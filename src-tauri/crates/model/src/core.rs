//! Core board data types shared across workspace crates: summaries, accounts, notices, pull
//! request cards, automatic review status, and lane lookup (`home`).
//!
//! Field names serialize in camelCase to match `src/types.ts`. Worktrees, sessions, and plan usage
//! go to other devices too, so they live in `codealong-peer-types` (`peer/types/src/model.rs`,
//! which `codealong-peer` re-exports) and are re-exported here; the full desktop `Board` envelope
//! lives in `codealong-engine::model`.

use serde::{Deserialize, Serialize};

pub use codealong_peer_types::model::*;
/// Whose move an open PR is, where its review state doesn't say: GitHub keeps a request for
/// changes until its reviewer approves or dismisses it, whatever comes after (`board::turn_of`).
/// A PR's card tells your other devices of it in this shape, so it's codealong-peer's.
pub use codealong_peer_types::pr::{AskedBy, AskingBot, PrAsked, PrimaryBy, Turn, TurnKind};

/// The app-wide mark: attention wins over unread results, then running sessions.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum LogoStatus {
    Error,
    Needs,
    Unread,
    Working,
    #[default]
    Idle,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub name: String,
    pub lanes: usize,
    pub folder: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub name: String,
    pub lanes: usize,
    pub repos: Vec<RepoSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<ProjectIcon>,
    /// Bare id of this project's default coordinator bot (`ProjectCfg::default_bot`), when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub default_bot: Option<String>,
}

/// A kept picture, or the cached GitHub organization avatar as a data URL.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum ProjectIcon {
    Picture(crate::config_types::ProjectPicture),
    Avatar(String),
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionTarget {
    pub name: String,
    pub accounts: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppNames {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub session_target: Option<SessionTarget>,
    pub terminal: String,
    pub terminal_id: String,
    pub editor: String,
    pub editor_id: String,
    /// The editors installed here, in menu order: the Open in menus list the ones besides
    /// `editor_id`, and a folder opens in one with the target `l|editor|<id>`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub editors: Vec<crate::config_types::Profile>,
    /// The editor a PR's changed file opens in as a diff (editors.rs `diff_editor`): yours when it
    /// can, else the first installed that can; none when none can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_editor: Option<crate::config_types::Profile>,
    /// `[apps] new_terminal`: where a terminal Codealong opens goes.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub new_terminal: crate::config_types::NewTerminal,
    /// `[apps] run_in`: where a session's new terminals and the commands run from it open.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub run_in: crate::config_types::RunIn,
}

/// Readiness of Chrome browser control for an account, shown in Settings › Accounts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChromeState {
    /// Ready for this account's sessions to drive Chrome.
    Ready,
    /// Partially configured or blocked (e.g. profile chosen without extension, or Chrome remote
    /// debugging turned off); an action or setting fixes it.
    NeedsSetup,
    /// Not configured yet (no browser MCP or extension set up on this account).
    NotConfigured,
}

/// One-click setup action Codealong can run from Settings › Accounts to configure Chrome for an
/// account.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ChromeSetupKind {
    /// Opens the extension's Chrome Web Store listing (or `chrome://extensions` when disabled) in
    /// the account's configured Chrome profile.
    InstallExtension,
    /// Opens Chrome to `chrome://inspect/#remote-debugging` so the user can turn on remote
    /// debugging.
    EnableRemoteDebugging,
    /// Adds `chrome-devtools-mcp --autoConnect` to this account's MCP config (and opens remote
    /// debugging in Chrome if it's still off).
    AddChromeMcp,
}

/// What Settings › Accounts shows for an account's Chrome browser automation readiness.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChromeStatus {
    pub state: ChromeState,
    /// Short label for the account card tag (e.g. "Chrome ready", "Remote debugging off",
    /// "Extension not installed").
    pub label: String,
    /// Plain-English explanation shown on the Chrome row and tooltip.
    pub detail: String,
    /// Optional one-click setup action for the account card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub setup: Option<ChromeSetupKind>,
    /// Button label when `setup` is present (e.g. "Set up Chrome", "Enable in Chrome",
    /// "Install extension").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub setup_label: Option<String>,
}

/// A configured account and whether it's ready, for the Accounts dialog.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub name: String,
    #[cfg_attr(feature = "ts-bindings", ts(as = "codealong_peer_types::model::Harness"))]
    pub harness: String,
    pub home: String,
    pub command: Option<String>,
    /// Where its sessions start unless you pick another (config.toml's `start`).
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub start: Option<String>,
    /// Where this account can start a session on this machine (`Adapter::places`), in default-first
    /// order, computed against the real home directory so Settings matches the engine on every OS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub start_places: Option<Vec<codealong_peer_types::api::Place>>,
    /// config.toml's `acp`, `monthly`, `per_token` and `usage_cap`, named as there: Settings saves the
    /// accounts whole, so it hands back what it was given.
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub acp: Option<String>,
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub monthly: Option<f64>,
    #[serde(rename = "per_token")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub per_token: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "usage_cap")]
    pub usage_cap: Option<u8>,
    /// Turned off (config.toml's `disabled`): Codealong starts nothing on it.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub disabled: bool,
    /// config.toml's `chrome_profile`, named as there: the Chrome profile the pages its sessions
    /// make open in.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "chrome_profile")]
    pub chrome_profile: Option<String>,
    /// config.toml's `effort`, named as there: per-account default effort override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub effort: Option<String>,
    /// The effort level the harness's own config file sets (`settings.json`'s `effortLevel`,
    /// `config.toml`'s `model_reasoning_effort`), when read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub native_effort: Option<String>,
    /// The harness's native settings file or folder (`Adapter::settings_path`), shown as a tilde
    /// path in Settings › Accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub settings_path: Option<String>,
    /// Whether Chrome browser automation is configured and ready for this account, or how to set
    /// it up; `None` for harnesses without Chrome browser-control integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub chrome_status: Option<ChromeStatus>,
    /// Its harness records the pages its sessions make (`Adapter::artifact_needles`), so a Chrome
    /// profile set for it has something to open: Settings offers one only then.
    #[serde(default)]
    pub makes_pages: bool,
    /// Its harness can give a new account what you made in this one's folder
    /// (`Adapter::copy_settings`): Settings offers this account to copy from then.
    #[serde(default)]
    pub copies_settings: bool,
    pub folder_exists: bool,
    pub signed_in: bool,
    pub email: Option<String>,
    /// What Settings says of its sign-in in place of the email (`Adapter::sign_in_note`).
    pub sign_in_note: Option<String>,
    /// Its command line's program when it isn't on this Mac (`Adapter::missing_cli`): Settings
    /// offers a session that installs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_cli: Option<String>,
    /// Default mode, model, effort and start place for new sessions on this account
    /// (`account_defaults.rs`), mirrored from the harness's native config and `config.toml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub defaults: Option<AccountDefaults>,
}

/// One selectable default permission mode for an account (`AccountDefaults::modes`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DefaultModeOption {
    pub id: String,
    pub kind: codealong_peer_types::model::ModeKind,
    pub label: String,
    pub detail: String,
    /// Optional icon name when two options share a `ModeKind` (e.g. `"lock"` for Strict alongside
    /// Request review).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub icon: Option<String>,
}

/// One selectable default model for an account (`AccountDefaults::models`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DefaultModelOption {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub detail: Option<String>,
    /// Reasoning effort levels this model supports when restricted (empty means all harness
    /// levels apply, or none when the harness has no levels).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub efforts: Vec<String>,
}

/// Read-only permission mode kept by another program Codealong doesn't write (Cursor desktop app).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SecondaryMode {
    pub surface: String,
    pub kind: codealong_peer_types::model::ModeKind,
    pub label: String,
    pub hint: String,
}

/// Default settings for new sessions on one configured account: default permission mode,
/// default model, default effort, and where new sessions start (`account_defaults.rs`).
/// This machine's own: not sent to other devices.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountDefaults {
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub mode: Option<String>,
    #[serde(default)]
    pub mode_skips: bool,
    #[serde(default)]
    pub modes: Vec<DefaultModeOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub mode_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub secondary_mode: Option<SecondaryMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub model_label: Option<String>,
    #[serde(default)]
    pub models: Vec<DefaultModelOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub model_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub harness_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub native_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub start: Option<codealong_peer_types::api::Place>,
    #[serde(default)]
    pub start_places: Vec<codealong_peer_types::api::Place>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub settings_path: Option<String>,
}

/// One default field changed on an account (`set_account_default`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "field", content = "value", rename_all = "camelCase")]
pub enum AccountDefaultChange {
    Mode(String),
    Model(Option<String>),
    Effort(Option<String>),
    Start(Option<codealong_peer_types::api::Place>),
}

/// Result of saving an account default: the refreshed reading and the file path written.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountDefaultSaved {
    pub defaults: AccountDefaults,
    pub saved_to: String,
}

/// Something in the background that isn't working: a file that doesn't read, GitHub not
/// answering. It's said in the windows until it's put right or you dismiss it. What goes wrong
/// with something you just did is never one of these: the window you did it in says so.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// What it's about (`config`, `github`, `watch`, `todos`, `pr-links`, `previews`,
    /// `reusable`, `held`, `limits`), one of each at most. A window knows one it has dismissed by this
    /// and its title.
    pub key: String,
    /// A few words, for where there's room for no more.
    pub title: String,
    /// The whole of it.
    pub text: String,
    /// When what it tells of ends, where that's known: the hour of a rate limit.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub until: Option<i64>,
    /// The PR (`owner/name#number`) whose review didn't start or wasn't posted, which the notice
    /// offers to try again (autoreview.rs `again`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub review_again: Option<String>,
    /// The account whose sign-in was turned down, which the notice offers to sign in
    /// (`board::signed_out_notices`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<String>,
    /// What a terminal shows that the notice is about, to be drawn as it's laid out: the screen a
    /// start that never made its session waits on (origins.rs `stuck_notices`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
}

/// The lane and session for `key`: prefers the lane where the session lives (`visitor.is_none()`),
/// falling back to any visiting copy.
pub fn home<'a>(lanes: &'a [Lane], key: &str) -> Option<(&'a Lane, &'a Session)> {
    let find = |own: bool| lanes.iter().find_map(|l| l.sessions.iter().find(|s| s.key == key && (!own || s.visitor.is_none())).map(|s| (l, s)));
    find(true).or_else(|| find(false))
}

/// Every session on `lanes` once, with the lane `home` finds it in: where it lives, or where it
/// first visits when it lives on none of them. The ones that live there come first.
pub fn sessions_once(lanes: &[Lane]) -> Vec<(&Session, &Lane)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for lane in lanes {
        for s in lane.sessions.iter().filter(|s| s.visitor.is_none()) {
            if seen.insert(s.key.clone()) {
                out.push((s, lane));
            }
        }
    }
    for lane in lanes {
        for s in lane.sessions.iter().filter(|s| s.visitor.is_some()) {
            if seen.insert(s.key.clone()) {
                out.push((s, lane));
            }
        }
    }
    out
}

/// Why a todo looks done: how sure Jev is, and what showed it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TodoHint {
    pub p: f64,
    pub why: String,
}

/// A question a teammate's agent asked you about a PR (sharing/network/requests.rs), which has the
/// PR wait on you until you answer on it (board/teamasks.rs). Its words are the agent's: a
/// teammate's request, never yours.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamAsk {
    /// The team message that asked, by which Done puts it away.
    pub id: String,
    /// The project whose team it was asked in.
    pub project: String,
    /// The teammate whose agent asked, by name.
    pub from: String,
    /// The bot of theirs that asked, by name; none for a session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub bot: Option<String>,
    pub text: String,
    /// When it reached this machine.
    pub at: i64,
    /// Its questions with answers to pick, where the agent gave them that way: they show as the PR's
    /// (board/asked.rs), and `text` only sums them up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub card: Option<codealong_peer_types::pr::AskCard>,
    /// What your bot that drafts replies makes of it; none without such a bot in its project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub draft: Option<AskDraft>,
}

/// A bot of yours on a teammate's agent's question (`Bot::drafts_replies`): it has the question
/// first, and what it writes is yours to post (sharing/network/drafts.rs).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AskDraft {
    /// The bot, by its id, and its name.
    pub bot: String,
    pub name: String,
    /// The session of its that wrote what's below, whose boundary group keeps it in (boundary.rs
    /// `veil_drafts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub session: Option<String>,
    /// It's at work on it: the question waits on you only once it's done, or has had its time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub holds: bool,
    /// Since when it's been where it is: asked, drafted, or out of time.
    pub at: i64,
    /// The reply it wrote, for you to post on the PR as yours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub text: Option<String>,
    /// What it says to you alone: what it couldn't check, or why there's no reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub note: Option<String>,
}

impl TeamAsk {
    /// It waits on you now, and not on your bot's draft (`AskDraft::holds`).
    pub fn waits(&self) -> bool {
        !self.draft.as_ref().is_some_and(|d| d.holds)
    }

    /// Since when it waits on you: since it was asked, or since your bot was done with it.
    pub fn since(&self) -> i64 {
        self.draft.as_ref().map_or(self.at, |d| d.at.max(self.at))
    }

    /// Who asked, in words: `Sam’s agent`, or `Triage, Sam’s bot`.
    pub fn asker(&self) -> String {
        match &self.bot {
            Some(bot) => format!("{bot}, {}’s bot", self.from),
            None => format!("{}’s agent", self.from),
        }
    }
}

/// A PR in the PRs view, with the worktrees and sessions that worked on it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrItem {
    /// `owner/name#number`.
    pub key: String,
    pub repo_slug: String,
    pub repo: String,
    pub project: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PrState,
    pub author: Option<String>,
    /// You opened it.
    pub mine: bool,
    /// Your review is requested.
    pub review_requested: bool,
    /// Who asked for it, when GitHub says; often not the author.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub requested_by: Option<String>,
    /// When your review was last asked for, when GitHub says: what the review waits on you since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_at: Option<i64>,
    /// Whose reviews it still waits on besides yours (`review_requested`), as its review requests
    /// list them: people by their login, teams by their name. Only an open PR's, and only one the
    /// board reads (github.rs `asked_of_whom`); its card says them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewers_asked: Vec<String>,
    /// What teammates' agents asked you about it and you haven't answered, the longest wait first
    /// (board/teamasks.rs). It waits on you while there's one, whether or not GitHub asks for your
    /// review, and starts no automatic review of its own (`review_requested`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub team_asks: Vec<TeamAsk>,
    /// What it asks you in its description or its discussion, with answers suggested
    /// (board/asked.rs). It says what the PR's review needs of you, and has it wait on you no more
    /// than it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub asked: Option<PrAsked>,
    /// You snoozed your review from Codealong until then (`board::apply_review_snoozes`): it's
    /// out of Review requested, the floating bar's reviews and the mark until the time comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    /// What wakes the PR's snooze early before `snoozed_until`, when snoozed until an event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub snoozed_wake: Option<SnoozeWake>,
    /// Its primary session is told of what happens on it (nudges.rs): turned on for this PR, from
    /// its card or menu or by `codealong pr nudge`, or for every PR of yours by `[pull_requests]
    /// nudge_by_default` unless turned off for this one. Said only while it's open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nudge: bool,
    /// The nudge is on through `[pull_requests] nudge_by_default`, not turned on for this PR.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nudge_by_default: bool,
    /// Watched, from its card or by `codealong pr watch`: its nudge tells of everything, whatever
    /// `[pull_requests] nudge_about` says (nudges.rs `about_of`), and wakes its primary session for
    /// it. Starting a watch picks that session as the PR's primary, and it's said only while one
    /// picked is: archived, a session isn't listed and the next takes over, which never asked to
    /// watch. Said after it ended too, so that its ending is told.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watched: bool,
    /// Your review of it goes ahead of the sessions that need you in what waits on you, as
    /// `[pull_requests] reviews_first` goes for its repo (config.rs `pull_requests_for`). Said only
    /// while it's on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_first: bool,
    /// It's yours, GitHub would merge it now and you may (`PrRaw::writes`), and nothing else
    /// brings it to you: no session of it is at work, and its primary session doesn't wait on you
    /// with Merge and done on its strip. board.rs `pr_item` says whether it's yours to merge, and
    /// `merge_waits` keeps it only for the rest. It waits on you to merge it as a review does, until you
    /// merge it or snooze it (`snoozed_until`). Said only while that's so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_to_merge: bool,
    /// Its primary session did none of the PR's work itself (board.rs `pr_item`): it took the PR
    /// over from a helper it started, or was picked, by hand, by a watch, or as the copy a primary
    /// was resumed as. It's told of what happens on the PR, but the PR isn't its work: merging it
    /// doesn't make that session done, nor finished, its own work elsewhere isn't the PR's, and
    /// Codealong's review of a PR of yours isn't handed to it. Said only while that's so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taken_over: bool,
    /// The session that's the PR's own, of `sessions`, by key: the one picked as its primary,
    /// else the one that pushed to its branch most, the one that opened it winning a tie, else
    /// the one that started first (board.rs `pr_primary`). Only it is nudged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub primary: Option<String>,
    /// Why `primary` is the one it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub primary_by: Option<PrimaryBy>,
    pub head: String,
    pub base: Option<String>,
    pub checks: Checks,
    pub merge: Merge,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub created_at: i64,
    pub updated_at: i64,
    pub merged_at: Option<i64>,
    pub closed_at: Option<i64>,
    /// Worktrees that hold the PR: the ones whose heading in Sessions shows it.
    pub lanes: Vec<String>,
    /// The sessions that worked on the PR, each with the worktree it's listed under: archived
    /// ones too, which are never its primary (board.rs `pr_primary`).
    pub sessions: Vec<PrSession>,
    /// The commit its branch is at, when GitHub says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub head_oid: Option<String>,
    /// Which harness wrote the PR when its head commit or description says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authored_by: Option<Harness>,
    /// Its labels on GitHub, in the order of their names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<PrLabel>,
    /// Where Codealong's own review of it stands, once it's had one (autoreview.rs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub auto_review: Option<AutoReview>,
    /// The review you last submitted on it, once you have (github.rs `last_review_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub last_review: Option<LastReview>,
    /// It's approved only by approvals of an earlier commit (github.rs `stale_approval_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub stale_approval: Option<StaleApproval>,
    /// Whose move it is, where that says more than its review state (`board::turn_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub turn: Option<Turn>,
    /// How far it has gone toward production, once merged in a repo that records its deploys on
    /// GitHub (deploys.rs). None for any other PR, and while the commits that tell aren't here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub deploy: Option<PrDeploy>,
    /// What this machine's automatic reviews of it come to (autoreview.rs `shared_review`), as its
    /// feed tells your other machines (peerfeed.rs), which weigh it as this one does.
    #[serde(skip)]
    pub shared_review: codealong_peer_types::pr::SharedReview,
}

/// How far a merged PR has gone toward production (deploys.rs `deploy_of`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrDeploy {
    pub state: DeployState,
    /// The environment, as its repo names it: `production`, `Production – web`.
    pub environment: String,
    /// When it went live: when the first deployment that had it succeeded, where that's known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub at: Option<i64>,
    /// What the deployment that has it said last (`Deploying: Migrations`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub says: Option<String>,
    /// Where that deployment can be followed, such as the run that deploys it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub url: Option<String>,
}

/// Where a merged PR is: in no deployment yet (waiting), in one on its way (deploying), in one
/// that succeeded (deployed), or in none that succeeded and the latest that has it failed.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum DeployState {
    Waiting,
    Deploying,
    Deployed,
    Failed,
}

/// The review you last submitted on a PR, as GitHub has it (`viewerLatestReview`, which leaves a
/// draft out): what it said and the commit it was of, which tells a PR whose review is asked of
/// you again after you gave it from one you've reviewed as it is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LastReview {
    pub state: LastReviewState,
    /// The commit it was of; none where GitHub doesn't say.
    pub commit: Option<String>,
    pub at: Option<i64>,
    /// It has text of your own, not an agent's review sent as yours: an approval without says
    /// nothing of what the PR asks you (board/asked.rs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub words: bool,
}

/// What your last review of a PR said. One GitHub dismissed (by hand, or by new commits where the
/// repo dismisses stale approvals) no longer says which it was.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum LastReviewState {
    Approved,
    Changes,
    Commented,
    Dismissed,
}

impl From<crate::config_types::Verdict> for LastReviewState {
    fn from(v: crate::config_types::Verdict) -> Self {
        match v {
            crate::config_types::Verdict::Approve => LastReviewState::Approved,
            crate::config_types::Verdict::RequestChanges => LastReviewState::Changes,
            crate::config_types::Verdict::Comment => LastReviewState::Commented,
        }
    }
}

/// Where a round of Codealong's automatic review of a PR stands (autoreview.rs).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ReviewStage {
    /// Its commit is to be reviewed, and no session has started on it yet: it's waiting for its
    /// branch to hold still, or for another review to finish. Only ever shown, never kept.
    Queued,
    /// Its session is reviewing it.
    Reviewing,
    /// Reviewed, and posted on the PR as a comment.
    Posted,
    /// Reviewed, and put in a draft review on your account, for you to finish.
    Drafted,
    /// Reviewed, and left in its session: config.toml says not to post.
    Kept,
    /// Its agent said it couldn't review it.
    Skipped,
    /// It didn't get done.
    Failed,
}

/// Codealong's automatic review of a PR, for its card: the latest round.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AutoReview {
    pub stage: ReviewStage,
    /// The commit it reviews, as GitHub names it.
    pub head: String,
    /// The reviewer's part in it, with its session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ReviewPart>,
    /// When the round began, or ended once it has.
    pub at: i64,
    /// The latest review it posted, by its link: this round's, else an earlier one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Why it was skipped or didn't get done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// A provider flagged a conversation that reviewed the PR, or its primary session: who, since
    /// when, and who reviews it instead, or that this PR's reviews are paused and what ends that
    /// (autoreview/flags.rs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flagged: Option<String>,
    /// How many rounds the PR has had, this one with them.
    pub rounds: usize,
    /// The PR has new commits since this round's: another follows while it waits on your review.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub behind: bool,
    /// Its review of the PR's commit isn't done yet, so the PR is held out of what waits on you
    /// (`PrItem::waits_on_review`) until it is: you review it once the agent has.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds: bool,
    /// It's a review of a PR of yours (`[reviews.own]`), which goes back to the session that
    /// opened it rather than to GitHub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// The session this round's review was sent to, and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<i64>,
    /// The session it goes back to, which can be sent it now: it runs here and doesn't wait on
    /// you, for the Review tab's Send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sendable: Option<String>,
    /// What this round's agent would do with the PR, which its windows suggest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggests: Option<crate::config_types::Verdict>,
    /// The commit the agent's latest written review approved, when that review approves someone
    /// else's PR that still waits on your review (`autoreview::wants`): what's asked of you is a
    /// sign-off once it's of the PR's commit (prStatus.ts `agentApproves`), and one of an earlier
    /// commit says what the agent made of it while the commits since are reviewed, which hold the
    /// PR out of what waits on you as any new commits do (autoreview.rs `apply`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approves: Option<String>,
    /// What its review was submitted as yours as (`[reviews] submit`), and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<crate::config_types::Verdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_at: Option<i64>,
    /// The machine whose review this is, when it's another of yours: your machines review a PR
    /// on one of them (autoreview.rs `reviewer_of`), and the others show its round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// The sessions its earlier rounds asked that no round goes to again, another having the
    /// reviewer's place since (autoreview.rs `Tracked::replaced`): they're done with
    /// (reviewdone.rs). The engine's own, which no window is sent.
    #[serde(skip)]
    pub replaced: Vec<String>,
}

/// Where the reviewer's part in a round stands (autoreview.rs).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum PartState {
    /// Its session is reviewing.
    Reviewing,
    /// Its review is written.
    Done,
    /// Its agent said it couldn't review it.
    Skipped,
    /// It didn't get done.
    Failed,
}

/// The reviewer's part in a round, for a PR's card.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReviewPart {
    /// The reviewer, by its account and model (`claude opus`), or `auto`.
    pub who: String,
    /// Its session, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub state: PartState,
    /// Why it was skipped or didn't get done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl PrItem {
    /// The teammates' agents' questions that wait on you now, the longest wait first: not one your
    /// bot is still drafting a reply to.
    pub fn questions(&self) -> impl Iterator<Item = &TeamAsk> {
        self.team_asks.iter().filter(|a| a.waits())
    }

    /// Something is asked of you on it: your review, or an answer to a teammate's agent.
    pub fn asks_you(&self) -> bool {
        self.review_requested || self.questions().next().is_some()
    }

    /// It's open, your review is asked for, you haven't snoozed it, and Codealong's agent isn't
    /// still reviewing it (`AutoReview::holds`): what the floating bar lists and the mark says
    /// needs you. So does one a teammate's agent asked you about, which no review of an agent's
    /// answers, so none holds it.
    pub fn waits_on_review(&self) -> bool {
        let held = self.questions().next().is_none() && self.auto_review.as_ref().is_some_and(|a| a.holds);
        self.asks_you() && self.state.is_open() && self.snoozed_until.is_none() && !held
    }

    /// Since when it waits on you: the latest thing asked of you on it, your review or a teammate's
    /// agent's question, else its last update. A question asked after you dealt with the PR moves
    /// it on, so the queue, which keeps out what you dealt with until then, has it back.
    pub fn waits_since(&self) -> i64 {
        self.requested_at.into_iter().chain(self.questions().map(TeamAsk::since)).max().unwrap_or(self.updated_at)
    }

    /// It waits on you to merge it (`waits_to_merge`), and you haven't snoozed it: the floating
    /// bar lists it in its own pill and the queue goes to it in its own kind (`merges`).
    pub fn waits_on_merge(&self) -> bool {
        self.waits_to_merge && self.state.is_open() && self.snoozed_until.is_none()
    }
}

/// A session that worked on a PR, or a main conversation / bot whose helper did.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrSession {
    pub key: String,
    /// The lane it's listed under: its own, or the worktree it made or worked in.
    pub lane: String,
    /// How often its records show it pushed to the PR's branch before the PR ended.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub pushes: u32,
    /// One on another of your machines is the PR's primary session there, which that machine's
    /// nudges tell, and this is why (peerfeed.rs `pr_sessions_for_windows`). This machine's own is
    /// the PR's `primary`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub primary: Option<PrimaryBy>,
    /// Associated only because a helper of this session worked on the PR (not on its branch,
    /// pushing, opening, or linked by hand). Keeps the main conversation / bot visible on the PR
    /// and vice versa without making the PR look worked on, blocking merge waits or nudges, or
    /// marking the parent finished when the PR merges.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub via_helper: bool,
}
