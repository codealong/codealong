//! `[reviews]`, `[reviews.own]` and `[repos]` settings, plus per-repo resolution against
//! team config (`.codealong/config.toml`).

use super::{Config, PullRequestsCfg, PullRequestsPatch};

use crate::config_types::{OwnReviewsPatch, RepoCfg, ReviewsCfg, ReviewsPatch};
pub(super) use crate::config_types::default_own_max_rounds;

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

