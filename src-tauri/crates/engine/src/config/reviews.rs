//! `[reviews]`, `[reviews.own]` and `[repos]` settings, plus per-repo resolution against
//! team config (`.codealong/config.toml`).

use serde::{Deserialize, Serialize};

use super::{yes, Config, PullRequestsCfg, PullRequestsPatch};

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

pub(super) fn default_own_max_rounds() -> u32 {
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


/// Whether a name is one of the accounts or routing groups: what reviews and schedules run on.
pub fn valid_reviewer(cfg: &Config, name: &str) -> bool {
    cfg.accounts.iter().any(|a| a.name == name) || cfg.routing.groups.iter().any(|g| g.name.trim() == name)
}

