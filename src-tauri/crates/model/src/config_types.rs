//! Pure configuration data types shared between `model` (layer 0) and `config` (layer 1).
//!
//! Holding these serde structs and enums here keeps `model` free of any dependency on `config`'s
//! file I/O, TOML editing, validation, or harnesses. `config` re-exports everything from here so
//! callers continue to write `config::*`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{anyhow, Result};
use codealong_sys::util::expand;
use serde::{Deserialize, Serialize};

pub use crate::transcript_archive::{
    ArchiveAction, ArchiveAuth, ArchiveOverview, ArchiveProjectStatus, ArchiveProvider, ArchiveRunSummary, ArchiveSessionResult, ArchiveTargetCfg, ArchiveTargetStatus, ProjectArchiveCfg, RedactMode, TranscriptArchiveCfg,
};

/// How strictly Codealong checks each account's provider and local privacy settings (`[privacy]
/// level`, or per-boundary `privacy` on `[[boundaries]]`). Levels are ordered from least to most
/// restrictive so a check required at `level` applies whenever `check.level <= effective_level`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum PrivacyLevel {
    /// Don't flag privacy settings in the usage bar.
    Off,
    /// Only check that providers don't train models on your work (and don't auto-share sessions).
    NoTraining,
    /// No model training, error/crash reports, feedback/survey prompts, session sharing, or
    /// zero-side-effect telemetry (keeps Claude Code Remote Control and feature flags working).
    #[default]
    Private,
    /// Everything in `private` plus disable all usage telemetry (in Claude Code, this also
    /// disables live feature flags and Remote Control).
    NoTelemetry,
    /// Cut off all non-essential background traffic: feature flags, update checks, and
    /// non-essential services.
    Strict,
}

impl PrivacyLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            PrivacyLevel::Off => "off",
            PrivacyLevel::NoTraining => "no-training",
            PrivacyLevel::Private => "private",
            PrivacyLevel::NoTelemetry => "no-telemetry",
            PrivacyLevel::Strict => "strict",
        }
    }
}

/// Account privacy checks (`[privacy]` in config.toml).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct PrivacyCfg {
    #[serde(default)]
    pub level: PrivacyLevel,
}

impl Default for PrivacyCfg {
    fn default() -> Self {
        PrivacyCfg { level: PrivacyLevel::Private }
    }
}

/// Where this machine stands for the automations your machines share (PR reviews, `RunsOn::One`
/// schedules): a first choice runs them whenever it can (unless strained while another isn't), a
/// backup runs them when no first choice can or a first choice is strained, and `never` never runs
/// them locally while still letting linked machines review the PRs its sessions open
/// (`SharedReview::owner`).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "Rank"))]
#[serde(rename_all = "lowercase")]
pub enum AutomationsRank {
    #[default]
    First,
    Backup,
    Never,
}

impl AutomationsRank {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Backup => "backup",
            Self::Never => "never",
        }
    }

    /// Whether this machine may run shared automations locally.
    pub fn runs_locally(self) -> bool {
        !matches!(self, Self::Never)
    }

    /// Wire representation on `codealong_peer::feed::DeviceInfo`: older peers only know `First`
    /// and `Backup`, so `Never` goes as `(Rank::Backup, offload_only: true)` alongside
    /// `would: false` / `able: false`.
    pub fn to_wire(self) -> (codealong_peer_types::model::Rank, bool) {
        match self {
            Self::First => (codealong_peer_types::model::Rank::First, false),
            Self::Backup => (codealong_peer_types::model::Rank::Backup, false),
            Self::Never => (codealong_peer_types::model::Rank::Backup, true),
        }
    }

    pub fn from_wire(shares: codealong_peer_types::model::Rank, offload_only: bool) -> Self {
        if offload_only {
            return Self::Never;
        }
        match shares {
            codealong_peer_types::model::Rank::First => Self::First,
            codealong_peer_types::model::Rank::Backup => Self::Backup,
        }
    }
}

fn yes() -> bool {
    true
}

/// What a review of a PR says: approved, a comment, or changes asked for. A comment or a request
/// for changes needs something written; an approval's text is optional.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Approve,
    Comment,
    RequestChanges,
}

/// A verdict as other devices are told it (codealong-peer's `pr::Verdict`), and back.
impl From<Verdict> for codealong_peer_types::pr::Verdict {
    fn from(v: Verdict) -> Self {
        match v {
            Verdict::Approve => codealong_peer_types::pr::Verdict::Approve,
            Verdict::Comment => codealong_peer_types::pr::Verdict::Comment,
            Verdict::RequestChanges => codealong_peer_types::pr::Verdict::RequestChanges,
        }
    }
}

impl From<codealong_peer_types::pr::Verdict> for Verdict {
    fn from(v: codealong_peer_types::pr::Verdict) -> Self {
        match v {
            codealong_peer_types::pr::Verdict::Approve => Verdict::Approve,
            codealong_peer_types::pr::Verdict::Comment => Verdict::Comment,
            codealong_peer_types::pr::Verdict::RequestChanges => Verdict::RequestChanges,
        }
    }
}

impl Verdict {
    /// What was done, for a message: "approve" in "Couldn't approve #12".
    pub fn verb(self) -> &'static str {
        match self {
            Verdict::Approve => "approve",
            Verdict::Comment => "comment on",
            Verdict::RequestChanges => "request changes on",
        }
    }
}


#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct AppearanceCfg {
    #[serde(default)]
    pub theme: Theme,
    /// How big the board's windows draw, in percent; ⌘= and ⌘- step it (zoom.rs).
    #[serde(default = "default_zoom")]
    pub zoom: u32,
    /// Glass (glass.rs): the main window and the project windows show what's behind them through
    /// macOS's own material, Liquid Glass from macOS 26 and the sidebar's vibrancy before it, with
    /// what was gray in them see-through over it. On by default on macOS, the only OS that has it.
    #[serde(default = "default_glass")]
    pub glass: bool,
    /// Keyboard shortcuts show beside the buttons and rows they work, and in the lines that say
    /// them, all the time: on by default. Off, they show while ⌘ or ⌃ is held (src/keysShown.ts),
    /// and tooltips and menus say them either way.
    #[serde(default = "default_show_keys")]
    pub show_keys: bool,
    /// How tool calls and intermediate work appear in a session's conversation (`src/toolDisplay.ts`,
    /// `src/turnFolds.ts`): folded into a "Worked for …" line per finished turn by default, compact
    /// 1-line tool summaries, detailed tool lines, or zen (prompts and final replies only).
    #[serde(default)]
    pub tools: ToolDisplay,
}

impl Default for AppearanceCfg {
    fn default() -> Self {
        AppearanceCfg { theme: Theme::default(), zoom: default_zoom(), glass: default_glass(), show_keys: default_show_keys(), tools: ToolDisplay::default() }
    }
}

/// How tool calls appear in a session's conversation (`[appearance] tools`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ToolDisplay {
    /// Finished turns collapse their tool calls and intermediate replies into one expandable line.
    #[default]
    Folded,
    /// Consecutive tool calls collapse into one summary line each; intermediate replies stay visible.
    Compact,
    /// Individual tool lines, folding runs of three or more while keeping the latest call in view.
    Detailed,
    /// Prompts and final replies only; approvals, questions, errors, artifacts and sent files stay.
    Zen,
}

impl ToolDisplay {
    pub fn as_str(self) -> &'static str {
        match self {
            ToolDisplay::Folded => "folded",
            ToolDisplay::Compact => "compact",
            ToolDisplay::Detailed => "detailed",
            ToolDisplay::Zen => "zen",
        }
    }
}

/// Light or dark. `System` follows macOS, and changes when macOS does.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
}

/// Keys show all the time unless config.toml turns them off.
pub fn default_show_keys() -> bool {
    true
}

/// Glass is on unless config.toml turns it off, on macOS; elsewhere there's none to turn on.
pub fn default_glass() -> bool {
    codealong_sys::os::is_macos()
}

pub fn default_zoom() -> u32 {
    crate::zoom_scale::ACTUAL
}

/// Your PRs (nudges.rs). A PR's own switch, on its card, its menu or `codealong pr nudge`, wins
/// over this either way.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct PullRequestsCfg {
    /// Every open PR of yours tells its primary session (board.rs `pr_primary`) what happens on
    /// it. Off, a PR tells nobody until turned on for it.
    #[serde(default)]
    pub nudge_by_default: bool,
    /// What a PR whose nudge is on tells its session about.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub nudge_about: NudgeAbout,
    /// Run a read-only side-fork triage helper (nudges/triage.rs) before notifying or waking a
    /// PR's primary session on PR nudges and automatic own-PR review handbacks.
    #[serde(default = "yes")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub triage_nudges: bool,
    /// Bot logins allowed to trigger PR nudges (empty ignores all bots; `"*"` allows every bot).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub nudge_bots: Vec<String>,
    /// On a PR of yours whose reviewer asked for changes, ask them to review it again once
    /// commits came after their last word, nobody said so on it, and it's been quiet a while
    /// (rerequest.rs): GitHub tells a reviewer of a request, not of a push. It acts as you, so
    /// it's off until you turn it on.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub rerequest_after_fixes: bool,
    /// A PR waiting on your review goes ahead of everything else in what waits on you (src/queue.ts
    /// `byPlace`), in the notch, the waiting window and the quick panel's list. Off, reviews come
    /// where `[queue] order` puts them. A repo's team can turn it on for everyone (teamfile.rs),
    /// and your table for a repo wins over both.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub reviews_first: bool,
}

impl Default for PullRequestsCfg {
    fn default() -> Self {
        PullRequestsCfg { nudge_by_default: false, nudge_about: NudgeAbout::Everything, triage_nudges: true, nudge_bots: Vec::new(), rerequest_after_fixes: false, reviews_first: false }
    }
}

/// What a nudge tells a PR's session about (nudges.rs `NudgeAbout::keep`). `everything`: reviews,
/// comments, an approval, a merge or close, failing checks, and a branch that came to conflict
/// with its base. `feedback`: only what asks for work: comments, and reviews that ask for changes
/// or say something, never an approval, a merge or a close. `feedback-and-checks`: that, failing
/// checks and conflicts. `feedback-and-merges` and `feedback-checks-and-merges`: one of those, and
/// a merge, so the session can wrap its work up; still never an approval or a close.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum NudgeAbout {
    #[default]
    Everything,
    Feedback,
    FeedbackAndChecks,
    FeedbackAndMerges,
    FeedbackChecksAndMerges,
}

impl NudgeAbout {
    pub fn as_str(self) -> &'static str {
        match self {
            NudgeAbout::Everything => "everything",
            NudgeAbout::Feedback => "feedback",
            NudgeAbout::FeedbackAndChecks => "feedback-and-checks",
            NudgeAbout::FeedbackAndMerges => "feedback-and-merges",
            NudgeAbout::FeedbackChecksAndMerges => "feedback-checks-and-merges",
        }
    }

    /// It tells of failing checks and conflicts.
    pub fn checks(self) -> bool {
        matches!(self, NudgeAbout::Everything | NudgeAbout::FeedbackAndChecks | NudgeAbout::FeedbackChecksAndMerges)
    }

    /// It tells of a merge.
    pub fn merges(self) -> bool {
        matches!(self, NudgeAbout::Everything | NudgeAbout::FeedbackAndMerges | NudgeAbout::FeedbackChecksAndMerges)
    }
}

/// `[pull_requests]` for one repo, key by key.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct PullRequestsPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_by_default: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_about: Option<NudgeAbout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triage_nudges: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_bots: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerequest_after_fixes: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviews_first: Option<bool>,
}

impl PullRequestsPatch {
    pub fn is_empty(&self) -> bool {
        *self == PullRequestsPatch::default()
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub account: String,
    /// The model they start on, as a start's `--model` takes it; empty for the account's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub model: String,
    /// The effort they start at, as a start's `--effort` takes it; empty for the account's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub effort: String,
    /// Prefer an account of another harness than the PR's author when Auto or a routing group picks
    /// the reviewer and a session here or a trailer on the PR says which harness wrote it.
    #[serde(default = "yes")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub other_harness: bool,
    /// Review someone else's draft too when it asks for your review, not only once it's ready
    /// for review. Being assigned to a draft doesn't ask for your review (`PrRaw::assigned_review`).
    #[serde(default = "yes")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub drafts: bool,
    /// What the reviewer is told to do, in place of Codealong's own instructions
    /// (autoreview.rs `INSTRUCTIONS`): what to look for and how, and whether to start subagents
    /// of its own. Empty for Codealong's. Which PR, where it's written out, that nothing is to
    /// change and how the last message is laid out are said either way.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub prompt: String,
    /// Where review sessions start, of your own pull requests too and with Review with…: never
    /// in a terminal unless this says so.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub start: ReviewStart,
    /// Where each review goes once it's done.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub post: ReviewPost,
    /// Which of the agents' verdicts are submitted as your review once its review is posted.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub verify: bool,
    /// Account or routing group for the verifier pass; empty picks a fast account that supports
    /// read-only side runs.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub verify_account: String,
    /// Model for the verifier pass; empty uses the verifier account's default.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub verify_model: String,
    /// Your own pull requests, `[reviews.own]`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub own: OwnReviewsCfg,
    /// What a repo's team adds to the reviewer's instructions for its pull requests
    /// (`.codealong/config.toml`, teamfile.rs), put in by `reviews_for`; never in config.toml.
    #[serde(skip)]
    pub team_instructions: String,
    /// The verdicts a repo's team never has submitted as anyone's review, whatever `submit` says
    /// (`reviews_for`); never in config.toml.
    #[serde(skip)]
    pub never_submit: Vec<Verdict>,
}

impl Default for ReviewsCfg {
    fn default() -> Self {
        ReviewsCfg { auto: false, account: String::new(), model: String::new(), effort: String::new(), other_harness: true, drafts: true, prompt: String::new(), start: ReviewStart::NoTerminal, post: ReviewPost::Draft, submit: ReviewSubmit::Never, auto_approve: false, reviewers: Vec::new(), verify: true, verify_account: String::new(), verify_model: String::new(), own: OwnReviewsCfg::default(), team_instructions: String::new(), never_submit: Vec::new() }
    }
}

pub fn default_own_max_rounds() -> u32 {
    3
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub account: String,
    /// The model they start on; empty for the account's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub model: String,
    /// The effort they start at; empty for the account's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub effort: String,
    /// Prefer an account of another harness than the PR's author when Auto or a routing group picks
    /// the reviewer.
    #[serde(default = "yes")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub other_harness: bool,
    /// What the reviewer is told to do, as `[reviews] prompt` is; empty for Codealong's own.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub prompt: String,
    /// Send each review to the PR's primary session, once it runs here and doesn't wait on
    /// you; else it's kept here, to send from the PR's Review tab.
    #[serde(default = "yes")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub send: bool,
    /// Also hand back `Verdict: comment` reviews automatically. Off by default: only reviews that
    /// request changes (or leave no verdict line) interrupt the primary session; comment-only
    /// reviews stay in the Reviews tab to send by hand.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub send_comments: bool,
    /// Maximum automatic own-PR review rounds per PR before stopping (0 for unlimited; manual
    /// reviews still run). Keeps review→fix→re-review loops bounded.
    #[serde(default = "default_own_max_rounds")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub max_rounds: u32,
    /// Review your draft PRs too, not only the ones ready for review. Other people's drafts go by
    /// `[reviews] drafts`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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


/// The decision models Codealong asks narrow questions of (decisions.rs), feature by feature, and
/// the one a request goes to when nothing chose another for it. Every feature is off until you
/// turn it on; each provider's API key lives in the login keychain, not here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct DecisionsCfg {
    /// The model whatever names none goes to: a project without `decisions`, a session outside
    /// any boundary group. A name from `models` (Jev, `jev`, is always there), or `none`.
    #[serde(default = "default_decider")]
    pub default: String,
    /// The quick panel suggests where what you type goes, warns about work already under way and
    /// suggests a model for it.
    #[serde(default)]
    pub quick_panel: bool,
    /// Reads how each session's turn ended: a question for you, stuck or just slow, how far the
    /// work landed, whether it's finished, how risky a waiting command looks.
    #[serde(default)]
    pub sessions: bool,
    /// Links new sessions to the todo they're for, says when a todo looks done, and suggests a
    /// new todo's project, labels and what it waits on.
    #[serde(default)]
    pub todos: bool,
    /// Marks the review comments on a pull request that ask for a change.
    #[serde(default)]
    pub pull_requests: bool,
    /// Reads what each prompt you typed did with what its agent had last said: set out new work,
    /// agreed, steered, redirected or asked (stance.rs). It does nothing until `[experimental]
    /// analytics` is on.
    #[serde(default)]
    pub prompts: bool,
    /// The models a project, a boundary group or `default` can name, `[[decisions.models]]`. Jev
    /// is there without one, as `jev` on `jev-preview` (`decisions::models`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<DecisionModelCfg>,
}

impl Default for DecisionsCfg {
    fn default() -> Self {
        DecisionsCfg { default: default_decider(), quick_panel: false, sessions: false, todos: false, pull_requests: false, prompts: false, models: Vec::new() }
    }
}

impl DecisionsCfg {
    pub fn any(&self) -> bool {
        self.quick_panel || self.sessions || self.todos || self.pull_requests || self.prompts
    }
}

/// A decision model, `[[decisions.models]]`: a provider's model under a name of your own, which
/// `[decisions] default`, a project's `decisions` and a boundary group's name it by.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct DecisionModelCfg {
    pub name: String,
    /// Who answers: `typesafe`, `openai` or `gemini` (`decisions::PROVIDERS`).
    pub provider: String,
    /// The provider's model: `jev-preview`, `gpt-6-luna`, `gemini-decision-1`.
    pub model: String,
    /// The model a request goes on to when this one fails for now (rate limited, overloaded,
    /// unreachable), for what goes by `[decisions] default` only: what a project or boundary
    /// group chose goes to that model or nowhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
}

/// `[decisions] default` unless set: Jev.
pub fn default_decider() -> String {
    "jev".to_string()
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
    /// Exchange read-only copies of dashboards with other opted-in computers.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub sync_dashboards: bool,
    /// The TCP port Codealong listens on, on this device's tailnet address only.
    #[serde(default = "default_devices_port")]
    pub port: u16,
    /// Where this machine stands for the automations your machines share, so that one of them
    /// runs each (a review of a PR that asks for yours or of one of yours, autoreview.rs
    /// `reviewer_of`, or a `RunsOn::One` schedule): a backup runs one when no first choice can or
    /// a first choice is strained; `never` never runs them locally while still letting linked
    /// machines review the PRs its sessions open.
    #[serde(default)]
    pub automations: AutomationsRank,
    // Merge personal todo lists between opted-in linked computers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub sync_todos: bool,
}

impl Default for DevicesCfg {
    fn default() -> Self {
        DevicesCfg { enabled: false, name: String::new(), tailscale: true, iroh: true, remote_control: false, in_bar: true, sync_todos: false, sync_dashboards: false, port: default_devices_port(), automations: AutomationsRank::First }
    }
}

pub const DEFAULT_DEVICES_PORT: u16 = 47471;

fn default_devices_port() -> u16 {
    DEFAULT_DEVICES_PORT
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
    /// message, with that message, which tells it it had stopped (send/wake.rs `wakes`), and the sender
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
    /// The worktree made for a session stays this many days after you mark the session done, so
    /// a session that comes back finds it as it was, before the server removes it where nothing
    /// in it would be lost (worktree_sweep.rs). 0 removes it as the session is done. A background
    /// job's record stays as long once it has finished and its session is done (job_sweep.rs).
    #[serde(default = "keep_done_worktrees")]
    pub keep_done_worktrees: u32,
    /// Days a session's conversation is kept after it was last active, on this machine, before it's
    /// deleted from its harness for good (retention.rs). 0, the default, leaves it to each harness;
    /// otherwise at least `MIN_KEEP_CONVERSATIONS`, as far back as the board goes.
    #[serde(default)]
    pub keep_conversations: u32,
    /// The same for one account, by its name, over `keep_conversations`; 0 leaves that account to
    /// its harness.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keep_conversations_for: BTreeMap<String, u32>,
    /// A session the quick panel starts where nothing of its own opens (in the background, in
    /// Codealong) is shown in the main window as it starts (src/newSession.ts). Off until turned on.
    #[serde(default)]
    pub show_started: bool,
    /// What Codealong does when an agent asks to move its own session (`config/sessions.rs`).
    #[serde(default)]
    pub agent_move: AgentMove,
    /// What a bot does whose session stopped because its account is signed out (bots/switch.rs).
    #[serde(default)]
    pub when_bot_signed_out: WhenBotSignedOut,
    /// Environment variables for every session Codealong starts or resumes on a command line,
    /// `[sessions.env]`: in the shell a terminal or tmux start types into, and, for Claude Code's
    /// background service (whose jobs keep the service's own environment), as `--settings`'
    /// `env`. A project's `env` goes over it, name by name (session_env.rs). Sessions in an app,
    /// or run by Codealong itself, keep their own. Names are shell variable names; Codealong's own
    /// (`CODEALONG_…`) can't be set.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

/// What Codealong does when an agent asks to move its own session to another account
/// (`codealong session handoff me --to <account>` or `--mcp <service>`): `ask` (default) waits
/// for you to confirm in the session before moving; `move` moves it once its turn ends, unless
/// moving would escalate permissions, which always asks you first.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum AgentMove {
    #[default]
    Ask,
    Move,
}

impl AgentMove {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentMove::Ask => "ask",
            AgentMove::Move => "move",
        }
    }
}

/// What a bot does whose session stopped because its account is signed out, when another account
/// of its routing group has room: `move` (default) moves it there by itself, and it carries on,
/// asking you first only where the only move there is needs it (another harness, or one that skips
/// permission prompts its session has); `ask` always asks you, as at a usage limit.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum WhenBotSignedOut {
    #[default]
    Move,
    Ask,
}

impl WhenBotSignedOut {
    pub fn as_str(self) -> &'static str {
        match self {
            WhenBotSignedOut::Move => "move",
            WhenBotSignedOut::Ask => "ask",
        }
    }
}

impl SessionsCfg {
    /// The days `account`'s conversations are kept, or None where its harness is left to it.
    pub fn keeps_for(&self, account: &str) -> Option<u32> {
        let days = self.keep_conversations_for.get(account).copied().unwrap_or(self.keep_conversations);
        (days > 0).then_some(days)
    }

    pub fn blocks(&self, session: &codealong_peer_types::model::Session) -> bool {
        self.block_flagged_sessions && session.flagged
    }
}

impl Default for SessionsCfg {
    fn default() -> Self {
        SessionsCfg { block_flagged_sessions: true, continue_after_network_error: true, continue_after_sign_in: true, continue_after_restart: true, resume_for_sessions_it_started: true, resume_for_any_session: true, resume_for_pr_news: true, live_replies: false, hibernate_after: 0, keep_done_worktrees: keep_done_worktrees(), keep_conversations: 0, keep_conversations_for: BTreeMap::new(), show_started: false, agent_move: AgentMove::default(), when_bot_signed_out: WhenBotSignedOut::default(), env: BTreeMap::new() }
    }
}

/// The fewest days `[sessions] keep_conversations` may say: the board lists sessions active in the
/// last 14 days, and none it lists is deleted from under it.
pub const MIN_KEEP_CONVERSATIONS: u32 = 14;

/// The most: ten years, which is as good as for ever.
pub const MAX_KEEP_CONVERSATIONS: u32 = 3650;

/// How many days a worktree stays after its session is done, by default.
fn keep_done_worktrees() -> u32 {
    3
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
    /// Within a kind, the latest to wait on you goes first, rather than the one that has waited
    /// longest: a stack, not a queue (src/queue.ts `byPlace`). Todos keep their own order, due ones
    /// by their day and ready ones as you have them.
    #[serde(default)]
    pub newest_first: bool,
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
        QueueCfg { order: default_queue_order(), due_within: 0, newest_first: false }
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
        QueueCfg { order: self.kinds(), due_within: self.due_within.min(DUE_WITHIN_MAX), newest_first: self.newest_first }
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub analytics: bool,
    /// Experiments (`experiments/`): side-by-side pinned agent trials, local review and blind judge.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub experiments: bool,
    /// Dashboards (dashboards/): named pages in a project that sessions, schedules and people write
    /// to with `codealong dashboard`, shown in the main window's Dashboards view.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub dashboards: bool,
    /// `glass` from 0.22.0, when glass was an experiment: accepted, folded into `[appearance] glass`
    /// as the file has it (`from_text`), and never written back.
    #[serde(default, skip_serializing)] #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub glass: bool,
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
pub struct ProjectPicture {
    /// The name of a kept image in Codealong's images folder.
    pub picture: String,
    /// Optional artwork for dark mode, for a logo whose colors change with the theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_picture: Option<String>,
    /// Use the text color wherever the image is opaque.
    #[serde(default)]
    pub monochrome: bool,
}

impl ProjectPicture {
    pub fn files(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.picture.as_str()).chain(self.dark_picture.as_deref())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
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
    /// Bare id of the bot that coordinates work in this project (for example `b-abc12345`),
    /// resolved dynamically across this Mac and connected linked Macs so moving the bot keeps
    /// working. Used as the quick panel's default hand-off target and for Improve Codealong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_bot: Option<String>,
    /// The decision model that may read what's said in this project (decisions.rs `for_project`):
    /// a name from `[[decisions.models]]`, or `none`. None is `[decisions] default`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<String>,
    /// Extra routing instructions for the decision model in the quick panel when starting new
    /// work in this project (route.rs): combined with `[routing] prompt`, or used on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing_prompt: Option<String>,
    /// The picture chosen for this project in place of its GitHub avatar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<ProjectPicture>,
    /// Environment variables for the sessions Codealong starts or resumes in this project, over
    /// `[sessions.env]` name by name (session_env.rs), such as caps on the build tools' threads
    /// for a Mac that runs many agents at once.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Optional per-project transcript archive destination and filters (`transcript_archive/`).
    /// None keeps every session in this project local-only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<ProjectArchiveCfg>,
}


/// A terminal or editor profile the `[apps]` table can name.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Profile {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)] #[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct AccountCfg {
    /// What you type, and what chips show: claude, claude-work, codex, opencode, antigravity, cursor.
    pub name: String,
    /// `claude`, `codex`, `opencode`, `antigravity` or `cursor`.
    #[cfg_attr(feature = "ts-bindings", ts(as = "crate::core::Harness"))]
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
            codealong_peer_types::api::Place::from_word(s)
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
