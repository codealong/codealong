//! `config.toml`: apps, theme, accounts, projects and scan roots. Codealong writes it on first
//! run from what it finds. After that you edit it, or Settings does: its form sets each value
//! in place, leaving the rest of the file, comments included, as you wrote it; its config.toml
//! tab saves the text as typed, once it parses.
//!
//! The settings to act on are `current()`'s: in the app the last good ones, so a mistake in the
//! file never leaves it half working. That holds for what asks `current()` and no further:
//! a few functions here read the file themselves and give a default of their own while it has
//! an error (`theme`, `updates_check` and the others that call `load`), Settings reads it to
//! show its text and what's wrong with it (`view`), and `codealong config check` reads the
//! text it's asked to check (cli/setup.rs). A new setting is read through `current()`.
//! Codealong writes the file only from here: a setting changed in place goes through `update`,
//! under the file's lock, which reads the text as it is then; Settings' config.toml tab saves
//! the text as it was typed (`save_text_with`), whatever the file has become meanwhile.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

use crate::util::expand;

pub use crate::config_types::*;

mod reviews;
pub use reviews::*;
mod check;
pub use check::*;
mod edit;
pub use edit::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Config {
    #[serde(default = "default_scan")]
    pub scan: Vec<String>,
    #[serde(default)]
    pub apps: AppsCfg,
    #[serde(default)]
    pub appearance: AppearanceCfg,
    #[serde(default)]
    pub shortcuts: ShortcutsCfg,
    #[serde(default)]
    pub accounts: Vec<AccountCfg>,
    /// Per-harness defaults (`[harnesses.<harness>]`), inherited by accounts of that harness
    /// unless an account overrides them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub harnesses: BTreeMap<String, HarnessCfg>,
    #[serde(default)]
    pub projects: Vec<ProjectCfg>,
    #[serde(default)]
    pub decisions: DecisionsCfg,
    /// `[jev]` from before `[decisions]` (`LegacyJev`).
    #[serde(default, skip_serializing)] #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub jev: Option<LegacyJev>,
    /// `[router]` from before `[jev]`: its `enabled` turns the quick panel's suggestions on.
    /// Read, folded into `decisions`, and never written back.
    #[serde(default, skip_serializing)] #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub router: Option<LegacyRouter>,
    #[serde(default)]
    pub emblems: EmblemsCfg,
    #[serde(default)]
    pub search: SearchCfg,
    #[serde(default)]
    pub devices: DevicesCfg,
    #[serde(default)]
    pub updates: UpdatesCfg,
    #[serde(default)]
    pub limits: LimitsCfg,
    #[serde(default)]
    pub routing: RoutingCfg,
    #[serde(default)]
    pub sessions: SessionsCfg,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub paging: Option<PagingCfg>,
    #[serde(default)]
    pub reviews: ReviewsCfg,
    #[serde(default)]
    pub pull_requests: PullRequestsCfg,
    /// Your settings for particular repos, `[repos."github.com/owner/name"]`, by repo.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub repos: BTreeMap<String, RepoCfg>,
    #[serde(default)]
    pub queue: QueueCfg,
    #[serde(default)]
    pub sounds: SoundsCfg,
    #[serde(default)]
    pub experimental: ExperimentalCfg,
    #[serde(default)]
    pub voice: VoiceCfg,
    #[serde(default)]
    pub aside: AsideCfg,
    #[serde(default)]
    pub browser: BrowserCfg,
    #[serde(default)]
    pub debug: DebugCfg,
    /// API prices for models prices.json doesn't have or has wrong, `[prices."<model>"]`, in
    /// dollars per million tokens (prices.rs).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prices: BTreeMap<String, crate::prices::Price>,
    /// Named experiment presets, `[experiments."<name>"]` (experiments/mod.rs `PresetCfg`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub experiments: BTreeMap<String, crate::experiments::PresetCfg>,
}

/// A single provider for this machine. Existing paging configurations use Pushover.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum PagingProvider {
    #[default]
    Pushover,
    Bark,
}

impl PagingProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pushover => "pushover",
            Self::Bark => "bark",
        }
    }
}

/// The sessions that may interrupt you. Each provider's keys and destination stay together
/// in the OS secret store, outside the settings the app and agents read.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, deny_unknown_fields)]
pub struct PagingCfg {
    pub enabled: bool,
    pub provider: PagingProvider,
    pub allow: Vec<String>,
    pub include_note: bool,
    pub session_link: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            scan: default_scan(),
            apps: AppsCfg::default(),
            appearance: AppearanceCfg::default(),
            shortcuts: ShortcutsCfg::default(),
            accounts: Vec::new(),
            harnesses: BTreeMap::new(),
            projects: Vec::new(),
            decisions: DecisionsCfg::default(),
            jev: None,
            router: None,
            emblems: EmblemsCfg::default(),
            search: SearchCfg::default(),
            devices: DevicesCfg::default(),
            updates: UpdatesCfg::default(),
            limits: LimitsCfg::default(),
            routing: RoutingCfg::default(),
            sessions: SessionsCfg::default(),
            paging: None,
            reviews: ReviewsCfg::default(),
            pull_requests: PullRequestsCfg::default(),
            repos: BTreeMap::new(),
            queue: QueueCfg::default(),
            sounds: SoundsCfg::default(),
            experimental: ExperimentalCfg::default(),
            voice: VoiceCfg::default(),
            aside: AsideCfg::default(),
            browser: BrowserCfg::default(),
            debug: DebugCfg::default(),
            prices: BTreeMap::new(),
            experiments: BTreeMap::new(),
        }
    }
}

/// The alias TypeSafe moves to each release as it comes out; `jev-latest` waits until a release
/// is called stable (1.14 came out a week before it). Jev's model unless `[[decisions.models]]`
/// names another.
pub fn default_jev_model() -> String {
    "jev-preview".to_string()
}

/// `[jev]` from before `[decisions]`: its switches and its model. Read, folded into `decisions`,
/// and never written back.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LegacyJev {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub quick_panel: bool,
    #[serde(default)]
    pub sessions: bool,
    #[serde(default)]
    pub todos: bool,
    #[serde(default)]
    pub pull_requests: bool,
    #[serde(default)]
    pub prompts: bool,
    /// `emblems = true` from before `[emblems]`, when Jev gave sessions icons: folded into
    /// `[emblems]` as emoji.
    #[serde(default)]
    pub emblems: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct LegacyRouter {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub model: Option<String>,
}

/// Settings from config.toml's text, with an old `[jev]` or older `[router]` folded into
/// `[decisions]`, an old `[jev] emblems` into `[emblems]` and an old `[experimental] glass` into
/// `[appearance]`.
fn from_text(text: &str) -> std::result::Result<Config, toml::de::Error> {
    let mut cfg: Config = toml::from_str(text)?;
    let doc = text.parse::<toml_edit::DocumentMut>().ok();
    let has = |table: &str, key: &str| doc.as_ref().is_some_and(|d| d.get(table).and_then(|t| t.get(key)).is_some());
    let has_table = |name: &str| doc.as_ref().is_some_and(|d| d.get(name).is_some());
    if let Some(first) = cfg.reviews.reviewers.first().cloned() {
        if !has("reviews", "account") {
            cfg.reviews.account = first.account;
        }
        if !has("reviews", "model") {
            cfg.reviews.model = first.model.unwrap_or_default();
        }
    }
    cfg.reviews.reviewers.clear();
    if cfg.reviews.auto_approve && cfg.reviews.submit == ReviewSubmit::Never && !has("reviews", "submit") {
        cfg.reviews.submit = ReviewSubmit::Approve;
    }
    cfg.reviews.auto_approve = false;
    if cfg.jev.as_ref().is_some_and(|j| j.emblems) && !has_table("emblems") {
        cfg.emblems.kind = EmblemKind::Emoji;
    }
    // `[jev]` as `[decisions]` with Jev the only model, unless the file has `[decisions]` too,
    // which then has the say.
    if let Some(old) = cfg.jev.take().filter(|_| !has_table("decisions")) {
        let d = &mut cfg.decisions;
        (d.quick_panel, d.sessions, d.todos, d.pull_requests, d.prompts) = (old.quick_panel, old.sessions, old.todos, old.pull_requests, old.prompts);
        if let Some(m) = old.model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty() && *m != default_jev_model()) {
            d.models.push(DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: m, fallback: None });
        }
    }
    // As the old file has it, on or off: glass turned off as an experiment stays off now it's on by
    // default.
    if let Some(d) = doc.as_ref() {
        let said = |table: &str| d.get(table).and_then(|t| t.get("glass"));
        if let (Some(old), None) = (said("experimental").and_then(toml_edit::Item::as_bool), said("appearance")) {
            cfg.appearance.glass = old;
        }
    }
    cfg.experimental.glass = false;
    if let Some(old) = cfg.router.take() {
        if !has_table("jev") && !has_table("decisions") {
            cfg.decisions.quick_panel = old.enabled;
            if let Some(m) = old.model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty() && *m != default_jev_model()) {
                cfg.decisions.models.push(DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: m, fallback: None });
            }
        }
    }
    Ok(cfg)
}

/// Searching what was said in sessions (search.rs), not just their titles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SearchCfg {
    /// Sessions active in this many days have their prompts and replies searched; 0 turns it
    /// off. The board goes back 14 days, so that's the most.
    #[serde(default = "default_search_days")]
    pub days: u32,
}

impl Default for SearchCfg {
    fn default() -> Self {
        SearchCfg { days: default_search_days() }
    }
}

pub const MAX_SEARCH_DAYS: u32 = 14;

/// Session emblems (emblems.rs): something you can name beside each session's title, to tell it
/// from the sessions beside it at a glance and remember it by. Off until you turn it on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct EmblemsCfg {
    /// What each session gets.
    #[serde(default)]
    pub kind: EmblemKind,
    /// The account that draws them, for `drawn`: one whose harness draws (Codex). Empty, or one
    /// that can't now (turned off, gone), is the first that can (`drawing_account`).
    #[serde(default)]
    pub account: String,
    /// How they're drawn, for `drawn`, said to the account with each one. Empty is Codealong's
    /// own (`emblems::DRAWN_STYLE`).
    #[serde(default)]
    pub prompt: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum EmblemKind {
    /// None.
    #[default]
    Off,
    /// An emoji Jev picks for what the session works on, so it needs Jev's key.
    Emoji,
    /// A small picture an account draws of one thing that stands for it, an image turn of the
    /// account's usage each.
    Drawn,
}

impl EmblemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EmblemKind::Off => "off",
            EmblemKind::Emoji => "emoji",
            EmblemKind::Drawn => "drawn",
        }
    }
}

/// The account that draws emblems: `[emblems] account` while it can, else the first that can.
/// None when none can, which the engine says in a notice: a save isn't refused over it, so an
/// account can be turned off or removed without changing emblems first. Callers pass `can_draw`
/// so `config` has no direct `crate::harness` dependency; most callers use `harness::drawing_account`.
pub fn drawing_account_with<'a>(cfg: &'a Config, can_draw: impl Fn(&AccountCfg) -> bool) -> Option<&'a AccountCfg> {
    let draws = |a: &&AccountCfg| !a.disabled && can_draw(a);
    let named = cfg.emblems.account.trim();
    cfg.accounts.iter().filter(draws).find(|a| a.name == named).or_else(|| cfg.accounts.iter().find(draws))
}

fn default_search_days() -> u32 {
    MAX_SEARCH_DAYS
}

/// `[devices] automations` as config.toml writes it.
fn rank_word(r: AutomationsRank) -> &'static str {
    r.as_str()
}

fn yes() -> bool {
    true
}

/// What Codealong does about a session its account's usage limit stopped (`start::limit_moves`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct LimitsCfg {
    #[serde(default)]
    pub when_hit: WhenLimited,
    /// A session still stopped at its limit when the limit lifts, and still open where it stopped
    /// (reconnect.rs `open_where_it_stopped`), is told to carry on, unless its agent already did
    /// by itself.
    #[serde(default = "yes")]
    pub continue_when_lifted: bool,
}

impl Default for LimitsCfg {
    fn default() -> Self {
        LimitsCfg { when_hit: WhenLimited::default(), continue_when_lifted: true }
    }
}

/// Model groups (`[[routing.groups]]`), which group Auto starts from (`auto`), and what Jev is
/// told when suggesting an account and model for a start in the quick panel (`prompt`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct RoutingCfg {
    /// The group Auto starts from; empty uses the first account's harness by usage room.
    #[serde(default)]
    pub auto: String,
    /// What the decision model is told when `[decisions] quick_panel` is on, so it can suggest an account and model
    /// for what you type alongside where it goes; empty asks for no model suggestion.
    #[serde(default)]
    pub prompt: String,
    /// The room (percent) below an account's `usage_cap` that Auto and routing groups leave for
    /// the sessions already running on it rather than send every start there: Auto's soonest
    /// reset and a fallback group's next member go first once an account is this close to its
    /// cap. None is 5 (`start::BUFFER`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<u8>,
    #[serde(default)]
    pub groups: Vec<RoutingGroupCfg>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct RoutingGroupCfg {
    pub name: String,
    #[serde(default)]
    pub strategy: RoutingStrategy,
    /// Which accounts and models are in the group; empty means every enabled account that can
    /// start a session, on its own model.
    #[serde(default)]
    pub members: Vec<GroupMemberCfg>,
    /// A boundary (boundary.rs): only members whose provider says they're on a commercial plan
    /// count as in it, and what its members' sessions say stays with sessions in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boundary: bool,
    /// For a boundary, the decision model that may read its sessions (`jev`, or `none` for
    /// none); unset is Jev, whatever another default becomes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum RoutingStrategy {
    /// The member with the soonest weekly reset or the most room under its `usage_cap`.
    #[default]
    Usage,
    /// Rotates across members by the burn rate needed to spend their remaining room before reset,
    /// damped by short-window usage and in-flight sessions.
    Pace,
    /// Rotates across harnesses least-recently-used, then picks the best account of that
    /// harness by usage room.
    AlternateHarness,
    /// Rotates evenly across the group's members that have room.
    RoundRobin,
    /// The first of the group's members, in their order, with room under its `usage_cap` less
    /// the buffer (`[routing] buffer`); once every one is that close, the one with the most room.
    Fallback,
}

impl RoutingStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            RoutingStrategy::Usage => "usage",
            RoutingStrategy::Pace => "pace",
            RoutingStrategy::AlternateHarness => "alternate-harness",
            RoutingStrategy::RoundRobin => "round-robin",
            RoutingStrategy::Fallback => "fallback",
        }
    }

    pub fn word(self) -> &'static str {
        self.as_str()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct GroupMemberCfg {
    pub account: String,
    /// Empty for Auto's: the account's own, else the best other with room once its own limit is
    /// at the account's cap (`start::auto_model`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The effort level its sessions start at; empty for the account's own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
}

/// A sound when something starts to wait on you (sounds.rs): each the name of one of macOS's
/// sounds or one in ~/Library/Sounds, or "" for none. The defaults are a pop and a click, not
/// chimes (asked 2026-10-12).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SoundsCfg {
    /// A session asks you something, waits on a call to allow, or stopped with an error.
    #[serde(default = "default_needs_you_sound")]
    pub needs_you: String,
    /// A session's turn ended.
    #[serde(default = "default_your_turn_sound")]
    pub your_turn: String,
    /// A pull request asks for your review.
    #[serde(default)]
    pub review_requested: String,
    /// A meeting in your calendar is about to start, and Codealong offers to take its notes
    /// (meetings.rs): only with `[voice] meetings` on.
    #[serde(default = "default_meeting_sound")]
    pub meeting: String,
    /// In percent of the Mac's own volume.
    #[serde(default = "default_sound_volume")]
    pub volume: u32,
}

impl Default for SoundsCfg {
    fn default() -> Self {
        SoundsCfg { needs_you: default_needs_you_sound(), your_turn: default_your_turn_sound(), review_requested: String::new(), meeting: default_meeting_sound(), volume: default_sound_volume() }
    }
}

fn default_meeting_sound() -> String {
    crate::os::sound::meeting_default().into()
}

fn default_needs_you_sound() -> String {
    crate::os::sound::defaults().0.into()
}

fn default_your_turn_sound() -> String {
    crate::os::sound::defaults().1.into()
}

fn default_sound_volume() -> u32 {
    60
}

/// Automatic updates (updates.rs). Only release builds update themselves.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct UpdatesCfg {
    /// Look for a newer release now and then, and put it in place for the next launch. Asking
    /// (the app menu's Check for updates…) works either way.
    #[serde(default = "yes")]
    pub check: bool,
    /// Codealong Dev only: while the app is open, scripts/relaunch.sh builds a new copy but
    /// leaves it aside rather than quitting the app for it, and the app offers to switch to it
    /// (held.rs). A switch that changes the engine hands the server over in place, which takes
    /// seconds on a quiet Mac and has taken minutes on one short of memory (2026-12-03).
    #[serde(default)]
    pub hold: bool,
}

impl Default for UpdatesCfg {
    fn default() -> Self {
        UpdatesCfg { check: true, hold: false }
    }
}

impl Config {
    /// The shortcuts to register: those of an experiment that's off are off with it, whatever
    /// the file has them as.
    pub fn shortcuts_in_use(&self) -> ShortcutsCfg {
        let mut shortcuts = self.shortcuts.clone();
        if !self.experimental.voice {
            shortcuts.talk.clear();
            shortcuts.talk_orchestrator.clear();
            shortcuts.listen.clear();
        }
        shortcuts
    }
}

/// Voice's settings, which matter once `[experimental] voice` is on (Settings › Experimental).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct VoiceCfg {
    /// The language spoken, as a locale macOS has a speech model for ("en-US"). Empty for the
    /// Mac's own.
    #[serde(default)]
    pub locale: String,
    /// What you say to your orchestrator is sent as you let go of the key, rather than put in
    /// its box for you to read over first.
    #[serde(default)]
    pub send_on_release: bool,
    /// How often, in seconds, a session that listens is told what's new, at most.
    #[serde(default = "default_tell_every")]
    pub tell_every: u32,
    /// As a meeting in your calendar is about to start, Codealong offers to take its notes
    /// (meetings.rs). Off until you turn it on: it's what has macOS ask for your calendar.
    #[serde(default)]
    pub meetings: bool,
    /// Where your meetings are kept, a folder each. Empty for `meetings` beside this file.
    #[serde(default)]
    pub meetings_folder: String,
    /// The account a meeting's session is started on: an account, a routing group, or empty for
    /// what Auto picks. And its model, empty for the account's own.
    #[serde(default)]
    pub meeting_account: String,
    #[serde(default)]
    pub meeting_model: String,
    /// How many minutes before a meeting starts it's offered.
    #[serde(default = "default_meeting_lead")]
    pub meeting_lead: u32,
    /// How many minutes before a meeting starts the windows count down to it, quietly, until
    /// it's offered; 0 for no countdown.
    #[serde(default = "default_meeting_countdown")]
    pub meeting_countdown: u32,
    /// The calendars whose meetings aren't offered, by the ids macOS has for them: Settings
    /// lists every calendar to pick from.
    #[serde(default)]
    pub meeting_calendars_off: Vec<String>,
}

impl Default for VoiceCfg {
    fn default() -> Self {
        VoiceCfg {
            locale: String::new(),
            send_on_release: false,
            tell_every: default_tell_every(),
            meetings: false,
            meetings_folder: String::new(),
            meeting_account: String::new(),
            meeting_model: String::new(),
            meeting_lead: default_meeting_lead(),
            meeting_countdown: default_meeting_countdown(),
            meeting_calendars_off: Vec::new(),
        }
    }
}

fn default_meeting_lead() -> u32 {
    1
}

/// The most `[voice] meeting_lead` can be, in minutes: an offer is for a meeting about to start.
pub const MEETING_LEAD_MAX: u32 = 30;

fn default_meeting_countdown() -> u32 {
    5
}

/// The most `[voice] meeting_countdown` can be, in minutes.
pub const MEETING_COUNTDOWN_MAX: u32 = 60;

fn default_tell_every() -> u32 {
    20
}

/// The least `[voice] tell_every` can be: a session told more often than its turns take only
/// queues what it's told.
pub const TELL_EVERY_MIN: u32 = 5;

fn default_aside_enabled() -> bool {
    true
}

/// Aside Browser integration (`[aside]` in config.toml): tracks Aside sessions from
/// `~/.aside/accounts.json` outside coding-agent subscriptions (`[[accounts]]`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct AsideCfg {
    /// Track Aside sessions when Aside is installed on this machine (on by default).
    #[serde(default = "default_aside_enabled")]
    pub enabled: bool,
    /// Aside account IDs (`u/0`, `u/1`, ...) to leave out; empty includes every active profile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<u64>,
    /// Override for the `aside` CLI command; omitted uses `"aside"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

impl Default for AsideCfg {
    fn default() -> Self {
        AsideCfg { enabled: true, exclude: Vec::new(), command: None }
    }
}

/// One Aside Browser account from `~/.aside/accounts.json`, for Settings › General.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AsideProfile {
    pub id: u64,
    pub name: String,
    pub email: Option<String>,
}

/// What Codealong gives agents to drive a browser with (`[browser]` in config.toml).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct BrowserCfg {
    /// Every account's agents get Chrome DevTools' MCP server, `chrome-devtools`, which
    /// `codealong browser mcp` runs: the plugin carries it in a Claude Code account, and the
    /// other harnesses' own MCP settings list it (install.rs `devtools_mcp`). Off by default;
    /// turned off, what Codealong put in is taken out again.
    #[serde(default)]
    pub devtools_mcp: bool,
    /// Codealong presses Allow when Chrome asks "Allow remote debugging?" for a session's
    /// chrome-devtools-mcp, and only when every connection Chrome has open on the port comes
    /// from one a `codealong browser mcp` started (devtools/allow.rs). macOS only, with
    /// Accessibility allowed for the app. Off by default.
    #[serde(default)]
    pub allow_own_connections: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct DebugCfg {
    /// Appends timings to ~/Library/Logs/Codealong/perf.log (see perf.rs).
    #[serde(default)]
    pub perf_log: bool,
}

mod sessions;
pub use sessions::save_show_started_with;

/// Keyboard shortcuts that work whichever app is in front. An empty one is off.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ShortcutsCfg {
    /// Opens the quick panel: find a session, or start one.
    #[serde(default = "default_quick_panel")]
    pub quick_panel: String,
    /// Opens the quick panel on General chat, to start a chat of its own in no project rather
    /// than in a worktree (quick.rs `toggle_chat`).
    #[serde(default = "default_chat")]
    pub chat: String,
    /// Opens the first session that waits on you, to answer one after another: in the notch when
    /// the bar is docked there, else in the waiting window.
    #[serde(default = "default_waiting")]
    pub waiting: String,
    /// Opens the quick panel to improve Codealong itself: on Codealong's own project, with a
    /// picture of every Codealong window as it is (improve.rs).
    #[serde(default = "default_improve")]
    pub improve: String,
    /// Brings forward the board window you were in last, or hides Codealong when that window is
    /// the one you're in (front.rs `toggle_board`).
    #[serde(default = "default_main_window")]
    pub main_window: String,
    /// Held to talk to the session you're looking at: what you say goes into its box as you let
    /// go (dictation.rs). It does nothing until `[experimental] voice` is on.
    #[serde(default = "default_talk")]
    pub talk: String,
    /// Held to talk to the bot that keeps watch (an orchestrator: All projects' first, else a
    /// project's), whatever you're looking at.
    #[serde(default = "default_talk_orchestrator")]
    pub talk_orchestrator: String,
    /// Opens the quick panel set to listen: Codealong hears a meeting from then on, with a
    /// session started for it (meetings.rs `now`). It does nothing until `[experimental] voice`
    /// is on.
    #[serde(default = "default_listen")]
    pub listen: String,
}

impl Default for ShortcutsCfg {
    fn default() -> Self {
        ShortcutsCfg { quick_panel: default_quick_panel(), chat: default_chat(), waiting: default_waiting(), improve: default_improve(), main_window: default_main_window(), talk: default_talk(), talk_orchestrator: default_talk_orchestrator(), listen: default_listen() }
    }
}

/// The shortcuts a new config.toml has, written as Settings records them on each OS; Settings'
/// "Use …" buttons put them back (`ConfigView::default_shortcuts`).
#[derive(Clone, Copy, Debug)]
pub struct DefaultShortcuts {
    pub quick_panel: &'static str,
    pub chat: &'static str,
    pub waiting: &'static str,
    pub improve: &'static str,
    pub main_window: &'static str,
    pub talk: &'static str,
    pub talk_orchestrator: &'static str,
    pub listen: &'static str,
}

/// On macOS ⌥⌘ and the keys right of the letters, which sit together: ⌥⌘/ the quick panel, / for
/// search as in many apps (the other / keys are taken: ⌘/ comments out lines in editors, ⌘?
/// searches the Help menu, ⌃/ is undo in shells, which terminals send as ^_, and ⌥/ and ⌥⇧/ type ÷
/// and ¿); ⌥⌘' beside it, the quick panel set to a chat; ⌥⌘. what waits on you; ⌥⌘, improving
/// Codealong (⌘, alone is every app's Settings); ⌥⌘; the main window (⌘; alone checks spelling in
/// text apps). ⌥⌘ and a letter is mostly taken (⌥⌘M minimizes every window, ⌥⌘H hides the other
/// apps, the Finder's and Chrome's menus have most of the rest), and ⌥⌘0 to ⌥⌘9 switch projects in
/// Codealong's own windows; no macOS shortcut or common app's uses these. On Linux the same keys
/// with Ctrl and Alt, which desktops leave to apps; Super and a key is the desktop's own. The two
/// held to talk are the brackets beside them, a pair under one hand: editors fold code with ⌥⌘[
/// and ⌥⌘], which these take from them while voice is on. Listen now is ⌥⌘=, the key over the
/// brackets, so voice's three sit together. Not ⌥⌘\, the key beside them: 1Password shows its
/// Quick Access with it (its default from the macOS after 26, where it was ⇧⌘Space; read on
/// 2026-11-11 from support.1password.com/keyboard-shortcuts and from the app's own defaults, which
/// have both). macOS zooms the screen with ⌥⌘= only once Accessibility › Zoom's keyboard
/// shortcuts are turned on, which they aren't as it comes.
pub fn default_shortcuts() -> DefaultShortcuts {
    match crate::os::current() {
        crate::os::Os::MacOs => DefaultShortcuts { quick_panel: "Option+Cmd+/", chat: "Option+Cmd+'", waiting: "Option+Cmd+.", improve: "Option+Cmd+,", main_window: "Option+Cmd+;", talk: "Option+Cmd+[", talk_orchestrator: "Option+Cmd+]", listen: "Option+Cmd+=" },
        crate::os::Os::Linux | crate::os::Os::Windows => DefaultShortcuts { quick_panel: "Ctrl+Alt+/", chat: "Ctrl+Alt+'", waiting: "Ctrl+Alt+.", improve: "Ctrl+Alt+,", main_window: "Ctrl+Alt+;", talk: "Ctrl+Alt+[", talk_orchestrator: "Ctrl+Alt+]", listen: "Ctrl+Alt+=" },
    }
}

fn default_main_window() -> String {
    default_shortcuts().main_window.to_string()
}

fn default_talk() -> String {
    default_shortcuts().talk.to_string()
}

fn default_talk_orchestrator() -> String {
    default_shortcuts().talk_orchestrator.to_string()
}

fn default_listen() -> String {
    default_shortcuts().listen.to_string()
}

fn default_chat() -> String {
    default_shortcuts().chat.to_string()
}

fn default_improve() -> String {
    default_shortcuts().improve.to_string()
}

fn default_quick_panel() -> String {
    default_shortcuts().quick_panel.to_string()
}

fn default_waiting() -> String {
    default_shortcuts().waiting.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SessionTargetCfg {
    pub name: String,
    pub socket: String,
    pub accounts: Vec<String>,
}

impl SessionTargetCfg {
    pub fn shown(&self) -> crate::model::SessionTarget {
        crate::model::SessionTarget { name: self.name.clone(), accounts: self.accounts.clone() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct AppsCfg {
    /// A second way to start a session, in a local app listening on a Unix socket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub session_target: Option<SessionTargetCfg>,
    #[serde(default = "default_terminal")]
    pub terminal: String,
    #[serde(default = "default_editor")]
    pub editor: String,
    /// Preferred browser for opening links when no profile is picked (`""` for system default,
    /// `"aside"`, or `"chrome"`), and whose profiles list first in link menus.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub browser: String,
    #[serde(default)]
    pub new_terminal: NewTerminal,
    /// After bringing a session's terminal forward on another screen, moves the pointer to it
    /// (flash.rs). Off by default: the terminal is outlined either way.
    #[serde(default)]
    pub move_pointer: bool,
    /// How many minutes after a command Codealong ran in a tab of your terminal ends that the tab
    /// closes by itself, unless you took a shell there (terminal.rs `wrapper`); 0 keeps it open.
    #[serde(default = "default_close_command_tabs_after")]
    pub close_command_tabs_after: u32,
    /// When the sessions Codealong starts in a terminal run in tmux, shown in the terminal, rather
    /// than in the terminal itself (launch.rs `host_for`).
    #[serde(default)]
    pub tmux: TmuxUse,
    /// Where a session's new terminals and the commands you run from it (Run on a block, `!` in
    /// its box, an agent's request) open: in a terminal of Codealong's own under the session
    /// (terminals.rs), or in a tab of your terminal app (terminal.rs).
    #[serde(default)]
    pub run_in: RunIn,
}

impl Default for AppsCfg {
    fn default() -> Self {
        AppsCfg { session_target: None, terminal: default_terminal(), editor: default_editor(), browser: String::new(), new_terminal: NewTerminal::default(), move_pointer: false, close_command_tabs_after: default_close_command_tabs_after(), tmux: TmuxUse::default(), run_in: RunIn::default() }
    }
}

/// When a session Codealong starts in a terminal runs in tmux, in a server of Codealong's own,
/// with the terminal showing it: for every start, only while the screen is locked (when Ghostty
/// can't start a terminal, and a start would fail), or never. Linux's terminals are tmux
/// sessions whatever this says.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum TmuxUse {
    Always,
    #[default]
    WhenLocked,
    Never,
}

impl TmuxUse {
    pub fn as_str(self) -> &'static str {
        match self {
            TmuxUse::Always => "always",
            TmuxUse::WhenLocked => "when-locked",
            TmuxUse::Never => "never",
        }
    }
}

/// Long enough to read how a command ended, or to come back from another app and see it; what it
/// printed is kept a week whatever this says.
pub const CLOSE_COMMAND_TABS_AFTER: u32 = 10;

fn default_close_command_tabs_after() -> u32 {
    CLOSE_COMMAND_TABS_AFTER
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct AccountCfg {
    /// What you type, and what chips show: claude, claude-work, codex, opencode, antigravity, cursor.
    pub name: String,
    /// `claude`, `codex`, `opencode`, `antigravity` or `cursor`.
    #[cfg_attr(feature = "ts-bindings", ts(as = "crate::model::Harness"))]
    pub harness: String,
    pub home: String,
    /// The command that starts this account, used for `<command> --resume <id>`.
    #[serde(default)]
    pub command: Option<String>,
    /// Where a new session on this account starts unless you pick another: `terminal`,
    /// `background`, `claude-app`, `codex-app` or `codealong`. None leaves it to the usual place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub start: Option<String>,
    /// The command that runs this account's Agent Client Protocol adapter, for sessions
    /// Codealong runs itself (acp.rs). None uses the one `codealong install` adds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acp: Option<String>,
    /// What its plan costs you a month, in dollars: what the Analytics window counts as paid for it,
    /// a day's share at a time, against what its work would have cost at API prices (ledger.rs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly: Option<f64>,
    /// It pays for each token at API prices (an API key), so what its work cost at those prices
    /// is what was paid.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_token: bool,
    /// Turned off: Codealong starts nothing on it (a session, a resume, fork or move, a review,
    /// a helper, a side question), offers it nowhere, and neither reads its usage nor shows it
    /// in the usage bar. Its sessions still show on the board, and running ones still take
    /// what you send them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// Where Auto and routing groups pass over this account for one with more room (1 to 100
    /// percent); None is 90%.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_cap: Option<u8>,
    /// The Chrome profile signed in to this account's provider, by its name, the account signed
    /// in to it or its folder (chrome.rs `find`): a page its sessions made (`Session.artifacts`,
    /// a Claude artifact) opens there, wherever its link is clicked (`engine::open_link`). None
    /// opens them in the default browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_profile: Option<String>,
    /// Default effort level for sessions started on this account, overriding
    /// `[harnesses.<harness>] effort` and the harness's own config. None inherits the harness
    /// default, else the harness's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub effort: Option<String>,
}

/// Per-harness defaults (`[harnesses.<harness>]`), inherited by every account of that harness
/// unless the account sets its own override.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct HarnessCfg {
    /// Default effort level for sessions started on accounts of this harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub effort: Option<String>,
}

impl HarnessCfg {
    pub fn is_empty(&self) -> bool {
        self.effort.as_deref().map(str::trim).unwrap_or("").is_empty()
    }
}

impl Config {
    /// Configured default effort for `account`: the account's own `effort`, else its harness's
    /// `[harnesses.<harness>] effort`. None when neither sets one.
    pub fn default_effort_for<'a>(&'a self, account: &'a AccountCfg) -> Option<&'a str> {
        account
            .effort
            .as_deref()
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .or_else(|| {
                self.harnesses
                    .get(account.harness.trim())
                    .and_then(|h| h.effort.as_deref())
                    .map(str::trim)
                    .filter(|e| !e.is_empty())
            })
    }

    /// The default effort level a new start on `account` resolves to, and where it comes from:
    /// `"account"` (`[[accounts]] effort`), `"harness"` (`[harnesses.<harness>] effort`), or
    /// `"native"` (the harness's own config file).
    pub fn resolved_default_effort(&self, account: &AccountCfg, native: Option<String>) -> (Option<String>, Option<String>) {
        if let Some(e) = account.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
            return (Some(e.to_string()), Some("account".into()));
        }
        if let Some(e) = self.harnesses.get(account.harness.trim()).and_then(|h| h.effort.as_deref()).map(str::trim).filter(|e| !e.is_empty()) {
            return (Some(e.to_string()), Some("harness".into()));
        }
        if let Some(e) = native.map(|s| s.trim().to_string()).filter(|e| !e.is_empty()) {
            return (Some(e), Some("native".into()));
        }
        (None, None)
    }
}

impl AccountCfg {
    pub fn home_path(&self) -> PathBuf {
        expand(&self.home)
    }
    pub fn command(&self) -> &str {
        self.command.as_deref().unwrap_or(&self.name)
    }
    /// Canonical wire value for `start` (`Place::word`), trimming valid whitespace-padded words
    /// like `" terminal "` while preserving unrecognized values so unrelated Settings or Accounts
    /// saves surface a validation error instead of silently erasing the user's `start` line.
    pub fn canonical_start(&self) -> Option<String> {
        self.start.as_deref().map(|s| {
            codealong_peer::api::Place::from_word(s)
                .map_or_else(|| s.to_string(), |p| p.word().to_string())
        })
    }
    /// Refuses an account that's turned off (`disabled`): asked by whatever starts something on
    /// one.
    pub fn ensure_on(&self) -> Result<()> {
        if self.disabled {
            return Err(anyhow!("{} is turned off in Settings › Accounts.", self.name));
        }
        Ok(())
    }
}

/// The routing group Auto starts from in `project`: the project's `default`, else
/// `[routing] auto`; empty for Auto's own rule (the first account's harness by room).
pub fn auto_group<'a>(cfg: &'a Config, project: Option<&str>) -> &'a str {
    let own = project.and_then(|p| cfg.projects.iter().find(|x| x.name.trim() == p.trim())).and_then(|p| p.default.as_deref()).map(str::trim).filter(|d| !d.is_empty());
    own.unwrap_or_else(|| cfg.routing.auto.trim())
}

fn default_scan() -> Vec<String> {
    vec!["~/projects".to_string()]
}
fn default_terminal() -> String {
    crate::launch::default_terminal().to_string()
}
fn default_editor() -> String {
    "cursor".to_string()
}

// Codealong's own folders, on each OS.
pub use crate::os::dirs::{cache_dir, logs_dir, support_dir};

pub fn config_path() -> PathBuf {
    support_dir().join("config.toml")
}

/// Where a session that belongs to none of your projects starts: each in a folder of its own
/// in here (start.rs), all of them in one lane on the board (engine/reposcan.rs `chat_roots`).
pub fn chats_dir() -> PathBuf {
    support_dir().join("chats")
}

/// Loads the config, or `None` when there isn't one yet.
pub fn load() -> Result<Option<Config>> {
    read_text()?.map(|text| load_text(&text)).transpose()
}

/// The settings the app runs on, which its engine sets each time it reads config.toml: while the
/// file doesn't parse, the last good ones, as its notice says. None in a process with no app
/// engine (the `codealong` command, `--snapshot`), which reads the file instead.
static RUNNING: std::sync::RwLock<Option<std::sync::Arc<Config>>> = std::sync::RwLock::new(None);

/// Says which settings the app runs on (the engine, each time it reads config.toml).
pub fn running_on(cfg: &Config) {
    *RUNNING.write().unwrap_or_else(|e| e.into_inner()) = Some(std::sync::Arc::new(cfg.clone()));
}

/// For the app, which has no engine to read config.toml for it (view.rs): reads it again when it
/// changed since the last look, and runs on what it reads when it parses, so a mistake in it
/// leaves the last good settings, as the engine does. Each look is a `stat`.
pub fn follow_file() {
    static SEEN: std::sync::Mutex<Option<Option<std::time::SystemTime>>> = std::sync::Mutex::new(None);
    let stamp = std::fs::metadata(config_path()).and_then(|m| m.modified()).ok();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if *seen == Some(stamp) {
        return;
    }
    *seen = Some(stamp);
    match from_file(load()) {
        Ok(cfg) => running_on(&cfg),
        Err(e) => eprintln!("{e:#} The app goes on with the last good settings."),
    }
}

/// The settings to act on. In the app, the ones it runs on, so a mistake in config.toml never
/// leaves it half working: everything goes on with the last good settings and the notice says
/// what's wrong. Elsewhere config.toml itself (the defaults when there's none yet), and when it
/// doesn't read or parse, an error that says so and where to look, never the defaults in its
/// place: those have no accounts, and whatever acted on them would act on settings that aren't
/// yours.
pub fn current() -> Result<std::sync::Arc<Config>> {
    if let Some(cfg) = RUNNING.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(std::sync::Arc::clone) {
        return Ok(cfg);
    }
    from_file(load()).map(std::sync::Arc::new)
}

/// The settings `load` read from the file: the defaults when there's no file yet, and when it
/// doesn't read or parse, an error that says where to look.
fn from_file(loaded: Result<Option<Config>>) -> Result<Config> {
    match loaded {
        Ok(cfg) => Ok(cfg.unwrap_or_default()),
        Err(e) => Err(anyhow!("{e:#}. `codealong config check` says what's wrong with it.")),
    }
}

/// config.toml's text, or `None` when there isn't one yet.
pub fn read_text() -> Result<Option<String>> {
    let path = config_path();
    if !path.exists() {
        return Ok(None);
    }
    std::fs::read_to_string(&path).map(Some).with_context(|| format!("reading {}", path.display()))
}

/// The settings in config.toml's text, as `load` reads them.
pub fn load_text(text: &str) -> Result<Config> {
    from_text(text).with_context(|| format!("{} has an error", crate::util::tilde(&config_path())))
}

/// The theme the app runs on: `system` when there's no file yet or it has an error.
pub fn theme() -> Theme {
    current().map(|c| c.appearance.theme).unwrap_or_default()
}

/// The zoom the app runs on: actual size when there's no file yet or it has an error.
pub fn zoom() -> u32 {
    current().map_or(crate::zoom_scale::ACTUAL, |c| c.appearance.zoom)
}

/// The shortcuts the app runs on: the defaults when there's no file yet or it has an error.
pub fn shortcuts() -> ShortcutsCfg {
    current().unwrap_or_default().shortcuts_in_use()
}

/// Whether Codealong may look for updates by itself: yes when there's no file yet or it has an
/// error.
pub fn updates_check() -> bool {
    current().map(|c| c.updates.check).unwrap_or(true)
}

/// Whether a relaunch of Codealong Dev leaves its new copy aside while the app is open
/// (`[updates] hold`): no when there's no file yet or it has an error, so a relaunch goes ahead.
pub fn hold_builds() -> bool {
    current().is_ok_and(|c| c.updates.hold)
}

/// Whether the board's windows have glass (`[appearance] glass`, glass.rs).
pub fn glass() -> bool {
    current().map_or_else(|_| default_glass(), |c| c.appearance.glass)
}

/// The experiments turned on: none when there's no file yet or it has an error.
pub fn experimental() -> ExperimentalCfg {
    current().map(|c| c.experimental.clone()).unwrap_or_default()
}

/// Writes a new config.toml, for the first launch. Returns the text written, or the file's own
/// when one appeared meanwhile, which is left as it is.
pub fn write(cfg: &Config) -> Result<String> {
    let path = config_path();
    let _lock = crate::store::lock(&path)?;
    if let Some(there) = crate::store::text(&path)? {
        return Ok(there);
    }
    let text = render(cfg);
    crate::store::write(&path, &text)?;
    Ok(text)
}

/// Changes config.toml's text with `change` and writes it back, keeping everything `change`
/// leaves as written; returns what `change` answers alongside. See `update_at`.
fn update<R>(change: impl FnMut(&str) -> Result<(String, R)>) -> Result<R> {
    update_at(&config_path(), change)
}

/// The file's text as a change starts from: a new file's when there's none yet. One that's
/// there and can't be read (its permissions, text that isn't UTF-8) is an error, never the
/// defaults, which would be written over it with every account and project lost.
fn text_to_change(path: &Path) -> Result<String> {
    Ok(crate::store::text(path)?.unwrap_or_else(|| render(&Config::default())))
}

/// How every change Codealong makes to config.toml is made: the theme and zoom buttons, an Open
/// in menu, Settings, the account list. Each holds the one lock on `config.toml.lock`
/// (`store::lock`) from reading the file to writing it, so two of them, in this process or the
/// `codealong` command, never write over each other's change. An agent or an editor saving the
/// file by hand takes no lock, so the file is read again just before it's replaced, and a
/// change saved meanwhile is changed in turn rather than written over (a file that changes
/// under every try is left alone, with an error); only one saved in the moment between that
/// read and the write can be lost. Written through a temporary file (`store::write`), so the
/// watcher never reads half a file.
fn update_at<R>(path: &Path, mut change: impl FnMut(&str) -> Result<(String, R)>) -> Result<R> {
    let _lock = crate::store::lock(path)?;
    let mut text = text_to_change(path)?;
    for _ in 0..3 {
        let (changed, answer) = change(&text)?;
        let now = text_to_change(path)?;
        if now == text {
            crate::store::write(path, &changed)?;
            runs_on_written(path, &changed);
            return Ok(answer);
        }
        text = now;
    }
    Err(anyhow!("{} kept changing while Codealong saved it, so this change wasn't saved; try it again.", crate::util::tilde(path)))
}

/// What Codealong itself writes to config.toml is what the app runs on from then: a command that
/// acts on it (an install for an account just added) goes by it at once, not once the engine's
/// watcher has read the file again, which it still does to apply it. Only in the app, where the
/// engine said what it runs on (`running_on`), and only for config.toml itself.
fn runs_on_written(path: &Path, text: &str) {
    let mut running = RUNNING.write().unwrap_or_else(|e| e.into_inner());
    if running.is_some() && path == config_path() {
        if let Ok(cfg) = load_text(text) {
            *running = Some(std::sync::Arc::new(cfg));
        }
    }
}

/// `f` of `[prices]`, for what asks with every session it reads (its context meter's window,
/// prices.rs), so it neither copies the settings nor reads the file each time: the ones the app
/// runs on, else config.toml's as this process first read it (the command and `--snapshot`, which
/// don't live long), and none in tests, which mustn't depend on this Mac's.
pub fn with_prices<T>(f: impl FnOnce(&BTreeMap<String, crate::prices::Price>) -> T) -> T {
    if let Some(cfg) = RUNNING.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return f(&cfg.prices);
    }
    if crate::os::in_tests() {
        return f(&BTreeMap::new());
    }
    static READ: std::sync::OnceLock<BTreeMap<String, crate::prices::Price>> = std::sync::OnceLock::new();
    f(READ.get_or_init(|| current().map(|c| c.prices.clone()).unwrap_or_default()))
}

/// Whether the app's engine has read config.toml, or written a first run's: until then the
/// settings are the defaults, which a first run is about to replace.
pub fn read_by_the_app() -> bool {
    RUNNING.read().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// What the Settings form offers for `[apps]`: the terminal profiles installed here (see
/// launch.rs), and the editors installed here (editors.rs).
pub fn terminal_profiles() -> Vec<Profile> {
    crate::launch::profiles().filter(|(_, t)| t.installed()).map(|(id, t)| Profile { id: id.into(), name: t.name().into() }).collect()
}
pub fn editor_profiles() -> Vec<Profile> {
    crate::editors::installed()
}

/// What Settings works from: the settings as parsed, the file as written, and why it couldn't
/// be parsed, if it couldn't (then `config` is the defaults and the form stays read-only), and
/// the profiles the pickers offer.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    pub config: Config,
    pub text: String,
    pub path: String,
    pub error: Option<String>,
    pub terminals: Vec<Profile>,
    pub editors: Vec<Profile>,
    /// Installed browser choices for `[apps] browser` (`""` system default, `"aside"`, `"chrome"`).
    pub browsers: Vec<Profile>,
    /// Chrome and Aside profiles, ordered with `[apps] browser` first, for project/account/preview pickers.
    pub chrome_profiles: Vec<crate::chrome::Profile>,
    /// What a reviewer is told to do while `[reviews] prompt` is empty, for Settings to show and
    /// edit (autoreview.rs `INSTRUCTIONS`).
    pub review_prompt: String,
    /// The sounds `[sounds]` can name (sounds.rs `names`).
    pub sounds: Vec<String>,
    /// The shortcuts a new config.toml has on this OS, which Settings offers to put back.
    pub default_shortcuts: ShortcutsCfg,
    /// Whether tmux is where Codealong looks for it, for `[apps] tmux`.
    pub tmux_installed: bool,
    /// The terminal profiles that keep sessions out of sight and start them while the screen is
    /// locked by themselves (`Terminal::holds_sessions`), for which `[apps] tmux` matters only
    /// when it says always.
    pub holds_sessions: Vec<String>,
    /// Whether Aside Browser (`Aside.app`, `aside` CLI, or `~/.aside/accounts.json`) is on this machine.
    pub aside_installed: bool,
    /// Active Aside accounts from `~/.aside/accounts.json`, for Settings › General's profile switches.
    pub aside_profiles: Vec<AsideProfile>,
}

pub fn view() -> ConfigView {
    let path = config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    view_of(&text, &crate::util::tilde(&path))
}

fn view_of(text: &str, path: &str) -> ConfigView {
    let (mut config, error) = match from_text(text) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(e.to_string().trim().to_string())),
    };
    for a in &mut config.accounts {
        a.start = a.canonical_start();
    }
    let preferred = crate::chrome::Browser::from_id(&config.apps.browser);
    ConfigView { config, text: text.to_string(), path: path.to_string(), error, terminals: terminal_profiles(), editors: editor_profiles(), browsers: crate::chrome::browser_profiles(), chrome_profiles: crate::chrome::all_profiles(preferred), review_prompt: crate::autoreview::INSTRUCTIONS.to_string(), sounds: crate::sounds::names(), default_shortcuts: ShortcutsCfg::default(), tmux_installed: crate::launch::tmux_installed(), holds_sessions: crate::launch::profiles().filter(|(_, t)| t.holds_sessions()).map(|(id, _)| id.to_string()).collect(), aside_installed: crate::aside::is_installed(), aside_profiles: crate::aside::profiles() }
}

/// The settings in `text`, or why it can't be saved. Callers pass `efforts_of` so `config` has
/// no direct `crate::harness` dependency; most callers use `harness::parse_config`.
pub fn parse_with(text: &str, efforts_of: impl Fn(&AccountCfg) -> &'static [(&'static str, &'static str)]) -> Result<Config> {
    let cfg: Config = from_text(text).map_err(|e| anyhow!("{}", e.to_string().trim()))?;
    check_with(&cfg, efforts_of).map_err(anyhow::Error::msg)?;
    Ok(cfg)
}

/// remote matches.
pub fn project_with_folder<'a>(projects: &'a [ProjectCfg], path: &Path) -> Option<&'a ProjectCfg> {
    projects.iter().find(|p| p.folders.iter().any(|f| expand(f.trim()) == path))
}

/// Puts `folder` (as config.toml writes it, `~` for your home folder) in a project, keeping
/// everything else in config.toml as written: in `project`, or with none in a project of its
/// own, named after the folder (the one of that name, when there's one already). A folder a
/// Suggests one project per GitHub owner your agents worked in, named the way GitHub names
/// the owner (`display_name`), or by the owner's login when it has no name.
pub fn suggest_projects(owners: &BTreeMap<String, usize>, display_name: impl Fn(&str) -> Option<String>) -> Vec<ProjectCfg> {
    owners
        .keys()
        .map(|owner| ProjectCfg {
            name: display_name(owner).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| owner.clone()),
            repos: vec![format!("github.com/{owner}/*")],
            folders: vec![],
            chrome_profile: None,
            default: None,
            decisions: None,
            routing_prompt: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(cfg: &Config) -> std::result::Result<(), String> {
        crate::harness::check_config(cfg)
    }

    fn parse(text: &str) -> Result<Config> {
        crate::harness::parse_config(text)
    }

    #[test]
    fn provider_flag_protection_defaults_on_and_round_trips() {
        assert!(Config::default().sessions.block_flagged_sessions);
        for text in ["", "[sessions]\ncontinue_after_restart = false\n"] {
            assert!(parse(text).unwrap().sessions.block_flagged_sessions);
        }
        let mut cfg = Config::default();
        cfg.sessions.block_flagged_sessions = false;
        for text in [render(&cfg), with_config("# Keep this comment\n[sessions]\nlive_replies = false\n", &cfg).unwrap()] {
            assert!(!parse(&text).unwrap().sessions.block_flagged_sessions);
            assert!(text.contains("block_flagged_sessions = false"));
        }
    }

    /// A config.toml that doesn't parse is an error that says where to look, never the
    /// defaults, which have no accounts: what acted on those would act on settings that aren't
    /// yours. No file yet is the defaults.
    #[test]
    fn settings_that_dont_parse_are_an_error_not_the_defaults() {
        let broken = load_text("[[accounts]\nname = ");
        let e = from_file(broken.map(Some)).unwrap_err().to_string();
        assert!(e.ends_with("`codealong config check` says what's wrong with it."), "{e}");
        assert_eq!(from_file(Ok(None)).unwrap(), Config::default());
        let cfg = load_text("[[accounts]]\nname = \"work\"\nharness = \"claude\"\nhome = \"~/.claude\"\n").unwrap();
        assert_eq!(from_file(Ok(Some(cfg.clone()))).unwrap(), cfg);
    }

    #[test]
    fn renders_and_parses_back() {
        let cfg = Config {
            scan: vec!["~/projects".into()],
            apps: AppsCfg::default(),
            appearance: AppearanceCfg { theme: Theme::Dark, ..AppearanceCfg::default() },
            shortcuts: ShortcutsCfg { quick_panel: "Cmd+Ctrl+K".into(), chat: "Cmd+Ctrl+C".into(), waiting: "Ctrl+Option+N".into(), improve: "Ctrl+Option+I".into(), main_window: "Ctrl+Option+M".into(), talk: "Ctrl+Option+T".into(), talk_orchestrator: "Ctrl+Option+O".into(), listen: "Ctrl+Option+L".into() },
            accounts: vec![
                AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: Some(85), disabled: false, chrome_profile: None, effort: None },
                AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
            ],
            harnesses: BTreeMap::new(),
            projects: vec![ProjectCfg {
                name: "Spruce".into(),
                repos: vec!["github.com/sprucehq/*".into()],
                folders: vec!["~/projects/sparkhq/vault".into()],
                chrome_profile: Some("Work".into()),
                default: Some("authorized".into()),
                decisions: Some("luna".into()),
                routing_prompt: Some("Use authorized for production.".into()),
            }],
            decisions: DecisionsCfg {
                default: "jev".into(),
                quick_panel: true,
                sessions: false,
                todos: true,
                pull_requests: false,
                prompts: false,
                models: vec![
                    DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: "jev-1.13.0".into(), fallback: None },
                    DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: Some("jev".into()) },
                ],
            },
            jev: None,
            router: None,
            emblems: EmblemsCfg { kind: EmblemKind::Emoji, account: String::new(), prompt: "Pixel art, 16 by 16.".into() },
            search: SearchCfg { days: 7 },
            devices: DevicesCfg { enabled: true, name: "Studio".into(), tailscale: true, iroh: false, remote_control: true, in_bar: false, sync_todos: true, sync_dashboards: true, port: 47000, automations: AutomationsRank::Backup },
            updates: UpdatesCfg { check: false, hold: false },
            limits: LimitsCfg { when_hit: WhenLimited::Move, continue_when_lifted: false },
            routing: RoutingCfg {
                auto: "reviewers".into(),
                prompt: "Use Haiku for small edits.".into(),
                buffer: Some(8),
                groups: vec![RoutingGroupCfg {
                    name: "reviewers".into(),
                    strategy: RoutingStrategy::AlternateHarness,
                    members: vec![GroupMemberCfg { account: "claude".into(), model: "opus".into(), effort: String::new() }, GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }],
                    ..RoutingGroupCfg::default()
                }, RoutingGroupCfg {
                    name: "authorized".into(),
                    members: vec![GroupMemberCfg { account: "claude".into(), model: String::new(), effort: String::new() }],
                    boundary: true,
                    decisions: Some("none".into()),
                    ..RoutingGroupCfg::default()
                }],
            },
            paging: Some(PagingCfg { enabled: true, provider: PagingProvider::Bark, allow: vec!["bot:nightly".into()], include_note: false, session_link: true }),
            sessions: SessionsCfg { block_flagged_sessions: false, continue_after_network_error: false, continue_after_sign_in: false, continue_after_restart: false, resume_for_sessions_it_started: false, resume_for_any_session: false, resume_for_pr_news: false, live_replies: true, hibernate_after: 0, keep_done_worktrees: 7, show_started: false, agent_move: AgentMove::Move },
            reviews: ReviewsCfg { auto: true, account: "claude".into(), model: "opus".into(), effort: String::new(), other_harness: true, drafts: true, prompt: "Start two subagents.\nThen combine their findings.".into(), start: ReviewStart::Codealong, post: ReviewPost::None, submit: ReviewSubmit::Approve, auto_approve: false, reviewers: Vec::new(), verify: true, verify_account: String::new(), verify_model: String::new(), own: OwnReviewsCfg::default(), team_instructions: String::new(), never_submit: Vec::new() },
            pull_requests: PullRequestsCfg { nudge_by_default: true, nudge_about: NudgeAbout::FeedbackAndChecks, triage_nudges: true, nudge_bots: Vec::new(), rerequest_after_fixes: false, reviews_first: true },
            repos: BTreeMap::from([("github.com/sprucehq/web".to_string(), RepoCfg { reviews: ReviewsPatch { auto: Some(true), account: Some("codex".into()), post: Some(ReviewPost::Draft), own: OwnReviewsPatch { send: Some(false), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, pull_requests: PullRequestsPatch { nudge_about: Some(NudgeAbout::Feedback), reviews_first: Some(false), ..PullRequestsPatch::default() } })]),
            queue: QueueCfg { order: vec!["reviews".into(), "needs".into(), "unread".into(), "due".into()], due_within: 2 },
            sounds: SoundsCfg { needs_you: "Tink".into(), your_turn: String::new(), review_requested: "Purr".into(), meeting: "Glass".into(), volume: 35 },
            experimental: ExperimentalCfg { boards: true, voice: true, analytics: true, experiments: true, dashboards: true, heartbeat: true, glass: false },
            voice: VoiceCfg { locale: "en-GB".into(), send_on_release: true, tell_every: 45, meetings: true, meetings_folder: "~/Meetings".into(), meeting_account: String::new(), meeting_model: "haiku".into(), meeting_lead: 2, meeting_countdown: 10, meeting_calendars_off: vec!["C1".into(), "C2".into()] },
            aside: AsideCfg { enabled: true, exclude: vec![1], command: None },
            browser: BrowserCfg { devtools_mcp: true, allow_own_connections: true },
            debug: DebugCfg::default(),
            prices: BTreeMap::new(),
            experiments: BTreeMap::new(),
        };
        let parsed: Config = toml::from_str(&render(&cfg)).unwrap();

        assert_eq!(parsed, cfg);
    }

    #[test]
    fn saving_accounts_keeps_the_rest_of_the_file() {
        let text = render(&Config {
            accounts: vec![AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }],
            projects: vec![ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None }],
            ..Config::default()
        });
        let text = text.replace("[apps]\n", "[apps]\n# my editor of choice\n");
        let accounts = vec![
            AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
            AccountCfg { name: "claude3".into(), harness: "claude".into(), home: "~/.claude3".into(), command: Some("CLAUDE_CONFIG_DIR=~/.claude3 claude".into()), start: Some("background".into()), acp: None, monthly: None, per_token: false, usage_cap: Some(80), disabled: false, chrome_profile: Some("Work".into()), effort: None },
        ];
        let out = with_accounts(&text, &accounts).unwrap();
        assert!(out.contains("# my editor of choice"));
        assert!(out.contains("# Harness accounts."));
        assert!(out.find("claude3").unwrap() < out.find("[[projects]]").unwrap());
        let parsed: Config = toml::from_str(&out).unwrap();
        assert_eq!(parsed.accounts, accounts);
        assert_eq!(parsed.projects.len(), 1);
    }

    #[test]
    fn rejects_bad_accounts() {
        let a = |name: &str, home: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: home.into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        assert!(check_accounts(&[a("claude", "~/.claude"), a("claude", "~/.claude2")]).is_err());
        assert!(check_accounts(&[a("claude", "~/.claude"), a("claude2", "~/.claude")]).is_err());
        assert!(check_accounts(&[a("my claude", "~/.claude")]).is_err());
        assert!(check_accounts(&[a("claude", "~/.claude"), a("claude2", "~/.claude2")]).is_ok());
        let start = |place: &str| AccountCfg { start: Some(place.into()), ..a("claude2", "~/.claude2") };
        assert!(check_accounts(&[start("background")]).is_ok());
        assert!(check_accounts(&[start("claude-app")]).is_err(), "the Claude app runs ~/.claude only");
        assert!(check_accounts(&[start("the moon")]).is_err());
        assert!(check_accounts(&[AccountCfg { usage_cap: Some(0), ..a("claude", "~/.claude") }]).is_err());
        assert!(check_accounts(&[AccountCfg { usage_cap: Some(101), ..a("claude", "~/.claude") }]).is_err());
        assert!(check_accounts(&[AccountCfg { usage_cap: Some(85), ..a("claude", "~/.claude") }]).is_ok());
        assert!(check_accounts(&[AccountCfg { chrome_profile: Some(" ".into()), ..a("claude", "~/.claude") }]).unwrap_err().contains("chrome_profile is empty"));
        assert!(check_accounts(&[AccountCfg { effort: Some(" ".into()), ..a("claude", "~/.claude") }]).unwrap_err().contains("effort is empty"));
        assert!(check_accounts(&[AccountCfg { effort: Some("turbo".into()), ..a("claude", "~/.claude") }]).is_err());
        assert!(check_accounts(&[AccountCfg { effort: Some("xhigh".into()), ..a("claude", "~/.claude") }]).is_ok());
    }

    #[test]
    fn harness_and_account_default_efforts_round_trip_and_validate() {
        let mut cfg = Config {
            accounts: vec![
                AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
                AccountCfg { name: "claude-work".into(), harness: "claude".into(), home: "~/.claude-work".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: Some("max".into()) },
                AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
            ],
            harnesses: BTreeMap::from([
                ("claude".to_string(), HarnessCfg { effort: Some("high".into()) }),
                ("codex".to_string(), HarnessCfg { effort: Some("xhigh".into()) }),
            ]),
            ..Config::default()
        };
        assert_eq!(cfg.default_effort_for(&cfg.accounts[0]), Some("high"));
        assert_eq!(cfg.default_effort_for(&cfg.accounts[1]), Some("max"));
        assert_eq!(cfg.default_effort_for(&cfg.accounts[2]), Some("xhigh"));
        assert_eq!(cfg.resolved_default_effort(&cfg.accounts[1], Some("low".into())), (Some("max".into()), Some("account".into())));
        assert_eq!(cfg.resolved_default_effort(&cfg.accounts[0], Some("low".into())), (Some("high".into()), Some("harness".into())));

        // Render and parse round-trip preserves [harnesses.*] and per-account effort.
        let rendered = render(&cfg);
        assert!(rendered.contains("[harnesses.claude]\neffort = \"high\""), "{rendered}");
        assert!(rendered.contains("effort = \"max\""), "{rendered}");
        let parsed: Config = toml::from_str(&rendered).unwrap();
        assert_eq!(parsed.harnesses, cfg.harnesses);
        assert_eq!(parsed.accounts, cfg.accounts);

        // In-place update removes empty [harnesses] tables and preserves other comments.
        let commented = rendered.replace("[apps]\n", "[apps]\n# keep me\n");
        cfg.harnesses.clear();
        assert_eq!(cfg.resolved_default_effort(&cfg.accounts[0], Some("low".into())), (Some("low".into()), Some("native".into())));
        assert_eq!(cfg.resolved_default_effort(&cfg.accounts[0], None), (None, None));
        let cleared = with_config(&commented, &cfg).unwrap();
        assert!(cleared.contains("# keep me"));
        assert!(!cleared.contains("[harnesses"));
        assert!(toml::from_str::<Config>(&cleared).unwrap().harnesses.is_empty());

        // Validation rejects unknown harnesses, unsupported harnesses, and unknown effort levels.
        let efforts_of = |a: &AccountCfg| match a.harness.as_str() {
            "claude" => &[("low", "Low"), ("high", "High"), ("max", "Max")][..],
            _ => &[],
        };
        let mut bad = cfg.clone();
        bad.harnesses.insert("bogus".into(), HarnessCfg { effort: Some("high".into()) });
        assert!(check_harnesses_with(&bad.harnesses, efforts_of).unwrap_err().contains("[harnesses.bogus] isn't a harness"));
        bad.harnesses = BTreeMap::from([("cursor".into(), HarnessCfg { effort: Some("high".into()) })]);
        assert!(check_harnesses_with(&bad.harnesses, efforts_of).unwrap_err().contains("takes no effort level"));
        bad.harnesses = BTreeMap::from([("claude".into(), HarnessCfg { effort: Some("ultra".into()) })]);
        assert!(check_harnesses_with(&bad.harnesses, efforts_of).unwrap_err().contains("claude takes low, high, max"));
        bad.harnesses = BTreeMap::from([("claude".into(), HarnessCfg { effort: Some(" ".into()) })]);
        assert!(check_harnesses_with(&bad.harnesses, efforts_of).unwrap_err().contains("effort is empty"));
        bad.harnesses = BTreeMap::from([("claude".into(), HarnessCfg { effort: Some("high".into()) })]);
        assert!(check_harnesses_with(&bad.harnesses, efforts_of).is_ok());

        // Targeted `with_harness_effort` preserves unrelated account edits and inline comments.
        let with_comment = "[[accounts]]\nname = \"claude\" # primary account\nharness = \"claude\"\nhome = \"~/.claude\"\neffort = \"max\" # keep this override\n";
        let updated = with_harness_effort(with_comment, "claude", Some("high"), efforts_of).unwrap();
        assert!(updated.contains("# primary account"), "{updated}");
        assert!(updated.contains("# keep this override"), "{updated}");
        let reparsed: Config = toml::from_str(&updated).unwrap();
        assert_eq!(reparsed.harnesses.get("claude").and_then(|h| h.effort.as_deref()), Some("high"));
        assert_eq!(reparsed.accounts[0].effort.as_deref(), Some("max"));

        // Inline TOML table representations for `[harnesses]` update cleanly and reparse.
        let inline_sub = "[harnesses]\ncodex = { effort = \"low\" }\n";
        let codex_efforts = |a: &AccountCfg| match a.harness.as_str() {
            "codex" => &[("low", "Low"), ("high", "High")][..],
            _ => &[],
        };
        let inline_sub_out = with_harness_effort(inline_sub, "codex", Some("high"), codex_efforts).unwrap();
        assert_eq!(toml::from_str::<Config>(&inline_sub_out).unwrap().harnesses["codex"].effort.as_deref(), Some("high"), "{inline_sub_out}");

        let inline_root = "harnesses = { codex = { effort = \"low\" } }\n";
        let inline_root_out = with_harness_effort(inline_root, "codex", Some("high"), codex_efforts).unwrap();
        assert_eq!(toml::from_str::<Config>(&inline_root_out).unwrap().harnesses["codex"].effort.as_deref(), Some("high"), "{inline_root_out}");
    }

    #[test]
    fn fills_defaults() {
        let cfg: Config = toml::from_str("").unwrap();
        // The first terminal installed here; Terminal comes with macOS.
        assert_eq!(cfg.apps.terminal, crate::launch::default_terminal());
        assert_eq!(cfg.apps.editor, "cursor");
        assert_eq!(cfg.apps.new_terminal, NewTerminal::Project);
        assert_eq!(cfg.scan, vec!["~/projects".to_string()]);
        assert_eq!(cfg.appearance.theme, Theme::System);
    }

    #[test]
    fn reads_the_theme() {
        let cfg: Config = toml::from_str("[appearance]\ntheme = \"dark\"\n").unwrap();
        assert_eq!(cfg.appearance.theme, Theme::Dark);
        let err = toml::from_str::<Config>("[appearance]\ntheme = \"auto\"\n").unwrap_err().to_string();
        assert!(err.contains("system") && err.contains("light") && err.contains("dark"), "{err}");
    }

    #[test]
    fn setting_the_theme_adds_appearance_after_apps() {
        // A file written before there was a theme: no [appearance] table.
        let text = render(&Config {
            accounts: vec![AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }],
            projects: vec![ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None }],
            ..Config::default()
        });
        let start = text.find(APPEARANCE_COMMENT).unwrap();
        let end = text.find("\n# Harness accounts.").unwrap();
        let old = format!("{}{}", &text[..start], &text[end + 1..]);
        assert!(!old.contains("[appearance]"));

        let out = with_theme(&old, Theme::Dark).unwrap();
        let parsed: Config = toml::from_str(&out).unwrap();
        assert_eq!(parsed.appearance.theme, Theme::Dark);
        assert_eq!(parsed.accounts.len(), 1);
        assert_eq!(parsed.projects.len(), 1);
        assert!(out.find("[apps]").unwrap() < out.find("[appearance]").unwrap());
        assert!(out.find("[appearance]").unwrap() < out.find("[[accounts]]").unwrap());
        assert!(out.contains(&format!("{APPEARANCE_COMMENT}[appearance]\ntheme = \"dark\"\n")));
        // Saving again changes the one value and nothing else.
        assert_eq!(with_theme(&out, Theme::Dark).unwrap(), out);
        assert_eq!(with_theme(&out, Theme::Light).unwrap(), out.replace("theme = \"dark\"", "theme = \"light\""));
    }

    #[test]
    fn setting_the_theme_keeps_comments() {
        let text = "scan = [\"~/code\"]\n\n[appearance]\n# mine\ntheme = \"light\" # for daytime\n\n[apps]\neditor = \"zed\"\n";
        let out = with_theme(text, Theme::System).unwrap();
        assert_eq!(out, text.replace("\"light\"", "\"system\""));
        assert!(with_theme("scan = [", Theme::Dark).is_err());
    }

    #[test]
    fn picking_an_editor_changes_only_the_editor() {
        let text = "scan = [\"~/code\"]\n\n[apps]\n# mine\neditor = \"cursor\" # for now\nterminal = \"ghostty\"\n";
        let out = with_editor(text, "vscode").unwrap();
        assert_eq!(out, text.replace("\"cursor\"", "\"vscode\""));
        // A file without [apps] gets one, commented as a new file's is.
        let out = with_editor("scan = [\"~/code\"]\n", "zed").unwrap();
        assert!(out.contains(&format!("{APPS_COMMENT}[apps]\neditor = \"zed\"\n")), "{out}");
        assert_eq!(toml::from_str::<Config>(&out).unwrap().apps.editor, "zed");
        assert!(with_editor("scan = [", "zed").is_err());
    }

    #[test]
    fn a_start_from_the_quick_panel_sets_only_its_accounts_start() {
        let text = "scan = [\"~/code\"]\n\n# Harness accounts.\n[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = \"~/.claude\"\nstart = \"terminal\" # for now\n\n[[accounts]]\nname = \"claude2\"\nharness = \"claude\"\nhome = \"~/.claude2\"\nusage_cap = 85\n\n[[accounts]]\nname = \"codex\"\nharness = \"codex\"\nhome = \"~/.codex\"\n";
        let out = with_start(text, &["claude".into(), "claude2".into()], "background").unwrap();
        let want = text.replace("\"terminal\" # for now", "\"background\" # for now").replace("usage_cap = 85\n", "usage_cap = 85\nstart = \"background\"\n");
        assert_eq!(out, want);
        let starts: Vec<Option<String>> = toml::from_str::<Config>(&out).unwrap().accounts.into_iter().map(|a| a.start).collect();
        assert_eq!(starts, vec![Some("background".into()), Some("background".into()), None]);
        assert!(with_start("scan = [", &["claude".into()], "terminal").is_err());
    }

    #[test]
    fn accounts_move_into_the_order_given_as_written() {
        let text = "scan = [\"~/code\"]\n\n# Harness accounts.\n\n[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = \"~/.claude\"\nstart = \"terminal\" # for now\n\n# The work one.\n[[accounts]]\nname = \"claude2\"\nharness = \"claude\"\nhome = \"~/.claude2\"\nusage_cap = 85\n\n[[accounts]]\nname = \"opencode\"\nharness = \"opencode\"\nhome = \"~/.local/share/opencode\"\ndisabled = true\n\n[[accounts]]\nname = \"codex\"\nharness = \"codex\"\nhome = \"~/.codex\"\npreferred = true\n\n[[projects]]\nname = \"Mine\"\n";
        // The usage bar leaves out the account that's off: it keeps its place.
        let out = with_account_order(text, &["codex".into(), "claude".into(), "claude2".into()]).unwrap();
        let want = "scan = [\"~/code\"]\n\n# Harness accounts.\n\n[[accounts]]\nname = \"codex\"\nharness = \"codex\"\nhome = \"~/.codex\"\npreferred = true\n\n[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = \"~/.claude\"\nstart = \"terminal\" # for now\n\n[[accounts]]\nname = \"opencode\"\nharness = \"opencode\"\nhome = \"~/.local/share/opencode\"\ndisabled = true\n\n# The work one.\n[[accounts]]\nname = \"claude2\"\nharness = \"claude\"\nhome = \"~/.claude2\"\nusage_cap = 85\n\n[[projects]]\nname = \"Mine\"\n";
        assert_eq!(out, want);
        let (before, after) = (toml::from_str::<Config>(text).unwrap().accounts, toml::from_str::<Config>(&out).unwrap().accounts);
        let names: Vec<&str> = after.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["codex", "claude", "opencode", "claude2"]);
        // So the engine has nothing to read again for it.
        assert!(same_accounts(&before, &after));
        assert!(!same_accounts(&before, &after[1..]));
        // Back again, it's the file it was.
        assert_eq!(with_account_order(&out, &["claude".into(), "claude2".into(), "codex".into()]).unwrap(), text);
        // The same order, or names it doesn't have, change nothing.
        assert_eq!(with_account_order(text, &["claude".into(), "claude2".into(), "codex".into()]).unwrap(), text);
        assert_eq!(with_account_order(text, &["gone".into(), "claude".into()]).unwrap(), text);
        assert!(with_account_order("scan = [", &["claude".into()]).is_err());
    }

    #[test]
    fn accounts_moved_take_the_places_they_held_among_themselves() {
        let listed = [Some("a"), Some("b"), Some("c"), Some("d")];
        let names = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(moved_order(&listed, &names(&["d", "a", "b", "c"])), [3, 0, 1, 2]);
        // b is left out: it stays second.
        assert_eq!(moved_order(&listed, &names(&["c", "a", "d"])), [2, 1, 0, 3]);
        assert_eq!(moved_order(&listed, &names(&["b", "b", "a", "x"])), [1, 0, 2, 3]);
        assert_eq!(split_comment("\n# Accounts.\n\n# Mine.\n"), ("\n# Accounts.\n\n", "# Mine.\n"));
        assert_eq!(split_comment("# Mine.\n"), ("", "# Mine.\n"));
        assert_eq!(split_comment("\n"), ("\n", ""));
    }

    #[test]
    fn a_new_file_has_the_theme() {
        let cfg = Config { appearance: AppearanceCfg { theme: Theme::Light, ..AppearanceCfg::default() }, ..Config::default() };
        let text = render(&cfg);
        assert!(text.contains("[appearance]\ntheme = \"light\"\n"));
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), cfg);
    }

    /// `text` with `item` added to its `scan` list, as a change that keeps everything else would.
    fn scanning(text: &str, item: &str) -> Result<(String, ())> {
        let mut doc: toml_edit::DocumentMut = text.parse()?;
        doc["scan"].as_array_mut().unwrap().push(item);
        Ok((doc.to_string(), ()))
    }

    fn scanned(path: &Path) -> Vec<String> {
        from_text(&std::fs::read_to_string(path).unwrap()).unwrap().scan
    }

    #[test]
    fn changes_to_the_settings_from_two_places_at_once_both_land() {
        let dir = crate::fixtures::scratch("config-update");
        let path = dir.join("config.toml");
        // No file yet: a change starts from a new one's text.
        update_at(&path, |t| with_theme(t, Theme::Dark).map(|t| (t, ()))).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        assert_eq!(from_text(&first).unwrap(), Config { appearance: AppearanceCfg { theme: Theme::Dark, ..AppearanceCfg::default() }, ..Config::default() });
        // Settings and the theme buttons, say, each changing the file as the other does.
        let each = 25;
        let threads: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|who| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..each {
                        update_at(&path, |t| scanning(t, &format!("{who}{i}"))).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let scan = scanned(&path);
        for who in ["a", "b"] {
            assert_eq!(scan.iter().filter(|s| s.starts_with(who)).count(), each, "{scan:?}");
        }
        assert_eq!(from_text(&std::fs::read_to_string(&path).unwrap()).unwrap().appearance.theme, Theme::Dark, "the first change is kept too");
    }

    #[test]
    fn a_change_saved_by_hand_meanwhile_is_changed_in_turn() {
        let dir = crate::fixtures::scratch("config-by-hand");
        let path = dir.join("config.toml");
        std::fs::write(&path, "scan = [\"~/projects\"]\n").unwrap();
        // An agent saves the file, taking no lock, while the theme is being set.
        let mut tries = 0;
        update_at(&path, |t| {
            tries += 1;
            if tries == 1 {
                std::fs::write(&path, "scan = [\"~/projects\", \"~/work\"]\n").unwrap();
            }
            scanning(t, "~/src")
        })
        .unwrap();
        assert_eq!(tries, 2);
        assert_eq!(scanned(&path), ["~/projects", "~/work", "~/src"]);
        // One that changes under every try is left as it is.
        let mut n = 0;
        let e = update_at(&path, |t| {
            n += 1;
            std::fs::write(&path, format!("scan = [\"{n}\"]\n")).unwrap();
            scanning(t, "~/src")
        })
        .unwrap_err();
        assert!(e.to_string().contains("kept changing while Codealong saved it"), "{e}");
        assert_eq!(scanned(&path), ["3"]);
    }

    #[test]
    fn a_config_that_cannot_be_read_is_never_replaced_by_the_defaults() {
        let dir = crate::fixtures::scratch("config-unreadable");
        let path = dir.join("config.toml");
        // Not UTF-8: read_to_string fails, as it does for a file without permission to read it.
        let bytes = b"[[accounts]]\nname = \"w\xffrk\"\n".to_vec();
        std::fs::write(&path, &bytes).unwrap();
        let e = update_at(&path, |t| with_theme(t, Theme::Light).map(|t| (t, ()))).unwrap_err().to_string();
        assert!(e.starts_with("Couldn't read ") && e.contains("config.toml"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        // A change that can't be made leaves the file as it is too.
        std::fs::write(&path, "scan = [").unwrap();
        assert!(update_at(&path, |t| with_theme(t, Theme::Light).map(|t| (t, ()))).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "scan = [");
    }

    #[test]
    fn zooming_steps_the_file_in_place_and_only_a_zoomed_one_says_it() {
        use crate::zoom_scale::Step;
        let text = render(&Config::default());
        assert!(!text.contains("zoom ="), "actual size isn't written");
        let (bigger, zoom) = with_zoom_step(&text, Step::In).unwrap();
        assert_eq!(zoom, 110);
        assert!(bigger.contains("[appearance]\ntheme = \"system\"\nzoom = 110\n"), "{bigger}");
        assert_eq!(parse(&bigger).unwrap().appearance.zoom, 110);
        // Back to actual size, a file that says its zoom keeps saying it.
        let (back, zoom) = with_zoom_step(&bigger, Step::Actual).unwrap();
        assert_eq!((zoom, back.contains("zoom = 100\n")), (100, true));
        assert_eq!(with_zoom_step(&text, Step::Actual).unwrap(), (text.clone(), 100));
        // A zoom written by hand steps to the next one, with its comment kept; a file without
        // [appearance] gets the table.
        let (out, zoom) = with_zoom_step("[appearance]\nzoom = 115 # big screen\n", Step::Out).unwrap();
        assert_eq!((out.as_str(), zoom), ("[appearance]\nzoom = 110 # big screen\n", 110));
        let (out, _) = with_zoom_step("scan = []\n\n[apps]\nterminal = \"ghostty\"\n", Step::Out).unwrap();
        assert!(out.contains(&format!("{APPEARANCE_COMMENT}[appearance]\nzoom = 90\n")), "{out}");
        assert!(with_zoom_step("scan = [", Step::In).is_err());
        assert!(parse("[appearance]\nzoom = 400\n").unwrap_err().to_string().contains("zoom is 400"));
    }

    #[test]
    fn devices_are_opt_in_and_saved_in_place() {
        // A file from before [devices] doesn't get the table until something in it changes.
        let text = render(&full());
        assert!(!text.contains("[devices]"));
        assert!(!with_config(&text, &full()).unwrap().contains("[devices]"));

        let on = Config { devices: DevicesCfg { enabled: true, remote_control: true, ..DevicesCfg::default() }, ..full() };
        let out = with_config(&text, &on).unwrap();
        assert!(out.contains(DEVICES_COMMENT), "{out}");
        assert!(out.contains("[devices]\nenabled = true\ntailscale = true\niroh = true\nremote_control = true\n"), "{out}");
        assert!(out.find("[devices]").unwrap() > out.find("[search]").unwrap_or(0));
        assert!(!out.contains("port ="), "the default port isn't written");
        assert_eq!(parse(&out).unwrap().devices, on.devices);

        // Turning it back off keeps the table, with the value changed in place.
        let off = with_config(&out, &full()).unwrap();
        assert!(off.contains("[devices]\nenabled = false"));
        assert!(parse(&"[devices]\nport = 80\n".to_string()).is_err(), "ports under 1024 are refused");

        // A first choice for shared automations isn't written; a backup or never is, and reads back.
        assert!(!out.contains("automations ="), "{out}");
        let backup = Config { devices: DevicesCfg { automations: AutomationsRank::Backup, ..on.devices.clone() }, ..full() };
        let out = with_config(&out, &backup).unwrap();
        assert!(out.contains("remote_control = true\nautomations = \"backup\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().devices.automations, AutomationsRank::Backup);
        let never = Config { devices: DevicesCfg { automations: AutomationsRank::Never, ..on.devices.clone() }, ..full() };
        let never_out = with_config(&out, &never).unwrap();
        assert!(never_out.contains("remote_control = true\nautomations = \"never\"\n"), "{never_out}");
        assert_eq!(parse(&never_out).unwrap().devices.automations, AutomationsRank::Never);
        assert!(parse("[devices]\nautomations = \"sometimes\"\n").is_err());

        // Other devices' sessions in the bar are on unless turned off, which is written and reads
        // back; turned on again, the line stays, changed in place.
        assert!(!out.contains("in_bar ="), "{out}");
        assert!(parse("[devices]\nenabled = true\n").unwrap().devices.in_bar);
        let apart = Config { devices: DevicesCfg { in_bar: false, ..backup.devices.clone() }, ..full() };
        let out = with_config(&out, &apart).unwrap();
        assert!(out.contains("in_bar = false\n"), "{out}");
        assert!(!parse(&out).unwrap().devices.in_bar);
        let together = with_config(&out, &backup).unwrap();
        assert!(together.contains("in_bar = true\n"), "{together}");
        assert!(render(&apart).contains("remote_control = true\nin_bar = false\n"));
    }

    fn full() -> Config {
        Config {
            scan: vec!["~/projects".into(), "~/work".into()],
            apps: AppsCfg::default(),
            appearance: AppearanceCfg { theme: Theme::Dark, ..AppearanceCfg::default() },
            shortcuts: ShortcutsCfg::default(),
            accounts: vec![
                AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
                AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
            ],
            harnesses: BTreeMap::new(),
            projects: vec![
                ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec!["~/projects/sparkhq/vault".into()], chrome_profile: None, default: None, decisions: None, routing_prompt: None },
                ProjectCfg { name: "Spur".into(), repos: vec!["github.com/spurhq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None },
            ],
            decisions: DecisionsCfg::default(),
            jev: None,
            router: None,
            emblems: EmblemsCfg::default(),
            search: SearchCfg::default(),
            devices: DevicesCfg::default(),
            updates: UpdatesCfg::default(),
            limits: LimitsCfg::default(),
            routing: RoutingCfg::default(),
            sessions: SessionsCfg::default(),
            paging: None,
            reviews: ReviewsCfg::default(),
            pull_requests: PullRequestsCfg::default(),
            repos: BTreeMap::new(),
            queue: QueueCfg::default(),
            sounds: SoundsCfg::default(),
            experimental: ExperimentalCfg::default(),
            voice: VoiceCfg::default(),
            aside: AsideCfg::default(),
            browser: BrowserCfg::default(),
            debug: DebugCfg { perf_log: true },
            prices: BTreeMap::new(),
            experiments: BTreeMap::new(),
        }
    }

    #[test]
    fn a_limit_is_suggested_unless_the_file_says_to_move() {
        assert_eq!(toml::from_str::<Config>("").unwrap().limits.when_hit, WhenLimited::Suggest);
        let old = render(&full());
        assert!(!old.contains("[limits]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[limits]"));
        let moving = Config { limits: LimitsCfg { when_hit: WhenLimited::Move, ..LimitsCfg::default() }, ..full() };
        let out = with_config(&old, &moving).unwrap();
        assert!(out.contains("[limits]\nwhen_hit = \"move\"\ncontinue_when_lifted = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap().limits.when_hit, WhenLimited::Move);
        // Back to suggesting keeps the table, the value changed in place.
        assert!(with_config(&out, &full()).unwrap().contains("[limits]\nwhen_hit = \"suggest\""));
        assert!(parse(&"[limits]\nwhen_hit = \"wait\"\n".to_string()).is_err());
    }

    #[test]
    fn paging_is_opt_in_and_settings_keep_the_grants_and_privacy_choices() {
        let old = render(&full());
        assert!(!old.contains("[paging]"));
        let off = parse("[paging]\nallow = [\"bot:nightly\"]\n").unwrap().paging.unwrap();
        assert!(!off.enabled && !off.include_note && !off.session_link);
        assert_eq!(off.provider, PagingProvider::Pushover);
        assert!(parse("[paging]\nprovider = \"unknown\"").is_err());
        assert!(parse("[paging]\nprovider = \"bark\"\ndevice_key = \"keep out\"").is_err());
        let on = PagingCfg { enabled: true, provider: PagingProvider::Bark, include_note: true, ..off };
        let cfg = Config { paging: Some(on.clone()), ..full() };
        let text = with_config(&old, &cfg).unwrap();
        assert_eq!(parse(&text).unwrap().paging, Some(on));
        let off = Config { paging: Some(PagingCfg::default()), ..cfg };
        assert_eq!(parse(&with_config(&text, &off).unwrap()).unwrap().paging, off.paging);
        assert!(parse("[paging]\ntoken = \"keep this out of settings\"").is_err());
    }

    #[test]
    fn agent_move_asks_by_default_and_round_trips() {
        assert_eq!(toml::from_str::<Config>("").unwrap().sessions.agent_move, AgentMove::Ask);
        let old = render(&full());
        assert!(!old.contains("agent_move"), "{old}");
        let moving = Config { sessions: SessionsCfg { agent_move: AgentMove::Move, ..SessionsCfg::default() }, ..full() };
        let out = with_config(&old, &moving).unwrap();
        assert!(out.contains("agent_move = \"move\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().sessions.agent_move, AgentMove::Move);
        // Switching back to ask keeps the key written in place.
        let back = with_config(&out, &full()).unwrap();
        assert!(back.contains("agent_move = \"ask\"\n"), "{back}");
        assert_eq!(parse(&back).unwrap().sessions.agent_move, AgentMove::Ask);
        assert!(parse(&"[sessions]\nagent_move = \"never\"\n".to_string()).is_err());
    }

    #[test]
    fn a_session_carries_on_when_its_limit_lifts_unless_the_file_says_not_to() {
        assert!(toml::from_str::<Config>("").unwrap().limits.continue_when_lifted);
        // A file from before the setting reads as on, and keeps the table it had.
        let older = parse(&"[limits]\nwhen_hit = \"move\"\n".to_string()).unwrap();
        assert!(older.limits.continue_when_lifted);
        let off = Config { limits: LimitsCfg { continue_when_lifted: false, ..LimitsCfg::default() }, ..full() };
        let out = with_config(&render(&full()), &off).unwrap();
        assert!(out.contains("[limits]\nwhen_hit = \"suggest\"\ncontinue_when_lifted = false\n"), "{out}");
        assert!(!parse(&out).unwrap().limits.continue_when_lifted);
    }

    #[test]
    fn a_file_from_when_nudging_was_a_setting_still_reads_and_loses_it_when_saved() {
        let old = format!("{}\n[pull_requests]\nwhen_approved = \"nudge\"\n", render(&full()));
        assert_eq!(parse(&old).unwrap(), full());
        let out = with_config(&old, &full()).unwrap();
        assert!(!out.contains("pull_requests]") && !out.contains("when_approved"), "{out}");
        // A table someone keeps other things in stays, without the key.
        let kept = with_config(&format!("{old}theirs = 1\n"), &full()).unwrap();
        assert!(kept.contains("[pull_requests]\ntheirs = 1") && !kept.contains("when_approved"), "{kept}");
        // Nudging by default takes its place.
        let on = Config { pull_requests: PullRequestsCfg { nudge_by_default: true, ..Default::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("[pull_requests]\nnudge_by_default = true\n") && !out.contains("when_approved"), "{out}");
    }

    #[test]
    fn the_queue_goes_by_the_default_order_until_the_file_changes_it() {
        let d = toml::from_str::<Config>("").unwrap().queue;
        assert_eq!((d.kinds(), d.due_within), (QUEUE_KINDS.map(String::from).to_vec(), 0));
        let old = render(&full());
        assert!(!old.contains("[queue]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[queue]"));
        let mine = Config { queue: QueueCfg { order: vec!["due".into(), "needs".into(), "unread".into()], due_within: 1 }, ..full() };
        let out = with_config(&old, &mine).unwrap();
        assert!(out.contains(&format!("{QUEUE_COMMENT}[queue]\norder = [\"due\", \"needs\", \"unread\"]\ndue_within = 1\n")), "{out}");
        assert!(out.find("[queue]").unwrap() < out.find("[sounds]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), mine);
        assert_eq!(parse(&render(&mine)).unwrap(), mine);
        // Back to the default, the table stays, saying so.
        let back = with_config(&out, &full()).unwrap();
        assert!(back.contains("[queue]\norder = [\"needs\", \"reviews\", \"merges\", \"due\", \"unread\", \"ready\"]\ndue_within = 0\n"), "{back}");
    }

    #[test]
    fn migrating_an_old_queue_adds_merges_after_reviews_once() {
        // Any earlier stock [queue] comment is refreshed, while keeping the rest of the order,
        // user comments and due_within.
        let earlier = "# What waits on you, in the order the notch, the waiting window and a session's panel go through it:\n# \"needs\", sessions that need you; \"reviews\", PRs waiting on your review; \"due\", todos due; \"unread\", sessions\n# whose turn ended; \"ready\", todos ready to start, which come last. One left out doesn't wait on you, but\n# sessions always do.\n# due_within: how many days before its due date a todo comes due: 0 on the day.\n";
        let old = format!("# Keep my note.\n{earlier}[queue]\norder = [\"needs\", \"reviews\", \"due\", \"unread\"] # mine\ndue_within = 1\n");
        let migrated = with_queue_merges(&old).unwrap().expect("migrates old queue");
        assert!(migrated.contains(&format!("# Keep my note.\n{QUEUE_COMMENT}[queue]\norder = [\"needs\", \"reviews\", \"merges\", \"due\", \"unread\"] # mine\ndue_within = 1\n")), "{migrated}");
        assert_eq!(parse(&migrated).unwrap().queue, QueueCfg { order: vec!["needs".into(), "reviews".into(), "merges".into(), "due".into(), "unread".into()], due_within: 1 });
        // Already migrated (or already naming merges): untouched.
        assert_eq!(with_queue_merges(&migrated).unwrap(), None);
        assert_eq!(with_queue_merges("[queue]\norder = [\"merges\", \"needs\", \"reviews\", \"unread\"]\n").unwrap(), None);
        // Reviews put first: merges still goes right after reviews.
        let first = with_queue_merges("[queue]\norder = [\"reviews\", \"needs\", \"unread\"]\n").unwrap().unwrap();
        assert_eq!(parse(&first).unwrap().queue.kinds(), vec!["reviews", "merges", "needs", "unread"]);
        // Reviews already turned off, no [queue] table, or no order key: untouched.
        assert_eq!(with_queue_merges("[queue]\norder = [\"needs\", \"due\", \"unread\"]\n").unwrap(), None);
        assert_eq!(with_queue_merges("scan = [\"~/projects\"]\n").unwrap(), None);
        assert_eq!(with_queue_merges("[queue]\ndue_within = 2\n").unwrap(), None);
        // Broken TOML errors rather than silently passing.
        assert!(with_queue_merges("[queue\norder = [").is_err());

        // End-to-end once-only behavior on disk: a missing or broken file doesn't flip `done`;
        // once migrated, turning merges off later isn't undone on the next launch.
        let dir = crate::fixtures::scratch("queue-merges-migrate");
        let path = dir.join("config.toml");
        let mut done = false;
        assert!(!migrate_queue_merges_at(&path, &mut done).unwrap() && !done);
        std::fs::write(&path, "[queue\norder = [").unwrap();
        assert!(migrate_queue_merges_at(&path, &mut done).is_err() && !done);
        std::fs::write(&path, &old).unwrap();
        assert!(migrate_queue_merges_at(&path, &mut done).unwrap() && done);
        assert_eq!(parse(&std::fs::read_to_string(&path).unwrap()).unwrap().queue.kinds(), vec!["needs", "reviews", "merges", "due", "unread"]);
        // User turns merges back off in Settings: the next startup leaves it off.
        let off = "[queue]\norder = [\"needs\", \"reviews\", \"due\", \"unread\"]\ndue_within = 1\n";
        std::fs::write(&path, off).unwrap();
        assert!(!migrate_queue_merges_at(&path, &mut done).unwrap() && done);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), off);
        // A file with no [queue] (or reviews already off) marks `done` without rewriting it.
        let mut fresh = false;
        std::fs::write(&path, "scan = [\"~/projects\"]\n").unwrap();
        assert!(!migrate_queue_merges_at(&path, &mut fresh).unwrap() && fresh);
    }

    #[test]
    fn what_the_queue_leaves_out_doesnt_wait_but_sessions_always_do() {
        let queue = |order: &[&str], due_within: u32| QueueCfg { order: order.iter().map(|k| k.to_string()).collect(), due_within };
        // Reviews, merges and ready todos out: they don't wait; the rest in your order.
        let q = queue(&["due", "unread", "needs"], 0);
        assert_eq!(q.kinds(), vec!["due", "unread", "needs"]);
        assert!(!q.waits("reviews") && !q.waits("merges") && !q.waits("ready") && q.waits("due"));
        assert_eq!(check_queue(&q), Ok(()));
        // Reviews and merges move and turn off apart from each other.
        let q = queue(&["merges", "needs", "unread"], 0);
        assert_eq!(q.kinds(), vec!["merges", "needs", "unread"]);
        assert!(!q.waits("reviews") && q.waits("merges"));
        assert_eq!(check_queue(&q), Ok(()));
        // A session's kind left out goes where the default has it among the rest, and is said.
        let q = queue(&["reviews", "ready"], 0);
        assert_eq!(q.kinds(), vec!["needs", "reviews", "unread", "ready"]);
        assert_eq!(check_queue(&q).unwrap_err(), "[queue] order leaves out \"needs\": sessions always wait on you, so it goes where the default order has it.");
        // Ready ones go last wherever they're put, and that's said too.
        let q = queue(&["ready", "due", "needs", "unread"], 0);
        assert_eq!(q.kinds(), vec!["due", "needs", "unread", "ready"]);
        assert_eq!(check_queue(&q).unwrap_err(), "[queue] order has \"ready\" before another: todos ready to start come once nothing else waits on you, so it goes last.");
        assert_eq!(queue(&["ready", "due"], 0).kinds(), vec!["needs", "due", "unread", "ready"]);
        // A name that isn't a kind is passed over, and one named twice goes where it's first.
        let q = queue(&["needs", "Reviews", "unread", "needs"], 0);
        assert_eq!(q.kinds(), vec!["needs", "unread"]);
        assert!(check_queue(&q).unwrap_err().starts_with("[queue] order has \"Reviews\", which is none of \"needs\", "));
        assert_eq!(check_queue(&queue(&["needs", "unread", "needs"], 0)).unwrap_err(), "[queue] order has \"needs\" twice.");
        // Days ahead, up to a month.
        assert_eq!(check_queue(&queue(&["needs", "unread"], 31)).unwrap_err(), "[queue] due_within is 31; it's in days, 30 at the most.");
        assert_eq!(queue(&["needs", "unread"], 45).settled(), queue(&["needs", "unread"], 30));
        let mut cfg = full();
        // macOS's sounds aren't on every computer the test runs on.
        cfg.sounds.needs_you = String::new();
        cfg.sounds.your_turn = String::new();
        cfg.sounds.meeting = String::new();
        cfg.queue = queue(&["needs"], 0);
        assert!(check(&cfg).unwrap_err().starts_with("[queue] order leaves out \"unread\""));
    }

    #[test]
    fn experiments_are_off_until_the_file_turns_one_on() {
        assert!(!toml::from_str::<Config>("").unwrap().experimental.boards);
        let old = render(&full());
        // The table itself: the shortcuts' comment names it.
        assert!(!old.contains("\n[experimental]\n"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("\n[experimental]\n"));
        let on = Config { experimental: ExperimentalCfg { boards: true, ..Default::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{EXPERIMENTAL_COMMENT}[experimental]\nboards = true\n")), "{out}");
        assert!(out.find("[sounds]").unwrap() < out.find("\n[experimental]\n").unwrap(), "{out}");
        assert!(out.find("\n[experimental]\n").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Turned off again, the table stays, saying so.
        let off = with_config(&out, &full()).unwrap();
        assert!(off.contains("[experimental]\nboards = false"), "{off}");
        assert_eq!(parse(&off).unwrap(), full());
        // The heartbeat, turned on in Settings, is written and read back, and stays said once off.
        assert!(!toml::from_str::<Config>("").unwrap().experimental.heartbeat);
        let beats = Config { experimental: ExperimentalCfg { heartbeat: true, ..Default::default() }, ..full() };
        let out = with_config(&old, &beats).unwrap();
        assert!(out.contains("\nheartbeat = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), beats);
        assert_eq!(parse(&render(&beats)).unwrap(), beats);
        assert!(with_config(&out, &full()).unwrap().contains("\nheartbeat = false\n"));
    }

    #[test]
    fn glass_is_on_by_default_on_macos_and_a_file_says_it_only_when_it_differs() {
        use crate::os::{as_if, Os};
        // Read with `from_text`, not `parse`: as if on macOS, the fixture's sounds are macOS's, which
        // `check` looks for in folders a Linux or Windows runner hasn't.
        // Elsewhere there's no glass to turn on.
        for os in [Os::Linux, Os::Windows] {
            as_if(os, || assert!(!toml::from_str::<Config>("").unwrap().appearance.glass, "{os:?}"));
        }
        for (os, default) in [(Os::MacOs, true)] {
            as_if(os, || {
                assert_eq!(toml::from_str::<Config>("").unwrap().appearance.glass, default, "{os:?}");
                let old = render(&full());
                assert!(!old.contains("glass = "), "{old}");
                // Set the other way, the file says so; set back, the line it has stays, saying so.
                let other = Config { appearance: AppearanceCfg { glass: !default, ..full().appearance }, ..full() };
                let out = with_config(&old, &other).unwrap();
                assert!(out.contains(&format!("[appearance]\ntheme = \"dark\"\nglass = {}\n", !default)), "{out}");
                assert_eq!(from_text(&out).unwrap(), other);
                assert_eq!(from_text(&render(&other)).unwrap(), other);
                let back = with_config(&out, &full()).unwrap();
                assert!(back.contains(&format!("[appearance]\ntheme = \"dark\"\nglass = {default}\n")), "{back}");
                assert_eq!(from_text(&back).unwrap(), full());
            });
        }
    }

    #[test]
    fn keys_show_by_default_and_a_file_says_so_only_once_turned_off() {
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        assert!(toml::from_str::<Config>("").unwrap().appearance.show_keys);
        let old = render(&full());
        assert!(!old.contains("show_keys ="), "{old}");
        let off = Config { appearance: AppearanceCfg { show_keys: false, ..full().appearance }, ..full() };
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("[appearance]\ntheme = \"dark\"\nshow_keys = false\n"), "{out}");
        assert_eq!(from_text(&out).unwrap(), off);
        assert_eq!(from_text(&render(&off)).unwrap(), off);
        // Turned on again, the line it has stays, saying so.
        let back = with_config(&out, &full()).unwrap();
        assert!(back.contains("show_keys = true\n"), "{back}");
        assert_eq!(from_text(&back).unwrap(), full());
    }

    #[test]
    fn tools_fold_by_default_and_a_file_says_so_only_once_changed() {
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        assert_eq!(toml::from_str::<Config>("").unwrap().appearance.tools, ToolDisplay::Folded);
        let old = render(&full());
        assert!(!old.contains("tools ="), "{old}");
        for mode in [ToolDisplay::Compact, ToolDisplay::Detailed, ToolDisplay::Zen] {
            let changed = Config { appearance: AppearanceCfg { tools: mode, ..full().appearance }, ..full() };
            let out = with_config(&old, &changed).unwrap();
            assert!(out.contains(&format!("tools = \"{}\"\n", mode.as_str())), "{out}");
            assert_eq!(from_text(&out).unwrap(), changed);
            assert_eq!(from_text(&render(&changed)).unwrap(), changed);
            // Put back to the default, the line stays saying so.
            let back = with_config(&out, &full()).unwrap();
            assert!(back.contains("tools = \"folded\"\n"), "{back}");
            assert_eq!(from_text(&back).unwrap(), full());
        }
    }

    #[test]
    fn glass_from_when_it_was_an_experiment_moves_to_appearance_on_or_off() {
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        for was in [true, false] {
            let now = Config { appearance: AppearanceCfg { glass: was, ..full().appearance }, ..full() };
            let old = render(&full()).replace("[appearance]\n", &format!("[experimental]\nboards = false\nglass = {was}\n\n[appearance]\n"));
            assert_eq!(from_text(&old).unwrap(), now, "{was}");
            let out = with_config(&old, &now).unwrap();
            assert!(out.contains("[experimental]\nboards = false\n\n"), "{out}");
            assert_eq!(from_text(&out).unwrap(), now, "{out}");
        }
        // Set where it is now, it isn't set again from where it was.
        let old = render(&full()).replace("[appearance]\n", "[experimental]\nboards = false\nglass = true\n\n[appearance]\n");
        let both = old.replace("theme = \"dark\"\n", "theme = \"dark\"\nglass = false\n");
        assert!(!from_text(&both).unwrap().appearance.glass);
    }

    #[test]
    fn voice_is_off_until_the_file_turns_it_on_and_brings_its_settings_and_keys() {
        let none = toml::from_str::<Config>("").unwrap();
        assert!(!none.experimental.voice);
        assert_eq!(none.voice, VoiceCfg { locale: String::new(), send_on_release: false, tell_every: 20, meetings: false, meetings_folder: String::new(), meeting_account: String::new(), meeting_model: String::new(), meeting_lead: 1, meeting_countdown: 5, meeting_calendars_off: Vec::new() });
        let old = render(&full());
        assert!(!old.contains("\n[voice]\n") && !old.contains("\ntalk = ") && !old.contains("voice = "), "{old}");
        // Turned on in a file from before it: the flag, and the keys held to talk, which the
        // file didn't have.
        let on = Config { experimental: ExperimentalCfg { voice: true, ..Default::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("[experimental]\nboards = false\nvoice = true\n"), "{out}");
        let talk = default_shortcuts().talk;
        assert!(out.contains(&format!("talk = \"{talk}\"\ntalk_orchestrator = ")), "{out}");
        assert!(!out.contains("\n[voice]\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Its settings get their table once one isn't the default, after the experiments.
        let set = Config { voice: VoiceCfg { locale: "en-GB".into(), send_on_release: true, tell_every: 45, meetings: true, meetings_folder: "~/Meetings".into(), meeting_model: "haiku".into(), meeting_lead: 5, meeting_countdown: 15, meeting_calendars_off: vec!["C1".into()], ..VoiceCfg::default() }, ..on.clone() };
        let out = with_config(&out, &set).unwrap();
        assert!(
            out.contains(&format!("{VOICE_COMMENT}[voice]\nlocale = \"en-GB\"\nsend_on_release = true\ntell_every = 45\nmeetings = true\nmeetings_folder = \"~/Meetings\"\nmeeting_account = \"\"\nmeeting_model = \"haiku\"\nmeeting_lead = 5\nmeeting_countdown = 15\nmeeting_calendars_off = [\"C1\"]\n")),
            "{out}"
        );
        assert!(out.find("\n[experimental]\n").unwrap() < out.find("\n[voice]\n").unwrap(), "{out}");
        assert!(out.find("\n[voice]\n").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), set);
        assert_eq!(parse(&render(&set)).unwrap(), set);
        // `on_speakers` is gone: a file that has it still reads, and loses it once written.
        let had = out.replace("meeting_calendars_off = [\"C1\"]\n", "meeting_calendars_off = [\"C1\"]\non_speakers = true\n");
        assert_eq!(parse(&had).unwrap(), set);
        let written = with_config(&had, &set).unwrap();
        assert!(!written.contains("on_speakers") && written.contains("meeting_calendars_off = [\"C1\"]\n"), "{written}");
        // The keys held to talk take nothing while voice is off: another shortcut can have them.
        let talk = default_shortcuts().talk;
        let taken = |voice: bool| Config { shortcuts: ShortcutsCfg { quick_panel: talk.into(), ..ShortcutsCfg::default() }, experimental: ExperimentalCfg { voice, ..Default::default() }, ..full() };
        assert_eq!(check(&taken(false)), Ok(()));
        assert_eq!(check(&taken(true)).unwrap_err(), "[shortcuts] talk is the same keys as quick_panel; one press can only do one of them.");
        // A session told more often than its turns take only queues what it's told.
        let err = check(&Config { voice: VoiceCfg { tell_every: 1, ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] tell_every is 1; it's in seconds, 5 at the least.");
        let err = check(&Config { voice: VoiceCfg { meeting_lead: 45, ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] meeting_lead is 45; it's in minutes, 30 at the most.");
        let err = check(&Config { voice: VoiceCfg { meeting_countdown: 90, ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] meeting_countdown is 90; it's in minutes, 60 at the most.");
        // A meeting's session starts on an account or a routing group there is, or on Auto.
        let err = check(&Config { voice: VoiceCfg { meeting_account: "nobody".into(), ..VoiceCfg::default() }, ..full() }).unwrap_err();
        assert_eq!(err, "[voice] meeting_account is nobody, which is no account or routing group here.");
        for on in ["", "auto", full().accounts[0].name.as_str()] {
            assert!(check(&Config { voice: VoiceCfg { meeting_account: on.into(), ..VoiceCfg::default() }, ..full() }).is_ok(), "{on}");
        }
    }

    #[test]
    fn nudging_by_default_is_off_until_the_file_turns_it_on() {
        assert!(!toml::from_str::<Config>("").unwrap().pull_requests.nudge_by_default);
        let old = render(&full());
        assert!(!old.contains("[pull_requests]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[pull_requests]"));
        let on = Config { pull_requests: PullRequestsCfg { nudge_by_default: true, ..Default::default() }, reviews: ReviewsCfg { auto: true, ..ReviewsCfg::default() }, ..full() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{PULL_REQUESTS_COMMENT}[pull_requests]\nnudge_by_default = true\n")), "{out}");
        assert!(out.find("[reviews]").unwrap() < out.find("[pull_requests]").unwrap(), "{out}");
        assert!(out.find("[pull_requests]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Turned off again, the table stays, saying so.
        let off = with_config(&out, &Config { reviews: on.reviews.clone(), ..full() }).unwrap();
        assert!(off.contains("[pull_requests]\nnudge_by_default = false"), "{off}");
        // What a nudge tells of is everything until the file says otherwise, with or without
        // nudging by default.
        assert_eq!(toml::from_str::<Config>("").unwrap().pull_requests.nudge_about, NudgeAbout::Everything);
        let feedback = Config { pull_requests: PullRequestsCfg { nudge_by_default: false, nudge_about: NudgeAbout::Feedback, ..Default::default() }, ..full() };
        let out = with_config(&old, &feedback).unwrap();
        assert!(out.contains("[pull_requests]\nnudge_by_default = false\nnudge_about = \"feedback\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), feedback);
        assert_eq!(parse(&render(&feedback)).unwrap(), feedback);
    }


    #[test]
    fn updates_are_on_unless_the_file_turns_them_off() {
        assert!(toml::from_str::<Config>("").unwrap().updates.check);
        let old = render(&full());
        assert!(!old.contains("[updates]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[updates]"));
        let mut off = full();
        off.updates.check = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains(&format!("{UPDATES_COMMENT}[updates]\ncheck = false")), "{out}");
        assert!(out.find("[updates]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert!(!toml::from_str::<Config>(&out).unwrap().updates.check);
        // Turned back on, the table stays, saying so.
        let on = with_config(&out, &full()).unwrap();
        assert!(on.contains("[updates]\ncheck = true"), "{on}");
    }

    /// Holding new builds is off unless the file says so, and only a file that holds them, or
    /// had it said, gets the line.
    #[test]
    fn new_builds_are_held_only_when_the_file_says_so() {
        assert!(!toml::from_str::<Config>("").unwrap().updates.hold);
        assert!(!toml::from_str::<Config>("[updates]\ncheck = false\n").unwrap().updates.hold);
        let old = render(&full());
        let mut held = full();
        held.updates.hold = true;
        let out = with_config(&old, &held).unwrap();
        assert!(out.contains("[updates]\ncheck = true\nhold = true"), "{out}");
        assert!(toml::from_str::<Config>(&out).unwrap().updates.hold);
        assert!(render(&held).contains("[updates]\ncheck = true\nhold = true"), "{}", render(&held));
        // Checks turned off alone don't bring the line in.
        let mut off = full();
        off.updates.check = false;
        assert!(!with_config(&old, &off).unwrap().contains("hold ="));
        // Let go again, the line stays, saying so.
        let back = with_config(&out, &full()).unwrap();
        assert!(back.contains("hold = false"), "{back}");
        assert!(!toml::from_str::<Config>(&back).unwrap().updates.hold);
    }

    #[test]
    fn sounds_are_on_for_what_waits_on_you_and_name_sounds_the_mac_has() {
        let d = toml::from_str::<Config>("").unwrap().sounds;
        let (pop, tink) = crate::os::sound::defaults();
        let glass = crate::os::sound::meeting_default();
        assert_eq!((d.needs_you.as_str(), d.your_turn.as_str(), d.review_requested.as_str(), d.meeting.as_str(), d.volume), (pop, tink, "", glass, 60));
        // A new file says so, before the accounts.
        let new = render(&full());
        assert!(new.contains(&format!("{}[sounds]\nneeds_you = \"{pop}\"\nyour_turn = \"{tink}\"\nreview_requested = \"\"\nmeeting = \"{glass}\"\nvolume = 60\n", sounds_comment())), "{new}");
        assert!(new.find("[sounds]").unwrap() < new.find("[[accounts]]").unwrap(), "{new}");
        // An older file gets the table only once a sound changes.
        let start = new.find(&sounds_comment()).unwrap();
        let old = format!("{}{}", &new[..start - 1], &new[new.find("\n# Harness accounts.").unwrap()..]);
        assert!(!with_config(&old, &full()).unwrap().contains("[sounds]"));
        let mut quieter = full();
        quieter.sounds.your_turn = String::new();
        quieter.sounds.volume = 30;
        let out = with_config(&old, &quieter).unwrap();
        assert!(out.contains(&format!("{}[sounds]\nneeds_you = \"{pop}\"\nyour_turn = \"\"\nreview_requested = \"\"\nmeeting = \"{glass}\"\nvolume = 30\n", sounds_comment())), "{out}");
        assert!(out.find("[sounds]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), quieter);
        // A sound the Mac doesn't have, and a volume over the Mac's own, are refused.
        let mut kazoo = full();
        kazoo.sounds.review_requested = "Kazoo".into();
        assert!(check(&kazoo).unwrap_err().starts_with("[sounds] review_requested is \"Kazoo\""));
        let mut loud = full();
        loud.sounds.volume = 101;
        assert_eq!(check(&loud).unwrap_err(), "[sounds] volume is 101; it goes from 0 to 100 (percent).");
    }

    #[test]
    fn continuing_after_a_network_error_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.continue_after_network_error);
        let old = render(&full());
        assert!(!old.contains("[sessions]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[sessions]"));
        let mut off = full();
        off.sessions.continue_after_network_error = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains(&format!("{SESSIONS_COMMENT}[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = false\ncontinue_after_restart = true\nresume_for_sessions_it_started = true")), "{out}");
        assert!(out.find("[sessions]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
        // Turned back on, the table stays, saying so.
        let on = with_config(&out, &full()).unwrap();
        assert!(on.contains("[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = true"), "{on}");
    }

    #[test]
    fn continuing_after_a_sign_in_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.continue_after_sign_in);
        let older: Config = toml::from_str("[sessions]\ncontinue_after_network_error = false\n").unwrap();
        assert!(older.sessions.continue_after_sign_in, "a file from before it has it on");
        let old = render(&full());
        let mut off = full();
        off.sessions.continue_after_sign_in = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("live_replies = false\ncontinue_after_sign_in = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
        // Turned back on, the key stays, saying so; a table written for another setting gets none.
        assert!(with_config(&out, &full()).unwrap().contains("continue_after_sign_in = true"));
        let mut restart = full();
        restart.sessions.continue_after_restart = false;
        assert!(!with_config(&old, &restart).unwrap().contains("continue_after_sign_in ="));
    }

    #[test]
    fn continuing_after_a_restart_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.continue_after_restart);
        // A file written before the setting has it on, and keeps the others as they were.
        let older: Config = toml::from_str("[sessions]\ncontinue_after_network_error = false\n").unwrap();
        assert!(older.sessions.continue_after_restart && !older.sessions.continue_after_network_error);
        let old = render(&full());
        let mut off = full();
        off.sessions.continue_after_restart = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = true\ncontinue_after_restart = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn a_command_tab_closes_after_ten_minutes_unless_the_file_says_otherwise() {
        assert_eq!(toml::from_str::<Config>("").unwrap().apps.close_command_tabs_after, CLOSE_COMMAND_TABS_AFTER);
        let old = render(&full());
        assert!(!old.contains("close_command_tabs_after ="), "the default isn't written: {old}");
        assert!(!with_config(&old, &full()).unwrap().contains("close_command_tabs_after ="));
        let mut never = full();
        never.apps.close_command_tabs_after = 0;
        let out = with_config(&old, &never).unwrap();
        assert!(out.contains("close_command_tabs_after = 0"), "{out}");
        assert_eq!(parse(&out).unwrap(), never);
        assert_eq!(parse(&render(&never)).unwrap(), never);
        // Set back to the default, the line stays, saying so.
        assert!(with_config(&out, &full()).unwrap().contains(&format!("close_command_tabs_after = {CLOSE_COMMAND_TABS_AFTER}")));
    }

    #[test]
    fn sessions_run_in_tmux_only_while_locked_unless_the_file_says_otherwise() {
        assert_eq!(toml::from_str::<Config>("").unwrap().apps.tmux, TmuxUse::WhenLocked);
        let old = render(&full());
        assert!(!old.contains("tmux ="), "the default isn't written: {old}");
        assert!(!with_config(&old, &full()).unwrap().contains("tmux ="));
        for tmux in [TmuxUse::Always, TmuxUse::Never] {
            let mut cfg = full();
            cfg.apps.tmux = tmux;
            let out = with_config(&old, &cfg).unwrap();
            assert!(out.contains(&format!("tmux = \"{}\"", tmux.as_str())), "{out}");
            assert_eq!(parse(&out).unwrap(), cfg);
            assert_eq!(parse(&render(&cfg)).unwrap(), cfg);
        }
        // Set back to the default, the line stays, saying so.
        let mut always = full();
        always.apps.tmux = TmuxUse::Always;
        let out = with_config(&old, &always).unwrap();
        assert!(with_config(&out, &full()).unwrap().contains("tmux = \"when-locked\""));
    }

    #[test]
    fn commands_run_in_codealongs_own_terminals_unless_the_file_says_your_terminal() {
        assert_eq!(toml::from_str::<Config>("").unwrap().apps.run_in, RunIn::Codealong);
        let old = render(&full());
        assert!(!old.contains("run_in ="), "the default isn't written: {old}");
        let mut cfg = full();
        cfg.apps.run_in = RunIn::Terminal;
        let out = with_config(&old, &cfg).unwrap();
        assert!(out.contains("run_in = \"terminal\""), "{out}");
        assert_eq!(parse(&out).unwrap(), cfg);
        assert_eq!(parse(&render(&cfg)).unwrap(), cfg);
    }

    #[test]
    fn resuming_a_session_for_one_it_started_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.resume_for_sessions_it_started);
        // A file written before the setting keeps continuing after a network error as it was.
        let older: Config = toml::from_str("[sessions]\ncontinue_after_network_error = false\n").unwrap();
        assert!(older.sessions.resume_for_sessions_it_started && !older.sessions.continue_after_network_error);
        let old = render(&full());
        let mut off = full();
        off.sessions.resume_for_sessions_it_started = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("[sessions]\nblock_flagged_sessions = true\ncontinue_after_network_error = true\ncontinue_after_restart = true\nresume_for_sessions_it_started = false"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn a_done_sessions_worktree_stays_three_days_until_the_file_says_otherwise() {
        assert_eq!(toml::from_str::<Config>("").unwrap().sessions.keep_done_worktrees, 3);
        assert_eq!(toml::from_str::<Config>("[sessions]\nkeep_done_worktrees = 0\n").unwrap().sessions.keep_done_worktrees, 0);
        // The default isn't written.
        let mut three = Config::default();
        three.sessions.hibernate_after = 60;
        assert!(!with_config("", &three).unwrap().contains("keep_done_worktrees ="));
        assert!(!render(&three).contains("keep_done_worktrees ="));
        let mut once = three.clone();
        once.sessions.keep_done_worktrees = 0;
        let out = with_config("", &once).unwrap();
        assert!(out.contains("\nkeep_done_worktrees = 0\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), once);
        assert_eq!(parse(&render(&once)).unwrap(), once);
        // Set back to three days, the line stays, saying so.
        assert!(with_config(&out, &three).unwrap().contains("\nkeep_done_worktrees = 3\n"));
    }

    #[test]
    fn hibernation_is_off_until_the_file_sets_a_wait() {
        assert_eq!(toml::from_str::<Config>("").unwrap().sessions.hibernate_after, 0);
        let old = render(&full());
        assert!(!old.contains("hibernate_after ="), "off isn't written: {old}");
        assert!(!with_config(&old, &full()).unwrap().contains("hibernate_after ="));
        let mut on = full();
        on.sessions.hibernate_after = 120;
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("\nhibernate_after = 120\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Turned off again, the line stays, saying so.
        assert!(with_config(&out, &full()).unwrap().contains("\nhibernate_after = 0\n"));
        // A file that turns only this on gets a [sessions] table with it.
        let mut only = Config::default();
        only.sessions.hibernate_after = 60;
        assert_eq!(parse(&with_config("", &only).unwrap()).unwrap().sessions.hibernate_after, 60);
    }

    #[test]
    fn live_replies_are_off_until_the_file_turns_them_on() {
        assert!(!toml::from_str::<Config>("").unwrap().sessions.live_replies);
        let older: Config = toml::from_str("[sessions]\ncontinue_after_restart = false\n").unwrap();
        assert!(!older.sessions.live_replies);
        let mut on = full();
        on.sessions.live_replies = true;
        let out = with_config(&render(&full()), &on).unwrap();
        assert!(out.contains("\nlive_replies = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
    }

    #[test]
    fn chrome_devtools_for_agents_is_off_until_the_file_turns_it_on() {
        assert!(!toml::from_str::<Config>("").unwrap().browser.devtools_mcp);
        let old = render(&full());
        assert!(!old.contains("[browser]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[browser]"));
        let mut on = full();
        on.browser.devtools_mcp = true;
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains("[browser]\ndevtools_mcp = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Off again keeps the table, the value changed in place.
        assert!(with_config(&out, &full()).unwrap().contains("[browser]\ndevtools_mcp = false\n"));
        assert!(parse("[browser]\ndevtools_mcp = \"yes\"\n").is_err(), "`codealong config check` says it's wrong");
    }

    #[test]
    fn allowing_chromes_prompt_is_off_until_the_file_turns_it_on() {
        assert!(!toml::from_str::<Config>("").unwrap().browser.allow_own_connections);
        assert!(!parse("[browser]\ndevtools_mcp = true\n").unwrap().browser.allow_own_connections);
        let mut on = full();
        on.browser.allow_own_connections = true;
        let out = with_config(&render(&full()), &on).unwrap();
        assert!(out.contains("[browser]\ndevtools_mcp = false\nallow_own_connections = true\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Off again keeps it, the value changed in place; a file without it doesn't get it.
        assert!(with_config(&out, &full()).unwrap().contains("allow_own_connections = false\n"));
        let mut mcp = full();
        mcp.browser.devtools_mcp = true;
        assert!(!with_config(&render(&full()), &mcp).unwrap().contains("allow_own_connections ="));
    }

    #[test]
    fn resuming_a_session_for_any_session_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.resume_for_any_session);
        // A file written before the setting has it on, and keeps the others as they were.
        let older: Config = toml::from_str("[sessions]\nresume_for_sessions_it_started = false\n").unwrap();
        assert!(older.sessions.resume_for_any_session && !older.sessions.resume_for_sessions_it_started);
        let old = render(&full());
        let mut off = full();
        off.sessions.resume_for_any_session = false;
        let out = with_config(&old, &off).unwrap();
        assert!(out.contains("\nresume_for_sessions_it_started = true\nresume_for_any_session = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn resuming_a_prs_session_for_its_news_is_on_unless_the_file_turns_it_off() {
        assert!(toml::from_str::<Config>("").unwrap().sessions.resume_for_pr_news);
        let older: Config = toml::from_str("[sessions]\nresume_for_any_session = false\n").unwrap();
        assert!(older.sessions.resume_for_pr_news && !older.sessions.resume_for_any_session);
        let mut off = full();
        off.sessions.resume_for_pr_news = false;
        let out = with_config(&render(&full()), &off).unwrap();
        assert!(out.contains("\nresume_for_any_session = true\nresume_for_pr_news = false\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), off);
        assert_eq!(parse(&render(&off)).unwrap(), off);
    }

    #[test]
    fn reviews_are_off_until_the_file_turns_them_on_and_name_an_account_it_has() {
        let none = toml::from_str::<Config>("").unwrap().reviews;
        assert_eq!(none, ReviewsCfg::default());
        assert_eq!((none.auto, none.account.as_str(), none.model.as_str(), none.prompt.as_str(), none.post), (false, "", "", "", ReviewPost::Draft));
        // Someone else's draft that asks for your review is reviewed unless the file says not to.
        assert!(none.drafts);
        let old = render(&full());
        assert!(!old.contains("[reviews]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[reviews]"));
        let mut on = full();
        on.reviews = ReviewsCfg { auto: true, account: "claude".into(), model: "opus".into(), effort: String::new(), other_harness: true, drafts: true, prompt: "Start two subagents, on Opus and Sonnet.\nCombine what they find.".into(), start: ReviewStart::Terminal, post: ReviewPost::Comment, submit: ReviewSubmit::ApproveOrComment, auto_approve: false, reviewers: Vec::new(), verify: true, verify_account: String::new(), verify_model: String::new(), own: OwnReviewsCfg::default(), team_instructions: String::new(), never_submit: Vec::new() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{REVIEWS_COMMENT}[reviews]\nauto = true\naccount = \"claude\"\nmodel = \"opus\"\nprompt = ")), "{out}");
        assert!(out.find("[reviews]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert!(out.contains("\nstart = \"terminal\"\npost = \"comment\""), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // An effort is written once one is picked (after the model in a new file, last in its
        // table in one that has it), and stays as it's cleared.
        let mut hard = on.clone();
        hard.reviews.effort = "xhigh".into();
        hard.reviews.own.effort = "high".into();
        let with_effort = with_config(&out, &hard).unwrap();
        assert!(with_effort.contains("\neffort = \"xhigh\"\n") && with_effort.contains("\neffort = \"high\"\n"), "{with_effort}");
        assert_eq!(parse(&with_effort).unwrap(), hard);
        assert!(render(&hard).contains("model = \"opus\"\neffort = \"xhigh\"\n"));
        assert_eq!(parse(&render(&hard)).unwrap(), hard);
        assert!(with_config(&with_effort, &on).unwrap().contains("\neffort = \"\"\n"));
        let mut bad = hard.clone();
        bad.reviews.effort = "hard".into();
        assert!(check(&bad).unwrap_err().contains("[reviews] effort is \"hard\""));
        // Drafts are written only once they're turned off, and stay written as they're turned on again.
        assert!(!out.contains("drafts ="), "{out}");
        let mut no_drafts = on.clone();
        no_drafts.reviews.drafts = false;
        let without = with_config(&out, &no_drafts).unwrap();
        assert!(without.contains("\ndrafts = false\n"), "{without}");
        assert_eq!(parse(&without).unwrap(), no_drafts);
        assert!(render(&no_drafts).contains("\ndrafts = false\n"));
        assert_eq!(parse(&render(&no_drafts)).unwrap(), no_drafts);
        assert!(with_config(&without, &on).unwrap().contains("\ndrafts = true\n"));
        // Turned off again, the table stays, saying so.
        let off = with_config(&out, &full()).unwrap();
        assert!(off.contains("[reviews]\nauto = false\naccount = \"\"\nmodel = \"\"\nprompt = \"\"\nstart = \"no-terminal\"\npost = \"draft\""), "{off}");
        // A file from before `start` reviews where no terminal opens.
        assert_eq!(parse(&format!("{old}\n[reviews]\nauto = true\n")).unwrap().reviews.start, ReviewStart::NoTerminal);
        // A file from the day several reviewers could be named: the first is the reviewer, and
        // what's gone is dropped as it's saved.
        let then = format!("{old}\n[reviews]\nauto = true\nreviewers = [{{ account = \"codex\", model = \"gpt-5.5\" }}, {{ account = \"claude\" }}]\ncombine = true\ncomment = false\n");
        let read = parse(&then).unwrap().reviews;
        assert_eq!((read.account.as_str(), read.model.as_str(), read.reviewers.len()), ("codex", "gpt-5.5", 0));
        let saved = with_config(&then, &parse(&then).unwrap()).unwrap();
        assert!(!saved.contains("reviewers =") && !saved.contains("combine =") && !saved.contains("comment =") && saved.contains("account = \"codex\""), "{saved}");
        // A file from before `submit`: auto-approving is `submit = "approve"`, written so as it's
        // saved, unless the file says `submit` itself.
        let then = format!("{old}\n[reviews]\nauto = true\nauto_approve = true\n");
        assert_eq!(parse(&then).unwrap().reviews.submit, ReviewSubmit::Approve);
        let saved = with_config(&then, &parse(&then).unwrap()).unwrap();
        assert!(!saved.contains("auto_approve") && saved.contains("submit = \"approve\""), "{saved}");
        assert_eq!(parse(&format!("{old}\n[reviews]\nauto_approve = false\n")).unwrap().reviews.submit, ReviewSubmit::Never);
        assert_eq!(parse(&format!("{old}\n[reviews]\nauto_approve = true\nsubmit = \"never\"\n")).unwrap().reviews.submit, ReviewSubmit::Never);
        assert_eq!(parse(&format!("{old}\n[reviews]\nsubmit = \"approve-or-request-changes\"\n")).unwrap().reviews.submit, ReviewSubmit::ApproveOrRequestChanges);
        // Each reads back as it's written.
        for s in [ReviewSubmit::Never, ReviewSubmit::Approve, ReviewSubmit::ApproveOrRequestChanges, ReviewSubmit::ApproveOrComment, ReviewSubmit::RequestChanges, ReviewSubmit::Comment] {
            assert_eq!(parse(&format!("{old}\n[reviews]\nsubmit = \"{}\"\n", s.as_str())).unwrap().reviews.submit, s);
        }
        // An account that isn't listed can't review, nor a model name that can't be typed.
        assert_eq!(check(&on), Ok(()));
        let mut bad = on.clone();
        bad.reviews.account = "claude9".into();
        assert!(check(&bad).unwrap_err().contains("claude9"));
        let mut bad = on.clone();
        bad.reviews.model = "opus; rm".into();
        assert!(check(&bad).unwrap_err().contains("isn't a model name"));
    }

    fn team() -> crate::teamfile::TeamCfg {
        crate::teamfile::TeamCfg {
            review_instructions: "Check migrations.".into(),
            own_review_instructions: "Mind the tests.".into(),
            never_submit: vec![crate::github::Verdict::Approve],
            nudge_about: Some(NudgeAbout::Feedback),
            reviews_first: Some(true),
            suggests: RepoCfg {
                reviews: ReviewsPatch { auto: Some(true), post: Some(ReviewPost::Comment), own: OwnReviewsPatch { auto: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() },
                pull_requests: PullRequestsPatch { nudge_by_default: Some(true), nudge_about: None, ..Default::default() },
            },
        }
    }

    /// A repo's settings are yours, then what its team sets for everyone, then yours for that
    /// repo. What the team only suggests goes for nobody until they take it.
    #[test]
    fn a_repos_settings_are_yours_then_the_teams_then_yours_for_it() {
        let global = ReviewsCfg { submit: ReviewSubmit::ApproveOrComment, account: "claude".into(), ..ReviewsCfg::default() };
        let prs = PullRequestsCfg::default();
        assert_eq!(reviews_for(&global, None, None), global);

        let r = reviews_for(&global, Some(&team()), None);
        assert_eq!((r.auto, r.post, r.own.auto), (false, ReviewPost::Draft, false), "suggestions aren't taken by themselves");
        assert_eq!((r.team_instructions.as_str(), r.own.team_instructions.as_str()), ("Check migrations.", "Mind the tests."));
        assert_eq!(r.never_submit, vec![crate::github::Verdict::Approve]);
        assert_eq!((r.submit, r.account.as_str()), (ReviewSubmit::ApproveOrComment, "claude"), "what's submitted as you and where reviews run stay yours");
        let p = pull_requests_for(&prs, Some(&team()), None);
        assert_eq!((p.nudge_by_default, p.nudge_about, p.reviews_first), (false, NudgeAbout::Feedback, true));

        let mine = RepoCfg {
            reviews: ReviewsPatch { auto: Some(true), account: Some(" codex ".into()), post: Some(ReviewPost::None), drafts: Some(false), own: OwnReviewsPatch { send: Some(false), drafts: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() },
            pull_requests: PullRequestsPatch { nudge_by_default: Some(true), nudge_about: Some(NudgeAbout::Everything), reviews_first: Some(false), ..Default::default() },
        };
        let r = reviews_for(&global, Some(&team()), Some(&mine));
        assert_eq!((r.auto, r.account.as_str(), r.post, r.drafts, r.own.send, r.own.drafts), (true, "codex", ReviewPost::None, false, false, true));
        assert_eq!(r.team_instructions, "Check migrations.", "the team's words are added whatever you set");
        assert_eq!(r.model, "", "what you don't set for the repo is as [reviews] says");
        let p = pull_requests_for(&prs, Some(&team()), Some(&mine));
        assert_eq!((p.nudge_by_default, p.nudge_about, p.reviews_first), (true, NudgeAbout::Everything, false), "your table for the repo wins over the team");
    }

    #[test]
    fn what_the_team_offers_is_what_would_change() {
        let t = team();
        let reviews = ReviewsCfg::default();
        let left = suggestions_left(&t.suggests, &reviews, &PullRequestsCfg::default());
        assert_eq!(left, t.suggests);
        // What you have already isn't offered.
        let have = ReviewsCfg { auto: true, post: ReviewPost::Comment, ..ReviewsCfg::default() };
        let left = suggestions_left(&t.suggests, &have, &PullRequestsCfg { nudge_by_default: true, ..PullRequestsCfg::default() });
        assert_eq!(left, RepoCfg { reviews: ReviewsPatch { own: OwnReviewsPatch { auto: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, ..RepoCfg::default() });
        let all = ReviewsCfg { own: OwnReviewsCfg { auto: true, ..OwnReviewsCfg::default() }, ..have };
        assert!(suggestions_left(&t.suggests, &all, &PullRequestsCfg { nudge_by_default: true, ..PullRequestsCfg::default() }).is_empty());
    }

    #[test]
    fn a_repos_table_is_saved_value_by_value_and_goes_once_empty() {
        let old = render(&full());
        let mut on = full();
        let key = repo_key("sprucehq/web");
        on.repos.insert(key.clone(), RepoCfg { reviews: ReviewsPatch { post: Some(ReviewPost::None), own: OwnReviewsPatch { auto: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, ..RepoCfg::default() });
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("\n{REPOS_COMMENT}[repos.\"github.com/sprucehq/web\".reviews]\npost = \"none\"\n")), "{out}");
        assert!(out.contains("[repos.\"github.com/sprucehq/web\".reviews.own]\nauto = true\n"), "{out}");
        assert!(!out.contains("[repos]") && !out.contains("[repos.\"github.com/sprucehq/web\"]\n"), "only the tables with values get a header: {out}");
        assert!(out.find("[[projects]]").unwrap() < out.find("[repos.").unwrap() && out.find("[repos.").unwrap() < out.find("[debug]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);

        // A comment beside a value stays as the value changes; a value no longer set goes.
        let commented = out.replace("post = \"none\"\n", "post = \"none\" # quiet here\n");
        let mut next = on.clone();
        let repo = next.repos.get_mut(&key).unwrap();
        repo.reviews.post = Some(ReviewPost::Draft);
        repo.reviews.own.auto = None;
        repo.pull_requests.nudge_about = Some(NudgeAbout::Feedback);
        let again = with_config(&commented, &next).unwrap();
        assert!(again.contains("post = \"draft\" # quiet here\n"), "{again}");
        assert!(!again.contains("reviews.own]"), "{again}");
        assert!(again.contains("[repos.\"github.com/sprucehq/web\".pull_requests]\nnudge_about = \"feedback\"\n"), "{again}");
        assert_eq!(parse(&again).unwrap(), next);

        // Nothing set for it: the table goes, and [repos] with it.
        next.repos.insert(key, RepoCfg::default());
        let gone = with_config(&again, &next).unwrap();
        assert!(!gone.contains("[repos."), "{gone}");
        assert_eq!(parse(&gone).unwrap().repos, BTreeMap::new());
    }

    /// A table with only `[reviews.own]` values, as turning on reviews of your own PRs for one repo
    /// makes, is written whole, under a header of its own.
    #[test]
    fn a_repos_table_with_only_reviews_of_your_own_prs_is_saved() {
        let mut on = full();
        let key = repo_key("sprucehq/web");
        on.repos.insert(key.clone(), RepoCfg { reviews: ReviewsPatch { own: OwnReviewsPatch { auto: Some(true), drafts: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, ..RepoCfg::default() });
        let out = with_config(&render(&full()), &on).unwrap();
        assert!(out.contains(&format!("\n{REPOS_COMMENT}[repos.\"github.com/sprucehq/web\".reviews.own]\nauto = true\ndrafts = true\n")), "{out}");
        assert!(!out.contains("[repos.\"github.com/sprucehq/web\".reviews]\n"), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        let taken = with_suggestions(&render(&full()), "sprucehq/web", &on.repos[&key]).unwrap();
        assert_eq!(parse(&taken).unwrap().repos, on.repos);
        // A value of its own later gives [reviews] its header.
        let mut more = on.clone();
        more.repos.get_mut(&key).unwrap().reviews.post = Some(ReviewPost::None);
        let again = with_config(&out, &more).unwrap();
        assert!(again.contains("[repos.\"github.com/sprucehq/web\".reviews]\npost = \"none\"\n"), "{again}");
        assert_eq!(parse(&again).unwrap(), more);
        // And losing it takes the header away again.
        let back = with_config(&again, &on).unwrap();
        assert!(!back.contains("[repos.\"github.com/sprucehq/web\".reviews]\n"), "{back}");
        assert_eq!(parse(&back).unwrap(), on);
    }

    #[test]
    fn taking_the_teams_suggestions_writes_them_into_your_table_for_the_repo() {
        let text = render(&full());
        let first = RepoCfg { reviews: ReviewsPatch { auto: Some(true), ..ReviewsPatch::default() }, ..RepoCfg::default() };
        let out = with_suggestions(&text, "sprucehq/web", &first).unwrap();
        assert_eq!(parse(&out).unwrap().repos[&repo_key("sprucehq/web")], first);
        // Another later keeps what's there and adds to it.
        let more = RepoCfg { pull_requests: PullRequestsPatch { nudge_by_default: Some(true), nudge_about: None, ..Default::default() }, ..RepoCfg::default() };
        let out = with_suggestions(&out, "sprucehq/web", &more).unwrap();
        assert_eq!(parse(&out).unwrap().repos[&repo_key("sprucehq/web")], first.with(&more));
        assert!(out.starts_with(&text[..text.find(&debug_comment()).unwrap()]), "the rest stays as written");
    }

    #[test]
    fn a_repos_table_names_a_repo_and_accounts_and_models_you_have() {
        let mut cfg = full();
        cfg.repos.insert("github.com/sprucehq/web".into(), RepoCfg { reviews: ReviewsPatch { account: Some("codex".into()), model: Some("opus".into()), ..ReviewsPatch::default() }, ..RepoCfg::default() });
        assert_eq!(check(&cfg), Ok(()));
        cfg.repos.insert("github.com/sprucehq/web".into(), RepoCfg { reviews: ReviewsPatch { own: OwnReviewsPatch { account: Some("codex9".into()), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, ..RepoCfg::default() });
        assert!(check(&cfg).unwrap_err().contains("sprucehq/web's [reviews.own] account is \"codex9\""));
        cfg.repos.clear();
        cfg.repos.insert("sprucehq/web".into(), RepoCfg::default());
        assert!(check(&cfg).unwrap_err().contains("name it as github.com/owner/name"));
    }

    #[test]
    fn reviews_of_your_own_prs_are_a_table_of_their_own_under_reviews() {
        let none = toml::from_str::<Config>("").unwrap().reviews.own;
        assert_eq!(none, OwnReviewsCfg::default());
        // Three automatic rounds a PR, and three handbacks in a row to one session.
        assert_eq!(none.max_rounds, 3);
        // Each review goes back to the PR's session unless that's turned off, and drafts wait.
        assert!(none.send && !none.auto && !none.drafts && none.other_harness);
        let old = render(&full());
        let mut on = full();
        on.reviews.own = OwnReviewsCfg { auto: true, account: "codex".into(), model: "gpt-5.5".into(), effort: String::new(), other_harness: true, prompt: "Look hard at the tests.".into(), send: true, send_comments: false, max_rounds: default_own_max_rounds(), drafts: false, team_instructions: String::new() };
        let out = with_config(&old, &on).unwrap();
        assert!(out.contains(&format!("{OWN_REVIEWS_COMMENT}[reviews.own]\nauto = true\naccount = \"codex\"\nmodel = \"gpt-5.5\"\nprompt = \"Look hard at the tests.\"\nsend = true\ndrafts = false")), "{out}");
        // Right after [reviews], whose own lines stay as they were.
        assert!(out.find("[reviews]\nauto = false").unwrap() < out.find("[reviews.own]").unwrap() && out.find("[reviews.own]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap(), on);
        assert_eq!(parse(&render(&on)).unwrap(), on);
        // Kept as it's changed, sending turned off and drafts on.
        let mut quiet = on.clone();
        quiet.reviews.own.send = false;
        quiet.reviews.own.drafts = true;
        let again = with_config(&out, &quiet).unwrap();
        assert_eq!(again.matches("\n[reviews.own]\n").count(), 1, "{again}");
        assert!(again.contains("send = false\ndrafts = true"), "{again}");
        assert_eq!(parse(&again).unwrap(), quiet);
        let mut bad = on.clone();
        bad.reviews.own.account = "codex9".into();
        assert!(check(&bad).unwrap_err().contains("[reviews.own] account"));
    }

    #[test]
    fn routing_groups_and_other_harness_are_checked_and_saved() {
        let mut cfg = full();
        cfg.routing = RoutingCfg {
            auto: "reviewers".into(),
            prompt: "Prefer fast models for small edits.".into(),
            buffer: Some(10),
            groups: vec![
                RoutingGroupCfg {
                    name: "reviewers".into(),
                    strategy: RoutingStrategy::AlternateHarness,
                    members: vec![GroupMemberCfg { account: "claude".into(), model: "opus".into(), effort: String::new() }, GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }],
                    ..RoutingGroupCfg::default()
                },
                // A fallback group's members keep their order, and their effort.
                RoutingGroupCfg {
                    name: "overflow".into(),
                    strategy: RoutingStrategy::Fallback,
                    members: vec![GroupMemberCfg { account: "codex".into(), model: String::new(), effort: "xhigh".into() }, GroupMemberCfg { account: "claude".into(), model: "sonnet".into(), effort: "high".into() }],
                    ..RoutingGroupCfg::default()
                },
                RoutingGroupCfg {
                    name: "balanced".into(),
                    strategy: RoutingStrategy::Pace,
                    members: vec![GroupMemberCfg { account: "claude".into(), model: String::new(), effort: String::new() }, GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }],
                    ..RoutingGroupCfg::default()
                },
            ],
        };
        cfg.reviews.account = "reviewers".into();
        cfg.reviews.other_harness = false;
        cfg.reviews.own.account = "reviewers".into();
        cfg.reviews.own.other_harness = false;
        assert_eq!(check(&cfg), Ok(()));
        let out = with_config(&render(&full()), &cfg).unwrap();
        assert_eq!(parse(&out).unwrap(), cfg);
        assert_eq!(parse(&render(&cfg)).unwrap(), cfg);

        let mut collision = cfg.clone();
        collision.routing.groups[0].name = "claude".into();
        assert!(check(&collision).unwrap_err().contains("same name as an account"));
        let mut bad_auto = cfg.clone();
        bad_auto.routing.auto = "missing".into();
        assert!(check(&bad_auto).unwrap_err().contains("[routing] auto"));
        let mut no_level = cfg.clone();
        no_level.routing.groups[1].members[1].effort = "ultra".into();
        assert!(check(&no_level).unwrap_err().contains("claude takes low, medium, high, xhigh, max"), "{:?}", check(&no_level));
        let mut wide = cfg.clone();
        wide.routing.buffer = Some(60);
        assert!(check(&wide).unwrap_err().contains("[routing] buffer"));
        // Back to the default, the line goes.
        let mut unset = cfg.clone();
        unset.routing.buffer = None;
        let out = with_config(&render(&cfg), &unset).unwrap();
        assert!(!out.contains("buffer ="), "{out}");
        assert_eq!(parse(&out).unwrap(), unset);
    }

    /// A boundary group may sit inside another, every one of its members in it, in either order;
    /// two with the same members are one boundary under two names, the first listed the outer.
    /// Two that only partly overlap are refused, and so is a decision model named on the inner
    /// one, since the outer one's reads its members' sessions (boundary.rs `group_of`).
    #[test]
    fn a_boundary_group_may_sit_inside_another() {
        let mut cfg = full();
        for name in ["atlas-team", "kestrel-team", "orbit-team"] {
            cfg.accounts.push(AccountCfg { name: name.into(), home: format!("~/.{name}"), ..cfg.accounts[0].clone() });
        }
        let boundary = |name: &str, members: &[&str]| RoutingGroupCfg {
            name: name.into(),
            members: members.iter().map(|m| GroupMemberCfg { account: (*m).into(), ..GroupMemberCfg::default() }).collect(),
            boundary: true,
            ..RoutingGroupCfg::default()
        };
        let outer = boundary("northwind", &["atlas-team", "kestrel-team", "codex"]);
        let inner = boundary("northwind-claude", &["atlas-team", "kestrel-team"]);
        for groups in [vec![outer.clone(), inner.clone()], vec![inner.clone(), outer.clone()]] {
            cfg.routing.groups = groups;
            assert_eq!(check(&cfg), Ok(()));
            // Settings saves through the same check (`save_with`), and it reads back as it was.
            let out = with_config(&render(&full()), &cfg).unwrap();
            assert_eq!(parse(&out).unwrap(), cfg);
        }
        cfg.routing.groups = vec![outer.clone(), boundary("northwind-too", &["codex", "kestrel-team", "atlas-team"])];
        assert_eq!(check(&cfg), Ok(()), "the same members");
        // Inside, and an inner one inside that.
        cfg.routing.groups = vec![boundary("northwind-atlas", &["atlas-team"]), inner.clone(), outer.clone()];
        assert_eq!(check(&cfg), Ok(()), "three deep");

        cfg.routing.groups = vec![outer.clone(), boundary("orbit", &["kestrel-team", "orbit-team"])];
        assert_eq!(
            check(&cfg).unwrap_err(),
            "kestrel-team is in two boundary groups, northwind and orbit, and neither has all of the other's members: one boundary group can sit inside another, every one of its members in it, but not partly overlap it."
        );

        // The outer one names the model; the inner one goes by it, its own line saying no other.
        let says = |g: &RoutingGroupCfg, d: Option<&str>| RoutingGroupCfg { decisions: d.map(String::from), ..g.clone() };
        cfg.decisions.models = vec![DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: None }];
        for (o, i) in [(Some("none"), None), (None, Some("jev")), (Some("none"), Some("none")), (Some("luna"), Some("luna"))] {
            cfg.routing.groups = vec![says(&inner, i), says(&outer, o)];
            assert_eq!(check(&cfg), Ok(()), "{o:?} {i:?}");
        }
        for (o, i) in [(None, Some("none")), (Some("none"), Some("jev")), (Some("luna"), Some("none"))] {
            cfg.routing.groups = vec![says(&inner, i), says(&outer, o)];
            assert_eq!(
                check(&cfg).unwrap_err(),
                "Routing group northwind-claude is inside the boundary group northwind, whose decision model reads its members' sessions, so it names no other: take out its decisions line.",
                "{o:?} {i:?}"
            );
        }
        cfg.routing.groups = vec![outer.clone(), says(&boundary("northwind-too", &["codex", "kestrel-team", "atlas-team"]), Some("none"))];
        assert!(check(&cfg).unwrap_err().starts_with("Routing group northwind-too is inside the boundary group northwind"), "the same members: the second listed is inside");
    }

    #[test]
    fn check_routing_with_validates_efforts_against_injected_levels() {
        const LEVELS: &[(&str, &str)] = &[("low", "Low"), ("high", "High")];
        let efforts_of = |a: &AccountCfg| if a.harness == "claude" { LEVELS } else { &[] };
        let with_member = |account: &str, effort: &str| {
            let mut cfg = full();
            cfg.routing.groups = vec![RoutingGroupCfg {
                name: "team".into(),
                members: vec![GroupMemberCfg { account: account.into(), model: String::new(), effort: effort.into() }],
                ..RoutingGroupCfg::default()
            }];
            cfg
        };
        assert_eq!(check_routing_with(&with_member("claude", "high"), efforts_of), Ok(()));
        assert_eq!(
            check_routing_with(&with_member("claude", "max"), efforts_of).unwrap_err(),
            "Routing group team's effort for claude is \"max\"; claude takes low, high.",
        );
        assert_eq!(
            check_routing_with(&with_member("codex", "high"), efforts_of).unwrap_err(),
            "Routing group team's effort for codex is \"high\", but codex takes no effort level.",
        );
    }

    /// A project's `default` is the group Auto starts from there, over `[routing] auto`; it's
    /// saved with the project and has to name a group.
    #[test]
    fn a_projects_default_group_is_autos_there() {
        let mut cfg = full();
        cfg.routing.auto = "everyone".into();
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "everyone".into(), ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "work".into(), members: vec![GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }], ..RoutingGroupCfg::default() },
        ];
        cfg.projects[0].default = Some("work".into());
        let (with, without) = (cfg.projects[0].name.clone(), cfg.projects[1].name.clone());
        assert_eq!(auto_group(&cfg, Some(&with)), "work");
        assert_eq!(auto_group(&cfg, Some(&without)), "everyone", "a project without one goes by [routing] auto");
        assert_eq!(auto_group(&cfg, None), "everyone");
        assert_eq!(auto_group(&cfg, Some("Elsewhere")), "everyone");
        assert_eq!(check(&cfg), Ok(()));
        let out = with_config(&render(&full()), &cfg).unwrap();
        assert!(out.contains("default = \"work\""), "{out}");
        assert_eq!(parse(&out).unwrap(), cfg);

        let mut missing = cfg.clone();
        missing.projects[0].default = Some("gone".into());
        assert!(check(&missing).unwrap_err().contains("'s default is \"gone\""), "{:?}", check(&missing));
        let mut cleared = cfg.clone();
        cleared.projects[0].default = None;
        assert!(!with_config(&out, &cleared).unwrap().contains("default = "));
    }

    #[test]
    fn search_days_are_added_when_changed_and_capped() {
        let old = render(&full()).replace(&format!("\n{SEARCH_COMMENT}[search]\ndays = 14\n"), "");
        assert!(!old.contains("[search]"), "{old}");
        assert!(!with_config(&old, &full()).unwrap().contains("[search]"));
        let mut week = full();
        week.search.days = 7;
        let out = with_config(&old, &week).unwrap();
        assert!(out.contains("[search]\ndays = 7"), "{out}");
        assert!(out.find("[search]").unwrap() > out.find("[shortcuts]").unwrap() && out.find("[search]").unwrap() < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(toml::from_str::<Config>(&out).unwrap().search.days, 7);
        assert_eq!(toml::from_str::<Config>("").unwrap().search.days, 14);
        week.search.days = 30;
        assert!(check(&week).unwrap_err().contains("[search] days"));
    }

    #[test]
    fn decisions_are_added_after_the_shortcuts_only_once_something_is_on() {
        let text = render(&full());
        assert!(!text.contains("[decisions]"), "{text}");
        assert!(!with_config(&text, &full()).unwrap().contains("[decisions]"));
        let mut on = full();
        on.decisions.sessions = true;
        let out = with_config(&text, &on).unwrap();
        let shortcuts = out.find("[shortcuts]").unwrap();
        let table = out.find(&format!("{DECISIONS_COMMENT}[decisions]\nquick_panel = false\nsessions = true\ntodos = false\npull_requests = false\n")).unwrap_or_else(|| panic!("{out}"));
        assert!(table > shortcuts && table < out.find("[[accounts]]").unwrap(), "{out}");
        // Turned off again, the table stays and says so.
        assert!(with_config(&out, &full()).unwrap().contains("sessions = false\n"));
        assert_eq!(parse(&out).unwrap().decisions, on.decisions);
        // Its models after it, a project's model in its table, and back.
        on.decisions.default = "none".into();
        on.decisions.models = vec![DecisionModelCfg { name: "luna".into(), provider: "openai".into(), model: "gpt-6-luna".into(), fallback: Some("jev".into()) }];
        on.projects[0].decisions = Some("luna".into());
        let out = with_config(&out, &on).unwrap();
        // A line the table didn't have goes at its end, as every table's does.
        assert!(out.contains("pull_requests = false\ndefault = \"none\"\n"), "{out}");
        assert!(out.contains("[[decisions.models]]\nname = \"luna\"\nprovider = \"openai\"\nmodel = \"gpt-6-luna\"\nfallback = \"jev\"\n"), "{out}");
        assert!(out.contains("decisions = \"luna\"\n"), "{out}");
        let back = parse(&out).unwrap();
        assert_eq!((&back.decisions, &back.projects), (&on.decisions, &on.projects));
        assert_eq!(parse(&render(&on)).unwrap().decisions, on.decisions);
        // Taken out again, the models go.
        on.decisions.models.clear();
        on.projects[0].decisions = None;
        on.decisions.default = "jev".into();
        assert!(!with_config(&out, &on).unwrap().contains("decisions.models"));
    }

    /// The text of `render(&full())` with `table` put in right after `[shortcuts]`, where an old
    /// file has `[jev]`.
    fn after_shortcuts(table: &str) -> String {
        let text = render(&full());
        let at = text.find("[shortcuts]").unwrap();
        let end = at + text[at..].find("\n\n").unwrap() + 1;
        format!("{}{table}{}", &text[..end], &text[end..])
    }

    #[test]
    fn an_old_jev_table_is_read_as_decisions_and_gives_way_to_them_in_its_place() {
        // As a file from before has it, Jev on its own default model.
        let old = after_shortcuts("\n# What Codealong asks TypeSafe's Jev.\n[jev]\nmodel = \"jev-preview\"\nquick_panel = true\nsessions = true\ntodos = true\npull_requests = true\nprompts = true\n");
        let cfg = parse(&old).unwrap();
        let d = &cfg.decisions;
        assert!(d.quick_panel && d.sessions && d.todos && d.pull_requests && d.prompts);
        assert_eq!((d.default.as_str(), d.models.len(), cfg.jev.as_ref()), ("jev", 0, None));
        assert_eq!(crate::decisions::model_named(&cfg, "jev").map(|m| m.model), Some("jev-preview".to_string()));
        let out = with_config(&old, &cfg).unwrap();
        assert!(!out.contains("[jev]") && !out.contains("TypeSafe's Jev.\n"), "{out}");
        let table = out.find("[decisions]\nquick_panel = true\nsessions = true\ntodos = true\npull_requests = true\nprompts = true\n").unwrap_or_else(|| panic!("{out}"));
        assert!(table > out.find("[shortcuts]").unwrap() && table < out.find("[[accounts]]").unwrap(), "{out}");
        assert_eq!(parse(&out).unwrap().decisions, cfg.decisions);
        // Another model of Jev's is Jev's entry.
        let pinned = parse(&old.replace("model = \"jev-preview\"", "model = \"jev-1.13.0\"")).unwrap();
        assert_eq!(pinned.decisions.models, [DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: "jev-1.13.0".into(), fallback: None }]);
        let out = with_config(&old, &pinned).unwrap();
        assert!(out.contains("[[decisions.models]]\nname = \"jev\"\nprovider = \"typesafe\"\nmodel = \"jev-1.13.0\"\n"), "{out}");
        // With [decisions] in the file too, it has the say.
        let both = format!("{old}\n[decisions]\nsessions = false\n");
        let cfg = parse(&both).unwrap();
        assert!(!cfg.decisions.sessions && !cfg.decisions.quick_panel);
    }

    #[test]
    fn decision_models_are_checked_with_what_names_them() {
        let model = |name: &str, provider: &str, fallback: Option<&str>| DecisionModelCfg { name: name.into(), provider: provider.into(), model: "m".into(), fallback: fallback.map(String::from) };
        let with = |models: Vec<DecisionModelCfg>| {
            let mut cfg = full();
            cfg.decisions.models = models;
            cfg
        };
        assert_eq!(check(&with(vec![model("luna", "openai", Some("jev")), model("sol", "gemini", Some("luna"))])), Ok(()));
        let refused = |cfg: &Config, says: &str| {
            let e = check(cfg).unwrap_err();
            assert!(e.contains(says), "{e}");
        };
        refused(&with(vec![model("luna", "anthropic", None)]), "provider is \"anthropic\"");
        refused(&with(vec![model("jev", "openai", None)]), "jev is TypeSafe's");
        refused(&with(vec![model("none", "openai", None)]), "can't be named \"none\"");
        refused(&with(vec![model("luna", "openai", None), model("luna", "gemini", None)]), "Two decision models are named luna");
        refused(&with(vec![model("luna", "openai", Some("sol"))]), "fallback is \"sol\"");
        refused(&with(vec![model("luna", "openai", Some("luna"))]), "fallback is \"luna\"");
        refused(&with(vec![model("luna", "openai", Some("sol")), model("sol", "gemini", Some("luna"))]), "come back to luna");
        refused(&with(vec![DecisionModelCfg { model: " ".into(), ..model("luna", "openai", None) }]), "names no model");
        let mut cfg = with(vec![model("luna", "openai", None)]);
        cfg.decisions.default = "sol".into();
        refused(&cfg, "[decisions] default is \"sol\"");
        cfg.decisions.default = "none".into();
        cfg.projects[0].decisions = Some("sol".into());
        refused(&cfg, "decisions is \"sol\"");
        cfg.projects[0].decisions = Some("luna".into());
        assert_eq!(check(&cfg), Ok(()));
        cfg.routing.groups.push(RoutingGroupCfg { name: "work".into(), members: vec![GroupMemberCfg { account: "claude".into(), ..Default::default() }], boundary: true, decisions: Some("sol".into()), ..Default::default() });
        refused(&cfg, "Routing group work's decisions is \"sol\"");
        cfg.routing.groups[0].decisions = Some("luna".into());
        assert_eq!(check(&cfg), Ok(()));
        cfg.routing.groups[0].boundary = false;
        refused(&cfg, "only a boundary group");
    }

    #[test]
    fn emblems_have_a_table_of_their_own_that_an_old_jev_switch_folds_into() {
        let text = render(&full());
        assert!(!text.contains("[emblems]"), "{text}");
        let mut on = full();
        on.emblems.kind = EmblemKind::Emoji;
        let out = with_config(&text, &on).unwrap();
        assert!(out.contains(&format!("{EMBLEMS_COMMENT}[emblems]\nkind = \"emoji\"\n")), "{out}");
        assert_eq!(parse(&out).unwrap().emblems, on.emblems);
        on.emblems = EmblemsCfg { kind: EmblemKind::Drawn, account: "codex".into(), prompt: "Pixel art, 16 by 16.".into() };
        let out = with_config(&out, &on).unwrap();
        assert!(out.contains("[emblems]\nkind = \"drawn\"\naccount = \"codex\"\nprompt = \"Pixel art, 16 by 16.\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().emblems, on.emblems);
        assert_eq!(render(&on).matches("[emblems]").count(), 1);
        // `[jev] emblems = true` from before is emoji, and is written as the table.
        let old = format!("{text}\n[jev]\nmodel = \"jev-preview\"\nemblems = true\n");
        let cfg = parse(&old).unwrap();
        assert_eq!((cfg.emblems.kind, cfg.jev.is_none()), (EmblemKind::Emoji, true));
        let out = with_config(&old, &cfg).unwrap();
        assert!(!out.contains("emblems = true") && out.contains("[emblems]\nkind = \"emoji\"\n"), "{out}");
        // A table of its own wins over the old switch.
        assert_eq!(parse(&format!("{old}\n[emblems]\nkind = \"off\"\n")).unwrap().emblems.kind, EmblemKind::Off);
    }

    /// Drawn emblems go to the account named while it can draw, else the first that can; none
    /// that can refuses no save, so an account can be turned off or removed whatever emblems are.
    #[test]
    fn drawn_emblems_go_to_the_account_named_or_the_first_that_draws() {
        let mut cfg = full();
        cfg.emblems.kind = EmblemKind::Drawn;
        let drawer = |cfg: &Config| crate::harness::drawing_account(cfg).map(|a| a.name.clone());
        assert_eq!(drawer(&cfg).as_deref(), Some("codex"));
        cfg.accounts.push(AccountCfg { name: "codex2".into(), home: "~/.codex2".into(), ..cfg.accounts[1].clone() });
        cfg.emblems.account = "codex2".into();
        assert_eq!(drawer(&cfg).as_deref(), Some("codex2"));
        cfg.accounts[2].disabled = true;
        assert_eq!(drawer(&cfg).as_deref(), Some("codex"), "turned off, the first that can");
        cfg.emblems.account = "claude".into();
        assert_eq!(drawer(&cfg).as_deref(), Some("codex"), "one that can't draw, the first that can");
        cfg.accounts.retain(|a| a.harness != "codex");
        assert_eq!(drawer(&cfg), None);
        assert!(check(&cfg).is_ok());
    }

    #[test]
    fn an_old_router_table_turns_the_quick_panel_on_and_gives_way_to_decisions() {
        let old = format!("{}\n[router]\nenabled = true\nmodel = \"jev-1.13.0\"\n", render(&full()));
        let cfg = parse(&old).unwrap();
        assert!(cfg.decisions.quick_panel && !cfg.decisions.sessions);
        assert_eq!(crate::decisions::model_named(&cfg, "jev").map(|m| m.model), Some("jev-1.13.0".to_string()));
        let out = with_config(&old, &cfg).unwrap();
        assert!(!out.contains("[router]") && out.contains("[decisions]\nquick_panel = true\n"), "{out}");
        assert!(out.contains("[[decisions.models]]\nname = \"jev\"\nprovider = \"typesafe\"\nmodel = \"jev-1.13.0\"\n"), "{out}");
    }

    #[test]
    fn saving_everything_sets_each_value_in_place() {
        let text = render(&full()).replace("[apps]\n", "[apps]\n# my editor of choice\n").replace("scan = ", "# roots\nscan = ");
        let mut next = full();
        next.scan = vec!["~/code".into()];
        next.apps.editor = "zed".into();
        next.appearance.theme = Theme::Light;
        next.shortcuts.quick_panel = "Cmd+Ctrl+K".into();
        next.debug.perf_log = false;
        next.accounts.pop();
        next.projects[1].folders.push("~/extra".into());
        next.projects[0].chrome_profile = Some("Work".into());
        next.projects.push(ProjectCfg { name: "Codealong".into(), repos: vec!["github.com/codealong/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None });
        let out = with_config(&text, &next).unwrap();
        assert_eq!(toml::from_str::<Config>(&out).unwrap(), next);
        for kept in ["# my editor of choice", "# roots", "# Harness accounts.", "# Projects group repos", APPS_COMMENT, &debug_comment()] {
            assert!(out.contains(kept), "lost {kept:?} in:\n{out}");
        }
        // The file keeps its order: scan, apps, appearance, shortcuts, accounts, projects, debug.
        let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("no {s:?} in:\n{out}"));
        assert!(at("scan =") < at("[apps]") && at("[apps]") < at("[appearance]") && at("[appearance]") < at("[shortcuts]") && at("[shortcuts]") < at("[[accounts]]"));
        assert!(at("[[accounts]]") < at("[[projects]]") && at("[[projects]]") < at("[debug]"));
        // Saving the same settings again changes nothing.
        assert_eq!(with_config(&out, &next).unwrap(), out);
    }

    #[test]
    fn saving_everything_adds_what_a_bare_file_lacks() {
        let out = with_config("scan = [\"~/code\"]\n", &full()).unwrap();
        assert_eq!(toml::from_str::<Config>(&out).unwrap(), full());
        assert!(out.contains(&format!("{APPS_COMMENT}[apps]\n")), "{out}");
        assert!(out.contains(&format!("{}[debug]\nperf_log = true\n", debug_comment())), "{out}");
        assert!(with_config("scan = [", &full()).is_err());
    }

    #[test]
    fn checks_what_the_form_and_the_text_can_save() {
        assert!(check(&full()).is_ok());
        let mut bad = full();
        bad.projects[1].name = "Spruce".into();
        assert!(check(&bad).unwrap_err().contains("Two projects"));
        let mut bad = full();
        bad.projects[0].repos.push(" ".into());
        assert!(check(&bad).unwrap_err().contains("empty"));
        let mut bad = full();
        bad.projects[0].chrome_profile = Some(" ".into());
        assert!(check(&bad).unwrap_err().contains("chrome_profile is empty"));
        let mut bad = full();
        bad.scan.push(String::new());
        assert!(check(&bad).is_err());
        assert!(parse("scan = [").unwrap_err().to_string().contains("expected"));
        assert!(parse("[[accounts]]\nname = \"a b\"\nharness = \"claude\"\nhome = \"~/.claude\"\n").is_err());
        assert_eq!(parse(&render(&full())).unwrap(), full());
    }

    #[test]
    fn a_file_without_shortcuts_gets_them_after_appearance() {
        // A file written before there were shortcuts.
        let text = render(&full());
        let start = text.find(&shortcuts_comment()).unwrap();
        let end = text.find("\n# Harness accounts.").unwrap();
        let old = format!("{}{}", &text[..start], &text[end + 1..]);
        assert!(!old.contains("[shortcuts]"));
        assert_eq!(toml::from_str::<Config>(&old).unwrap().shortcuts.quick_panel, default_shortcuts().quick_panel);

        let mut next = full();
        next.shortcuts.quick_panel = "Ctrl+Alt+Space".into();
        let out = with_config(&old, &next).unwrap();
        assert_eq!(toml::from_str::<Config>(&out).unwrap(), next);
        assert!(out.contains(&format!("{}[shortcuts]\nquick_panel = \"Ctrl+Alt+Space\"\n", shortcuts_comment())), "{out}");
        assert!(out.find("[appearance]").unwrap() < out.find("[shortcuts]").unwrap());
        assert!(out.find("[shortcuts]").unwrap() < out.find("[[accounts]]").unwrap());
        // Turned off, it stays in the file as an empty string.
        next.shortcuts.quick_panel = String::new();
        let off = with_config(&out, &next).unwrap();
        assert!(off.contains("quick_panel = \"\"\n"), "{off}");
        assert_eq!(toml::from_str::<Config>(&off).unwrap().shortcuts.quick_panel, "");
    }

    #[test]
    fn checks_the_shortcut() {
        // Linux's defaults are keys of their own too.
        assert!(crate::os::as_if(crate::os::Os::Linux, || check(&full())).is_ok());
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        let mut cfg = full();
        // macOS's sounds aren't on every computer the test runs on.
        cfg.sounds.needs_you = String::new();
        cfg.sounds.your_turn = String::new();
        cfg.sounds.meeting = String::new();
        for ok in ["Option+Cmd+/", "Option+Shift+Space", "Cmd+Ctrl+K", "ctrl+alt+space", "F18", ""] {
            cfg.shortcuts.quick_panel = ok.into();
            assert!(check(&cfg).is_ok(), "{ok:?}: {:?}", check(&cfg));
        }
        for bad in ["Space", "Shift+K", "Cmd+Shift", "Option+Shift+Spacebar", "Cmd+Tab"] {
            cfg.shortcuts.quick_panel = bad.into();
            let err = check(&cfg).unwrap_err();
            assert!(err.starts_with("[shortcuts] quick_panel: "), "{bad:?}: {err}");
        }
        cfg.shortcuts.quick_panel = default_shortcuts().quick_panel.into();
        cfg.shortcuts.waiting = "Cmd+K".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] waiting: "));
        // One press can't do both, however it's written; both off is fine.
        cfg.shortcuts.waiting = "cmd+option+/".into();
        assert_eq!(check(&cfg).unwrap_err(), "[shortcuts] waiting is the same keys as quick_panel; one press can only do one of them.");
        cfg.shortcuts.waiting = default_shortcuts().waiting.into();
        cfg.shortcuts.improve = "Option+Cmd+.".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] improve is the same keys as waiting"));
        cfg.shortcuts.improve = "Cmd+I".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] improve: "));
        cfg.shortcuts.improve = default_shortcuts().improve.into();
        cfg.shortcuts.main_window = "Option+Cmd+,".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] main_window is the same keys as improve"));
        cfg.shortcuts.main_window = "M".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] main_window: "));
        cfg.shortcuts.main_window = default_shortcuts().main_window.into();
        cfg.shortcuts.chat = "Option+Cmd+;".into();
        assert!(check(&cfg).unwrap_err().starts_with("[shortcuts] main_window is the same keys as chat"));
        cfg.shortcuts = ShortcutsCfg { quick_panel: String::new(), chat: String::new(), waiting: String::new(), improve: String::new(), main_window: String::new(), talk: String::new(), talk_orchestrator: String::new(), listen: String::new() };
        assert!(check(&cfg).is_ok());
    }

    #[test]
    fn a_file_from_before_the_waiting_shortcut_has_its_default() {
        let linux = crate::os::as_if(crate::os::Os::Linux, || render(&Config::default()));
        assert!(linux.contains("[shortcuts]\nquick_panel = \"Ctrl+Alt+/\"\nchat = \"Ctrl+Alt+'\"\n"), "{linux}");
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        let cfg: Config = toml::from_str("[shortcuts]\nquick_panel = \"Cmd+Ctrl+K\"\n").unwrap();
        assert_eq!(cfg.shortcuts, ShortcutsCfg { quick_panel: "Cmd+Ctrl+K".into(), chat: default_shortcuts().chat.into(), waiting: default_shortcuts().waiting.into(), improve: default_shortcuts().improve.into(), main_window: default_shortcuts().main_window.into(), talk: default_shortcuts().talk.into(), talk_orchestrator: default_shortcuts().talk_orchestrator.into(), listen: default_shortcuts().listen.into() });
        let text = render(&Config::default());
        assert!(text.contains("[shortcuts]\nquick_panel = \"Option+Cmd+/\"\nchat = \"Option+Cmd+'\"\nwaiting = \"Option+Cmd+.\"\nimprove = \"Option+Cmd+,\"\nmain_window = \"Option+Cmd+;\"\n"), "{text}");
    }

    #[test]
    fn a_new_file_has_the_debug_table() {
        let text = render(&Config::default());
        assert!(text.ends_with("[debug]\nperf_log = false\n"), "{text}");
        assert_eq!(view_of(&text, "").error, None);
        let broken = view_of("scan = [", "~/x/config.toml");
        assert!(broken.error.is_some() && broken.config == Config::default() && broken.text == "scan = [");
    }

    #[test]
    fn suggests_projects_by_owner() {
        let mut owners = BTreeMap::new();
        owners.insert("spurhq".to_string(), 3);
        owners.insert("sprucehq".to_string(), 9);
        owners.insert("gwen".to_string(), 2);
        let names: BTreeMap<&str, &str> = [("sprucehq", "Spruce"), ("spurhq", "Spur")].into();
        let p = suggest_projects(&owners, |o| names.get(o).map(|n| n.to_string()));
        assert_eq!(p[0].name, "gwen");
        assert_eq!(p[1].name, "Spruce");
        assert_eq!(p[2].name, "Spur");
        assert_eq!(p[2].repos, vec!["github.com/spurhq/*".to_string()]);
    }

    #[test]
    fn a_folder_goes_into_a_project_of_its_own_or_the_one_asked() {
        let text = "scan = [\"~/projects\"]\n\n# Mine.\n[[projects]]\nname = \"Atlas\"\nrepos = [\"github.com/atlas/*\"]\nfolders = []\nchrome_profile = \"Work\"\n";
        let (out, project) = with_folder(text, "~/projects/kestrel", None).unwrap();
        assert_eq!(project, "kestrel");
        let cfg = parse(&out).unwrap();
        assert_eq!(cfg.projects.iter().map(|p| (p.name.as_str(), p.folders.clone())).collect::<Vec<_>>(), [("Atlas", vec![]), ("kestrel", vec!["~/projects/kestrel".to_string()])]);
        assert!(out.starts_with("scan = [\"~/projects\"]\n\n# Mine.\n[[projects]]\nname = \"Atlas\""), "the rest stays as written: {out}");
        assert_eq!(cfg.projects[0].chrome_profile.as_deref(), Some("Work"));

        let (out, project) = with_folder(text, "~/projects/kestrel", Some("Atlas")).unwrap();
        assert_eq!(project, "Atlas");
        assert_eq!(parse(&out).unwrap().projects[0].folders, ["~/projects/kestrel"]);
        assert!(with_folder(text, "~/projects/kestrel", Some("Gone")).unwrap_err().to_string().contains("no project named Gone"));
    }

    #[test]
    fn a_folder_a_project_lists_stays_there_and_one_named_alike_joins_it() {
        let text = "[[projects]]\nname = \"Atlas\"\nrepos = []\nfolders = [\"~/work/notes\"]\n\n[[projects]]\nname = \"kestrel\"\nrepos = [\"github.com/me/kestrel\"]\nfolders = []\n";
        let (out, project) = with_folder(text, "~/work/notes", Some("kestrel")).unwrap();
        assert_eq!((out.as_str(), project.as_str()), (text, "Atlas"), "nothing changes");
        let (out, project) = with_folder(text, "~/code/kestrel", None).unwrap();
        assert_eq!(project, "kestrel");
        let cfg = parse(&out).unwrap();
        assert_eq!(cfg.projects.len(), 2);
        assert_eq!(cfg.projects[1].folders, ["~/code/kestrel"]);
        assert_eq!(project_with_folder(&cfg.projects, &expand("~/code/kestrel")).map(|p| p.name.as_str()), Some("kestrel"));
        assert!(project_with_folder(&cfg.projects, &expand("~/code")).is_none(), "only the folder itself");
    }

    #[test]
    fn experiment_presets_parse_without_eval_and_survive_saving_other_settings() {
        let text = "\
[[accounts]]
name = \"claude\"
harness = \"claude\"
home = \"~/.claude\"

[[accounts]]
name = \"codex\"
harness = \"codex\"
home = \"~/.codex\"

[experiments.review-bakeoff]
arms = [\"claude:sonnet\", \"claude:sonnet+codex:medium\"]
judge = \"codex:high\"
rubric = \"Prefer small diffs that reuse existing helpers.\"
";
        let cfg = parse(text).unwrap();
        assert!(check(&cfg).is_ok());
        let preset = cfg.experiments.get("review-bakeoff").expect("preset parsed");
        assert_eq!(preset.arms, vec!["claude:sonnet", "claude:sonnet+codex:medium"]);
        assert_eq!(preset.judge.as_deref(), Some("codex:high"));
        assert_eq!(preset.rubric.as_deref(), Some("Prefer small diffs that reuse existing helpers."));
        assert_eq!(preset.eval, None);

        // Saving another setting leaves `[experiments.*]` untouched in config.toml.
        let mut edited = cfg.clone();
        edited.appearance.theme = Theme::Dark;
        let saved = with_config(text, &edited).unwrap();
        assert!(saved.contains("[experiments.review-bakeoff]"), "{saved}");
        assert_eq!(parse(&saved).unwrap().experiments.get("review-bakeoff"), Some(preset));
    }

    #[test]
    fn from_text_folds_all_legacy_sections_in_one_document_pass() {
        let text = "\
[reviews]
auto_approve = true
[[reviews.reviewers]]
account = \"codex\"
model = \"gpt-5\"

[jev]
emblems = true
quick_panel = true
model = \"jev-custom\"

[experimental]
glass = false
";
        let cfg = from_text(text).unwrap();
        assert_eq!(cfg.reviews.account, "codex");
        assert_eq!(cfg.reviews.model, "gpt-5");
        assert!(cfg.reviews.reviewers.is_empty());
        assert_eq!(cfg.reviews.submit, ReviewSubmit::Approve);
        assert!(!cfg.reviews.auto_approve);
        assert_eq!(cfg.emblems.kind, EmblemKind::Emoji);
        assert!(cfg.decisions.quick_panel);
        assert_eq!(cfg.decisions.models.len(), 1);
        assert_eq!(cfg.decisions.models[0].model, "jev-custom");
        assert!(!cfg.appearance.glass);
        assert!(!cfg.experimental.glass);
    }

    #[test]
    fn view_of_normalizes_account_start_places_at_wire_boundary() {
        let text = "\
[[accounts]]
name = \"claude\"
harness = \"claude\"
home = \"~/.claude\"
start = \" terminal \"

[[accounts]]
name = \"codex\"
harness = \"codex\"
home = \"~/.codex\"
start = \"not-a-place\"
";
        let mut view = view_of(text, "~/.config/codealong/config.toml");
        assert!(view.error.is_none());
        assert_eq!(view.config.accounts[0].start.as_deref(), Some("terminal"));
        assert_eq!(view.config.accounts[1].start.as_deref(), Some("not-a-place"));
        // Changing an unrelated setting and round-tripping through `with_config` / validation must
        // preserve the unrecognized `start` value and reject saving instead of silently erasing it.
        view.config.appearance.zoom = 110;
        let rewritten = with_config(text, &view.config).unwrap();
        assert!(rewritten.contains("start = \"terminal\""), "{rewritten}");
        assert!(rewritten.contains("start = \"not-a-place\""), "{rewritten}");
        assert!(parse_with(&rewritten, |_| &[]).is_err());
        // Validation still accepts whitespace-padded valid places and rejects unknown ones.
        let valid_only = "\
[[accounts]]
name = \"claude\"
harness = \"claude\"
home = \"~/.claude\"
start = \" terminal \"
";
        assert!(parse_with(valid_only, |_| &[]).is_ok());
        assert!(parse_with(text, |_| &[]).is_err());
    }
}
