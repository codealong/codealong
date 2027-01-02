//! What Codealong tells a session by itself of its helpers (`helpers`) and of a review of its pull
//! request (`reviews`), each message's wording beside its reading, so the two can't drift: what it
//! comes to on its card in the conversation (`Glance`), and for a review the commit it's of. With
//! them, what such messages are made of whoever words them: an item of a list (`item`), a card with
//! one line (`line`), and that news is no go-ahead to merge (`NOT_A_MERGE`). When a message goes,
//! and to whom, is the engine's helpers.rs and autoreview.rs, which re-export what's here under
//! the names they had, as its glance.rs and nudges.rs do.

use codealong_peer_types::glance::{About, Glance, Part};

use crate::clip::cut;

pub mod helpers;
pub mod reviews;

/// What an open PR's message ends with: the news is no go-ahead to merge (asked 2026-10-09), said
/// in each message as well as in the skill, since it's what must never be misread. What else a
/// session does with Codealong's news (take the PR on, weigh an agent's findings, and end a turn it
/// changes nothing for with `session seen`, so it isn't left for you to read: 2026-11-23) is said
/// once, in the skill's *Messages from Codealong* and `whoami --context`.
pub const NOT_A_MERGE: &str = "Not a go-ahead to merge.";

/// A glance of `about` with one part, `line`, about no session.
pub fn line(about: About, line: &str) -> Glance {
    Glance { about, parts: vec![Part { line: cut(line), ..Part::default() }], ..Glance::default() }
}

/// `text` as an item of a message's list: "- " and `text`, its further lines indented under it
/// (blank ones left blank), so that only an item starts a line with "- ", whatever a comment or
/// a question it quotes has in it, and its reader can tell one item from the next.
pub fn item(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').enumerate().map(|(n, l)| if n == 0 || l.is_empty() { l.to_string() } else { format!("  {l}") }).collect();
    format!("- {}", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_items_further_lines_go_under_it() {
        assert_eq!(item("ana commented: “Two:\n- one\n\n- two”"), "- ana commented: “Two:\n  - one\n\n  - two”");
        assert_eq!(item("ken approved it."), "- ken approved it.");
    }
}
