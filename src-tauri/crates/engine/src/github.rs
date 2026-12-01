//! Thin facade over the `codealong-github` workspace crate, wiring `harness::author_of_line`
//! into the PR parser and poller so `codealong-github` carries no harness-specific rules.

use anyhow::Result;

#[allow(unused_imports)]
pub use codealong_github::{
    add_to_draft, authored_by_with, busy, changes_since, comment, current_slug, detail, display_name, draft_review, drop_draft_comment, edit_draft, edit_draft_comment, for_reading, head_key, head_of_key, heads_file, keep_heads, kept_heads, merged_heads, merged_pr, parse_detail, pending_review, pr_diff, request_review, review, review_with, since, unreachable, your_review, Answer, Ask, Assigned, ChangesAsked, Draft, Failure, Glance, Head, LineComment, Made, PendingReview, Points, PrComment, PrDetail, PrRaw, PrReview, RepoPrs, Requested, Reviewed, Said, Since, Stamp, Verdict, YourReview, HEAD_KEPT_MS, MADE, REQUESTED, RESERVE, REVIEW_MARK,
};

/// Which harness wrote a commit or PR when a `Co-Authored-By:` trailer or `Generated with …`
/// line says so.
#[allow(dead_code)]
pub fn authored_by(text: &str) -> Option<crate::model::Harness> {
    authored_by_with(text, crate::harness::author_of_line)
}

pub fn one(slug: &str, number: u64) -> Result<(PrRaw, Option<String>)> {
    codealong_github::one_with(slug, number, crate::harness::author_of_line)
}

#[allow(dead_code)]
pub fn parse(json: &str) -> Result<RepoPrs> {
    codealong_github::parse_with(json, crate::harness::author_of_line)
}

#[allow(dead_code)]
pub fn parse_one(json: &str) -> Result<(PrRaw, Option<String>)> {
    codealong_github::parse_one_with(json, crate::harness::author_of_line)
}

#[allow(dead_code)]
pub fn parse_requested(json: &str) -> Result<Requested> {
    codealong_github::parse_requested_with(json, crate::harness::author_of_line)
}

#[allow(dead_code)]
pub fn parse_made(json: &str) -> Result<Made> {
    codealong_github::parse_made_with(json, crate::harness::author_of_line)
}

pub fn poll(ask: &Ask, on: &(dyn Fn(Answer) + Sync)) {
    codealong_github::poll_with(ask, crate::harness::author_of_line, on)
}

pub fn read_once(slugs: &[String], made: &[String]) -> Vec<Answer> {
    codealong_github::read_once_with(slugs, made, crate::harness::author_of_line)
}
