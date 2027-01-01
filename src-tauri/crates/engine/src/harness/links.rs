//! What its records show a session did besides talking, read as text: the folders it worked in, the
//! PRs it made, the branches it pushed, the pages it made, and whose a credit line is. Asked by
//! engine/records.rs, prlinks.rs, artifacts.rs, github.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::collections::HashMap;
use std::path::Path;

use super::Base;
use crate::config::AccountCfg;
use crate::model::Session;

/// What its records show a session did besides talking, read as text: the folders it worked in, the
/// PRs it made, the branches it pushed, the pages it made, and whose a credit line is.
pub trait Links: Base {
    /// Whether a lowercased `Co-Authored-By:` or `Generated with …` credit line names this
    /// harness (`github::authored_by`). `email_domains` is true for `Co-Authored-By:` trailers.
    fn matches_author_line(&self, _lower: &str, _email_domains: bool) -> bool {
        false
    }

    /// Text that marks a line of its records as what a tool gave back, which can name any
    /// folder: the engine passes over such lines when it looks for the folders sessions worked
    /// in without parsing them (engine/records.rs).
    fn output_marks(&self) -> &'static [&'static str] {
        &[]
    }

    /// Text on a line of its records that comes right before a folder a command ran in: a field
    /// of the line, or of a call's arguments. `cd` and `git worktree add` are the engine's own,
    /// whatever the harness.
    fn folder_marks(&self) -> &'static [&'static str] {
        &[]
    }

    /// Text a line of its records has when it may say the session made or changed a PR
    /// (`pr_made`) or pushed a branch (`pushed`): the engine decodes only lines with one of
    /// these, as it reads a whole record once for everything it looks for.
    fn pr_needles(&self) -> &'static [&'static str] {
        &[]
    }

    /// The PR a line of its records says the session made or changed, by its URL, with the
    /// line's time (prlinks.rs).
    fn pr_made(&self, _line: &str) -> Option<(String, i64)> {
        None
    }

    /// All PRs a line of its records says the session made or changed, by URL and time, with the
    /// log it came from (`source`) for harnesses whose command and output live on separate lines.
    fn pr_marks_on(&self, line: &str, _source: &Source<'_>) -> Vec<(String, i64)> {
        self.pr_made(line).into_iter().collect()
    }

    /// The branch a line of its records says the session pushed to, as the remote names it, with
    /// the line's time (prlinks.rs `line_push`): how often a session pushed to a PR's branch says
    /// whether it took the PR over (board.rs `pr_primary`).
    fn pushed(&self, _line: &str) -> Option<(String, i64)> {
        None
    }

    /// All branches a line of its records says the session pushed to, by remote branch name and
    /// time, with the log it came from (`source`) for harnesses whose command and output live on
    /// separate lines.
    fn pushes_on(&self, line: &str, _source: &Source<'_>) -> Vec<(String, i64)> {
        self.pushed(line).into_iter().collect()
    }

    /// Text a line of its records has when it may say the session made or showed you a page on
    /// the web (`artifact_made`), read as `pr_needles` are.
    fn artifact_needles(&self) -> &'static [&'static str] {
        &[]
    }

    /// The page on the web a line of its records says the session published, made or opened
    /// (an artifact Claude Code published), with the line's time (artifacts.rs).
    fn artifact_made(&self, _line: &str) -> Option<crate::model::Artifact> {
        None
    }

    /// Whether a link is to a page a session made, whose URL as its records have it is `made`
    /// (board.rs `sessions_with_page`): the same address, by default, whatever its query,
    /// fragment or trailing slash. A harness whose pages have more than one address says so.
    fn same_page(&self, made: &str, link: &str) -> bool {
        same_address(made, link)
    }

    /// Text a line of another harness's records has when it may name a session of this one that
    /// an agent started there by running its command (`children_in`): the engine decodes only
    /// lines with one of these. None by default, where no agent starts one that way.
    fn child_needles(&self) -> &'static [&'static str] {
        &[]
    }

    /// The IDs of sessions of this harness a line of another session's records names as started
    /// there (engine/records.rs), for `link_children`. None by default.
    fn children_in(&self, _line: &str) -> Vec<String> {
        Vec::new()
    }

    /// Links the sessions of this harness that other sessions started (`children_in`, kept by
    /// the session that named them in `links`) to the session that started them, as its
    /// helpers, with `cache` keeping what was found once the process that started one has gone
    /// (engine/sessions.rs). Nothing by default.
    fn link_children(&self, _sessions: &mut [Session], _accounts: &[AccountCfg], _ps: &[crate::procs::PsLine], _links: &HashMap<String, Vec<String>>, _seen: &crate::state::SeenState, _cache: &std::sync::Mutex<HashMap<String, String>>) {}
}

/// Where a log line being scanned for PR marks or pushes came from, so harnesses whose tool call
/// and output live on separate lines (Antigravity) can verify the command that produced an output
/// line.
pub enum Source<'a> {
    File(&'a Path),
    #[cfg(test)]
    Text(&'a str),
}

/// Whether two web addresses are of one page: the same but for a query, a fragment or a trailing
/// slash.
pub fn same_address(a: &str, b: &str) -> bool {
    let page = |u: &str| u.split(['?', '#']).next().unwrap_or(u).trim_end_matches('/').to_string();
    page(a) == page(b)
}
