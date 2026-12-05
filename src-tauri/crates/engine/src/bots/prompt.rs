//! What a bot's sessions are told. A new session starts from the bot's standing prompt, then who it
//! is and how a bot's sessions follow one another, where its notes are, that what it hands off goes
//! to helpers unless your user will take it up, the session it takes over from and the helpers
//! still at work for it, then what's sent to it (`start`). A session that's
//! there already is sent only what's sent to it (`send`): it has the rest.
//!
//! What's sent keeps its own words: a schedule's message ends with Codealong's line saying which
//! schedule it's from (runner.rs `prompt_of`), and another session's starts by saying whose it is.

use std::path::{Path, PathBuf};

/// The session a new one takes over from.
#[derive(Debug, Clone, PartialEq)]
pub struct Before {
    pub key: String,
    pub n: u32,
    /// Its conversation, where its harness keeps it.
    pub record: Option<PathBuf>,
}

/// A helper an earlier session started that's still at work, which reports to the new one.
#[derive(Debug, Clone, PartialEq)]
pub struct Helper {
    pub key: String,
    pub title: String,
}

/// What a bot's new session is told: its standing prompt, who it is, its notes, the session before
/// it and its helpers, and what's sent to it.
pub fn start(name: &str, slug: &str, standing: &str, notes: &Path, n: u32, before: Option<&Before>, helpers: &[Helper], messages: &[String]) -> String {
    if let Some(dir) = notes.parent() {
        // Made now, so the agent can write its notes there from its first turn.
        let _ = std::fs::create_dir_all(dir);
    }
    let mut who = format!(
        "You're “{name}”, one of Codealong's bots (bot:{slug}), in its session {n}. Codealong keeps one session of a bot going: once one has gone on long enough, or is started afresh, the next message starts another, which takes over from it. So what the next session should know goes in your notes, {}: read them first, and keep them up to date as you go. What's sent to you comes from your user, from the schedules that wake you (each says which), and from the helpers you start with `codealong start --helper --report`, whose reports come to whichever session of yours is the bot's then. Work you hand off goes to a helper by default, so its turns come back to you rather than to your user's lists, and they see it only when it needs them; start a session of theirs (`codealong start` without `--helper`) only for work they'll take up or steer themselves, and say in your reply that you did.",
        notes.display()
    );
    if let Some(b) = before {
        match &b.record {
            Some(path) => who.push_str(&format!(" Session {} came before you ({}): its conversation is in {}, should you need what it said.", b.n, b.key, path.display())),
            None => who.push_str(&format!(" Session {} came before you ({}).", b.n, b.key)),
        }
    }
    if !helpers.is_empty() {
        let list: Vec<String> = helpers.iter().map(|h| format!("“{}” ({})", h.title, h.key)).collect();
        who.push_str(&format!(" Still at work for you, and reporting to you: {}.", list.join(", ")));
    }
    let mut parts = vec![standing.trim().to_string(), who];
    parts.extend(messages.iter().map(|m| m.trim().to_string()));
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// What a bot's session that's there already is sent: what's sent to it, in the order it came.
pub fn send(messages: &[String]) -> String {
    messages.iter().map(|m| m.trim()).filter(|m| !m.is_empty()).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_session_starts_from_its_standing_prompt_then_who_it_is_then_what_was_sent() {
        let dir = crate::fixtures::scratch("bot-prompt");
        let notes = dir.join("b-1").join("notes.md");
        let before = Before { key: "claude:claude:old".into(), n: 13, record: Some(PathBuf::from("/tmp/old.jsonl")) };
        let helpers = [Helper { key: "claude:claude:h".into(), title: "Rotate the keys".into() }];
        let text = start("Security obligations", "security", "  You keep the security obligations.  ", &notes, 14, Some(&before), &helpers, &["Look at the new advisory.".into()]);
        let parts: Vec<&str> = text.split("\n\n").collect();
        assert_eq!(parts[0], "You keep the security obligations.");
        assert!(parts[1].starts_with("You're “Security obligations”, one of Codealong's bots (bot:security), in its session 14."), "{}", parts[1]);
        assert!(parts[1].contains(&format!("your notes, {}:", notes.display())), "{}", parts[1]);
        // What it hands off is a helper's, unless its user will take it up.
        assert!(parts[1].contains("Work you hand off goes to a helper by default"), "{}", parts[1]);
        assert!(parts[1].contains("only for work they'll take up or steer themselves"), "{}", parts[1]);
        assert!(parts[1].contains("Session 13 came before you (claude:claude:old): its conversation is in /tmp/old.jsonl"), "{}", parts[1]);
        assert!(parts[1].contains("Still at work for you, and reporting to you: “Rotate the keys” (claude:claude:h)."), "{}", parts[1]);
        assert_eq!(parts[2], "Look at the new advisory.");
        assert!(notes.parent().is_some_and(|d| d.is_dir()), "its folder is made for its notes");
    }

    #[test]
    fn its_first_session_has_none_before_it_and_a_running_one_is_sent_only_the_messages() {
        let dir = crate::fixtures::scratch("bot-prompt-first");
        let notes = dir.join("notes.md");
        let text = start("Release captain", "release", "Ship releases.", &notes, 1, None, &[], &[]);
        assert!(!text.contains("came before you"));
        assert!(!text.contains("Still at work"));
        assert_eq!(send(&[" one ".into(), String::new(), "two".into()]), "one\n\ntwo");
    }
}
