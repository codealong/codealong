//! How much of a long text a session's conversation shows: a tool's input as a page keeps it
//! (`clip_input`, `kept_whole`), every harness's reader clipping it the same way, and a line of a
//! card that says what one of Codealong's own messages is about (`cut`), every module that reads
//! its messages back cutting it the same way. The engine's transcript.rs and glance.rs re-export
//! them where they were.

use crate::util::truncate;

/// What a tool's input keeps in a conversation page: enough to read, not a build log.
pub const INPUT_MAX: usize = 4000;

/// The longest a card's part gets, in characters: the card shows one line, cut short where it's
/// narrow.
pub const MOST: usize = 200;

/// A tool's input as a page keeps it: trimmed, and cut short past `INPUT_MAX` characters.
pub fn clip_input(s: &str) -> String {
    truncate(s.trim(), INPUT_MAX)
}

/// Whether `clip_input` keeps all of `s`: a command cut short isn't one to run.
pub fn kept_whole(s: &str) -> bool {
    s.trim().chars().count() <= INPUT_MAX
}

/// `s` on one line, cut short past `MOST` characters.
pub fn cut(s: &str) -> String {
    truncate(&s.split_whitespace().collect::<Vec<_>>().join(" "), MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tools_input_is_kept_whole_up_to_its_most() {
        let most = "x".repeat(INPUT_MAX);
        assert!(kept_whole(&format!("  {most}\n")));
        assert_eq!(clip_input(&format!("  {most}\n")), most);
        let over = "x".repeat(INPUT_MAX + 1);
        assert!(!kept_whole(&over));
        let clipped = clip_input(&over);
        assert!(clipped.chars().count() == INPUT_MAX && clipped.ends_with('…'), "{clipped}");
    }

    #[test]
    fn a_cards_line_is_one_line_cut_at_its_most() {
        assert_eq!(cut("ken  approved\n it."), "ken approved it.");
        let line = cut(&"word ".repeat(80));
        assert!(line.chars().count() == MOST && line.ends_with('…'), "{line}");
    }
}
