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
mod render;
pub use render::*;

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
    /// Account privacy check level (`[privacy]`, default `private`), inherited by every account
    /// unless its boundary sets a `privacy` override.
    #[serde(default)]
    pub privacy: PrivacyCfg,
    /// Trust boundaries (`[[boundaries]]`, boundary.rs): disjoint sets of accounts whose sessions
    /// keep what they say among themselves and where their words may go (decision model, emblems).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boundaries: Vec<BoundaryCfg>,
    #[serde(default)]
    pub routing: RoutingCfg,
    #[serde(default)]
    pub sessions: SessionsCfg,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub paging: Option<PagingCfg>,
    #[serde(default)]
    pub notifications: NotificationsCfg,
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
    pub experiments: BTreeMap<String, codealong_model::experiments::PresetCfg>,
    /// Per-project transcript archiving defaults and destination targets (`transcript_archive/`).
    #[serde(default, skip_serializing_if = "is_default_transcript_archive")]
    pub transcript_archive: TranscriptArchiveCfg,
}

fn is_default_transcript_archive(cfg: &TranscriptArchiveCfg) -> bool {
    *cfg == TranscriptArchiveCfg::default()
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

/// The way an ordinary notification goes to your phone. Pages don't go by it: they're
/// `[paging]`'s alone.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum NotifyThrough {
    /// The service `[paging]` names, while it's on, saying only what that lets it.
    #[default]
    Paging,
    /// Codealong for iPhone, on each phone linked with this machine that takes them (the engine's
    /// phonepush.rs), whatever `[paging]` says.
    Codealong,
}

impl NotifyThrough {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Paging => "paging",
            Self::Codealong => "codealong",
        }
    }
}

/// What reaches your phone as an ordinary notification (the engine's asknotify.rs), and the way it
/// goes. A table of its own rather than keys of `[paging]`, which turns down one it doesn't know: a
/// build from before it would read no settings at all.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default)]
pub struct NotificationsCfg {
    /// A session asks you something, or a Loud one stops.
    pub asks_you: bool,
    pub through: NotifyThrough,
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
            privacy: PrivacyCfg::default(),
            boundaries: Vec::new(),
            routing: RoutingCfg::default(),
            sessions: SessionsCfg::default(),
            paging: None,
            notifications: NotificationsCfg::default(),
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
            transcript_archive: TranscriptArchiveCfg::default(),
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
pub fn from_text(text: &str) -> std::result::Result<Config, toml::de::Error> {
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
    fold_legacy_boundaries(&mut cfg, text)?;
    Ok(cfg)
}

#[derive(Deserialize, Default)]
struct LegacyRoutingFile {
    #[serde(default)]
    routing: LegacyRouting,
}

#[derive(Deserialize, Default)]
struct LegacyRouting {
    #[serde(default)]
    groups: Vec<LegacyGroup>,
}

#[derive(Deserialize, Default)]
struct LegacyGroup {
    #[serde(default)]
    boundary: bool,
    #[serde(default)]
    decisions: Option<String>,
}

/// Folds legacy routing groups with `boundary = true` (whether written as `[[routing.groups]]`
/// tables or an inline `[routing] groups = [...]` array) into `[[boundaries]]`, leaving the
/// routing groups as plain pools. Nested legacy boundary groups collapse into their outermost
/// boundary (failing closed to `decisions = "none"` if an inner group disagreed on its decision
/// model); partly overlapping ones both fold so `check_boundaries` rejects them.
fn fold_legacy_boundaries(cfg: &mut Config, text: &str) -> std::result::Result<(), toml::de::Error> {
    let raw: LegacyRoutingFile = toml::from_str(text)?;
    let legacy: Vec<(String, Vec<String>, Option<String>)> = raw
        .routing
        .groups
        .into_iter()
        .zip(cfg.routing.groups.iter())
        .filter(|(r, _)| r.boundary)
        .map(|(r, g)| {
            let mut accounts = Vec::new();
            for m in &g.members {
                let a = m.account.trim();
                if !a.is_empty() && !accounts.iter().any(|x: &String| x == a) {
                    accounts.push(a.to_string());
                }
            }
            let decisions = r.decisions.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            (g.name.trim().to_string(), accounts, decisions)
        })
        .collect();
    if legacy.is_empty() {
        return Ok(());
    }
    let has_all = |outer: &[String], inner: &[String]| !inner.is_empty() && inner.iter().all(|a| outer.iter().any(|o| o == a));
    fn model_of(d: Option<&str>) -> &str {
        d.map(str::trim).filter(|s| !s.is_empty()).unwrap_or("jev")
    }
    for (i, (name, accounts, decisions)) in legacy.iter().enumerate() {
        if let Some(existing) = cfg.boundaries.iter_mut().find(|b| has_all(&b.accounts, accounts)) {
            if decisions.is_some() && model_of(decisions.as_deref()) != model_of(existing.decisions.as_deref()) {
                existing.decisions = Some("none".into());
            }
            continue;
        }
        let nested = legacy.iter().enumerate().any(|(j, (_, other, _))| {
            j != i && has_all(other, accounts) && (other.len() > accounts.len() || j < i)
        });
        if nested {
            continue;
        }
        let outer_model = model_of(decisions.as_deref());
        let conflict = legacy.iter().enumerate().any(|(j, (_, inner, inner_dec))| {
            j != i && has_all(accounts, inner) && inner_dec.is_some() && model_of(inner_dec.as_deref()) != outer_model
        });
        let chosen = if conflict { Some("none".into()) } else { decisions.clone() };
        cfg.boundaries.push(BoundaryCfg { name: name.clone(), accounts: accounts.clone(), require_commercial: true, decisions: chosen, ..BoundaryCfg::default() });
    }
    Ok(())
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

/// What Codealong does about a session its account's usage limit stopped (`start::limit_moves`),
/// and about a limit reset that's about to be lost.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct LimitsCfg {
    #[serde(default)]
    pub when_hit: WhenLimited,
    /// A session still stopped at its limit when the limit lifts, and still open where it stopped
    /// (reconnect.rs `open_where_it_stopped`), is told to carry on, unless its agent already did
    /// by itself.
    #[serde(default = "yes")]
    pub continue_when_lifted: bool,
    /// A limit reset an account holds is used shortly before it expires, unless you say to let it
    /// go (the engine's expiring.rs).
    #[serde(default = "yes")]
    pub use_expiring_resets: bool,
}

impl Default for LimitsCfg {
    fn default() -> Self {
        LimitsCfg { when_hit: WhenLimited::default(), continue_when_lifted: true, use_expiring_resets: true }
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

/// A trust boundary (`[[boundaries]]`, boundary.rs): a disjoint set of accounts whose sessions
/// keep what they say among themselves and where their words may go (decision model, emblems).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct BoundaryCfg {
    pub name: String,
    /// The accounts in this boundary; each account belongs to at most one boundary.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// Only accounts whose provider confirms a commercial plan qualify as inside (default true).
    /// Turn off for non-commercial isolation (personal folders, separate clients, or harnesses
    /// whose plans Codealong can't verify).
    #[serde(default = "yes")]
    pub require_commercial: bool,
    /// The decision model that may read its sessions (`jev`, a model in `[[decisions.models]]`,
    /// or `none`); unset is Jev, whatever `[decisions] default` becomes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub decisions: Option<String>,
    /// How emblems are generated for sessions in this boundary: unset picks `[emblems] account`
    /// if it's a qualifying member here else the first qualifying drawing account inside this
    /// boundary; an account name in `accounts` draws with that account; `"emoji"` picks emoji via
    /// this boundary's decision model; `"none"` turns automatic emblems off here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub emblems: Option<String>,
    /// Privacy check level override for accounts in this boundary (`off`, `no-training`,
    /// `private`, `no-telemetry`, or `strict`); unset inherits `[privacy] level`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub privacy: Option<PrivacyLevel>,
    /// With `[paging] session_link` on, a page or a notification of one of its sessions links to
    /// that session, which sends the session's key (harness, account name and id) to the paging
    /// service. Off, the link opens Queue and names none. Never its title or words, either way.
    /// In config.toml only: Settings keeps it but has no control for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub session_link: bool,
    /// Chrome's profiles that are this boundary's, by the name its profile picker shows, the
    /// account signed in or the folder: through `codealong browser mcp`, its sessions reach these
    /// alone (`other_chrome_profiles` says otherwise), and a session outside it never does. Empty,
    /// it has none of its own, and its sessions reach what a session outside any boundary does
    /// (boundary.rs `chrome_rule`). In config.toml only: Settings keeps it but has no control for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub chrome_profiles: Vec<String>,
    /// Its sessions reach every other of Chrome's profiles too, but for the ones another boundary
    /// has; a new tab of theirs still opens in one of `chrome_profiles`. In config.toml only, as
    /// that is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub other_chrome_profiles: bool,
    /// Projects whose teams may receive this boundary's shared dashboard sections, agent PR
    /// questions, and shared bot team memory (empty by default: stays inside the boundary).
    /// Full session sharing also requires `PublishOptions.protected = ShareLevel::All`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub share_teams: Vec<String>,
    /// A message one of its sessions sends a session on another of your machines is held for you to
    /// read and send (the engine's letout/there.rs). Off, it's turned down.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub send_to_machines: bool,
}

impl Default for BoundaryCfg {
    fn default() -> Self {
        BoundaryCfg { name: String::new(), accounts: Vec::new(), require_commercial: true, decisions: None, emblems: None, privacy: None, session_link: false, chrome_profiles: Vec::new(), other_chrome_profiles: false, share_teams: Vec::new(), send_to_machines: false }
    }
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
    /// (the app menu's Check for updates…) works either way. And look whether each account's
    /// command line is the newest there is (cliversion.rs).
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
    /// The only Chrome profiles a session on no boundary's profiles reaches through `codealong
    /// browser mcp`, named as a boundary's `chrome_profiles` are; empty, every one no boundary has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub chrome_profiles: Vec<String>,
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

/// How long what waits on a first run waits for it to write config.toml (`read_by_the_app`): the
/// wizard (setup.rs `view_once_read`), and the adapters' install at launch (acp/install.rs).
pub const FIRST_RUN_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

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

/// The settings in `text`, or why they can't be saved, as `check` says: what a save must pass
/// asks the harnesses and the Mac (settings.rs `check_with`), so callers hand it in; most use
/// `settings::parse_config`.
pub fn parse_with(text: &str, check: impl Fn(&Config) -> std::result::Result<(), String>) -> Result<Config> {
    let cfg: Config = from_text(text).map_err(|e| anyhow!("{}", e.to_string().trim()))?;
    check(&cfg).map_err(anyhow::Error::msg)?;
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
            default_bot: None,
            icon: None,
            env: BTreeMap::new(), archive: None,
        })
        .collect()
}

/// A config.toml's settings with two accounts and two projects and the rest as a new file has
/// them, which the settings' tests write, read back and check, here and in the engine's settings.rs.
#[cfg(any(test, feature = "in-tests"))]
pub fn full() -> Config {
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
            ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec!["~/projects/sparkhq/vault".into()], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None },
            ProjectCfg { name: "Spur".into(), repos: vec!["github.com/spurhq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None },
        ],
        decisions: DecisionsCfg::default(),
        jev: None,
        router: None,
        emblems: EmblemsCfg::default(),
        search: SearchCfg::default(),
        devices: DevicesCfg::default(),
        updates: UpdatesCfg::default(),
        limits: LimitsCfg::default(),
        privacy: PrivacyCfg::default(),
        boundaries: Vec::new(),
        routing: RoutingCfg::default(),
        sessions: SessionsCfg::default(),
        paging: None,
        notifications: NotificationsCfg::default(),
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
        transcript_archive: TranscriptArchiveCfg::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                default_bot: Some("b-coord1".into()),
                icon: None,
                env: BTreeMap::from([("NX_PARALLEL".into(), "2".into()), ("VITEST_MAX_WORKERS".into(), "2".into())]),
                archive: None,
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
            limits: LimitsCfg { when_hit: WhenLimited::Move, continue_when_lifted: false, use_expiring_resets: false },
            privacy: PrivacyCfg { level: PrivacyLevel::Strict },
            boundaries: vec![BoundaryCfg {
                name: "authorized".into(),
                accounts: vec!["claude".into()],
                require_commercial: true,
                decisions: Some("none".into()),
                emblems: Some("emoji".into()),
                privacy: Some(PrivacyLevel::NoTelemetry),
                session_link: true,
                send_to_machines: true,
                chrome_profiles: vec!["Work".into()],
                other_chrome_profiles: true,
                share_teams: vec!["Spruce".into()],
            }],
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
                    ..RoutingGroupCfg::default()
                }],
            },
            paging: Some(PagingCfg { enabled: true, provider: PagingProvider::Bark, allow: vec!["bot:nightly".into()], include_note: false, session_link: true }),
            notifications: NotificationsCfg { asks_you: true, through: NotifyThrough::Codealong },
            sessions: SessionsCfg { block_flagged_sessions: false, continue_after_network_error: false, continue_after_sign_in: false, continue_after_restart: false, resume_for_sessions_it_started: false, resume_for_any_session: false, resume_for_pr_news: false, live_replies: true, hibernate_after: 0, keep_done_worktrees: 7, keep_conversations: 30, keep_conversations_for: BTreeMap::from([("codex".into(), 90)]), show_started: false, agent_move: AgentMove::Move, when_bot_signed_out: WhenBotSignedOut::Ask, env: BTreeMap::from([("GOMAXPROCS".into(), "2".into())]) },
            reviews: ReviewsCfg { auto: true, account: "claude".into(), model: "opus".into(), effort: String::new(), other_harness: true, drafts: true, prompt: "Start two subagents.\nThen combine their findings.".into(), start: ReviewStart::Codealong, post: ReviewPost::None, submit: ReviewSubmit::Approve, auto_approve: false, reviewers: Vec::new(), verify: true, verify_account: String::new(), verify_model: String::new(), own: OwnReviewsCfg::default(), team_instructions: String::new(), never_submit: Vec::new() },
            pull_requests: PullRequestsCfg { nudge_by_default: true, nudge_about: NudgeAbout::FeedbackAndChecks, triage_nudges: true, nudge_bots: Vec::new(), rerequest_after_fixes: false, reviews_first: true },
            repos: BTreeMap::from([("github.com/sprucehq/web".to_string(), RepoCfg { reviews: ReviewsPatch { auto: Some(true), account: Some("codex".into()), post: Some(ReviewPost::Draft), own: OwnReviewsPatch { send: Some(false), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() }, pull_requests: PullRequestsPatch { nudge_about: Some(NudgeAbout::Feedback), reviews_first: Some(false), ..PullRequestsPatch::default() } })]),
            queue: QueueCfg { order: vec!["reviews".into(), "needs".into(), "unread".into(), "due".into()], due_within: 2, newest_first: true },
            sounds: SoundsCfg { needs_you: "Tink".into(), your_turn: String::new(), review_requested: "Purr".into(), meeting: "Glass".into(), volume: 35 },
            experimental: ExperimentalCfg { boards: true, voice: true, analytics: true, experiments: true, dashboards: true, glass: false },
            voice: VoiceCfg { locale: "en-GB".into(), send_on_release: true, tell_every: 45, meetings: true, meetings_folder: "~/Meetings".into(), meeting_account: String::new(), meeting_model: "haiku".into(), meeting_lead: 2, meeting_countdown: 10, meeting_calendars_off: vec!["C1".into(), "C2".into()] },
            aside: AsideCfg { enabled: true, exclude: vec![1], command: None },
            browser: BrowserCfg { devtools_mcp: true, allow_own_connections: true, chrome_profiles: vec!["Personal".into()] },
            debug: DebugCfg::default(),
            prices: BTreeMap::new(),
            experiments: BTreeMap::new(),
            transcript_archive: TranscriptArchiveCfg::default(),
        };
        let parsed: Config = toml::from_str(&render(&cfg)).unwrap();

        assert_eq!(parsed, cfg);
    }

    /// The environment `[sessions]` and a project give their sessions stays through a save from
    /// Settings, which writes each project afresh, whether the file had it inline or as a table of
    /// its own; and goes when the settings have none.
    #[test]
    fn saving_the_settings_keeps_the_sessions_env() {
        let text = "scan = [\"~/code\"]\n\n[sessions]\nlive_replies = true\n\n[sessions.env]\nGOMAXPROCS = \"2\"\n\n[[projects]]\nname = \"Northwind\"\nrepos = [\"github.com/northwind/*\"]\nfolders = []\nenv = { NX_PARALLEL = \"2\", VITEST_MAX_WORKERS = \"2\" }\n";
        let cfg = from_text(text).unwrap();
        assert_eq!(cfg.sessions.env, BTreeMap::from([("GOMAXPROCS".to_string(), "2".to_string())]));
        assert_eq!(cfg.projects[0].env.get("VITEST_MAX_WORKERS").map(String::as_str), Some("2"));
        let saved = with_config(text, &cfg).unwrap();
        assert_eq!(from_text(&saved).unwrap(), cfg, "{saved}");
        assert!(saved.contains("env = { NX_PARALLEL = \"2\", VITEST_MAX_WORKERS = \"2\" }"), "{saved}");
        let mut none = cfg.clone();
        none.sessions.env.clear();
        none.projects[0].env.clear();
        let saved = with_config(&saved, &none).unwrap();
        assert!(!saved.contains("env"), "{saved}");
        assert_eq!(from_text(&saved).unwrap(), none);
    }

    #[test]
    fn saving_accounts_keeps_the_rest_of_the_file() {
        let text = render(&Config {
            accounts: vec![AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: Some("claude".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }],
            projects: vec![ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None }],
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
            projects: vec![ProjectCfg { name: "Spruce".into(), repos: vec!["github.com/sprucehq/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None }],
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
    fn the_old_queue_switch_is_ignored_and_drops_out_on_save() {
        for was in [true, false] {
            let old = format!("[experimental]\nqueue = {was}\nvoice = true\n\n[queue]\nnewest_first = true\n");
            let cfg = from_text(&old).unwrap();
            assert!(cfg.queue.newest_first && cfg.experimental.voice);
            let out = with_config(&old, &cfg).unwrap();
            assert!(!out.contains("queue = "), "{out}");
            assert_eq!(from_text(&out).unwrap(), cfg);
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

    fn team() -> codealong_model::teamfile::TeamCfg {
        codealong_model::teamfile::TeamCfg {
            review_instructions: "Check migrations.".into(),
            own_review_instructions: "Mind the tests.".into(),
            never_submit: vec![Verdict::Approve],
            nudge_about: Some(NudgeAbout::Feedback),
            reviews_first: Some(true),
            suggests: RepoCfg {
                reviews: ReviewsPatch { auto: Some(true), post: Some(ReviewPost::Comment), own: OwnReviewsPatch { auto: Some(true), ..OwnReviewsPatch::default() }, ..ReviewsPatch::default() },
                pull_requests: PullRequestsPatch { nudge_by_default: Some(true), nudge_about: None, ..Default::default() },
            },
            suggests_asking: false,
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
        assert_eq!(r.never_submit, vec![Verdict::Approve]);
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
        next.projects.push(ProjectCfg { name: "Codealong".into(), repos: vec!["github.com/codealong/*".into()], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None });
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
    fn transcript_archive_round_trips_and_validates() {
        let text = r#"
scan = ["~/projects"]

[[accounts]]
name = "claude"
harness = "claude"
home = "~/.claude"

[transcript_archive]
idle_minutes = 5
redact = "redact"
include_images = false
include_git_diff = true
max_patch_bytes = 1048576

[[transcript_archive.targets]]
name = "personal-r2"
provider = "s3"
bucket = "my-transcripts"
prefix = "codealong/v1"
endpoint = "https://acct.r2.cloudflarestorage.com"
region = "auto"
auth = "keychain"

[[projects]]
name = "Codealong"
repos = ["github.com/codealong/*"]
folders = []
archive = { target = "personal-r2", exclude_repos = ["github.com/codealong/private"] }
"#;
        let cfg = from_text(text).unwrap();
        assert_eq!(check_transcript_archive(&cfg), Ok(()));
        assert!(transcript_archive_warnings(&cfg).is_empty());
        let saved = with_config(text, &cfg).unwrap();
        assert_eq!(from_text(&saved).unwrap(), cfg);
        let rendered = render(&cfg);
        assert_eq!(from_text(&rendered).unwrap(), cfg);

        // Missing target name fails validation.
        let mut bad = cfg.clone();
        bad.projects[0].archive.as_mut().unwrap().target = "missing".into();
        assert!(check_transcript_archive(&bad).unwrap_err().contains("isn't one of"));

        // Mismatched provider/auth fails validation.
        let mut bad_auth = cfg.clone();
        bad_auth.transcript_archive.targets[0].auth = Some(ArchiveAuth::Gcloud);
        assert!(check_transcript_archive(&bad_auth).unwrap_err().contains("unsupported auth"));

        // Invalid custom redaction regex fails validation.
        let mut bad_re = cfg.clone();
        bad_re.projects[0].archive.as_mut().unwrap().custom_redact_patterns = vec!["[unclosed".into()];
        assert!(check_transcript_archive(&bad_re).unwrap_err().contains("invalid regex"));

        // Whitespace-significant custom redaction regex round-trips verbatim (not trimmed).
        let mut ws_re = cfg.clone();
        ws_re.projects[0].archive.as_mut().unwrap().custom_redact_patterns = vec![" SECRET-[0-9]+ ".into()];
        assert_eq!(check_transcript_archive(&ws_re), Ok(()));
        let ws_saved = with_config(text, &ws_re).unwrap();
        assert_eq!(from_text(&ws_saved).unwrap().projects[0].archive.as_ref().unwrap().custom_redact_patterns, vec![" SECRET-[0-9]+ "]);

        // include_boundary = true emits a warning when a boundary exists.
        let mut boundary_cfg = cfg.clone();
        boundary_cfg.boundaries.push(BoundaryCfg {
            name: "work".into(),
            accounts: vec!["claude".into()],
            ..BoundaryCfg::default()
        });
        boundary_cfg.projects[0].archive.as_mut().unwrap().include_boundary = true;
        assert!(transcript_archive_warnings(&boundary_cfg).iter().any(|w| w.contains("include_boundary")));
    }

    #[test]
    fn legacy_boundary_routing_groups_fold_into_boundaries() {
        let text = "\
[[accounts]]
name = \"claude-work\"
harness = \"claude\"
home = \"~/.claude-work\"

[[accounts]]
name = \"codex-work\"
harness = \"codex\"
home = \"~/.codex-work\"

[[routing.groups]]
name = \"authorized\"
strategy = \"pace\"
boundary = true
decisions = \"jev\"
members = [{ account = \"claude-work\" }, { account = \"codex-work\" }]

[[routing.groups]]
name = \"authorized-claude\"
strategy = \"pace\"
boundary = true
decisions = \"jev\"
members = [{ account = \"claude-work\" }]
";
        let cfg = from_text(text).unwrap();
        assert_eq!(cfg.boundaries.len(), 1);
        assert_eq!(cfg.boundaries[0], BoundaryCfg { name: "authorized".into(), accounts: vec!["claude-work".into(), "codex-work".into()], require_commercial: true, decisions: Some("jev".into()), ..BoundaryCfg::default() });
        assert_eq!(cfg.routing.groups.len(), 2);
        assert_eq!(check_boundaries(&cfg), Ok(()));
        assert_eq!(check_routing_with(&cfg, |_| &[]), Ok(()));
        // Conflicting inner decisions fails closed to "none".
        let conflict = text.replace("decisions = \"jev\"\nmembers = [{ account = \"claude-work\" }]", "decisions = \"none\"\nmembers = [{ account = \"claude-work\" }]");
        let cfg = from_text(&conflict).unwrap();
        assert_eq!(cfg.boundaries[0].decisions.as_deref(), Some("none"));
        // Saving rewrites cleanly to [[boundaries]] without boundary = true on routing groups.
        let saved = with_config(text, &from_text(text).unwrap()).unwrap();
        assert!(saved.contains("[[boundaries]]"), "{saved}");
        assert!(!saved.contains("boundary = true"), "{saved}");
        assert_eq!(from_text(&saved).unwrap(), from_text(text).unwrap());

        // Inline array form `[routing]\ngroups = [{ ... }]` folds and migrates the same way.
        let inline = r#"
[[accounts]]
name = "claude-work"
harness = "claude"
home = "~/.claude-work"

[routing]
groups = [{ name = "work", boundary = true, decisions = "none", members = [{ account = "claude-work" }] }]
"#;
        let parsed = from_text(inline).unwrap();
        assert_eq!(parsed.boundaries, vec![BoundaryCfg { name: "work".into(), accounts: vec!["claude-work".into()], require_commercial: true, decisions: Some("none".into()), ..BoundaryCfg::default() }]);
        let saved_inline = with_config(inline, &parsed).unwrap();
        assert!(saved_inline.contains("[[boundaries]]"), "{saved_inline}");
        assert!(!saved_inline.contains("boundary = true"), "{saved_inline}");
        assert_eq!(from_text(&saved_inline).unwrap(), parsed);

        // A malformed legacy `boundary` or `decisions` type fails `from_text` rather than silently
        // dropping valid legacy boundaries.
        let malformed_boundary = format!("{text}\n[[routing.groups]]\nname = \"bad\"\nboundary = \"true\"\nmembers = [{{ account = \"claude-work\" }}]\n");
        assert!(from_text(&malformed_boundary).is_err());
        let malformed_decisions = format!("{text}\n[[routing.groups]]\nname = \"bad\"\nboundary = true\ndecisions = false\nmembers = [{{ account = \"claude-work\" }}]\n");
        assert!(from_text(&malformed_decisions).is_err());
    }

    #[test]
    fn privacy_level_and_boundary_override_round_trip_in_place() {
        let base = "scan = [\"~/projects\"]\n\n[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = \"~/.claude\"\n";
        assert_eq!(from_text(base).unwrap().privacy.level, PrivacyLevel::Private);

        let strict_text = with_privacy_level(base, PrivacyLevel::Strict).unwrap();
        assert!(strict_text.contains("[privacy]"), "{strict_text}");
        assert_eq!(from_text(&strict_text).unwrap().privacy.level, PrivacyLevel::Strict);

        let mut cfg = from_text(&strict_text).unwrap();
        cfg.boundaries.push(BoundaryCfg { name: "work".into(), accounts: vec!["claude".into()], privacy: Some(PrivacyLevel::NoTelemetry), ..Default::default() });
        let saved = with_config(&strict_text, &cfg).unwrap();
        let parsed = from_text(&saved).unwrap();
        assert_eq!(parsed.privacy.level, PrivacyLevel::Strict);
        assert_eq!(parsed.boundaries[0].privacy, Some(PrivacyLevel::NoTelemetry));

        cfg.boundaries[0].privacy = None;
        let cleared = with_config(&saved, &cfg).unwrap();
        assert!(!cleared.contains("privacy = \"no-telemetry\""), "{cleared}");
        assert_eq!(from_text(&cleared).unwrap().boundaries[0].privacy, None);
    }
}
