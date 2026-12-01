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
//! the text as it was typed (`save_text`), whatever the file has become meanwhile.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

use crate::util::expand;

pub use codealong_peer::feed::Rank;
pub use crate::decisions::{DecisionModelCfg, DecisionsCfg};
use crate::decisions::default_decider;

mod pull_requests;
pub use pull_requests::{NudgeAbout, PullRequestsCfg, PullRequestsPatch};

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
    pub debug: DebugCfg,
    /// API prices for models prices.json doesn't have or has wrong, `[prices."<model>"]`, in
    /// dollars per million tokens (prices.rs).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub prices: BTreeMap<String, crate::prices::Price>,
    /// Named experiment presets, `[experiments."<name>"]` (experiments/mod.rs `PresetCfg`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub experiments: BTreeMap<String, crate::experiments::PresetCfg>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            scan: default_scan(),
            apps: AppsCfg::default(),
            appearance: AppearanceCfg::default(),
            shortcuts: ShortcutsCfg::default(),
            accounts: Vec::new(),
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
            reviews: ReviewsCfg::default(),
            pull_requests: PullRequestsCfg::default(),
            repos: BTreeMap::new(),
            queue: QueueCfg::default(),
            sounds: SoundsCfg::default(),
            experimental: ExperimentalCfg::default(),
            voice: VoiceCfg::default(),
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
/// account can be turned off or removed without changing emblems first.
pub fn drawing_account(cfg: &Config) -> Option<&AccountCfg> {
    let draws = |a: &&AccountCfg| !a.disabled && crate::harness::of(a).is_some_and(|h| h.draws());
    let named = cfg.emblems.account.trim();
    cfg.accounts.iter().filter(draws).find(|a| a.name == named).or_else(|| cfg.accounts.iter().find(draws))
}

fn default_search_days() -> u32 {
    MAX_SEARCH_DAYS
}

/// Your other devices (peers.rs): Codealong on each finds the others, shows their sessions here,
/// and reads or acts on them on request. Off until you turn it on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct DevicesCfg {
    #[serde(default)]
    pub enabled: bool,
    /// This device's name on your other devices; empty is the computer's name.
    #[serde(default)]
    pub name: String,
    /// Find your devices on your tailnet, when Tailscale runs here.
    #[serde(default = "yes")]
    pub tailscale: bool,
    /// Reach linked devices that aren't on your tailnet, through iroh (encrypted end to end; its
    /// relays only pass packets along).
    #[serde(default = "yes")]
    pub iroh: bool,
    /// Let your linked devices send prompts to sessions here, answer what they wait on you to
    /// allow, and start sessions. Reading and searching don't need it.
    #[serde(default)]
    pub remote_control: bool,
    /// Your other devices' sessions show in the bar, the notch and Waiting on you too, and sound
    /// as this device's do (barfeed.rs), while those devices are connected.
    #[serde(default = "yes")]
    pub in_bar: bool,
    /// The TCP port Codealong listens on, on this device's tailnet address only.
    #[serde(default = "default_devices_port")]
    pub port: u16,
    /// Where this machine stands for the automations your machines share, so that one of them
    /// runs each (a review of a PR that asks for yours or of one of yours, autoreview.rs
    /// `reviewer_of`): a backup
    /// runs one only when no first choice that can is around.
    #[serde(default)]
    pub automations: Rank,
}

impl Default for DevicesCfg {
    fn default() -> Self {
        DevicesCfg { enabled: false, name: String::new(), tailscale: true, iroh: true, remote_control: false, in_bar: true, port: default_devices_port(), automations: Rank::First }
    }
}

pub const DEFAULT_DEVICES_PORT: u16 = 47471;

fn default_devices_port() -> u16 {
    DEFAULT_DEVICES_PORT
}

/// `[devices] automations` as config.toml writes it.
fn rank_word(r: Rank) -> &'static str {
    match r {
        Rank::First => "first",
        Rank::Backup => "backup",
    }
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

/// `suggest`: the session says which account has room and offers to move it there. `move`:
/// Codealong moves it there itself, as soon as it stops, and it carries on.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum WhenLimited {
    #[default]
    Suggest,
    Move,
}

impl WhenLimited {
    pub fn as_str(self) -> &'static str {
        match self {
            WhenLimited::Suggest => "suggest",
            WhenLimited::Move => "move",
        }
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

/// What Codealong does for sessions by itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SessionsCfg {
    /// Keep provider-flagged conversations out of automatic sends, resumes and account moves.
    #[serde(default = "yes")]
    pub block_flagged_sessions: bool,
    /// A session whose turn ended because its agent couldn't reach its API (the Mac slept, or
    /// the network dropped) is told to carry on once the API can be reached again (reconnect.rs).
    #[serde(default = "yes")]
    pub continue_after_network_error: bool,
    /// A session whose turn ended because its account's sign-in was turned down (it expired or was
    /// revoked) is told to carry on once the account reads signed in again (reconnect.rs): most
    /// often the sign-in was renewed by another process moments later, else you signed in.
    #[serde(default = "yes")]
    pub continue_after_sign_in: bool,
    /// A session Codealong runs itself whose turn was cut off partway, by Codealong quitting
    /// (another session's relaunch, an update) or its agent's process ending, is told to carry on
    /// once Codealong is back (reconnect.rs): its agent ran as Codealong's child, and ended with it.
    #[serde(default = "yes")]
    pub continue_after_restart: bool,
    /// A session that isn't running is resumed out of sight when a session it started, or the one
    /// that started it, sends it a message (`codealong session send`), or when a reporting helper
    /// it started (`--helper --report`, helpers.rs) ends its turn, fails to show up, or stops at
    /// another account's usage limit, with that message, rather than nothing being sent: it asked
    /// for the work the message reports, or does the work the message hands it more of (send.rs
    /// `wakes`, helpers.rs `wakes_stopped`). Claude Code's background service ends a job left idle
    /// at its prompt for an hour, so a session waiting to hear back otherwise never does. Counts
    /// only while `resume_for_any_session` is off, which it's part of.
    #[serde(default = "yes")]
    pub resume_for_sessions_it_started: bool,
    /// A session that isn't running is resumed out of sight when any other session sends it a
    /// message, with that message, which tells it it had stopped (send.rs `wakes`), and the sender
    /// is told it was resumed. While it's on, `resume_for_sessions_it_started` is part of it.
    /// Files from before it have none: on.
    #[serde(default = "yes")]
    pub resume_for_any_session: bool,
    /// A PR's primary session that isn't running is resumed out of sight to be told what's new on
    /// the PR, when its nudge is on and the news asks for work (someone else's comments and
    /// reviews, changes asked for, failing checks, a conflict) or the PR is watched, unless another
    /// of the PR's sessions runs (nudges.rs `stopped_primaries`). Files from before it have none: on.
    #[serde(default = "yes")]
    pub resume_for_pr_news: bool,
    /// Claude Code sessions hand Codealong each batch of a reply as their terminal shows it (the
    /// plugin's `MessageDisplay` hook, install.rs `LIVE_HOOK`), so the panel shows a reply as it's
    /// written, and what came with a question before it's answered (claude/live.rs). Their
    /// terminals then show a reply a paragraph at a time, as the hook is handed it. Only sessions
    /// started after it's on: Claude Code reads hooks as a session starts. Off until turned on.
    #[serde(default)]
    pub live_replies: bool,
    /// A session in a terminal tab, or a background job, left idle this many minutes, wanting
    /// nothing from you, is hibernated: its tab closes, or its job stops, ending its agent's process
    /// and what that holds, and a click on it or a reply resumes it (hibernate.rs). 0, the
    /// default, is off.
    #[serde(default)]
    pub hibernate_after: u32,
    /// A session the quick panel starts where nothing of its own opens (in the background, in
    /// Codealong) is shown in the main window as it starts (src/newSession.ts). Off until turned on.
    #[serde(default)]
    pub show_started: bool,
    /// What Codealong does when an agent asks to move its own session (`config/sessions.rs`).
    #[serde(default)]
    pub agent_move: AgentMove,
}

pub use sessions::AgentMove;

impl SessionsCfg {
    pub fn blocks(&self, session: &crate::model::Session) -> bool {
        self.block_flagged_sessions && session.flagged
    }
}

impl Default for SessionsCfg {
    fn default() -> Self {
        SessionsCfg { block_flagged_sessions: true, continue_after_network_error: true, continue_after_sign_in: true, continue_after_restart: true, resume_for_sessions_it_started: true, resume_for_any_session: true, resume_for_pr_news: true, live_replies: false, hibernate_after: 0, show_started: false, agent_move: AgentMove::default() }
    }
}

/// Pull requests that wait on your review, reviewed by an agent of yours without being asked
/// (autoreview.rs). Off until you turn it on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ReviewsCfg {
    /// Start a review session for each open PR that waits on your review, and have it review the
    /// PR again when new commits come in while it still waits.
    #[serde(default)]
    pub auto: bool,
    /// The account or routing group the reviews run on; empty for the one Auto would start. Apart
    /// from the account new sessions start on.
    #[serde(default)]
    pub account: String,
    /// The model they start on, as a start's `--model` takes it; empty for the account's own.
    #[serde(default)]
    pub model: String,
    /// The effort they start at, as a start's `--effort` takes it; empty for the account's own.
    #[serde(default)]
    pub effort: String,
    /// Prefer an account of another harness than the PR's author when Auto or a routing group picks
    /// the reviewer and a session here or a trailer on the PR says which harness wrote it.
    #[serde(default = "yes")]
    pub other_harness: bool,
    /// Review someone else's draft too when it asks for your review, not only once it's ready
    /// for review. Being assigned to a draft doesn't ask for your review (`PrRaw::assigned_review`).
    #[serde(default = "yes")]
    pub drafts: bool,
    /// What the reviewer is told to do, in place of Codealong's own instructions
    /// (autoreview.rs `INSTRUCTIONS`): what to look for and how, and whether to start subagents
    /// of its own. Empty for Codealong's. Which PR, where it's written out, that nothing is to
    /// change and how the last message is laid out are said either way.
    #[serde(default)]
    pub prompt: String,
    /// Where review sessions start, of your own pull requests too and with Review with…: never
    /// in a terminal unless this says so.
    #[serde(default)]
    pub start: ReviewStart,
    /// Where each review goes once it's done.
    #[serde(default)]
    pub post: ReviewPost,
    /// Which of the agents' verdicts are submitted as your review once its review is posted.
    #[serde(default)]
    pub submit: ReviewSubmit,
    /// `auto_approve = true`, from before `submit` (2026-10-11): `submit = "approve"` where the
    /// file has no `submit` (`from_text`). Read and never written.
    #[serde(default, skip_serializing)] #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub auto_approve: bool,
    /// `reviewers = [{ account, model }]`, from the day several could review (2026-10-09): the
    /// first becomes `account` and `model` where those aren't set (`from_text`). Read and never
    /// written; `combine` from then is dropped as unknown.
    #[serde(default, skip_serializing)] #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub reviewers: Vec<ReviewerCfg>,
    /// Run an adversarial verification pass over a review's findings before posting it or handing
    /// it back (autoreview/verify.rs), dropping false positives and style nits.
    #[serde(default = "yes")]
    pub verify: bool,
    /// Account or routing group for the verifier pass; empty picks a fast account that supports
    /// read-only side runs.
    #[serde(default)]
    pub verify_account: String,
    /// Model for the verifier pass; empty uses the verifier account's default.
    #[serde(default)]
    pub verify_model: String,
    /// Your own pull requests, `[reviews.own]`.
    #[serde(default)]
    pub own: OwnReviewsCfg,
    /// What a repo's team adds to the reviewer's instructions for its pull requests
    /// (`.codealong/config.toml`, teamfile.rs), put in by `reviews_for`; never in config.toml.
    #[serde(skip)]
    pub team_instructions: String,
    /// The verdicts a repo's team never has submitted as anyone's review, whatever `submit` says
    /// (`reviews_for`); never in config.toml.
    #[serde(skip)]
    pub never_submit: Vec<crate::github::Verdict>,
}

impl Default for ReviewsCfg {
    fn default() -> Self {
        ReviewsCfg { auto: false, account: String::new(), model: String::new(), effort: String::new(), other_harness: true, drafts: true, prompt: String::new(), start: ReviewStart::NoTerminal, post: ReviewPost::Draft, submit: ReviewSubmit::Never, auto_approve: false, reviewers: Vec::new(), verify: true, verify_account: String::new(), verify_model: String::new(), own: OwnReviewsCfg::default(), team_instructions: String::new(), never_submit: Vec::new() }
    }
}

fn default_own_max_rounds() -> u32 {
    2
}

/// The pull requests your sessions open, each reviewed by an agent on another model or provider
/// than its primary session, its review kept here and handed back to that session
/// (autoreview.rs). Nothing goes on GitHub. Off until you turn it on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct OwnReviewsCfg {
    /// Review each open PR of yours that a session here opened, and again when new commits come in.
    #[serde(default)]
    pub auto: bool,
    /// The account or routing group the reviews run on; empty for the one Auto would start among
    /// the accounts of another harness than the PR's session, else Auto's.
    #[serde(default)]
    pub account: String,
    /// The model they start on; empty for the account's own.
    #[serde(default)]
    pub model: String,
    /// The effort they start at; empty for the account's own.
    #[serde(default)]
    pub effort: String,
    /// Prefer an account of another harness than the PR's author when Auto or a routing group picks
    /// the reviewer.
    #[serde(default = "yes")]
    pub other_harness: bool,
    /// What the reviewer is told to do, as `[reviews] prompt` is; empty for Codealong's own.
    #[serde(default)]
    pub prompt: String,
    /// Send each review to the PR's primary session, once it runs here and doesn't wait on
    /// you; else it's kept here, to send from the PR's Review tab.
    #[serde(default = "yes")]
    pub send: bool,
    /// Also hand back `Verdict: comment` reviews automatically. Off by default: only reviews that
    /// request changes (or leave no verdict line) interrupt the primary session; comment-only
    /// reviews stay in the Reviews tab to send by hand.
    #[serde(default)]
    pub send_comments: bool,
    /// Maximum automatic own-PR review rounds per PR before stopping (0 for unlimited; manual
    /// reviews still run). Keeps review→fix→re-review loops bounded.
    #[serde(default = "default_own_max_rounds")]
    pub max_rounds: u32,
    /// Review your draft PRs too, not only the ones ready for review. Other people's drafts go by
    /// `[reviews] drafts`.
    #[serde(default)]
    pub drafts: bool,
    /// What a repo's team adds to the instructions for reviews of your pull requests there, as
    /// `ReviewsCfg::team_instructions` is; never in config.toml.
    #[serde(skip)]
    pub team_instructions: String,
}

impl Default for OwnReviewsCfg {
    fn default() -> Self {
        OwnReviewsCfg { auto: false, account: String::new(), model: String::new(), effort: String::new(), other_harness: true, prompt: String::new(), send: true, send_comments: false, max_rounds: default_own_max_rounds(), drafts: false, team_instructions: String::new() }
    }
}

/// A reviewer as `[reviews] reviewers` named one for a day.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ReviewerCfg {
    pub account: String,
    #[serde(default)]
    pub model: Option<String>,
}

/// Where an automatic review goes (autoreview.rs). `draft`: a review on your GitHub account left
/// as a draft, with its comments on the lines they're about, which only you see until you finish
/// it on GitHub. `comment`: a comment on the PR from your account, each line it's about linked.
/// `none`: nowhere; it stays in its session for you to read.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ReviewPost {
    #[default]
    Draft,
    Comment,
    None,
}

impl ReviewPost {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewPost::Draft => "draft",
            ReviewPost::Comment => "comment",
            ReviewPost::None => "none",
        }
    }
}

/// Where a review's session starts (autoreview.rs `review_places`), in the quick panel's places.
/// `no-terminal`: under the harness's background service (Claude Code's `--bg`), else in
/// Codealong through the account's Agent Client Protocol adapter; an account that can do neither
/// doesn't review. `codealong`: in Codealong, Claude Code too. `background`: as the account's
/// Background goes, which for a harness with neither (Cursor) is a terminal opened
/// behind your windows: what reviews did until 2026-10-12. `terminal`: in your terminal, a tab or
/// a window as `[apps] new_terminal` says, which comes forward.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum ReviewStart {
    #[default]
    NoTerminal,
    Codealong,
    Background,
    Terminal,
}

impl ReviewStart {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewStart::NoTerminal => "no-terminal",
            ReviewStart::Codealong => "codealong",
            ReviewStart::Background => "background",
            ReviewStart::Terminal => "terminal",
        }
    }
}

/// Which of an automatic review's verdicts are submitted as your review once it's posted
/// (autoreview.rs `to_submit`). `never`: each is left for you. `approve`: a PR its agent would
/// approve is approved. `approve-or-request-changes`: that, and one it would ask for changes on gets
/// a request for changes from you. `approve-or-comment`: that, but the request for changes goes
/// as a comment, which doesn't hold the PR back. `request-changes` and `comment`: those, never
/// an approval, which stays yours to give. An agent that can't tell (`Verdict: comment`) leaves
/// it to you whatever this says.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum ReviewSubmit {
    #[default]
    Never,
    Approve,
    ApproveOrRequestChanges,
    ApproveOrComment,
    RequestChanges,
    Comment,
}

impl ReviewSubmit {
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewSubmit::Never => "never",
            ReviewSubmit::Approve => "approve",
            ReviewSubmit::ApproveOrRequestChanges => "approve-or-request-changes",
            ReviewSubmit::ApproveOrComment => "approve-or-comment",
            ReviewSubmit::RequestChanges => "request-changes",
            ReviewSubmit::Comment => "comment",
        }
    }
}

/// Your settings for one repo's pull requests, `[repos."github.com/owner/name"]` (Settings ›
/// Automation with the repo picked). Each value set here goes for that repo in place of
/// `[reviews]`'s or `[pull_requests]`'s, and over what the repo's own `.codealong/config.toml`
/// sets for its team (teamfile.rs); what isn't set is as they say (`reviews_for`,
/// `pull_requests_for`). Taking what the team suggests writes it here (`take_suggestions`), so
/// nothing the team turns on reaches you until you've said so.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct RepoCfg {
    #[serde(default, skip_serializing_if = "ReviewsPatch::is_empty")]
    pub reviews: ReviewsPatch,
    #[serde(default, skip_serializing_if = "PullRequestsPatch::is_empty")]
    pub pull_requests: PullRequestsPatch,
}

impl RepoCfg {
    pub fn is_empty(&self) -> bool {
        self.reviews.is_empty() && self.pull_requests.is_empty()
    }

    /// `self` with every value `over` sets put over it.
    pub fn with(&self, over: &RepoCfg) -> RepoCfg {
        let (r, o) = (&over.reviews, &over.reviews.own);
        let mut out = self.clone();
        let mine = &mut out.reviews;
        put(&mut mine.auto, &r.auto);
        put(&mut mine.account, &r.account);
        put(&mut mine.model, &r.model);
        put(&mut mine.effort, &r.effort);
        put(&mut mine.other_harness, &r.other_harness);
        put(&mut mine.drafts, &r.drafts);
        put(&mut mine.prompt, &r.prompt);
        put(&mut mine.post, &r.post);
        put(&mut mine.submit, &r.submit);
        put(&mut mine.verify, &r.verify);
        put(&mut mine.verify_account, &r.verify_account);
        put(&mut mine.verify_model, &r.verify_model);
        put(&mut mine.own.auto, &o.auto);
        put(&mut mine.own.account, &o.account);
        put(&mut mine.own.model, &o.model);
        put(&mut mine.own.effort, &o.effort);
        put(&mut mine.own.other_harness, &o.other_harness);
        put(&mut mine.own.prompt, &o.prompt);
        put(&mut mine.own.send, &o.send);
        put(&mut mine.own.send_comments, &o.send_comments);
        put(&mut mine.own.max_rounds, &o.max_rounds);
        put(&mut mine.own.drafts, &o.drafts);
        put(&mut out.pull_requests.nudge_by_default, &over.pull_requests.nudge_by_default);
        put(&mut out.pull_requests.nudge_about, &over.pull_requests.nudge_about);
        put(&mut out.pull_requests.triage_nudges, &over.pull_requests.triage_nudges);
        put(&mut out.pull_requests.nudge_bots, &over.pull_requests.nudge_bots);
        put(&mut out.pull_requests.rerequest_after_fixes, &over.pull_requests.rerequest_after_fixes);
        put(&mut out.pull_requests.reviews_first, &over.pull_requests.reviews_first);
        out
    }
}

fn put<T: Clone>(slot: &mut Option<T>, over: &Option<T>) {
    if over.is_some() {
        slot.clone_from(over);
    }
}

/// `[reviews]` for one repo, key by key: none for `[reviews]`'s own.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ReviewsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_harness: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drafts: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<ReviewPost>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submit: Option<ReviewSubmit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify_model: Option<String>,
    #[serde(default, skip_serializing_if = "OwnReviewsPatch::is_empty")]
    pub own: OwnReviewsPatch,
}

impl ReviewsPatch {
    pub fn is_empty(&self) -> bool {
        *self == ReviewsPatch::default()
    }
}

/// `[reviews.own]` for one repo, key by key.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct OwnReviewsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_harness: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_comments: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rounds: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drafts: Option<bool>,
}

impl OwnReviewsPatch {
    pub fn is_empty(&self) -> bool {
        *self == OwnReviewsPatch::default()
    }
}

/// The key a repo's table has in `[repos]`: `github.com/owner/name`, as `[[projects]] repos`
/// name repos.
pub fn repo_key(slug: &str) -> String {
    format!("github.com/{slug}")
}

/// `[reviews]` as it goes for one repo's pull requests: yours, then what the repo's team sets for
/// everyone in its `.codealong/config.toml` (`team`: what it adds to the reviewer's instructions,
/// and the verdicts never to submit), then yours for that repo (`mine`). What the team only
/// suggests isn't in it: taking it writes it into `mine` (`take_suggestions`).
pub fn reviews_for(global: &ReviewsCfg, team: Option<&crate::teamfile::TeamCfg>, mine: Option<&RepoCfg>) -> ReviewsCfg {
    let mut r = global.clone();
    if let Some(t) = team {
        r.team_instructions = t.review_instructions.clone();
        r.own.team_instructions = t.own_review_instructions.clone();
        r.never_submit = t.never_submit.clone();
    }
    if let Some(m) = mine.map(|m| &m.reviews) {
        let set = |v: &mut String, by: &Option<String>| {
            if let Some(by) = by {
                *v = by.trim().to_string();
            }
        };
        r.auto = m.auto.unwrap_or(r.auto);
        set(&mut r.account, &m.account);
        set(&mut r.model, &m.model);
        set(&mut r.effort, &m.effort);
        r.other_harness = m.other_harness.unwrap_or(r.other_harness);
        r.drafts = m.drafts.unwrap_or(r.drafts);
        set(&mut r.prompt, &m.prompt);
        r.post = m.post.unwrap_or(r.post);
        r.submit = m.submit.unwrap_or(r.submit);
        r.verify = m.verify.unwrap_or(r.verify);
        set(&mut r.verify_account, &m.verify_account);
        set(&mut r.verify_model, &m.verify_model);
        r.own.auto = m.own.auto.unwrap_or(r.own.auto);
        set(&mut r.own.account, &m.own.account);
        set(&mut r.own.model, &m.own.model);
        set(&mut r.own.effort, &m.own.effort);
        r.own.other_harness = m.own.other_harness.unwrap_or(r.own.other_harness);
        set(&mut r.own.prompt, &m.own.prompt);
        r.own.send = m.own.send.unwrap_or(r.own.send);
        r.own.send_comments = m.own.send_comments.unwrap_or(r.own.send_comments);
        r.own.max_rounds = m.own.max_rounds.unwrap_or(r.own.max_rounds);
        r.own.drafts = m.own.drafts.unwrap_or(r.own.drafts);
    }
    r
}

/// `[pull_requests]` as it goes for one repo's pull requests, as `reviews_for` has `[reviews]`:
/// the team sets what a nudge tells about and whether reviews go first for everyone.
pub fn pull_requests_for(global: &PullRequestsCfg, team: Option<&crate::teamfile::TeamCfg>, mine: Option<&RepoCfg>) -> PullRequestsCfg {
    let mut p = global.clone();
    if let Some(t) = team {
        p.nudge_about = t.nudge_about.unwrap_or(p.nudge_about);
        p.reviews_first = t.reviews_first.unwrap_or(p.reviews_first);
    }
    if let Some(m) = mine.map(|m| &m.pull_requests) {
        p.nudge_by_default = m.nudge_by_default.unwrap_or(p.nudge_by_default);
        p.nudge_about = m.nudge_about.unwrap_or(p.nudge_about);
        p.triage_nudges = m.triage_nudges.unwrap_or(p.triage_nudges);
        if let Some(bots) = &m.nudge_bots {
            p.nudge_bots = bots.clone();
        }
        p.rerequest_after_fixes = m.rerequest_after_fixes.unwrap_or(p.rerequest_after_fixes);
        p.reviews_first = m.reviews_first.unwrap_or(p.reviews_first);
    }
    p
}

/// What a team suggests that isn't how things go for you in its repo now: what taking its
/// suggestions would change (`take_suggestions`), and what the one-time offer names.
pub fn suggestions_left(suggests: &RepoCfg, reviews: &ReviewsCfg, prs: &PullRequestsCfg) -> RepoCfg {
    let differs = |s: &Option<bool>, now: bool| s.filter(|v| *v != now);
    let r = &suggests.reviews;
    RepoCfg {
        reviews: ReviewsPatch {
            auto: differs(&r.auto, reviews.auto),
            post: r.post.filter(|v| *v != reviews.post),
            own: OwnReviewsPatch { auto: differs(&r.own.auto, reviews.own.auto), send: differs(&r.own.send, reviews.own.send), ..OwnReviewsPatch::default() },
            ..ReviewsPatch::default()
        },
        pull_requests: PullRequestsPatch {
            nudge_by_default: differs(&suggests.pull_requests.nudge_by_default, prs.nudge_by_default),
            rerequest_after_fixes: differs(&suggests.pull_requests.rerequest_after_fixes, prs.rerequest_after_fixes),
            ..PullRequestsPatch::default()
        },
    }
}

/// Writes what a repo's team suggests into your table for it (`[repos."github.com/…"]`),
/// keeping everything else in config.toml as written: from then on it goes for you there, as
/// anything else you set for that repo does.
pub fn take_suggestions(slug: &str, suggests: &RepoCfg) -> Result<()> {
    update(|text| Ok((with_suggestions(text, slug, suggests)?, ())))
}

/// `text` with `suggests` written into repo `slug`'s table, as `take_suggestions` saves it.
pub fn with_suggestions(text: &str, slug: &str, suggests: &RepoCfg) -> Result<String> {
    let key = repo_key(slug);
    let mut cfg = from_text(text).map_err(|e| anyhow!("config.toml has an error; fix it before taking the team's settings: {}", e.to_string().trim()))?;
    let now = cfg.repos.get(&key).cloned().unwrap_or_default();
    cfg.repos.insert(key, now.with(suggests));
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before taking the team's settings")?;
    set_repos(&mut doc, &cfg.repos);
    Ok(doc.to_string())
}

/// Whether a name is one of the accounts or routing groups: what reviews and schedules run on.
pub fn valid_reviewer(cfg: &Config, name: &str) -> bool {
    cfg.accounts.iter().any(|a| a.name == name) || cfg.routing.groups.iter().any(|g| g.name.trim() == name)
}

/// Why the `[repos]` tables can't be saved, in words: an account that isn't one of yours, a model
/// that can't be started on, or a key that isn't a repo's.
pub fn check_repos(cfg: &Config) -> std::result::Result<(), String> {
    for (key, r) in &cfg.repos {
        let Some(slug) = key.strip_prefix("github.com/").filter(|s| s.split('/').count() == 2 && !s.split('/').any(str::is_empty)) else {
            return Err(format!("[repos.\"{key}\"] isn't a repo; name it as github.com/owner/name."));
        };
        let accounts = [("[reviews]", &r.reviews.account, &r.reviews.model, &r.reviews.effort), ("[reviews.own]", &r.reviews.own.account, &r.reviews.own.model, &r.reviews.own.effort)];
        for (table, account, model, effort) in accounts {
            if let Some(a) = account.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
                if !valid_reviewer(cfg, a) {
                    return Err(format!("{slug}'s {table} account is {a:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
                }
            }
            if let Some(m) = model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                if !crate::start::valid_model(m) {
                    return Err(format!("{slug}'s {table} model is {m:?}, which isn't a model name Codealong can start a session on."));
                }
            }
            if let Some(e) = effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                if !crate::start::effort_levels().contains(&e) {
                    return Err(format!("{slug}'s {table} effort is {e:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
                }
            }
        }
    }
    Ok(())
}

/// What waits on you, and the order the queue goes to it in (src/queue.ts `byPlace`): the notch,
/// the waiting window and a session's panel in Sessions go through it, ⌘] from one to the next
/// (Settings › Queue). Each kind is one of `QUEUE_KINDS`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct QueueCfg {
    /// The kinds that wait on you, the first first. One left out doesn't wait on you: a PR
    /// waiting on your review or ready to merge isn't on the bar or in the notch, nor is a todo,
    /// due or ready to start. The sessions' two always wait (`ALWAYS_WAITS`): one left out goes
    /// where the default order has it (`kinds`). Todos ready to start come last wherever they're
    /// put: they're there to pick up once nothing else waits. A repo whose `reviews_first` is on
    /// has its reviews go ahead of all of them.
    #[serde(default = "default_queue_order")]
    pub order: Vec<String>,
    /// How many days before its due date an unassigned todo joins what waits on you as due: 0 on
    /// the day, 1 the day before. Overdue ones wait until a session is assigned, or they're done
    /// or snoozed (barfeed.rs `todo_lists`).
    #[serde(default)]
    pub due_within: u32,
}

/// What can wait on you, in the order the queue goes to them by default (asked 2026-11-18, merges
/// divided from reviews 2026-11-20): sessions that need you, PRs waiting on your review, PRs of
/// yours ready to merge, todos due, sessions whose turn ended, and todos ready to start.
/// src/queue.ts `WAITS` has them too.
pub const QUEUE_KINDS: [&str; 6] = ["needs", "reviews", "merges", "due", "unread", "ready"];

/// The kinds that always wait on you: a session needing you or whose turn ended is what the bar
/// and the notch are for, and leaving one out would take sessions off them.
pub const ALWAYS_WAITS: [&str; 2] = ["needs", "unread"];

/// The most days ahead of its due date a todo joins what waits on you.
pub const DUE_WITHIN_MAX: u32 = 30;

fn default_queue_order() -> Vec<String> {
    QUEUE_KINDS.iter().map(|k| k.to_string()).collect()
}

impl Default for QueueCfg {
    fn default() -> Self {
        QueueCfg { order: default_queue_order(), due_within: 0 }
    }
}

impl QueueCfg {
    /// The kinds that wait on you, in your order: the ones `order` names that are kinds, each
    /// once, and each of `ALWAYS_WAITS` it leaves out where the default order has it among them;
    /// `ready` last. `check_queue` says so of a name that isn't a kind, of one left out that
    /// can't be, and of `ready` put before another.
    pub fn kinds(&self) -> Vec<String> {
        let rank = |k: &str| QUEUE_KINDS.iter().position(|q| *q == k);
        let mut out: Vec<&str> = Vec::new();
        for k in &self.order {
            if let Some(known) = QUEUE_KINDS.iter().find(|q| **q == k.trim()) {
                if !out.contains(known) {
                    out.push(known);
                }
            }
        }
        // The queue comes round to the ones you skipped before it reaches these (src/queue.ts
        // `leftAfter`), so they're last in any order.
        if let Some(at) = out.iter().position(|k| *k == "ready") {
            let ready = out.remove(at);
            out.push(ready);
        }
        for k in ALWAYS_WAITS {
            if !out.contains(&k) {
                let at = out.iter().position(|o| rank(o) > rank(k)).unwrap_or(out.len());
                out.insert(at, k);
            }
        }
        out.into_iter().map(String::from).collect()
    }

    /// Whether `kind` waits on you.
    pub fn waits(&self, kind: &str) -> bool {
        self.kinds().iter().any(|k| k == kind)
    }

    /// As the windows go by it: its kinds in order (`kinds`), and `due_within` no further than it
    /// goes.
    pub fn settled(&self) -> QueueCfg {
        QueueCfg { order: self.kinds(), due_within: self.due_within.min(DUE_WITHIN_MAX) }
    }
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
}

impl Default for UpdatesCfg {
    fn default() -> Self {
        UpdatesCfg { check: true }
    }
}

/// Features still being tried out, each off until you turn it on (Settings › Experimental).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ExperimentalCfg {
    /// Boards (boards.rs): the main window's Board view, as Kanban and as Canvas, Add to board in
    /// the menus, and `codealong board`.
    #[serde(default)]
    pub boards: bool,
    /// Voice (dictation.rs, listen.rs): a key held to talk to the session you're looking at or to
    /// your orchestrator, and sessions that listen to a meeting. `[voice]` has its settings.
    #[serde(default)]
    pub voice: bool,
    /// Analytics (began.rs, turns.rs, stance.rs): who began each session and each turn of its, what
    /// your prompts did with what the agent had said, and how the sessions you marked done stood,
    /// kept in the ledger and shown in the Analytics window.
    #[serde(default)]
    pub analytics: bool,
    /// Experiments (`experiments/`): side-by-side pinned agent trials, local review and blind judge.
    #[serde(default)]
    pub experiments: bool,
    /// `glass` from 0.22.0, when glass was an experiment: accepted, folded into `[appearance] glass`
    /// as the file has it (`from_text`), and never written back.
    #[serde(default, skip_serializing)] #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub glass: bool,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct DebugCfg {
    /// Appends timings to ~/Library/Logs/Codealong/perf.log (see perf.rs).
    #[serde(default)]
    pub perf_log: bool,
}

mod appearance;
pub use appearance::{AppearanceCfg, Theme, ToolDisplay, default_show_keys};
mod sessions;
pub use sessions::save_show_started;
use appearance::default_glass;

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
    /// Held to talk to your orchestrator, whatever you're looking at.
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
pub struct AppsCfg {
    #[serde(default = "default_terminal")]
    pub terminal: String,
    #[serde(default = "default_editor")]
    pub editor: String,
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
        AppsCfg { terminal: default_terminal(), editor: default_editor(), new_terminal: NewTerminal::default(), move_pointer: false, close_command_tabs_after: default_close_command_tabs_after(), tmux: TmuxUse::default(), run_in: RunIn::default() }
    }
}

/// Where a session's new terminals and the commands run from it open (`AppsCfg::run_in`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum RunIn {
    /// A terminal of Codealong's own, in the drawer under the session.
    #[default]
    Codealong,
    /// A tab of the terminal app (`[apps] terminal`).
    Terminal,
}

impl RunIn {
    pub fn as_str(self) -> &'static str {
        match self {
            RunIn::Codealong => "codealong",
            RunIn::Terminal => "terminal",
        }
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

/// Where a terminal Codealong opens goes: a window of its own, a tab in the front window (after
/// its worktree's, repo's or project's tabs there, where the terminal orders tabs), or a tab in a
/// window already showing the same worktree, repo or project (a window of its own when none does).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum NewTerminal {
    Window,
    Tab,
    #[default]
    Project,
}

impl NewTerminal {
    pub fn as_str(self) -> &'static str {
        match self {
            NewTerminal::Window => "window",
            NewTerminal::Tab => "tab",
            NewTerminal::Project => "project",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct AccountCfg {
    /// What you type, and what chips show: claude, claude-work, codex, opencode, antigravity, cursor.
    pub name: String,
    /// `claude`, `codex`, `opencode`, `antigravity` or `cursor`.
    pub harness: String,
    pub home: String,
    /// The command that starts this account, used for `<command> --resume <id>`.
    #[serde(default)]
    pub command: Option<String>,
    /// Where a new session on this account starts unless you pick another: `terminal`,
    /// `background`, `claude-app`, `codex-app` or `codealong`. None leaves it to the usual place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
}

impl AccountCfg {
    pub fn home_path(&self) -> PathBuf {
        expand(&self.home)
    }
    pub fn command(&self) -> &str {
        self.command.as_deref().unwrap_or(&self.name)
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ProjectCfg {
    pub name: String,
    /// Repo patterns such as `github.com/acme/*`, or exact `github.com/owner/name`.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Other folders that belong to the project; a repo among them is this project's, whatever
    /// its remote matches (`project_with_folder`).
    #[serde(default)]
    pub folders: Vec<String>,
    /// The Chrome profile its worktrees' previews open in (chrome.rs): the name Chrome's
    /// profile picker shows, the account signed in to it, or its folder. None opens them in the
    /// default browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_profile: Option<String>,
    /// The routing group a start in this project goes on when it's left on Auto, in place of
    /// `[routing] auto` (`auto_group`): the quick panel's, `codealong start`'s, a helper's, a
    /// schedule's run, a review, a meeting's session. None is `[routing] auto`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// The decision model that may read what's said in this project (decisions.rs `for_project`):
    /// a name from `[[decisions.models]]`, or `none`. None is `[decisions] default`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<String>,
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
static RUNNING: std::sync::RwLock<Option<Config>> = std::sync::RwLock::new(None);

/// Says which settings the app runs on (the engine, each time it reads config.toml).
pub fn running_on(cfg: &Config) {
    *RUNNING.write().unwrap_or_else(|e| e.into_inner()) = Some(cfg.clone());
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
pub fn current() -> Result<Config> {
    if let Some(cfg) = RUNNING.read().unwrap_or_else(|e| e.into_inner()).clone() {
        return Ok(cfg);
    }
    from_file(load())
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

/// Whether the board's windows have glass (`[appearance] glass`, glass.rs).
pub fn glass() -> bool {
    current().map_or_else(|_| default_glass(), |c| c.appearance.glass)
}

/// The experiments turned on: none when there's no file yet or it has an error.
pub fn experimental() -> ExperimentalCfg {
    current().map(|c| c.experimental).unwrap_or_default()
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
            *running = Some(cfg);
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
    f(READ.get_or_init(|| current().map(|c| c.prices).unwrap_or_default()))
}

/// Whether the app's engine has read config.toml, or written a first run's: until then the
/// settings are the defaults, which a first run is about to replace.
pub fn read_by_the_app() -> bool {
    RUNNING.read().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub const HARNESSES: [&str; 6] = ["claude", "codex", "opencode", "antigravity", "cursor", "aside"];

/// Why a list of accounts can't be saved, in words.
pub fn check_accounts(accounts: &[AccountCfg]) -> std::result::Result<(), String> {
    let mut names = std::collections::HashSet::new();
    let mut homes = std::collections::HashSet::new();
    for a in accounts {
        if a.name.is_empty() || !a.name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("\"{}\" can't be an account name. Use letters, numbers, dots, dashes or underscores.", a.name));
        }
        if !HARNESSES.contains(&a.harness.as_str()) {
            return Err(format!("{} needs a harness: claude, codex, opencode, antigravity, cursor or aside.", a.name));
        }
        if a.home.trim().is_empty() {
            return Err(format!("{} needs a config folder.", a.name));
        }
        if !names.insert(a.name.as_str()) {
            return Err(format!("Two accounts are named {}.", a.name));
        }
        if !homes.insert(expand(a.home.trim())) {
            return Err(format!("{} uses a config folder another account already uses.", a.name));
        }
        if let Some(place) = a.start.as_deref() {
            crate::start::check_start(a, place, &crate::util::home())?;
        }
        if let Some(cap) = a.usage_cap {
            if !(1..=100).contains(&cap) {
                return Err(format!("{}'s usage_cap is {cap}; it goes from 1 to 100 (percent).", a.name));
            }
        }
        if a.chrome_profile.as_deref().is_some_and(|c| c.trim().is_empty()) {
            return Err(format!("{}'s chrome_profile is empty; take the line out to open its pages in the default browser.", a.name));
        }
    }
    Ok(())
}

/// Why `[routing]` can't be saved, in words.
pub fn check_routing(cfg: &Config) -> std::result::Result<(), String> {
    let mut group_names = std::collections::HashSet::new();
    for g in &cfg.routing.groups {
        let name = g.name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("\"{}\" can't be a routing group name. Use letters, numbers, dots, dashes or underscores.", g.name));
        }
        if name.eq_ignore_ascii_case("auto") {
            return Err(format!("A routing group can't be named {name:?}; set [routing] auto to the group Auto should use."));
        }
        if cfg.accounts.iter().any(|a| a.name == name) {
            return Err(format!("Routing group {name:?} has the same name as an account in [[accounts]]."));
        }
        if !group_names.insert(name) {
            return Err(format!("Two routing groups are named {name}."));
        }
        if g.boundary && g.members.is_empty() {
            return Err(format!("Routing group {name} is a boundary, so it lists its members: an empty list would let every account in."));
        }
        // What it names is decisions.rs `check_config`'s to say.
        if g.decisions.is_some() && !g.boundary {
            return Err(format!("Routing group {name} names a decision model, which only a boundary group (boundary = true) does."));
        }
        if g.boundary {
            for m in &g.members {
                let other = cfg.routing.groups.iter().find(|o| o.boundary && o.name.trim() != name && o.members.iter().any(|x| x.account.trim() == m.account.trim()));
                if let Some(o) = other {
                    return Err(format!("{} is in two boundary groups, {name} and {}; an account can be in one.", m.account.trim(), o.name.trim()));
                }
            }
        }
        for m in &g.members {
            let acc = m.account.trim();
            if acc.is_empty() || !cfg.accounts.iter().any(|a| a.name == acc) {
                return Err(format!("Routing group {name}'s member account is {acc:?}, which isn't one of the [[accounts]]."));
            }
            let model = m.model.trim();
            if !model.is_empty() && !crate::start::valid_model(model) {
                return Err(format!("Routing group {name}'s model is {model:?}, which isn't a model name Codealong can start a session on."));
            }
            let effort = m.effort.trim();
            let levels = cfg.accounts.iter().find(|a| a.name == acc).and_then(crate::harness::of).map(|h| h.efforts()).unwrap_or(&[]);
            if !effort.is_empty() && !levels.iter().any(|(id, _)| *id == effort) {
                let takes = levels.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", ");
                return Err(if takes.is_empty() {
                    format!("Routing group {name}'s effort for {acc} is {effort:?}, but {acc} takes no effort level.")
                } else {
                    format!("Routing group {name}'s effort for {acc} is {effort:?}; {acc} takes {takes}.")
                });
            }
        }
    }
    if let Some(b) = cfg.routing.buffer {
        if b > 50 {
            return Err(format!("[routing] buffer is {b}; it goes from 0 to 50 (percent below each account's usage_cap)."));
        }
    }
    let auto = cfg.routing.auto.trim();
    if !auto.is_empty() && !group_names.contains(auto) {
        return Err(format!("[routing] auto is {auto:?}, which isn't one of the [[routing.groups]]; use one of them, or \"\" for the default."));
    }
    for p in &cfg.projects {
        let Some(d) = p.default.as_deref().map(str::trim) else { continue };
        if !group_names.contains(d) {
            return Err(format!("Project {}'s default is {d:?}, which isn't one of the [[routing.groups]]; use one of them, or take the line out for [routing] auto's.", p.name.trim()));
        }
    }
    Ok(())
}

/// Replaces the `[[accounts]]` tables in config.toml and keeps everything else as written.
pub fn save_accounts(accounts: &[AccountCfg]) -> Result<()> {
    check_accounts(accounts).map_err(anyhow::Error::msg)?;
    update(|text| Ok((with_accounts(text, accounts)?, ())))
}

/// Sets `start` on the named accounts in config.toml and keeps everything else as written: a
/// start from the quick panel keeps its place there (`start::keep_place`).
pub fn save_start(names: &[String], place: &str) -> Result<()> {
    update(|text| Ok((with_start(text, names, place)?, ())))
}

/// `text` with `start` set on the named `[[accounts]]` tables; a comment after the value stays.
pub fn with_start(text: &str, names: &[String], place: &str) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before saving where sessions start")?;
    if let Some(tables) = doc.get_mut("accounts").and_then(toml_edit::Item::as_array_of_tables_mut) {
        for t in tables.iter_mut().filter(|t| t.get("name").and_then(toml_edit::Item::as_str).is_some_and(|n| names.iter().any(|x| x == n))) {
            set_value(&mut t["start"], toml_edit::Value::from(place));
        }
    }
    Ok(doc.to_string())
}

/// Puts the named `[[accounts]]` tables in config.toml in the order given, each as written: the
/// usage bar's chips dragged into another order. The usage bar and Settings list the accounts in
/// that order, and a tie between accounts goes to the one listed first (`start::auto_pick`).
pub fn save_account_order(names: &[String]) -> Result<()> {
    update(|text| Ok((with_account_order(text, names)?, ())))
}

/// The same accounts, set the same way, whatever their order.
pub fn same_accounts(a: &[AccountCfg], b: &[AccountCfg]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}

/// `text` with the named `[[accounts]]` tables in the order given, in the places they held among
/// themselves; the ones not named (an account turned off, which the usage bar leaves out) stay
/// where they are. Each table keeps what it has as written, and a comment right above it goes with
/// it; one with a blank line under it, as the one above the first table has, stays in its place.
pub fn with_account_order(text: &str, names: &[String]) -> Result<String> {
    use toml_edit::{ArrayOfTables, Item, Table};
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before moving accounts")?;
    let Some(tables) = doc.get_mut("accounts").and_then(Item::as_array_of_tables_mut) else { return Ok(text.to_string()) };
    let old: Vec<Table> = tables.iter().cloned().collect();
    let listed: Vec<Option<&str>> = old.iter().map(|t| t.get("name").and_then(Item::as_str)).collect();
    let order = moved_order(&listed, names);
    if order.iter().enumerate().all(|(i, &from)| i == from) {
        return Ok(text.to_string());
    }
    fn prefix(t: &Table) -> &str {
        t.decor().prefix().and_then(|p| p.as_str()).unwrap_or("")
    }
    let mut next = ArrayOfTables::new();
    for (slot, &from) in order.iter().enumerate() {
        let mut t = old[from].clone();
        // The file draws its tables by position, not by their place in the array.
        if let Some(at) = old[slot].position() {
            t.set_position(Some(at));
        }
        let (lead, _) = split_comment(prefix(&old[slot]));
        let (_, own) = split_comment(prefix(&old[from]));
        t.decor_mut().set_prefix(format!("{lead}{own}"));
        next.push(t);
    }
    *tables = next;
    Ok(doc.to_string())
}

/// Which table goes in each place: those `names` names take the places they held among
/// themselves, in its order, and the rest keep theirs. A name twice, or one no table has, is
/// passed over.
fn moved_order(listed: &[Option<&str>], names: &[String]) -> Vec<usize> {
    let mut picked: Vec<usize> = Vec::new();
    for n in names {
        if let Some(i) = listed.iter().position(|l| *l == Some(n.as_str())) {
            if !picked.contains(&i) {
                picked.push(i);
            }
        }
    }
    let mut places = picked.clone();
    places.sort_unstable();
    let mut order: Vec<usize> = (0..listed.len()).collect();
    for (place, from) in places.into_iter().zip(picked) {
        order[place] = from;
    }
    order
}

/// What's above a table split where its last blank line ends: before it, what heads the place in
/// the file; after it, the comment that belongs to the table.
fn split_comment(prefix: &str) -> (&str, &str) {
    let mut at = 0;
    let mut start = 0;
    for line in prefix.split_inclusive('\n') {
        start += line.len();
        if line.trim().is_empty() {
            at = start;
        }
    }
    prefix.split_at(at)
}

/// `text` with its `[[accounts]]` tables replaced. The comment above the first one stays.
pub fn with_accounts(text: &str, accounts: &[AccountCfg]) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before saving accounts")?;
    set_accounts(&mut doc, accounts);
    Ok(doc.to_string())
}

fn set_accounts(doc: &mut toml_edit::DocumentMut, accounts: &[AccountCfg]) {
    use toml_edit::{value, Table};
    let rows = accounts
        .iter()
        .map(|a| {
            let mut t = Table::new();
            t["name"] = value(a.name.trim());
            t["harness"] = value(a.harness.trim());
            t["home"] = value(a.home.trim());
            if let Some(c) = a.command.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["command"] = value(c);
            }
            if let Some(p) = a.start.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
                t["start"] = value(p);
            }
            if let Some(c) = a.acp.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["acp"] = value(c);
            }
            if let Some(m) = a.monthly.filter(|m| m.is_finite() && *m >= 0.0) {
                t["monthly"] = value(m);
            }
            if a.per_token {
                t["per_token"] = value(true);
            }
            if a.disabled {
                t["disabled"] = value(true);
            }
            if let Some(cap) = a.usage_cap {
                t["usage_cap"] = value(i64::from(cap));
            }
            if let Some(c) = a.chrome_profile.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["chrome_profile"] = value(c);
            }
            t
        })
        .collect();
    set_tables(doc, "accounts", rows);
}

const APPS_COMMENT: &str = "# Where Codealong opens things. terminal: \"ghostty\", \"iterm2\", \"terminal\" or \"rex\". editor: \"vscode\", \"cursor\", \"zed\", \"xcode\" and the others\n# Settings lists, or any app's name. Picking another editor from an Open in menu sets it here.\n# new_terminal: \"window\", \"tab\" (in the front window), or \"project\" (a tab beside the same repo or project).\n# move_pointer: move the pointer to a terminal Codealong brings forward on another screen.\n# close_command_tabs_after: minutes after a command Codealong runs in your terminal ends that its tab\n# closes, unless you pressed Return for a shell there; 0 keeps it open.\n# tmux: when the sessions Codealong starts run in tmux, shown in your terminal: \"always\", \"when-locked\"\n# (only while the screen is locked, when Ghostty can't start a terminal) or \"never\".\n# run_in: where a session's new terminals (⌃`) and the commands you run from it open: \"codealong\", in a\n# terminal of Codealong's own under the session, or \"terminal\", in a tab of your terminal app.\n";
const APPEARANCE_COMMENT: &str = "# Light or dark. \"system\" follows macOS. The buttons at the foot of the sidebar set this too.\n# zoom: how big the windows draw, in percent, 50 to 200. View › Zoom in and Zoom out (⌘= and ⌘-) set it.\n# glass: the main and the project windows show what's behind them through macOS's glass; on by default.\n# show_keys: keyboard shortcuts show beside what they do; on by default. Off, they show while you hold ⌘ or ⌃.\n# tools: how tool calls appear in conversations: \"folded\" (default), \"compact\", \"detailed\", or \"zen\".\n";
const DECISIONS_COMMENT: &str = "# What Codealong asks a decision model (TypeSafe's Jev unless you add others), feature by feature;\n# Settings › Decisions says what each one sends. default: the model a project or boundary group that\n# names none goes to (`decisions = \"<name>\"` or \"none\" on [[projects]]). Each provider's API key is\n# kept in the login keychain; set it in Settings.\n";
const EMBLEMS_COMMENT: &str = "# Something to know each session by beside its title (Settings › Appearance): an emoji Jev picks\n# (`kind = \"emoji\"`), or a picture an account draws (`\"drawn\"`), as `prompt` says.\n";
const SEARCH_COMMENT: &str = "# The quick panel, the main window's filter and `codealong sessions find` search what was said in\n# sessions active in the last `days` days, not just their titles. 0 turns it off; 14, the board's\n# reach, is the most.\n";
const DEVICES_COMMENT: &str = "# Your other devices: Codealong on each shows the others' sessions and can read and search them.\n# tailscale finds them on your tailnet; iroh reaches devices you link with a code, anywhere.\n# remote_control lets your linked devices send prompts, answer approvals and start sessions here.\n# in_bar shows their sessions in the bar, the notch and Waiting on you too, while they're connected.\n# automations: \"first\" or \"backup\", where this machine stands for what your machines share, so one of them\n# runs it (reviewing a PR that asks for yours, or one of yours): a backup does only when no first choice can.\n";
const UPDATES_COMMENT: &str = "# check: look for a newer Codealong now and then, and put it in place for the next launch.\n# The app menu's Check for updates… works either way.\n";
const LIMITS_COMMENT: &str = "# When a session stops at its account's usage limit. when_hit: \"suggest\" offers to move it to an account\n# of its harness that has room; \"move\" moves it there by itself, and it carries on where it stopped.\n# continue_when_lifted: when the limit lifts and it's still stopped there, tell it to carry on.\n";
const ROUTING_COMMENT: &str = "# Model groups ([[routing.groups]]) that starts and reviews can pick, which group Auto uses (`auto`),\n# and what Jev is told when suggesting an account and model in the quick panel (`prompt`).\n# strategy: \"usage\" (most room under usage_cap), \"alternate-harness\" (rotate harnesses), \"round-robin\",\n# or \"fallback\" (the members in order, each until it's within `buffer` of its usage_cap).\n# buffer: the percent below each account's usage_cap left for the sessions already running on it (default 5).\n";
const SESSIONS_COMMENT: &str = "# block_flagged_sessions: keep provider-flagged sessions out of automatic messages, resumes and\n# account moves. On by default; manual replies and resumes remain available.\n# continue_after_network_error: when a session's turn ends because its agent couldn't reach its API\n# (the machine slept, or the network dropped), tell it to carry on once the API can be reached again.\n# continue_after_sign_in: when a session's turn ends because its account's sign-in was turned down,\n# tell it to carry on once the account is signed in again. On unless set to false.\n# continue_after_restart: when Codealong quitting cuts off a turn of a session it runs itself, tell it to\n# carry on once Codealong is back.\n# resume_for_sessions_it_started: when a session that isn't running is sent a message by a session it\n# started, or by the one that started it, or has news from a reporting helper (--report), resume it\n# out of sight with that message.\n# resume_for_any_session: the same for a message from any session, which tells it it had stopped;\n# while it's on, resume_for_sessions_it_started is part of it.\n# resume_for_pr_news: when a pull request's nudge has news that asks for work (comments, changes asked\n# for, failing checks, a conflict), or any news of one that's watched, and its primary session isn't\n# running, resume it out of sight with\n# it, unless another of the pull request's sessions is running.\n# live_replies: Claude Code sessions hand Codealong a reply as their terminal shows it, so Codealong\n# shows it as it's written; their terminals then show a reply a paragraph at a time. New sessions only.\n# hibernate_after: minutes a session in a terminal, or a background job, sits idle, wanting nothing from you,\n# before its tab closes or its job stops to free what its agent holds; a click on it or a reply resumes it.\n# 0 (the default) is off.\n# show_started: a session the quick panel starts in the background or in Codealong comes up in the main\n# window as it starts; off by default. The quick panel's agent menu has its switch.\n# agent_move: what Codealong does when an agent asks to move its own session to another account\n# (`codealong session handoff me --to <account>` or `--mcp <service>`): \"ask\" (default) asks you to\n# confirm in the session before moving; \"move\" moves it once its turn ends, except when the target\n# account skips permission prompts where this session doesn't, which always asks you first.\n";
const PULL_REQUESTS_COMMENT: &str = "# nudge_by_default: every open PR of yours tells its primary session (the one picked in its menu, else the one\n# that pushed to it most) what happens on it (reviews, comments, an approval, a merge, failing checks,\n# conflicts), in a message from Codealong. A PR's own switch wins either way.\n# nudge_about: what a nudge tells of: \"everything\"; \"feedback\", only comments and reviews that ask for changes\n# or say something, never an approval, a merge or a close; \"feedback-and-checks\", that, failing checks and\n# conflicts; or \"feedback-and-merges\" or \"feedback-checks-and-merges\", one of those and a merge.\n# rerequest_after_fixes: on a PR of yours whose reviewer asked for changes, once commits came after their last\n# word and nobody said so on it, ask them to review it again, as you. GitHub tells a reviewer of that, not of a push.\n# reviews_first: PRs waiting on your review come first in what waits on you, ahead of [queue] order.\n";
const REVIEWS_COMMENT: &str = "# auto: an agent reviews each open pull request that waits on your review, and again when new commits come
# in while it still waits. account, model and effort: what it runs on; \"\" for the account Auto would start, on its
# own model and effort. prompt: what it's told to do (what to look for, whether to start subagents of its own); \"\" for
# Codealong's own. start: where its session starts, for your own pull requests too: \"no-terminal\", Claude Code's
# background service, else in Codealong through the account's Agent Client Protocol adapter (an account that can
# do neither doesn't review); \"codealong\", in Codealong, Claude Code too; \"background\", as the account's
# Background goes, a terminal behind your windows for a harness with neither; \"terminal\", your terminal, in front.
# post: where each review goes: \"draft\", a draft review on your GitHub account with its
# comments on their lines, for you to finish; \"comment\", a comment on the PR from your account; \"none\",
# it stays in the review's session. submit: which of the agent's verdicts goes as your review once it's posted,
# your draft review submitted with it: \"never\"; \"approve\", when it would approve (nothing that needs fixing
# before it merges); \"approve-or-request-changes\", and a request for changes when it would ask for them;
# \"approve-or-comment\", that request sent as a comment instead; or \"request-changes\" or \"comment\", only that
# request, never an approval, which stays yours to give. When it can't tell, it's left for you.
# drafts: review someone else's draft too when it asks for your review (being assigned to one doesn't).
";
const OWN_REVIEWS_COMMENT: &str = "# [reviews.own] auto: an agent reviews each open pull request a session of yours opened here, and again when new
# commits come in. account, model and effort: what it runs on; \"\" for the account Auto would start among those of
# another harness than the PR's primary session. prompt: what it's told to do; \"\" for Codealong's own. send: hand each
# review to the PR's primary session, once it runs and doesn't wait on you. drafts: review your draft PRs too.
# Nothing goes on GitHub.
";
const QUEUE_COMMENT: &str = "# What waits on you, in the order the notch, the waiting window and the main window's panels go through it:\n# \"needs\", sessions that need you; \"reviews\", PRs waiting on your review; \"merges\", PRs of yours ready to\n# merge that nothing else brings to you; \"due\", unassigned todos due; \"unread\", sessions whose turn ended;\n# \"ready\", unassigned todos ready to start, which come last. One left out doesn't wait on you, but sessions\n# always do.\n# due_within: how many days before its due date an unassigned todo comes due: 0 on the day.\n";
const EXPERIMENTAL_COMMENT: &str = "# Features still being tried out, each off until it's turned on. boards: the main window's Board view, as\n# Kanban and as Canvas, Add to board in the menus, and `codealong board`. voice: a key held to talk to the\n# session you're looking at or to your orchestrator, and sessions that listen to a meeting ([voice]).\n# analytics: who began each session and turn, what your prompts did with what the agent had said, and how\n# the sessions you marked done stood, in the Analytics window and `codealong analytics`.\n";
const VOICE_COMMENT: &str = "# Voice, once [experimental] voice is on. locale: the language spoken, such as \"en-US\"; \"\" for this Mac's own.\n# send_on_release: what you say to your orchestrator is sent as you let go of the key, not put in its box\n# first. tell_every: how often, in seconds, a session that listens is told what's new, at most.\n# meetings: as a meeting in your calendar is about to start, offer to take its notes, in a folder of its own\n# under meetings_folder (\"\" for meetings beside this file), by a session on meeting_account (an account, a\n# routing group, or \"\" for Auto) and meeting_model, meeting_lead minutes before it starts, but for the\n# calendars in meeting_calendars_off (by id; Settings lists them). meeting_countdown: from how many minutes\n# before, the notch, the floating bar and the Meetings button count down to it (0 for none).\n";
const REPOS_COMMENT: &str = "# Your settings for one repo's pull requests, over [reviews] and [pull_requests] and over what the repo's\n# .codealong/config.toml sets for its team. Settings › Automation sets them with the repo picked.\n";
/// What config.toml says above `[sounds]`: where the OS keeps the sounds it can name.
fn sounds_comment() -> String {
    format!("# A sound when something starts to wait on you. needs_you: a session asks you something, waits on a call\n# to allow, or stops with an error. your_turn: a session's turn ended. review_requested: a pull request asks\n# for your review. meeting: a meeting in your calendar is about to start, with [voice] meetings on. {}\n", crate::os::sound::names_said())
}

/// What config.toml says above `[debug]`: where the timings go.
fn debug_comment() -> String {
    format!("# Timings for finding what makes the app slow, in {}.\n", crate::util::tilde(&crate::perf::log_path()))
}

/// What config.toml says above `[shortcuts]`, with examples in the OS's keys.
fn shortcuts_comment() -> String {
    let (a, b) = match crate::os::current() {
        crate::os::Os::MacOs => ("Option+Cmd+/", "Cmd+Ctrl+K"),
        crate::os::Os::Linux | crate::os::Os::Windows => ("Ctrl+Alt+/", "Ctrl+Shift+K"),
    };
    format!("# Shortcuts that work in any app, such as \"{a}\" or \"{b}\". \"\" turns one off.\n# quick_panel opens the quick panel: find a session, or start one.\n# chat opens the quick panel set to start a chat of its own, in no project.\n# waiting opens the first session that waits on you, to answer one after another: in the notch\n# when the bar is docked there, else in the waiting window.\n# improve opens the quick panel to improve Codealong itself, with pictures of its windows.\n# main_window brings Codealong's window forward, or hides Codealong when it's the window you're in.\n# talk and talk_orchestrator, with [experimental] voice on, are held while you talk: to the session\n# you're looking at, and to your orchestrator. listen, with voice on, opens the quick panel set to\n# listen: Codealong hears a meeting from then on.\n")
}

/// Sets `[apps] editor` in config.toml and keeps everything else as written: an editor picked
/// from an Open in menu is the one Open in <editor> uses from then on.
pub fn save_editor(id: &str) -> Result<()> {
    update(|text| Ok((with_editor(text, id)?, ())))
}

pub fn with_editor(text: &str, id: &str) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before changing the editor")?;
    ensure_table(&mut doc, "apps", APPS_COMMENT);
    set_value(&mut doc["apps"]["editor"], toml_edit::Value::from(id));
    Ok(doc.to_string())
}

/// Sets `[appearance] theme` in config.toml and keeps everything else as written.
pub fn save_theme(theme: Theme) -> Result<()> {
    update(|text| Ok((with_theme(text, theme)?, ())))
}

/// `text` with its theme set. A file from before there was a theme gets an `[appearance]`
/// table after `[apps]`, commented as a new file would be; a comment after the value stays.
pub fn with_theme(text: &str, theme: Theme) -> Result<String> {
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before changing the theme")?;
    set_theme(&mut doc, theme);
    Ok(doc.to_string())
}

fn set_theme(doc: &mut toml_edit::DocumentMut, theme: Theme) {
    ensure_appearance(doc);
    set_value(&mut doc["appearance"]["theme"], toml_edit::Value::from(theme.as_str()));
}

/// Steps `[appearance] zoom` in config.toml from what it says now (zoom.rs `stepped`), keeping
/// everything else as written, and answers the zoom it's at. It reads the file each time, not
/// the settings the app runs on, which catch up a moment later: so presses quicker than that
/// each step from the one before, one at a time under the file's lock (`update`).
pub fn step_zoom(step: crate::zoom_scale::Step) -> Result<u32> {
    update(|text| with_zoom_step(text, step))
}

/// `text` with its zoom stepped, and the zoom it's at. Only a file that zooms, or has the key
/// already, gets it; a comment after the value stays.
pub fn with_zoom_step(text: &str, step: crate::zoom_scale::Step) -> Result<(String, u32)> {
    use crate::zoom_scale::{stepped, ACTUAL};
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before zooming")?;
    let said = doc.get("appearance").and_then(|a| a.get("zoom"));
    let now = said.and_then(toml_edit::Item::as_integer).map_or(ACTUAL, |z| u32::try_from(z.max(0)).unwrap_or(u32::MAX));
    let zoom = stepped(now, step);
    if zoom != ACTUAL || said.is_some() {
        ensure_appearance(&mut doc);
        set_value(&mut doc["appearance"]["zoom"], toml_edit::Value::from(i64::from(zoom)));
    }
    Ok((doc.to_string(), zoom))
}

/// Gives a file from before there was an `[appearance]` table one after `[apps]`, commented as a
/// new file would be.
fn ensure_appearance(doc: &mut toml_edit::DocumentMut) {
    use toml_edit::{Item, Table};
    if !doc.get("appearance").is_some_and(Item::is_table_like) {
        let mut t = Table::new();
        t.decor_mut().set_prefix(format!("\n{APPEARANCE_COMMENT}"));
        // Tables made here have no place in the file, so they'd land at the end; this one goes
        // with [apps], the other setting you'd look for at the top.
        if let Some(at) = doc.get("apps").and_then(Item::as_table).and_then(|a| a.position()) {
            t.set_position(Some(at));
        }
        doc.insert("appearance", Item::Table(t));
        place_after(doc, "appearance", "apps");
    }
}

/// Sets `[shortcuts]`. A file from before there were shortcuts gets the table after
/// `[appearance]`, commented as a new file would be.
fn set_shortcuts(doc: &mut toml_edit::DocumentMut, shortcuts: &ShortcutsCfg, voice: bool) {
    use toml_edit::{Item, Table, Value};
    if !doc.get("shortcuts").is_some_and(Item::is_table_like) {
        let mut t = Table::new();
        t.decor_mut().set_prefix(format!("\n{}", shortcuts_comment()));
        // Like [appearance], it goes with the settings at the top rather than at the end.
        let after = ["appearance", "apps"].into_iter().find_map(|name| Some((name, doc.get(name).and_then(Item::as_table).and_then(|t| t.position())?)));
        if let Some((_, at)) = after {
            t.set_position(Some(at));
        }
        doc.insert("shortcuts", Item::Table(t));
        if let Some((name, _)) = after {
            place_after(doc, "shortcuts", name);
        }
    }
    set_value(&mut doc["shortcuts"]["quick_panel"], Value::from(shortcuts.quick_panel.trim()));
    set_value(&mut doc["shortcuts"]["chat"], Value::from(shortcuts.chat.trim()));
    set_value(&mut doc["shortcuts"]["waiting"], Value::from(shortcuts.waiting.trim()));
    set_value(&mut doc["shortcuts"]["improve"], Value::from(shortcuts.improve.trim()));
    set_value(&mut doc["shortcuts"]["main_window"], Value::from(shortcuts.main_window.trim()));
    // A file from before voice gets these only once they're not the defaults, or voice is on.
    if shortcuts.talk != default_talk() || shortcuts.talk_orchestrator != default_talk_orchestrator() || shortcuts.listen != default_listen() || voice || doc["shortcuts"].get("talk").is_some() {
        set_value(&mut doc["shortcuts"]["talk"], Value::from(shortcuts.talk.trim()));
        set_value(&mut doc["shortcuts"]["talk_orchestrator"], Value::from(shortcuts.talk_orchestrator.trim()));
        set_value(&mut doc["shortcuts"]["listen"], Value::from(shortcuts.listen.trim()));
    }
}

/// Moves a table just added to right before `before` in the file's map, as `place_after` does.
fn place_before(doc: &mut toml_edit::DocumentMut, name: &str, before: &str) {
    let order: Vec<String> = doc.as_table().iter().map(|(k, _)| k.to_string()).collect();
    let Some(anchor) = order.iter().position(|k| k == before) else { return };
    let rank = |k: &str| if k == name { (anchor, 0) } else { (order.iter().position(|x| x == k).unwrap_or(usize::MAX), 1) };
    doc.as_table_mut().sort_values_by(|a, _, b, _| rank(a.get()).cmp(&rank(b.get())));
}

/// Moves a table just added (it goes at the end of the file's map) to right after `after`, so
/// it's written there. The tables Settings rewrites whole, accounts and projects, have no place
/// in the file of their own and follow whatever comes before them in the map.
fn place_after(doc: &mut toml_edit::DocumentMut, name: &str, after: &str) {
    let order: Vec<String> = doc.as_table().iter().map(|(k, _)| k.to_string()).collect();
    let Some(anchor) = order.iter().position(|k| k == after) else { return };
    let rank = |k: &str| if k == name { (anchor, 1) } else { (order.iter().position(|x| x == k).unwrap_or(usize::MAX), 0) };
    doc.as_table_mut().sort_values_by(|a, _, b, _| rank(a.get()).cmp(&rank(b.get())));
}

/// A terminal or editor profile the `[apps]` table can name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Profile {
    pub id: String,
    pub name: String,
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
#[serde(rename_all = "camelCase")]
pub struct ConfigView {
    pub config: Config,
    pub text: String,
    pub path: String,
    pub error: Option<String>,
    pub terminals: Vec<Profile>,
    pub editors: Vec<Profile>,
    /// Chrome's profiles, for a project's `chrome_profile` and a worktree's preview.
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
}

pub fn view() -> ConfigView {
    let path = config_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    view_of(&text, &crate::util::tilde(&path))
}

fn view_of(text: &str, path: &str) -> ConfigView {
    let (config, error) = match from_text(text) {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(e.to_string().trim().to_string())),
    };
    ConfigView { config, text: text.to_string(), path: path.to_string(), error, terminals: terminal_profiles(), editors: editor_profiles(), chrome_profiles: crate::chrome::profiles(), review_prompt: crate::autoreview::INSTRUCTIONS.to_string(), sounds: crate::sounds::names(), default_shortcuts: ShortcutsCfg::default(), tmux_installed: crate::launch::tmux_installed(), holds_sessions: crate::launch::profiles().filter(|(_, t)| t.holds_sessions()).map(|(id, _)| id.to_string()).collect() }
}

/// Why a list of projects can't be saved, in words.
pub fn check_projects(projects: &[ProjectCfg]) -> std::result::Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for p in projects {
        let name = p.name.trim();
        if name.is_empty() {
            return Err("Every project needs a name.".into());
        }
        if !names.insert(name) {
            return Err(format!("Two projects are named {name}."));
        }
        if p.repos.iter().chain(&p.folders).any(|s| s.trim().is_empty()) {
            return Err(format!("{name} has an empty repo or folder entry."));
        }
        if p.chrome_profile.as_deref().is_some_and(|c| c.trim().is_empty()) {
            return Err(format!("{name}'s chrome_profile is empty; take the line out to open its previews in the default browser."));
        }
    }
    Ok(())
}

/// Why the whole config can't be saved, in words.
pub fn check(cfg: &Config) -> std::result::Result<(), String> {
    check_accounts(&cfg.accounts)?;
    check_routing(cfg)?;
    check_projects(&cfg.projects)?;
    check_repos(cfg)?;
    if cfg.scan.iter().any(|s| s.trim().is_empty()) {
        return Err("A scan folder is empty.".into());
    }
    if cfg.search.days > MAX_SEARCH_DAYS {
        return Err(format!("[search] days is {}; the board goes back {MAX_SEARCH_DAYS} days, so that's the most.", cfg.search.days));
    }
    crate::decisions::check_config(cfg)?;
    let reviewer = cfg.reviews.account.trim();
    if !reviewer.is_empty() && !valid_reviewer(cfg, reviewer) {
        return Err(format!("[reviews] account is {reviewer:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
    }
    let model = cfg.reviews.model.trim();
    if !model.is_empty() && !crate::start::valid_model(model) {
        return Err(format!("[reviews] model is {model:?}, which isn't a model name Codealong can start a session on."));
    }
    let effort = cfg.reviews.effort.trim();
    if !effort.is_empty() && !crate::start::effort_levels().contains(&effort) {
        return Err(format!("[reviews] effort is {effort:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
    }
    let reviewer = cfg.reviews.own.account.trim();
    if !reviewer.is_empty() && !valid_reviewer(cfg, reviewer) {
        return Err(format!("[reviews.own] account is {reviewer:?}, which isn't one of the [[accounts]] or [[routing.groups]]; use one of them, or \"\" for Auto."));
    }
    let model = cfg.reviews.own.model.trim();
    if !model.is_empty() && !crate::start::valid_model(model) {
        return Err(format!("[reviews.own] model is {model:?}, which isn't a model name Codealong can start a session on."));
    }
    let effort = cfg.reviews.own.effort.trim();
    if !effort.is_empty() && !crate::start::effort_levels().contains(&effort) {
        return Err(format!("[reviews.own] effort is {effort:?}; use one of {}, or \"\" for the account's own.", crate::start::effort_levels().join(", ")));
    }
    if cfg.devices.port < 1024 {
        return Err(format!("[devices] port is {}; use one from 1024 up ({DEFAULT_DEVICES_PORT} is the default).", cfg.devices.port));
    }
    if cfg.devices.name.chars().count() > 64 || cfg.devices.name.chars().any(char::is_control) {
        return Err("[devices] name is too long or has control characters.".into());
    }
    if !(crate::zoom_scale::MIN..=crate::zoom_scale::MAX).contains(&cfg.appearance.zoom) {
        return Err(format!("[appearance] zoom is {}; it goes from {} to {} (percent).", cfg.appearance.zoom, crate::zoom_scale::MIN, crate::zoom_scale::MAX));
    }
    if cfg.apps.terminal.trim().is_empty() || cfg.apps.editor.trim().is_empty() {
        return Err("The terminal and editor need a profile name.".into());
    }
    if crate::launch::terminal_app(&cfg.apps.terminal).is_none() {
        return Err(format!("[apps] terminal is {:?}; use {}.", cfg.apps.terminal, crate::launch::profile_names()));
    }
    // The ones in use: an experiment's that's off take no keys, so they clash with nothing.
    let shortcuts = &cfg.shortcuts_in_use();
    let mut taken: Vec<(&str, crate::shortcut::Shortcut)> = Vec::new();
    for (key, text) in [("quick_panel", &shortcuts.quick_panel), ("chat", &shortcuts.chat), ("waiting", &shortcuts.waiting), ("improve", &shortcuts.improve), ("main_window", &shortcuts.main_window), ("talk", &shortcuts.talk), ("talk_orchestrator", &shortcuts.talk_orchestrator), ("listen", &shortcuts.listen)] {
        let Some(shortcut) = crate::shortcut::parse(text).map_err(|e| format!("[shortcuts] {key}: {e}"))? else { continue };
        if let Some((other, _)) = taken.iter().find(|(_, s)| *s == shortcut) {
            return Err(format!("[shortcuts] {key} is the same keys as {other}; one press can only do one of them."));
        }
        taken.push((key, shortcut));
    }
    if cfg.voice.tell_every < TELL_EVERY_MIN {
        return Err(format!("[voice] tell_every is {}; it's in seconds, {TELL_EVERY_MIN} at the least.", cfg.voice.tell_every));
    }
    if cfg.voice.meeting_lead > MEETING_LEAD_MAX {
        return Err(format!("[voice] meeting_lead is {}; it's in minutes, {MEETING_LEAD_MAX} at the most.", cfg.voice.meeting_lead));
    }
    if cfg.voice.meeting_countdown > MEETING_COUNTDOWN_MAX {
        return Err(format!("[voice] meeting_countdown is {}; it's in minutes, {MEETING_COUNTDOWN_MAX} at the most.", cfg.voice.meeting_countdown));
    }
    let on = cfg.voice.meeting_account.trim();
    if !on.is_empty() && on != "auto" && !cfg.accounts.iter().any(|a| a.name == on) && !cfg.routing.groups.iter().any(|g| g.name == on) {
        return Err(format!("[voice] meeting_account is {on}, which is no account or routing group here."));
    }
    check_sounds(&cfg.sounds)?;
    check_queue(&cfg.queue)?;
    crate::experiments::check_presets(cfg)
}

/// Why `[queue]` can't be gone by as it says: a name in `order` that isn't a kind, one named
/// twice, a kind left out that always waits (`ALWAYS_WAITS`), or `due_within` past
/// `DUE_WITHIN_MAX`. The engine reads it all the same (`QueueCfg::settled`), and says so when
/// config.toml is edited by hand.
pub fn check_queue(queue: &QueueCfg) -> std::result::Result<(), String> {
    let kinds = QUEUE_KINDS.map(|k| format!("\"{k}\"")).join(", ");
    for (i, k) in queue.order.iter().enumerate() {
        if !QUEUE_KINDS.contains(&k.trim()) {
            return Err(format!("[queue] order has {k:?}, which is none of {kinds}."));
        }
        if queue.order[..i].iter().any(|o| o.trim() == k.trim()) {
            return Err(format!("[queue] order has {k:?} twice."));
        }
    }
    if queue.order.last().is_some_and(|k| k.trim() != "ready") && queue.order.iter().any(|k| k.trim() == "ready") {
        return Err("[queue] order has \"ready\" before another: todos ready to start come once nothing else waits on you, so it goes last.".into());
    }
    if let Some(k) = ALWAYS_WAITS.iter().find(|k| !queue.order.iter().any(|o| o.trim() == **k)) {
        return Err(format!("[queue] order leaves out \"{k}\": sessions always wait on you, so it goes where the default order has it."));
    }
    if queue.due_within > DUE_WITHIN_MAX {
        return Err(format!("[queue] due_within is {}; it's in days, {DUE_WITHIN_MAX} at the most.", queue.due_within));
    }
    Ok(())
}

/// Why `[sounds]` can't be played as it is: a sound this Mac doesn't have, or a volume past the
/// Mac's own. The engine says so when config.toml is edited by hand, since it reads the file
/// without these checks.
pub fn check_sounds(sounds: &SoundsCfg) -> std::result::Result<(), String> {
    for (key, name) in [("needs_you", &sounds.needs_you), ("your_turn", &sounds.your_turn), ("review_requested", &sounds.review_requested), ("meeting", &sounds.meeting)] {
        crate::sounds::check(key, name)?;
    }
    if sounds.volume > 100 {
        return Err(format!("[sounds] volume is {}; it goes from 0 to 100 (percent).", sounds.volume));
    }
    Ok(())
}

/// Saves every setting in config.toml, in place. The watcher sees the change and reloads.
pub fn save(cfg: &Config) -> Result<()> {
    check(cfg).map_err(anyhow::Error::msg)?;
    update(|text| Ok((with_config(text, cfg)?, ())))
}

/// Adds `"merges"` after `"reviews"` in an existing `[queue] order` written before `"merges"`
/// became its own kind, once (`done`, kept in `state.rs` `queue_merges_split`). Leaves files
/// without `[queue]`, without `"reviews"`, or with `"merges"` already untouched, and leaves `done`
/// false on an error so a file with a syntax mistake migrates once fixed.
pub fn migrate_queue_merges(done: &mut bool) -> Result<bool> {
    migrate_queue_merges_at(&config_path(), done)
}

fn migrate_queue_merges_at(path: &Path, done: &mut bool) -> Result<bool> {
    if *done {
        return Ok(false);
    }
    let Some(text) = crate::store::text(path)? else { return Ok(false) };
    if with_queue_merges(&text)?.is_none() {
        *done = true;
        return Ok(false);
    }
    let changed = update_at(path, |t| match with_queue_merges(t)? {
        Some(next) => Ok((next, true)),
        None => Ok((t.to_string(), false)),
    })?;
    *done = true;
    Ok(changed)
}

/// `text` with `"merges"` inserted right after `"reviews"` in `[queue] order`, when the file has
/// an explicit `[queue] order` that names `"reviews"` and not `"merges"`. None when nothing needs
/// to change.
pub fn with_queue_merges(text: &str) -> Result<Option<String>> {
    use toml_edit::{Array, Item, Value};
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error")?;
    let Some(table) = doc.get_mut("queue").and_then(Item::as_table_mut) else { return Ok(None) };
    let Some(order) = table.get("order").and_then(Item::as_array) else { return Ok(None) };
    let mut items: Vec<String> = order.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).collect();
    if items.len() != order.len() || items.iter().any(|k| k == "merges") {
        return Ok(None);
    }
    let Some(at) = items.iter().position(|k| k == "reviews") else { return Ok(None) };
    items.insert(at + 1, "merges".into());
    set_value(&mut table["order"], Value::Array(Array::from_iter(items.iter().map(String::as_str))));
    if let Some(prefix) = table.decor().prefix().and_then(|p| p.as_str()).map(str::to_string) {
        const TAIL: &str = "comes due: 0 on the day.\n";
        if let Some(start) = prefix.find("# What waits on you, in the order ") {
            if let Some(end) = prefix[start..].find(TAIL) {
                let mut updated = String::with_capacity(prefix.len() + 64);
                updated.push_str(&prefix[..start]);
                updated.push_str(QUEUE_COMMENT);
                updated.push_str(&prefix[start + end + TAIL.len()..]);
                table.decor_mut().set_prefix(updated);
            }
        }
    }
    Ok(Some(doc.to_string()))
}

/// Saves config.toml as typed, once it parses as settings: the whole of it, as you see it in
/// Settings, but after any other change Codealong is making to it (`update`).
pub fn save_text(text: &str) -> Result<()> {
    parse(text)?;
    update(|_| Ok((text.to_string(), ())))
}

/// The settings in `text`, or why it can't be saved.
pub fn parse(text: &str) -> Result<Config> {
    let cfg: Config = from_text(text).map_err(|e| anyhow!("{}", e.to_string().trim()))?;
    check(&cfg).map_err(anyhow::Error::msg)?;
    Ok(cfg)
}

/// `text` with every setting set to `cfg`'s, each in its place; tables the file doesn't have
/// yet are added, commented as a new file would be.
pub fn with_config(text: &str, cfg: &Config) -> Result<String> {
    use toml_edit::{Array, DocumentMut, Item, Table, Value};
    let mut doc: DocumentMut = text.parse().context("config.toml has an error; fix it before saving settings")?;
    let strings = |items: &[String]| Value::Array(Array::from_iter(items.iter().map(|s| s.trim())));

    set_value(&mut doc["scan"], strings(&cfg.scan));

    ensure_table(&mut doc, "apps", APPS_COMMENT);
    set_value(&mut doc["apps"]["terminal"], Value::from(cfg.apps.terminal.trim()));
    set_value(&mut doc["apps"]["editor"], Value::from(cfg.apps.editor.trim()));
    set_value(&mut doc["apps"]["new_terminal"], Value::from(cfg.apps.new_terminal.as_str()));
    // Opt-in: only a file that turns it on, or has it already, gets the key.
    if cfg.apps.move_pointer || doc["apps"].get("move_pointer").is_some() {
        set_value(&mut doc["apps"]["move_pointer"], Value::from(cfg.apps.move_pointer));
    }
    if cfg.apps.close_command_tabs_after != CLOSE_COMMAND_TABS_AFTER || doc["apps"].get("close_command_tabs_after").is_some() {
        set_value(&mut doc["apps"]["close_command_tabs_after"], Value::from(i64::from(cfg.apps.close_command_tabs_after)));
    }
    if cfg.apps.tmux != TmuxUse::default() || doc["apps"].get("tmux").is_some() {
        set_value(&mut doc["apps"]["tmux"], Value::from(cfg.apps.tmux.as_str()));
    }
    if cfg.apps.run_in != RunIn::default() || doc["apps"].get("run_in").is_some() {
        set_value(&mut doc["apps"]["run_in"], Value::from(cfg.apps.run_in.as_str()));
    }

    set_theme(&mut doc, cfg.appearance.theme);
    // Only a file that has it or sets it other than the default gets the line.
    if cfg.appearance.glass != default_glass() || doc["appearance"].get("glass").is_some() {
        set_value(&mut doc["appearance"]["glass"], Value::from(cfg.appearance.glass));
    }
    if cfg.appearance.show_keys != default_show_keys() || doc["appearance"].get("show_keys").is_some() {
        set_value(&mut doc["appearance"]["show_keys"], Value::from(cfg.appearance.show_keys));
    }
    if cfg.appearance.tools != ToolDisplay::default() || doc["appearance"].get("tools").is_some() {
        set_value(&mut doc["appearance"]["tools"], Value::from(cfg.appearance.tools.as_str()));
    }
    set_shortcuts(&mut doc, &cfg.shortcuts, cfg.experimental.voice);

    // Only a file that has the table, or turns something on, gets it: it's opt-in. An old `[jev]`
    // or `[router]` gives way to it, in its place.
    if cfg.decisions != DecisionsCfg::default() || ["decisions", "jev", "router"].iter().any(|t| doc.get(t).is_some()) {
        place_decisions(&mut doc);
        doc.remove("router");
        doc.remove("jev");
        let d = &cfg.decisions;
        if d.default.trim() != default_decider() || doc["decisions"].get("default").is_some() {
            set_value(&mut doc["decisions"]["default"], Value::from(d.default.trim()));
        }
        set_value(&mut doc["decisions"]["quick_panel"], Value::from(d.quick_panel));
        set_value(&mut doc["decisions"]["sessions"], Value::from(d.sessions));
        set_value(&mut doc["decisions"]["todos"], Value::from(d.todos));
        set_value(&mut doc["decisions"]["pull_requests"], Value::from(d.pull_requests));
        // Its experiment's: only a file that has it or turns it on gets the line.
        if d.prompts || doc["decisions"].get("prompts").is_some() {
            set_value(&mut doc["decisions"]["prompts"], Value::from(d.prompts));
        }
        set_decision_models(&mut doc, &d.models);
    }

    // Like [search], only a file that has the table or turns emblems on gets it.
    if cfg.emblems != EmblemsCfg::default() || doc.get("emblems").is_some() {
        if !doc.get("emblems").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{EMBLEMS_COMMENT}"));
            doc.insert("emblems", Item::Table(t));
            let after = if doc.get("decisions").is_some() { "decisions" } else { "shortcuts" };
            place_after(&mut doc, "emblems", after);
        }
        let e = &cfg.emblems;
        set_value(&mut doc["emblems"]["kind"], Value::from(e.kind.as_str()));
        if !e.account.trim().is_empty() || doc["emblems"].get("account").is_some() {
            set_value(&mut doc["emblems"]["account"], Value::from(e.account.trim()));
        }
        if !e.prompt.trim().is_empty() || doc["emblems"].get("prompt").is_some() {
            set_value(&mut doc["emblems"]["prompt"], Value::from(e.prompt.trim()));
        }
    }

    // Like [jev], only a file that has the table or changes the default gets it.
    if cfg.search != SearchCfg::default() || doc.get("search").is_some() {
        if !doc.get("search").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{SEARCH_COMMENT}"));
            doc.insert("search", Item::Table(t));
            let after = if doc.get("decisions").is_some() { "decisions" } else { "shortcuts" };
            place_after(&mut doc, "search", after);
        }
        set_value(&mut doc["search"]["days"], Value::from(cfg.search.days as i64));
    }

    // Opt-in like [search]: only a file that has the table or changes a default gets it.
    if cfg.devices != DevicesCfg::default() || doc.get("devices").is_some() {
        if !doc.get("devices").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{DEVICES_COMMENT}"));
            doc.insert("devices", Item::Table(t));
            let after = ["search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "devices", after);
        }
        let d = &cfg.devices;
        set_value(&mut doc["devices"]["enabled"], Value::from(d.enabled));
        if !d.name.trim().is_empty() || doc["devices"].get("name").is_some() {
            set_value(&mut doc["devices"]["name"], Value::from(d.name.trim()));
        }
        set_value(&mut doc["devices"]["tailscale"], Value::from(d.tailscale));
        set_value(&mut doc["devices"]["iroh"], Value::from(d.iroh));
        set_value(&mut doc["devices"]["remote_control"], Value::from(d.remote_control));
        if !d.in_bar || doc["devices"].get("in_bar").is_some() {
            set_value(&mut doc["devices"]["in_bar"], Value::from(d.in_bar));
        }
        if d.port != DEFAULT_DEVICES_PORT || doc["devices"].get("port").is_some() {
            set_value(&mut doc["devices"]["port"], Value::from(d.port as i64));
        }
        if d.automations != Rank::First || doc["devices"].get("automations").is_some() {
            set_value(&mut doc["devices"]["automations"], Value::from(rank_word(d.automations)));
        }
    }

    // Like [search]: only a file that has the table or turns checking off gets it.
    if cfg.updates != UpdatesCfg::default() || doc.get("updates").is_some() {
        if !doc.get("updates").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{UPDATES_COMMENT}"));
            doc.insert("updates", Item::Table(t));
            let after = ["devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "updates", after);
        }
        set_value(&mut doc["updates"]["check"], Value::from(cfg.updates.check));
    }

    // Like [updates]: only a file that has the table or moves by itself gets it.
    if cfg.limits != LimitsCfg::default() || doc.get("limits").is_some() {
        if !doc.get("limits").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{LIMITS_COMMENT}"));
            doc.insert("limits", Item::Table(t));
            let after = ["updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "limits", after);
        }
        set_value(&mut doc["limits"]["when_hit"], Value::from(cfg.limits.when_hit.as_str()));
        set_value(&mut doc["limits"]["continue_when_lifted"], Value::from(cfg.limits.continue_when_lifted));
    }

    set_routing(&mut doc, &cfg.routing);

    // Like [updates]: only a file that has the table or turns one of these off gets it.
    if cfg.sessions != SessionsCfg::default() || doc.get("sessions").is_some() {
        if !doc.get("sessions").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{SESSIONS_COMMENT}"));
            doc.insert("sessions", Item::Table(t));
            let after = ["routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "sessions", after);
        }
        set_value(&mut doc["sessions"]["block_flagged_sessions"], Value::from(cfg.sessions.block_flagged_sessions));
        set_value(&mut doc["sessions"]["continue_after_network_error"], Value::from(cfg.sessions.continue_after_network_error));
        set_value(&mut doc["sessions"]["continue_after_restart"], Value::from(cfg.sessions.continue_after_restart));
        set_value(&mut doc["sessions"]["resume_for_sessions_it_started"], Value::from(cfg.sessions.resume_for_sessions_it_started));
        set_value(&mut doc["sessions"]["resume_for_any_session"], Value::from(cfg.sessions.resume_for_any_session));
        set_value(&mut doc["sessions"]["resume_for_pr_news"], Value::from(cfg.sessions.resume_for_pr_news));
        set_value(&mut doc["sessions"]["live_replies"], Value::from(cfg.sessions.live_replies));
        // On by default: only a file that turns it off, or has it already, gets the key.
        if !cfg.sessions.continue_after_sign_in || doc["sessions"].get("continue_after_sign_in").is_some() {
            set_value(&mut doc["sessions"]["continue_after_sign_in"], Value::from(cfg.sessions.continue_after_sign_in));
        }
        // Off by default: only a file that turns it on, or has it already, gets the key.
        if cfg.sessions.hibernate_after != 0 || doc["sessions"].get("hibernate_after").is_some() {
            set_value(&mut doc["sessions"]["hibernate_after"], Value::from(i64::from(cfg.sessions.hibernate_after)));
        }
        set_value(&mut doc["sessions"]["show_started"], Value::from(cfg.sessions.show_started));
        if cfg.sessions.agent_move != AgentMove::default() || doc["sessions"].get("agent_move").is_some() {
            set_value(&mut doc["sessions"]["agent_move"], Value::from(cfg.sessions.agent_move.as_str()));
        }
    }

    // The same: only a file that has the table or turns reviews on gets it.
    if cfg.reviews != ReviewsCfg::default() || doc.get("reviews").is_some() {
        if !doc.get("reviews").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{REVIEWS_COMMENT}"));
            doc.insert("reviews", Item::Table(t));
            let after = ["sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "reviews", after);
        }
        set_value(&mut doc["reviews"]["auto"], Value::from(cfg.reviews.auto));
        set_value(&mut doc["reviews"]["account"], Value::from(cfg.reviews.account.trim()));
        set_value(&mut doc["reviews"]["model"], Value::from(cfg.reviews.model.trim()));
        if !cfg.reviews.effort.trim().is_empty() || doc["reviews"].get("effort").is_some() {
            set_value(&mut doc["reviews"]["effort"], Value::from(cfg.reviews.effort.trim()));
        }
        set_value(&mut doc["reviews"]["prompt"], Value::from(cfg.reviews.prompt.trim()));
        set_value(&mut doc["reviews"]["start"], Value::from(cfg.reviews.start.as_str()));
        set_value(&mut doc["reviews"]["post"], Value::from(cfg.reviews.post.as_str()));
        set_value(&mut doc["reviews"]["submit"], Value::from(cfg.reviews.submit.as_str()));
        if !cfg.reviews.other_harness || doc["reviews"].get("other_harness").is_some() {
            set_value(&mut doc["reviews"]["other_harness"], Value::from(cfg.reviews.other_harness));
        }
        if !cfg.reviews.drafts || doc["reviews"].get("drafts").is_some() {
            set_value(&mut doc["reviews"]["drafts"], Value::from(cfg.reviews.drafts));
        }
        if !cfg.reviews.verify || doc["reviews"].get("verify").is_some() {
            set_value(&mut doc["reviews"]["verify"], Value::from(cfg.reviews.verify));
        }
        if !cfg.reviews.verify_account.trim().is_empty() || doc["reviews"].get("verify_account").is_some() {
            set_value(&mut doc["reviews"]["verify_account"], Value::from(cfg.reviews.verify_account.trim()));
        }
        if !cfg.reviews.verify_model.trim().is_empty() || doc["reviews"].get("verify_model").is_some() {
            set_value(&mut doc["reviews"]["verify_model"], Value::from(cfg.reviews.verify_model.trim()));
        }
        // What said who reviewed and where it went for a day (2026-10-09): `comment`, then
        // `reviewers` (folded into `account` and `model` as it's read) and `combine`; and
        // `auto_approve`, folded into `submit` (2026-10-11).
        if let Some(t) = doc.get_mut("reviews").and_then(Item::as_table_like_mut) {
            for old in ["comment", "reviewers", "combine", "auto_approve"] {
                t.remove(old);
            }
        }
        // [reviews.own] the same way: only once it's turned on or the file has it. A table left
        // without a place of its own is written right after [reviews].
        let own = &cfg.reviews.own;
        if *own != OwnReviewsCfg::default() || doc["reviews"].get("own").is_some() {
            if !doc["reviews"].get("own").is_some_and(toml_edit::Item::is_table_like) {
                let mut t = Table::new();
                t.decor_mut().set_prefix(format!("\n{OWN_REVIEWS_COMMENT}"));
                if let Some(r) = doc["reviews"].as_table_like_mut() {
                    r.insert("own", Item::Table(t));
                }
            }
            set_value(&mut doc["reviews"]["own"]["auto"], Value::from(own.auto));
            set_value(&mut doc["reviews"]["own"]["account"], Value::from(own.account.trim()));
            set_value(&mut doc["reviews"]["own"]["model"], Value::from(own.model.trim()));
            if !own.effort.trim().is_empty() || doc["reviews"]["own"].get("effort").is_some() {
                set_value(&mut doc["reviews"]["own"]["effort"], Value::from(own.effort.trim()));
            }
            set_value(&mut doc["reviews"]["own"]["prompt"], Value::from(own.prompt.trim()));
            set_value(&mut doc["reviews"]["own"]["send"], Value::from(own.send));
            if own.send_comments || doc["reviews"]["own"].get("send_comments").is_some() {
                set_value(&mut doc["reviews"]["own"]["send_comments"], Value::from(own.send_comments));
            }
            if own.max_rounds != default_own_max_rounds() || doc["reviews"]["own"].get("max_rounds").is_some() {
                set_value(&mut doc["reviews"]["own"]["max_rounds"], Value::from(i64::from(own.max_rounds)));
            }
            set_value(&mut doc["reviews"]["own"]["drafts"], Value::from(own.drafts));
            if !own.other_harness || doc["reviews"]["own"].get("other_harness").is_some() {
                set_value(&mut doc["reviews"]["own"]["other_harness"], Value::from(own.other_harness));
            }
        }
    }

    // `[pull_requests] when_approved` was a setting for a day (2026-10-05), then nudges were
    // turned on PR by PR (nudges.rs), so a file that still has it loses it, and the table with
    // it unless the table has something else.
    if let Some(t) = doc.get_mut("pull_requests").and_then(Item::as_table_like_mut) {
        t.remove("when_approved");
        if t.is_empty() && cfg.pull_requests == PullRequestsCfg::default() {
            doc.remove("pull_requests");
        }
    }
    // Then as [reviews]: only a file that has the table or nudges by default gets it.
    if cfg.pull_requests != PullRequestsCfg::default() || doc.get("pull_requests").is_some() {
        if !doc.get("pull_requests").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{PULL_REQUESTS_COMMENT}"));
            doc.insert("pull_requests", Item::Table(t));
            let after = ["reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "pull_requests", after);
        }
        set_value(&mut doc["pull_requests"]["nudge_by_default"], Value::from(cfg.pull_requests.nudge_by_default));
        set_value(&mut doc["pull_requests"]["nudge_about"], Value::from(cfg.pull_requests.nudge_about.as_str()));
        if !cfg.pull_requests.triage_nudges || doc["pull_requests"].get("triage_nudges").is_some() {
            set_value(&mut doc["pull_requests"]["triage_nudges"], Value::from(cfg.pull_requests.triage_nudges));
        }
        if !cfg.pull_requests.nudge_bots.is_empty() || doc["pull_requests"].get("nudge_bots").is_some() {
            set_value(&mut doc["pull_requests"]["nudge_bots"], Value::Array(Array::from_iter(cfg.pull_requests.nudge_bots.iter().map(|b| b.trim()))));
        }
        set_value(&mut doc["pull_requests"]["rerequest_after_fixes"], Value::from(cfg.pull_requests.rerequest_after_fixes));
        set_value(&mut doc["pull_requests"]["reviews_first"], Value::from(cfg.pull_requests.reviews_first));
    }

    // Only a file that has the table, or changes what waits on you, gets it.
    if cfg.queue != QueueCfg::default() || doc.get("queue").is_some() {
        if !doc.get("queue").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{QUEUE_COMMENT}"));
            doc.insert("queue", Item::Table(t));
            let after = ["pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "queue", after);
        }
        set_value(&mut doc["queue"]["order"], Value::Array(Array::from_iter(cfg.queue.order.iter().map(|k| k.trim()))));
        set_value(&mut doc["queue"]["due_within"], Value::from(cfg.queue.due_within as i64));
    }

    // A new file has it (`render`); an older one gets it once a sound changes.
    if cfg.sounds != SoundsCfg::default() || doc.get("sounds").is_some() {
        if !doc.get("sounds").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{}", sounds_comment()));
            doc.insert("sounds", Item::Table(t));
            let after = ["queue", "pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "sounds", after);
        }
        let sounds = &cfg.sounds;
        set_value(&mut doc["sounds"]["needs_you"], Value::from(sounds.needs_you.trim()));
        set_value(&mut doc["sounds"]["your_turn"], Value::from(sounds.your_turn.trim()));
        set_value(&mut doc["sounds"]["review_requested"], Value::from(sounds.review_requested.trim()));
        set_value(&mut doc["sounds"]["meeting"], Value::from(sounds.meeting.trim()));
        set_value(&mut doc["sounds"]["volume"], Value::from(sounds.volume as i64));
    }

    // Like [updates]: only a file that has the table or turns an experiment on gets it.
    if cfg.experimental != ExperimentalCfg::default() || doc.get("experimental").is_some() {
        if !doc.get("experimental").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{EXPERIMENTAL_COMMENT}"));
            doc.insert("experimental", Item::Table(t));
            let after = ["sounds", "queue", "pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "experimental", after);
        }
        set_value(&mut doc["experimental"]["boards"], Value::from(cfg.experimental.boards));
        for (k, v) in [("voice", cfg.experimental.voice), ("analytics", cfg.experimental.analytics), ("experiments", cfg.experimental.experiments)] {
            if v || doc["experimental"].get(k).is_some() {
                set_value(&mut doc["experimental"][k], Value::from(v));
            }
        }
        // Folded into [appearance] as it was read.
        if let Some(experimental) = doc["experimental"].as_table_like_mut() {
            experimental.remove("glass");
        }
    }
    // Only a file that has the table, or changes one of its settings, gets it.
    if cfg.voice != VoiceCfg::default() || doc.get("voice").is_some() {
        if !doc.get("voice").is_some_and(toml_edit::Item::is_table_like) {
            let mut t = Table::new();
            t.decor_mut().set_prefix(format!("\n{VOICE_COMMENT}"));
            doc.insert("voice", Item::Table(t));
            let after = ["experimental", "sounds", "queue", "pull_requests", "reviews", "sessions", "routing", "limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
            place_after(&mut doc, "voice", after);
        }
        set_value(&mut doc["voice"]["locale"], Value::from(cfg.voice.locale.trim()));
        set_value(&mut doc["voice"]["send_on_release"], Value::from(cfg.voice.send_on_release));
        set_value(&mut doc["voice"]["tell_every"], Value::from(cfg.voice.tell_every as i64));
        set_value(&mut doc["voice"]["meetings"], Value::from(cfg.voice.meetings));
        set_value(&mut doc["voice"]["meetings_folder"], Value::from(cfg.voice.meetings_folder.trim()));
        set_value(&mut doc["voice"]["meeting_account"], Value::from(cfg.voice.meeting_account.trim()));
        set_value(&mut doc["voice"]["meeting_model"], Value::from(cfg.voice.meeting_model.trim()));
        set_value(&mut doc["voice"]["meeting_lead"], Value::from(cfg.voice.meeting_lead as i64));
        set_value(&mut doc["voice"]["meeting_countdown"], Value::from(cfg.voice.meeting_countdown as i64));
        set_value(&mut doc["voice"]["meeting_calendars_off"], Value::Array(Array::from_iter(cfg.voice.meeting_calendars_off.iter().map(|s| s.trim()))));
        // `on_speakers` had the microphone's voice processing on in every meeting for three days
        // (2026-11-10), until it was found to silence the Mac's audio and turn the call down
        // (main.swift `Mic`): a file that still has it loses it.
        if let Some(t) = doc["voice"].as_table_like_mut() {
            t.remove("on_speakers");
        }
    }

    set_repos(&mut doc, &cfg.repos);

    ensure_table(&mut doc, "debug", &debug_comment());
    set_value(&mut doc["debug"]["perf_log"], Value::from(cfg.debug.perf_log));

    set_accounts(&mut doc, &cfg.accounts);
    set_projects(&mut doc, &cfg.projects);
    Ok(doc.to_string())
}

/// Sets the `[[projects]]` tables to `projects`.
fn set_projects(doc: &mut toml_edit::DocumentMut, projects: &[ProjectCfg]) {
    use toml_edit::{Array, Item, Table, Value};
    let strings = |items: &[String]| Value::Array(Array::from_iter(items.iter().map(|s| s.trim())));
    let tables: Vec<Table> = projects
        .iter()
        .map(|p| {
            let mut t = Table::new();
            t["name"] = Item::Value(Value::from(p.name.trim()));
            t["repos"] = Item::Value(strings(&p.repos));
            t["folders"] = Item::Value(strings(&p.folders));
            if let Some(c) = p.chrome_profile.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                t["chrome_profile"] = Item::Value(Value::from(c));
            }
            if let Some(d) = p.default.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                t["default"] = Item::Value(Value::from(d));
            }
            if let Some(d) = p.decisions.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                t["decisions"] = Item::Value(Value::from(d));
            }
            t
        })
        .collect();
    set_tables(doc, "projects", tables);
}

/// The project whose `folders` list `path`: a repo there is in that project, whatever its
/// remote matches.
pub fn project_with_folder<'a>(projects: &'a [ProjectCfg], path: &Path) -> Option<&'a ProjectCfg> {
    projects.iter().find(|p| p.folders.iter().any(|f| expand(f.trim()) == path))
}

/// Puts `folder` (as config.toml writes it, `~` for your home folder) in a project, keeping
/// everything else in config.toml as written: in `project`, or with none in a project of its
/// own, named after the folder (the one of that name, when there's one already). A folder a
/// project lists already stays where it is. Answers the project it's in.
pub fn add_folder(folder: &str, project: Option<&str>) -> Result<String> {
    update(|text| with_folder(text, folder, project))
}

/// `text` with `folder` in a project, as `add_folder` saves it, and the project it's in.
pub fn with_folder(text: &str, folder: &str, project: Option<&str>) -> Result<(String, String)> {
    let mut cfg = from_text(text).map_err(|e| anyhow!("config.toml has an error; fix it before adding a folder: {}", e.to_string().trim()))?;
    if let Some(p) = project_with_folder(&cfg.projects, &expand(folder)) {
        return Ok((text.to_string(), p.name.clone()));
    }
    let name = match project {
        Some(p) => p.trim().to_string(),
        None => Path::new(folder).file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| anyhow!("{folder} has no name to give a project."))?,
    };
    match cfg.projects.iter_mut().find(|p| p.name.trim() == name) {
        Some(p) => p.folders.push(folder.to_string()),
        None if project.is_some() => return Err(anyhow!("There's no project named {name} any more.")),
        None => cfg.projects.push(ProjectCfg { name: name.clone(), repos: Vec::new(), folders: vec![folder.to_string()], chrome_profile: None, default: None, decisions: None }),
    }
    check_projects(&cfg.projects).map_err(anyhow::Error::msg)?;
    let mut doc: toml_edit::DocumentMut = text.parse().context("config.toml has an error; fix it before adding a folder")?;
    set_projects(&mut doc, &cfg.projects);
    Ok((doc.to_string(), name))
}

fn set_routing(doc: &mut toml_edit::DocumentMut, routing: &RoutingCfg) {
    use toml_edit::{Array, ArrayOfTables, InlineTable, Item, Table, Value};
    if *routing == RoutingCfg::default() && doc.get("routing").is_none() {
        return;
    }
    if !doc.get("routing").is_some_and(Item::is_table_like) {
        let mut t = Table::new();
        t.decor_mut().set_prefix(format!("\n{ROUTING_COMMENT}"));
        doc.insert("routing", Item::Table(t));
        let after = ["limits", "updates", "devices", "search", "decisions", "shortcuts"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
        place_after(doc, "routing", after);
    }
    set_value(&mut doc["routing"]["auto"], Value::from(routing.auto.trim()));
    if !routing.prompt.trim().is_empty() || doc["routing"].get("prompt").is_some() {
        set_value(&mut doc["routing"]["prompt"], Value::from(routing.prompt.trim()));
    }
    match routing.buffer {
        Some(b) => set_value(&mut doc["routing"]["buffer"], Value::from(i64::from(b))),
        None => {
            if let Some(t) = doc["routing"].as_table_like_mut() {
                t.remove("buffer");
            }
        }
    }
    if routing.groups.is_empty() {
        if let Some(t) = doc["routing"].as_table_like_mut() {
            t.remove("groups");
        }
    } else {
        let mut tables = ArrayOfTables::new();
        for g in &routing.groups {
            let mut t = Table::new();
            t.decor_mut().set_prefix("\n");
            t["name"] = Item::Value(Value::from(g.name.trim()));
            t["strategy"] = Item::Value(Value::from(g.strategy.as_str()));
            // A boundary's own lines: dropped on a save, the group would let its text out.
            if g.boundary {
                t["boundary"] = Item::Value(Value::from(true));
            }
            if let Some(d) = g.decisions.as_deref() {
                t["decisions"] = Item::Value(Value::from(d.trim()));
            }
            if !g.members.is_empty() {
                let mut members = Array::new();
                for m in &g.members {
                    let mut entry = InlineTable::new();
                    entry.insert("account", Value::from(m.account.trim()));
                    if !m.model.trim().is_empty() {
                        entry.insert("model", Value::from(m.model.trim()));
                    }
                    if !m.effort.trim().is_empty() {
                        entry.insert("effort", Value::from(m.effort.trim()));
                    }
                    members.push(Value::InlineTable(entry));
                }
                t["members"] = Item::Value(Value::Array(members));
            }
            tables.push(t);
        }
        doc["routing"]["groups"] = Item::ArrayOfTables(tables);
    }
}

/// Adds `[decisions]` with its comment when the file has none: where an old `[jev]` or
/// `[router]` is, which it takes the place of, else after `[shortcuts]`.
fn place_decisions(doc: &mut toml_edit::DocumentMut) {
    use toml_edit::{Item, Table};
    if doc.get("decisions").is_some_and(Item::is_table_like) {
        return;
    }
    let mut t = Table::new();
    t.decor_mut().set_prefix(format!("\n{DECISIONS_COMMENT}"));
    doc.insert("decisions", Item::Table(t));
    let after = ["jev", "router"].into_iter().find(|k| doc.get(k).is_some()).unwrap_or("shortcuts");
    place_after(doc, "decisions", after);
}

/// Sets `[[decisions.models]]` to `models`, or takes them out for none.
fn set_decision_models(doc: &mut toml_edit::DocumentMut, models: &[DecisionModelCfg]) {
    use toml_edit::{ArrayOfTables, Item, Table, Value};
    if models.is_empty() {
        if let Some(t) = doc["decisions"].as_table_like_mut() {
            t.remove("models");
        }
        return;
    }
    let mut tables = ArrayOfTables::new();
    for m in models {
        let mut t = Table::new();
        t.decor_mut().set_prefix("\n");
        t["name"] = Item::Value(Value::from(m.name.trim()));
        t["provider"] = Item::Value(Value::from(m.provider.trim()));
        t["model"] = Item::Value(Value::from(m.model.trim()));
        if let Some(f) = m.fallback.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            t["fallback"] = Item::Value(Value::from(f));
        }
        tables.push(t);
    }
    doc["decisions"]["models"] = Item::ArrayOfTables(tables);
}

/// Sets a value and keeps the comments and spacing around the old one.
fn set_value(slot: &mut toml_edit::Item, new: toml_edit::Value) {
    match slot.as_value_mut() {
        Some(v) => {
            let decor = v.decor().clone();
            *v = new;
            *v.decor_mut() = decor;
        }
        None => *slot = toml_edit::Item::Value(new),
    }
}

/// Adds an empty `[name]` table with its comment when the file has none. It lands at the end,
/// which is where a new file puts `[debug]` too.
fn ensure_table(doc: &mut toml_edit::DocumentMut, name: &str, comment: &str) {
    use toml_edit::{Item, Table};
    if doc.get(name).is_some_and(Item::is_table_like) {
        return;
    }
    let mut t = Table::new();
    t.decor_mut().set_prefix(format!("\n{comment}"));
    doc.insert(name, Item::Table(t));
}

/// Replaces the `[[name]]` tables. The comment above the first one stays.
fn set_tables(doc: &mut toml_edit::DocumentMut, name: &str, rows: Vec<toml_edit::Table>) {
    use toml_edit::{ArrayOfTables, Item};
    let lead = doc
        .get(name)
        .and_then(Item::as_array_of_tables)
        .and_then(|a| a.get(0))
        .and_then(|t| t.decor().prefix().and_then(|p| p.as_str().map(str::to_string)));
    let mut tables = ArrayOfTables::new();
    for (i, mut t) in rows.into_iter().enumerate() {
        let prefix = if i == 0 { lead.clone().unwrap_or_else(|| "\n".to_string()) } else { "\n".to_string() };
        t.decor_mut().set_prefix(prefix);
        tables.push(t);
    }
    doc[name] = Item::ArrayOfTables(tables);
}

/// Sets the `[repos."github.com/…"]` tables to `repos`, value by value, so a comment beside one
/// stays: what a table no longer sets is taken out, and a table left empty with it. A file
/// without `[repos]` gets its comment over the first one.
fn set_repos(doc: &mut toml_edit::DocumentMut, repos: &BTreeMap<String, RepoCfg>) {
    use toml_edit::{Item, Table, Value};
    let had = doc.get("repos").is_some_and(Item::is_table_like);
    if let Some(t) = doc.get_mut("repos").and_then(Item::as_table_like_mut) {
        let gone: Vec<String> = t.iter().map(|(k, _)| k.to_string()).filter(|k| !repos.get(k).is_some_and(|r| !r.is_empty())).collect();
        for k in gone {
            t.remove(&k);
        }
    }
    let repos: Vec<(&String, &RepoCfg)> = repos.iter().filter(|(_, r)| !r.is_empty()).collect();
    if repos.is_empty() {
        doc.remove("repos");
        return;
    }
    if !had {
        let mut t = Table::new();
        t.set_implicit(true);
        doc.insert("repos", Item::Table(t));
        // Tables made here have no place in the file and follow the table before them in the
        // map: the projects, with [debug] still last.
        place_before(doc, "repos", "debug");
    }
    let text = |s: &Option<String>| s.as_deref().map(|s| Value::from(s.trim()));
    let mut comment = (!had).then_some(REPOS_COMMENT);
    for (key, r) in repos {
        let Some(root) = doc["repos"].as_table_mut() else { return };
        if !root.get(key).is_some_and(Item::is_table_like) {
            let mut t = Table::new();
            t.set_implicit(true);
            root.insert(key, Item::Table(t));
        }
        let Some(repo) = root[key.as_str()].as_table_mut() else { continue };
        let (rv, own) = (&r.reviews, &r.reviews.own);
        let reviews = [
            ("auto", rv.auto.map(Value::from)),
            ("account", text(&rv.account)),
            ("model", text(&rv.model)),
            ("effort", text(&rv.effort)),
            ("other_harness", rv.other_harness.map(Value::from)),
            ("drafts", rv.drafts.map(Value::from)),
            ("prompt", text(&rv.prompt)),
            ("post", rv.post.map(|v| Value::from(v.as_str()))),
            ("submit", rv.submit.map(|v| Value::from(v.as_str()))),
            ("verify", rv.verify.map(Value::from)),
            ("verify_account", text(&rv.verify_account)),
            ("verify_model", text(&rv.verify_model)),
        ];
        let own_values = [
            ("auto", own.auto.map(Value::from)),
            ("account", text(&own.account)),
            ("model", text(&own.model)),
            ("effort", text(&own.effort)),
            ("other_harness", own.other_harness.map(Value::from)),
            ("prompt", text(&own.prompt)),
            ("send", own.send.map(Value::from)),
            ("send_comments", own.send_comments.map(Value::from)),
            ("max_rounds", own.max_rounds.map(|v| Value::from(i64::from(v)))),
            ("drafts", own.drafts.map(Value::from)),
        ];
        let prs = [
            ("nudge_by_default", r.pull_requests.nudge_by_default.map(Value::from)),
            ("nudge_about", r.pull_requests.nudge_about.map(|v| Value::from(v.as_str()))),
            ("triage_nudges", r.pull_requests.triage_nudges.map(Value::from)),
            ("nudge_bots", r.pull_requests.nudge_bots.as_ref().map(|v| Value::Array(toml_edit::Array::from_iter(v.iter().map(|b| b.trim()))))),
            ("rerequest_after_fixes", r.pull_requests.rerequest_after_fixes.map(Value::from)),
            ("reviews_first", r.pull_requests.reviews_first.map(Value::from)),
        ];
        // `reviews` holds `own`, so it's made for an `own` value alone; with no value of its own
        // it has no header of its own either.
        let own_any = own_values.iter().any(|(_, v)| v.is_some());
        if let Some(t) = sync_table(repo, "reviews", &reviews, &mut comment, own_any) {
            sync_table(t, "own", &own_values, &mut comment, false);
            if t.get("own").and_then(Item::as_table).is_some_and(Table::is_empty) {
                t.remove("own");
            }
            let values = t.iter().any(|(_, item)| !item.is_table());
            t.set_implicit(!values);
            if t.is_empty() {
                repo.remove("reviews");
            }
        }
        sync_table(repo, "pull_requests", &prs, &mut comment, false);
        if repo.get("pull_requests").and_then(Item::as_table).is_some_and(Table::is_empty) {
            repo.remove("pull_requests");
        }
    }
}

/// `parent`'s table `name` with each of `values` set, or taken out where it's none: added when
/// something's set, or `inner` (a table inside it has something), with `comment` over the first
/// header written; left alone when it isn't there and nothing is. The table, unless it's not there.
fn sync_table<'a>(parent: &'a mut toml_edit::Table, name: &str, values: &[(&str, Option<toml_edit::Value>)], comment: &mut Option<&str>, inner: bool) -> Option<&'a mut toml_edit::Table> {
    use toml_edit::{Item, Table};
    let any = values.iter().any(|(_, v)| v.is_some());
    if !parent.get(name).is_some_and(Item::is_table) {
        if !any && !inner {
            return None;
        }
        let mut t = Table::new();
        // A table with no value of its own has no header: the comment goes over the next one.
        if any {
            t.decor_mut().set_prefix(format!("\n{}", comment.take().unwrap_or_default()));
        }
        parent.insert(name, Item::Table(t));
    }
    let t = parent[name].as_table_mut()?;
    for (key, v) in values {
        match v {
            Some(v) => set_value(&mut t[*key], v.clone()),
            None => {
                t.remove(key);
            }
        }
    }
    Some(t)
}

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
        })
        .collect()
}

fn q(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.iter().map(|s| q(s)).collect::<Vec<_>>().join(", "))
}

/// Renders the config with comments, so the file explains itself.
pub fn render(cfg: &Config) -> String {
    let mut s = String::new();
    s.push_str("# Codealong settings. Codealong watches this file and applies changes when you save it.\n\n");
    s.push_str("# Folders searched for repos, three levels deep.\n");
    s.push_str(&format!("scan = {}\n\n", list(&cfg.scan)));
    s.push_str(APPS_COMMENT);
    s.push_str("[apps]\n");
    s.push_str(&format!("terminal = {}\n", q(&cfg.apps.terminal)));
    s.push_str(&format!("editor = {}\n", q(&cfg.apps.editor)));
    s.push_str(&format!("new_terminal = {}\n", q(cfg.apps.new_terminal.as_str())));
    if cfg.apps.move_pointer {
        s.push_str("move_pointer = true\n");
    }
    if cfg.apps.close_command_tabs_after != CLOSE_COMMAND_TABS_AFTER {
        s.push_str(&format!("close_command_tabs_after = {}\n", cfg.apps.close_command_tabs_after));
    }
    if cfg.apps.tmux != TmuxUse::default() {
        s.push_str(&format!("tmux = {}\n", q(cfg.apps.tmux.as_str())));
    }
    if cfg.apps.run_in != RunIn::default() {
        s.push_str(&format!("run_in = {}\n", q(cfg.apps.run_in.as_str())));
    }
    s.push('\n');
    s.push_str(APPEARANCE_COMMENT);
    s.push_str("[appearance]\n");
    s.push_str(&format!("theme = {}\n", q(cfg.appearance.theme.as_str())));
    if cfg.appearance.zoom != crate::zoom_scale::ACTUAL {
        s.push_str(&format!("zoom = {}\n", cfg.appearance.zoom));
    }
    if cfg.appearance.glass != default_glass() {
        s.push_str(&format!("glass = {}\n", cfg.appearance.glass));
    }
    if cfg.appearance.show_keys != default_show_keys() {
        s.push_str(&format!("show_keys = {}\n", cfg.appearance.show_keys));
    }
    if cfg.appearance.tools != ToolDisplay::default() {
        s.push_str(&format!("tools = {}\n", q(cfg.appearance.tools.as_str())));
    }
    s.push('\n');
    s.push_str(&shortcuts_comment());
    s.push_str("[shortcuts]\n");
    s.push_str(&format!("quick_panel = {}\n", q(&cfg.shortcuts.quick_panel)));
    s.push_str(&format!("chat = {}\n", q(&cfg.shortcuts.chat)));
    s.push_str(&format!("waiting = {}\n", q(&cfg.shortcuts.waiting)));
    s.push_str(&format!("improve = {}\n", q(&cfg.shortcuts.improve)));
    s.push_str(&format!("main_window = {}\n", q(&cfg.shortcuts.main_window)));
    if cfg.experimental.voice || cfg.shortcuts.talk != default_talk() || cfg.shortcuts.talk_orchestrator != default_talk_orchestrator() || cfg.shortcuts.listen != default_listen() {
        s.push_str(&format!("talk = {}\n", q(&cfg.shortcuts.talk)));
        s.push_str(&format!("talk_orchestrator = {}\n", q(&cfg.shortcuts.talk_orchestrator)));
        s.push_str(&format!("listen = {}\n", q(&cfg.shortcuts.listen)));
    }
    if cfg.decisions != DecisionsCfg::default() {
        let d = &cfg.decisions;
        s.push('\n');
        s.push_str(DECISIONS_COMMENT);
        s.push_str("[decisions]\n");
        if d.default.trim() != default_decider() {
            s.push_str(&format!("default = {}\n", q(d.default.trim())));
        }
        s.push_str(&format!("quick_panel = {}\n", d.quick_panel));
        s.push_str(&format!("sessions = {}\n", d.sessions));
        s.push_str(&format!("todos = {}\n", d.todos));
        s.push_str(&format!("pull_requests = {}\n", d.pull_requests));
        if d.prompts {
            s.push_str("prompts = true\n");
        }
        for m in &d.models {
            s.push_str(&format!("\n[[decisions.models]]\nname = {}\nprovider = {}\nmodel = {}\n", q(m.name.trim()), q(m.provider.trim()), q(m.model.trim())));
            if let Some(f) = m.fallback.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
                s.push_str(&format!("fallback = {}\n", q(f)));
            }
        }
    }
    if cfg.emblems != EmblemsCfg::default() {
        let e = &cfg.emblems;
        s.push('\n');
        s.push_str(EMBLEMS_COMMENT);
        s.push_str("[emblems]\n");
        s.push_str(&format!("kind = {}\n", q(e.kind.as_str())));
        if !e.account.trim().is_empty() {
            s.push_str(&format!("account = {}\n", q(e.account.trim())));
        }
        if !e.prompt.trim().is_empty() {
            s.push_str(&format!("prompt = {}\n", q(e.prompt.trim())));
        }
    }
    s.push('\n');
    s.push_str(SEARCH_COMMENT);
    s.push_str("[search]\n");
    s.push_str(&format!("days = {}\n", cfg.search.days));
    if cfg.devices != DevicesCfg::default() {
        let d = &cfg.devices;
        s.push('\n');
        s.push_str(DEVICES_COMMENT);
        s.push_str("[devices]\n");
        s.push_str(&format!("enabled = {}\n", d.enabled));
        if !d.name.is_empty() {
            s.push_str(&format!("name = {}\n", q(&d.name)));
        }
        s.push_str(&format!("tailscale = {}\n", d.tailscale));
        s.push_str(&format!("iroh = {}\n", d.iroh));
        s.push_str(&format!("remote_control = {}\n", d.remote_control));
        if !d.in_bar {
            s.push_str("in_bar = false\n");
        }
        if d.port != DEFAULT_DEVICES_PORT {
            s.push_str(&format!("port = {}\n", d.port));
        }
        if d.automations != Rank::First {
            s.push_str(&format!("automations = {}\n", q(rank_word(d.automations))));
        }
    }
    if cfg.updates != UpdatesCfg::default() {
        s.push('\n');
        s.push_str(UPDATES_COMMENT);
        s.push_str("[updates]\n");
        s.push_str(&format!("check = {}\n", cfg.updates.check));
    }
    if cfg.limits != LimitsCfg::default() {
        s.push('\n');
        s.push_str(LIMITS_COMMENT);
        s.push_str("[limits]\n");
        s.push_str(&format!("when_hit = {}\n", q(cfg.limits.when_hit.as_str())));
        s.push_str(&format!("continue_when_lifted = {}\n", cfg.limits.continue_when_lifted));
    }
    if cfg.routing != RoutingCfg::default() {
        let mut routing = toml_edit::DocumentMut::new();
        set_routing(&mut routing, &cfg.routing);
        s.push_str(&routing.to_string());
    }
    if cfg.sessions != SessionsCfg::default() {
        s.push('\n');
        s.push_str(SESSIONS_COMMENT);
        s.push_str("[sessions]\n");
        s.push_str(&format!("block_flagged_sessions = {}\n", cfg.sessions.block_flagged_sessions));
        s.push_str(&format!("continue_after_network_error = {}\n", cfg.sessions.continue_after_network_error));
        s.push_str(&format!("continue_after_restart = {}\n", cfg.sessions.continue_after_restart));
        s.push_str(&format!("resume_for_sessions_it_started = {}\n", cfg.sessions.resume_for_sessions_it_started));
        s.push_str(&format!("resume_for_any_session = {}\n", cfg.sessions.resume_for_any_session));
        s.push_str(&format!("resume_for_pr_news = {}\n", cfg.sessions.resume_for_pr_news));
        s.push_str(&format!("live_replies = {}\n", cfg.sessions.live_replies));
        if !cfg.sessions.continue_after_sign_in {
            s.push_str("continue_after_sign_in = false\n");
        }
        if cfg.sessions.hibernate_after != 0 {
            s.push_str(&format!("hibernate_after = {}\n", cfg.sessions.hibernate_after));
        }
        s.push_str(&format!("show_started = {}\n", cfg.sessions.show_started));
        if cfg.sessions.agent_move != AgentMove::default() {
            s.push_str(&format!("agent_move = {}\n", q(cfg.sessions.agent_move.as_str())));
        }
    }
    if cfg.reviews != ReviewsCfg::default() {
        s.push('\n');
        s.push_str(REVIEWS_COMMENT);
        s.push_str("[reviews]\n");
        s.push_str(&format!("auto = {}\n", cfg.reviews.auto));
        s.push_str(&format!("account = {}\n", q(cfg.reviews.account.trim())));
        s.push_str(&format!("model = {}\n", q(cfg.reviews.model.trim())));
        if !cfg.reviews.effort.trim().is_empty() {
            s.push_str(&format!("effort = {}\n", q(cfg.reviews.effort.trim())));
        }
        s.push_str(&format!("prompt = {}\n", toml_edit::Value::from(cfg.reviews.prompt.trim())));
        s.push_str(&format!("start = {}\n", q(cfg.reviews.start.as_str())));
        s.push_str(&format!("post = {}\n", q(cfg.reviews.post.as_str())));
        s.push_str(&format!("submit = {}\n", q(cfg.reviews.submit.as_str())));
        if !cfg.reviews.other_harness {
            s.push_str("other_harness = false\n");
        }
        if !cfg.reviews.drafts {
            s.push_str("drafts = false\n");
        }
        if !cfg.reviews.verify {
            s.push_str("verify = false\n");
        }
        if !cfg.reviews.verify_account.trim().is_empty() {
            s.push_str(&format!("verify_account = {}\n", q(cfg.reviews.verify_account.trim())));
        }
        if !cfg.reviews.verify_model.trim().is_empty() {
            s.push_str(&format!("verify_model = {}\n", q(cfg.reviews.verify_model.trim())));
        }
        let own = &cfg.reviews.own;
        if *own != OwnReviewsCfg::default() {
            s.push('\n');
            s.push_str(OWN_REVIEWS_COMMENT);
            s.push_str("[reviews.own]\n");
            s.push_str(&format!("auto = {}\n", own.auto));
            s.push_str(&format!("account = {}\n", q(own.account.trim())));
            s.push_str(&format!("model = {}\n", q(own.model.trim())));
            if !own.effort.trim().is_empty() {
                s.push_str(&format!("effort = {}\n", q(own.effort.trim())));
            }
            s.push_str(&format!("prompt = {}\n", toml_edit::Value::from(own.prompt.trim())));
            s.push_str(&format!("send = {}\n", own.send));
            if own.send_comments {
                s.push_str("send_comments = true\n");
            }
            if own.max_rounds != default_own_max_rounds() {
                s.push_str(&format!("max_rounds = {}\n", own.max_rounds));
            }
            s.push_str(&format!("drafts = {}\n", own.drafts));
            if !own.other_harness {
                s.push_str("other_harness = false\n");
            }
        }
    }
    if cfg.pull_requests != PullRequestsCfg::default() {
        s.push('\n');
        s.push_str(PULL_REQUESTS_COMMENT);
        s.push_str("[pull_requests]\n");
        s.push_str(&format!("nudge_by_default = {}\n", cfg.pull_requests.nudge_by_default));
        s.push_str(&format!("nudge_about = {}\n", q(cfg.pull_requests.nudge_about.as_str())));
        if !cfg.pull_requests.triage_nudges {
            s.push_str("triage_nudges = false\n");
        }
        if !cfg.pull_requests.nudge_bots.is_empty() {
            s.push_str(&format!("nudge_bots = [{}]\n", cfg.pull_requests.nudge_bots.iter().map(|b| q(b.trim())).collect::<Vec<_>>().join(", ")));
        }
        s.push_str(&format!("rerequest_after_fixes = {}\n", cfg.pull_requests.rerequest_after_fixes));
        s.push_str(&format!("reviews_first = {}\n", cfg.pull_requests.reviews_first));
    }
    if cfg.queue != QueueCfg::default() {
        s.push('\n');
        s.push_str(QUEUE_COMMENT);
        s.push_str("[queue]\n");
        s.push_str(&format!("order = [{}]\n", cfg.queue.order.iter().map(|k| q(k)).collect::<Vec<_>>().join(", ")));
        s.push_str(&format!("due_within = {}\n", cfg.queue.due_within));
    }
    s.push('\n');
    s.push_str(&sounds_comment());
    s.push_str("[sounds]\n");
    s.push_str(&format!("needs_you = {}\n", q(&cfg.sounds.needs_you)));
    s.push_str(&format!("your_turn = {}\n", q(&cfg.sounds.your_turn)));
    s.push_str(&format!("review_requested = {}\n", q(&cfg.sounds.review_requested)));
    s.push_str(&format!("meeting = {}\n", q(&cfg.sounds.meeting)));
    s.push_str(&format!("volume = {}\n", cfg.sounds.volume));
    if cfg.experimental != ExperimentalCfg::default() {
        s.push('\n');
        s.push_str(EXPERIMENTAL_COMMENT);
        s.push_str("[experimental]\n");
        s.push_str(&format!("boards = {}\n", cfg.experimental.boards));
        for (k, v) in [("voice", cfg.experimental.voice), ("analytics", cfg.experimental.analytics), ("experiments", cfg.experimental.experiments)] {
            if v {
                s.push_str(&format!("{k} = true\n"));
            }
        }
    }
    if cfg.voice != VoiceCfg::default() {
        s.push('\n');
        s.push_str(VOICE_COMMENT);
        s.push_str("[voice]\n");
        s.push_str(&format!("locale = {}\n", q(&cfg.voice.locale)));
        s.push_str(&format!("send_on_release = {}\n", cfg.voice.send_on_release));
        s.push_str(&format!("tell_every = {}\n", cfg.voice.tell_every));
        s.push_str(&format!("meetings = {}\n", cfg.voice.meetings));
        s.push_str(&format!("meetings_folder = {}\n", q(&cfg.voice.meetings_folder)));
        s.push_str(&format!("meeting_account = {}\n", q(&cfg.voice.meeting_account)));
        s.push_str(&format!("meeting_model = {}\n", q(&cfg.voice.meeting_model)));
        s.push_str(&format!("meeting_lead = {}\n", cfg.voice.meeting_lead));
        s.push_str(&format!("meeting_countdown = {}\n", cfg.voice.meeting_countdown));
        s.push_str(&format!("meeting_calendars_off = {}\n", list(&cfg.voice.meeting_calendars_off)));
    }
    s.push_str("\n# Harness accounts. `name` is what you type and what the board shows.\n# `start` is where new sessions start: \"terminal\", \"background\", \"claude-app\", \"codex-app\" or \"codealong\". Make default in the quick panel sets it.\n# `acp`: the command that runs the account's Agent Client Protocol adapter, for sessions Codealong runs itself.\n# `usage_cap`: where Auto and routing groups pass over this account for one with more room (1 to 100 percent; default 90).\n# `monthly`: what its plan costs you a month, in dollars; `per_token = true`: it pays for each token\n# at API prices. The Analytics window counts both as paid.\n# `disabled = true`: Codealong starts nothing on it and leaves it out of the usage bar; its sessions still show.\n# `chrome_profile`: the Chrome profile signed in to it, where the pages its sessions make (Claude's artifacts) open.\n");
    for a in &cfg.accounts {
        s.push_str("\n[[accounts]]\n");
        s.push_str(&format!("name = {}\n", q(&a.name)));
        s.push_str(&format!("harness = {}\n", q(&a.harness)));
        s.push_str(&format!("home = {}\n", q(&a.home)));
        if let Some(c) = &a.command {
            s.push_str(&format!("command = {}\n", q(c)));
        }
        if let Some(p) = &a.start {
            s.push_str(&format!("start = {}\n", q(p)));
        }
        if let Some(c) = &a.acp {
            s.push_str(&format!("acp = {}\n", q(c)));
        }
        if let Some(m) = a.monthly {
            s.push_str(&format!("monthly = {m:?}\n"));
        }
        if a.per_token {
            s.push_str("per_token = true\n");
        }
        if a.disabled {
            s.push_str("disabled = true\n");
        }
        if let Some(cap) = a.usage_cap {
            s.push_str(&format!("usage_cap = {cap}\n"));
        }
        if let Some(c) = &a.chrome_profile {
            s.push_str(&format!("chrome_profile = {}\n", q(c)));
        }
    }
    s.push_str("\n# Projects group repos (by pattern) and plain folders.\n");
    for p in &cfg.projects {
        s.push_str("\n[[projects]]\n");
        s.push_str(&format!("name = {}\n", q(&p.name)));
        s.push_str(&format!("repos = {}\n", list(&p.repos)));
        s.push_str(&format!("folders = {}\n", list(&p.folders)));
        if let Some(c) = &p.chrome_profile {
            s.push_str(&format!("chrome_profile = {}\n", q(c)));
        }
        if let Some(d) = &p.default {
            s.push_str(&format!("default = {}\n", q(d)));
        }
        if let Some(d) = &p.decisions {
            s.push_str(&format!("decisions = {}\n", q(d)));
        }
    }
    if !cfg.repos.is_empty() {
        let mut repos = toml_edit::DocumentMut::new();
        set_repos(&mut repos, &cfg.repos);
        s.push_str(&repos.to_string());
    }
    s.push('\n');
    s.push_str(&debug_comment());
    s.push_str("[debug]\n");
    s.push_str(&format!("perf_log = {}\n", cfg.debug.perf_log));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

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
                AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: Some(85), disabled: false, chrome_profile: None },
                AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None },
            ],
            projects: vec![ProjectCfg {
                name: "Spruce".into(),
                repos: vec!["github.com/sprucehq/*".into()],
                folders: vec!["~/projects/sparkhq/vault".into()],
                chrome_profile: Some("Work".into()),
                default: Some("authorized".into()),
                decisions: Some("luna".into()),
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
            devices: DevicesCfg { enabled: true, name: "Studio".into(), tailscale: true, iroh: false, remote_control: true, in_bar: false, port: 47000, automations: Rank::Backup },
            updates: UpdatesCfg { check: false },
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
            sessions: SessionsCfg { block_flagged_sessions: false, continue_after_network_error: false, continue_after_sign_in: false, continue_after_restart: false, resume_for_sessions_it_started: false, resume_for_any_session: false, resume_for_pr_news: false, live_replies: true, hibernate_after: 0, show_started: false, agent_move: AgentMove::Move },
            reviews: ReviewsCfg { auto: true, account: "claude".into(), model: "opus".into(), effort: String::new(), other_harness: true, drafts: true, prompt: "Start two subagents.\nThen combine their findings.".into(), start: ReviewStart::Codealong, post: ReviewPost::None, submit: ReviewSubmit::Approve, auto_approve: false, reviewers: Vec::new(), verify: true, verify_account: String::new(), verify_model: String::new(), own: OwnReviewsCfg::default(), team_instructions: String::new(), never_submit: Vec::new() },
            pull_requests: PullRequestsCfg { nudge_by_default: true, nudge_about: NudgeAbout::FeedbackAndChecks, triage_nudges: true, nudge_bots: Vec::new(), rerequest_after_fixes: false, reviews_first: true },
            repos: BTreeMap::from([("github.com/sprucehq/web".to_string(), RepoCfg { reviews: ReviewsPatch { auto: Some(true), account: Some("codex".into()), post: Some(ReviewPost::Draft), own: OwnReviewsPatch { send: Some(false), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, pull_requests: PullRequestsPatch { nudge_about: Some(NudgeAbout::Feedback), reviews_first: Some(false), ..PullRequestsPatch::default() } })]),
            queue: QueueCfg { order: vec!["reviews".into(), "needs".into(), "unread".into(), "due".into()], due_within: 2 },
            sounds: SoundsCfg { needs_you: "Tink".into(), your_turn: String::new(), review_requested: "Purr".into(), meeting: "Glass".into(), volume: 35 },
            experimental: ExperimentalCfg { boards: true, voice: true, analytics: true, experiments: true, glass: false },
            voice: VoiceCfg { locale: "en-GB".into(), send_on_release: true, tell_every: 45, meetings: true, meetings_folder: "~/Meetings".into(), meeting_account: String::new(), meeting_model: "haiku".into(), meeting_lead: 2, meeting_countdown: 10, meeting_calendars_off: vec!["C1".into(), "C2".into()] },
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
            accounts: vec![AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None }],
            projects: vec![ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None }],
            ..Config::default()
        });
        let text = text.replace("[apps]\n", "[apps]\n# my editor of choice\n");
        let accounts = vec![
            AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None },
            AccountCfg { name: "claude3".into(), harness: "claude".into(), home: "~/.claude3".into(), command: Some("CLAUDE_CONFIG_DIR=~/.claude3 claude".into()), start: Some("background".into()), acp: None, monthly: None, per_token: false, usage_cap: Some(80), disabled: false, chrome_profile: Some("Work".into()) },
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
        let a = |name: &str, home: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: home.into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None };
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
            accounts: vec![AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None }],
            projects: vec![ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None }],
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

        // A first choice for shared automations isn't written; a backup is, and reads back.
        assert!(!out.contains("automations ="), "{out}");
        let backup = Config { devices: DevicesCfg { automations: Rank::Backup, ..on.devices.clone() }, ..full() };
        let out = with_config(&out, &backup).unwrap();
        assert!(out.contains("remote_control = true\nautomations = \"backup\"\n"), "{out}");
        assert_eq!(parse(&out).unwrap().devices.automations, Rank::Backup);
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
                AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None },
                AccountCfg { name: "codex".into(), harness: "codex".into(), home: "~/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None },
            ],
            projects: vec![
                ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec!["~/projects/sparkhq/vault".into()], chrome_profile: None, default: None, decisions: None },
                ProjectCfg { name: "Spur".into(), repos: vec!["github.com/spurhq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None },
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
            reviews: ReviewsCfg::default(),
            pull_requests: PullRequestsCfg::default(),
            repos: BTreeMap::new(),
            queue: QueueCfg::default(),
            sounds: SoundsCfg::default(),
            experimental: ExperimentalCfg::default(),
            voice: VoiceCfg::default(),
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
        let drawer = |cfg: &Config| drawing_account(cfg).map(|a| a.name.clone());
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
        next.projects.push(ProjectCfg { name: "Codealong".into(), repos: vec!["github.com/codealong/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None });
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
}
