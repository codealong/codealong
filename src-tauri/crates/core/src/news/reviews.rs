//! A review of a pull request of yours, as the session that has the PR is told of it: handed back
//! (`back_message`) or held for you (`held_message`), and both read back, for the card in its
//! conversation (`glance`) and for what acp's queue keeps of them (`review_ref`,
//! `is_held_notice`). When a review goes back is the engine's autoreview.rs.

use codealong_peer_types::glance::{About, Glance, Pr};

use super::{line, NOT_A_MERGE};
use crate::model::PrItem;

/// A commit as people read it.
pub fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// What a PR of yours' primary session is sent with its review, kept at `file`
/// (`review_file`): who wrote it and of which commit, and to weigh it as another agent's.
pub fn back_message(pr: &PrItem, head: &str, agent: &str, login: &str, file: &str, comments: usize) -> String {
    let lines = match comments {
        0 => String::new(),
        1 => ", with a comment on a line".into(),
        n => format!(", with {n} comments on lines"),
    };
    format!(
        "{agent} reviewed your pull request #{} “{}” ({}) at {}. Its review is in {file}{lines}. It's that agent's review, not {login}'s word: fix concrete defects that hold up, push back or ask {login} rather than add disproportionate complexity, and say which findings you leave and why. {}",
        pr.number,
        pr.title.trim(),
        pr.url,
        short(head),
        NOT_A_MERGE
    )
}

/// What a PR of yours' primary session is sent when automatic review handback pauses at the
/// session-wide backstop (`check_send_cap`), so the session knows the review is held for its
/// user rather than waiting for a handback that isn't coming.
pub fn held_message(pr: &PrItem, head: &str, login: &str, handbacks: usize) -> String {
    let rounds = if handbacks == 1 { "1 automatic review handback".to_string() } else { format!("{handbacks} automatic review handbacks") };
    format!(
        "The review of your pull request #{} “{}” ({}) at {} is held for {login} after {rounds} in this session; don't wait for it.",
        pr.number,
        pr.title.trim(),
        pr.url,
        short(head),
    )
}

/// Parses `back_message` into `(agent, number, title, url, short_head, rest)`.
fn parse_back_message(text: &str) -> Option<(&str, &str, &str, Option<&str>, &str, &str)> {
    let (agent, rest) = text.split_once(" reviewed your pull request #")?;
    let (number, rest) = rest.split_once(' ')?;
    // “title” (address) at the commit, a title holding quotes, parentheses and " at " of its own:
    // the commit is a short hash before a period (a comma before 2026-12-05), after what reads as
    // the title and its address, or the title alone in one written before the address went in.
    let at_commit = || {
        rest.match_indices(" at ").filter_map(|(at, m)| {
            let after = &rest[at + m.len()..];
            let sha = after.split([',', '.']).next()?;
            (!sha.is_empty() && sha.chars().all(|c| c.is_ascii_hexdigit())).then(|| (rest[..at].strip_prefix('“'), sha, after))
        })
    };
    let (title, url, sha, rest) = at_commit()
        .find_map(|(named, sha, after)| named?.strip_suffix(')')?.rsplit_once("” (").map(|(title, url)| (title, Some(url), sha, after)))
        .or_else(|| at_commit().find_map(|(named, sha, after)| Some((named?.strip_suffix('”')?, None, sha, after))))?;
    Some((agent, number, title, url, sha, rest))
}

/// Returns `(pr_url, short_head)` when `text` is an own-PR review handback (`back_message`)
/// carrying a PR URL and commit SHA, or `None` for held notices, other messages, or URL-less
/// legacy messages.
pub fn review_ref(text: &str) -> Option<(String, String)> {
    if glance_held(text).is_some() {
        return None;
    }
    let (_, _, _, url, sha, _) = parse_back_message(text)?;
    let url = url?.trim();
    (!url.is_empty()).then(|| (url.to_string(), sha.to_string()))
}

/// What a review handed back (`back_message`) or held at the handback backstop (`held_message`)
/// comes to on its card in the conversation (glance.rs): the PR, and either who reviewed it (with
/// how many comments on lines) or that its review is held after N handbacks.
pub fn glance(text: &str) -> Option<Glance> {
    if let Some(g) = glance_held(text) {
        return Some(g);
    }
    let (agent, number, title, url, _, rest) = parse_back_message(text)?;
    // `back_message` says how many comments are on lines after the review's file.
    let lines = rest
        .split_once("Its review is in ")
        .and_then(|(_, r)| r.split_once(". "))
        .and_then(|(r, _)| r.split_once(", with "))
        .map(|(_, n)| match n {
            "a comment on a line" => " · 1 comment".to_string(),
            other => match other.strip_suffix(" comments on lines") {
                Some(count) => format!(" · {count} comments"),
                None => format!(" · {other}"),
            },
        })
        .unwrap_or_default();
    Some(Glance {
        pr: Some(Pr { number: number.parse().ok()?, title: title.trim().to_string(), url: url.map(String::from) }),
        ..line(About::Review, &format!("{} reviewed it{lines}", agent.trim()))
    })
}

/// Whether `text` is a Codealong held-review notice (`held_message`), which should not
/// replace a queued review handback in `acp::queue`.
pub fn is_held_notice(text: &str) -> bool {
    glance_held(text).is_some()
}

/// Reads back a held-review notice (`held_message`) into its conversation card glance.
fn glance_held(text: &str) -> Option<Glance> {
    let rest = text.strip_prefix("The review of your pull request #")?;
    let (number, rest) = rest.split_once(' ')?;
    let (title, url, after) = rest.match_indices(" at ").find_map(|(at, m)| {
        let after_at = &rest[at + m.len()..];
        let (sha, tail) = after_at.split_once(" is held for ")?;
        if sha.is_empty() || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let named = rest[..at].strip_prefix('“')?.strip_suffix(')')?;
        let (title, url) = named.rsplit_once("” (")?;
        Some((title, url, tail))
    })?;
    let (_, after_after) = after.rsplit_once(" after ")?;
    let count = after_after.split_once(" automatic review handback")?.0.parse::<usize>().ok()?;
    let label = if count == 1 { "review held after 1 handback".to_string() } else { format!("review held after {count} handbacks") };
    Some(Glance {
        pr: Some(Pr { number: number.parse().ok()?, title: title.trim().to_string(), url: Some(url.to_string()) }),
        ..line(About::Review, &label)
    })
}
