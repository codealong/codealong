//! `[reviews]`, `[reviews.own]` and `[repos]` settings, and what a team's config
//! (`.codealong/config.toml`) suggests. How they go for one repo with the team's file is
//! config_types.rs's in codealong-model (`reviews_for`, `pull_requests_for`).

use super::{Config, PullRequestsCfg, PullRequestsPatch};

use crate::config_types::{OwnReviewsPatch, RepoCfg, ReviewsCfg, ReviewsPatch};
pub(super) use crate::config_types::default_own_max_rounds;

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

