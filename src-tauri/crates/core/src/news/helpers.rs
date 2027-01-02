//! News of a session's helpers, as the session is told it (`words`) and as its card reads it back
//! (`glance`). What counts as news, and when it goes, is the engine's helpers.rs.

use codealong_peer_types::glance::{About, Glance, Named, Part};

use super::item;
use crate::clip::cut;

/// What a helper did, to tell its session.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// Its turn ended.
    Ended,
    /// It waits on its user: what for, as the board says, when it does.
    OnUser(Option<String>),
    /// Its account hit a usage limit (`Session::limit`), with which limit, when it resets, and
    /// whether Codealong will carry it on once the limit lifts (`SessionLimit::continues`).
    Limited { account: String, limit: String, resets_in: Option<String>, continues: bool },
    /// Its provider's safety filter ended its turn (`Session::blocked`): whose it was, where that's
    /// known, and whether what its session sends it still reaches it (`SessionsCfg::blocks`), which
    /// only its own machine knows of another's. It can't say so itself, its replies being what's blocked, and its user can't answer for it
    /// either: its session does the part itself, or gives it to another provider's.
    Blocked { by: Option<String>, reachable: Option<bool> },
    /// Started in a terminal some minutes ago, it hasn't made its session yet
    /// (`origins::Pending::stuck`): its terminal likely waits on its user, on what it shows
    /// (`screen`) where that was read.
    Unstarted { account: String, place: String, terminal: String, minutes: i64, screen: Option<String> },
    /// Started with its session's key known some minutes ago, that session hasn't shown up
    /// (`UNSEEN_MS`): its start likely failed.
    Unseen { account: String, minutes: i64 },
    /// Started in a terminal some minutes ago (`at`, its `Pending::at`), its process ended
    /// without making its session (origins.rs `Store::ended`).
    Closed { at: i64, account: String, place: String, terminal: String, minutes: i64 },
}

/// News of one helper.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub helper: String,
    pub title: String,
    pub news: News,
}

/// One helper's news, as the message has it: what it's called, then what happened. What a session
/// does with it (`session wait <key>` for its reply, `session done <key>` once it has what it
/// needs, telling its user of what a helper waits on them for, not retrying at a usage limit) is
/// said once, in the skill's *Messages from Codealong*, rather than in each message with the key
/// spelled out in each command.
fn line(n: &Note) -> String {
    let (title, key) = (n.title.trim(), &n.helper);
    match &n.news {
        News::Ended => format!("“{title}” ({key}) ended its turn."),
        News::OnUser(what) => match what.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
            Some(what) => format!("“{title}” ({key}) waits on your user: {what}"),
            None => format!("“{title}” ({key}) waits on your user."),
        },
        News::Limited { account, limit, resets_in, continues } => {
            let when = match resets_in {
                Some(when) => format!(" (resets in {when})"),
                None => String::new(),
            };
            let carry = if *continues { " Codealong will carry it on when the limit lifts." } else { "" };
            format!("“{title}” ({key}) stopped at {account}'s {limit}{when}.{carry}")
        }
        News::Blocked { by, reachable } => {
            let whose = by.as_deref().map_or("its provider's".to_string(), |by| format!("{by}'s"));
            let then = match reachable {
                Some(true) => "Sent more of the same, it would likely be blocked again",
                Some(false) => "Messages to it are blocked now",
                None => "Messages to it may be blocked now",
            };
            format!("“{title}” ({key}) was stopped by {whose} safety filter, which ended its turn. What it did before that stands. {then}, so do that part yourself or give it to a helper on another provider.")
        }
        News::Unstarted { account, place, terminal, minutes, screen: None } => format!(
            "you started on {account} in {terminal} {minutes} minutes ago, in {place}, hasn't made its session yet: its terminal may wait on your user on a screen of its own (an update offer, say). Your session shows them it waits on it, and its line under your session's title shows its tab or stops it: tell them."
        ),
        // Set in, so it stays within a list's item when there's other news.
        News::Unstarted { account, place, terminal, minutes, screen: Some(screen) } => format!(
            "you started on {account} in {terminal} {minutes} minutes ago, in {place}, hasn't made its session yet: its terminal waits on your user to answer what it shows:\n\n{}\n\nYour session shows them it waits on it, and its line under your session's title answers it, shows its tab or stops it: tell them what it asks.",
            screen.lines().map(|l| if l.is_empty() { String::new() } else { format!("    {l}") }).collect::<Vec<_>>().join("\n")
        ),
        News::Closed { account, place, terminal, minutes, .. } => format!(
            "you started on {account} in {terminal} {minutes} minutes ago, in {place}, ended before it made its session: its tab was closed, or it quit or was stopped. Start that part again if it's still needed, or tell your user."
        ),
        News::Unseen { account, minutes } => format!(
            "{key}, which you started on {account} {minutes} minutes ago, hasn't shown up in Codealong: its start likely failed (a worktree that couldn't be made, say), or its terminal waits on a screen of its own. Start the part again, or tell your user if it fails again."
        ),
    }
}

/// The message for a session's helpers' news.
pub fn words(notes: &[Note]) -> String {
    let named = |n: &Note| match n.news {
        News::Unstarted { .. } | News::Unseen { .. } | News::Closed { .. } => format!("The helper {}", line(n)),
        _ => line(n),
    };
    match notes {
        [one] => format!("Your helper {}", line(one)),
        // A note's further lines (what a helper waits on) go under it, so they don't read as
        // another helper's news (`glance`).
        _ => format!("About your helpers:\n{}", notes.iter().map(|n| item(&named(n))).collect::<Vec<_>>().join("\n")),
    }
}

/// What a message of helpers' news (`words`) comes to on its card in the conversation (glance.rs):
/// the helper, as a link to its session, and what happened, without the commands that go with it.
/// Several helpers' news is each in a few words.
pub fn glance(text: &str) -> Option<Glance> {
    // One helper's news (`line`), after "Your helper " or "The helper ": what happened, and the
    // helper where the news names its session, as “title” (key), a title holding quotes and
    // parentheses of its own.
    let one = |s: &str| -> Option<Part> {
        // The last place one is said that has “title” (key) before it: a key has no spaces or
        // parentheses, and a title, which comes before, may say any of them.
        let mut ats: Vec<usize> = [") ended its turn", ") waits on your user", ") stopped at ", ") was stopped by "].iter().flat_map(|m| s.match_indices(m).map(|(at, _)| at)).collect();
        ats.sort_unstable();
        // The key is a `harness:account:id` key right before what happened. A message before
        // 2026-12-05 named it again in the command after the news (`codealong session wait
        // <key>`), which a key it reads has to be the one of. Only its own wording is held to
        // that: what a helper waits on now may name another session's (review of #599).
        let named = |at: usize| {
            let rest = &s[at..];
            let before = rest.starts_with(") ended its turn: `codealong session wait ") || rest.contains(". They answer it in Codealong");
            s[..at]
                .strip_prefix('“')?
                .rsplit_once("” (")
                .filter(|(_, key)| {
                    let well_formed = !key.is_empty() && !key.contains(char::is_whitespace) && key.contains(':');
                    well_formed && (!before || rest.contains(&format!("codealong session wait {key}")))
                })
                .map(|n| (at, n))
        };
        if let Some((at, (title, key))) = ats.into_iter().rev().find_map(named) {
            let rest = &s[at + 2..];
            let line = if let Some(waits) = rest.strip_prefix("waits on your user") {
                // What it waits on runs to the end, or to what a message before 2026-12-05 said next.
                let what = waits.split(". They answer it in Codealong").next().unwrap_or("").trim_start_matches(':').trim();
                match if what == "." { "" } else { what } {
                    "" => "needs you".to_string(),
                    said => format!("needs you: {said}"),
                }
            } else if let Some(filter) = rest.strip_prefix("was stopped by ") {
                format!("stopped by {}", filter.split(',').next().unwrap_or(filter))
            } else if let Some(limit) = rest.strip_prefix("stopped at ") {
                let limit = limit.split('.').next().unwrap_or(limit).trim();
                match limit.strip_suffix(')').and_then(|r| r.rsplit_once(" (resets in ")) {
                    Some((what, when)) => format!("hit {what} · resets {when}"),
                    None => format!("hit {limit}"),
                }
            } else {
                "finished".to_string()
            };
            return Some(Part { session: Some(Named { key: key.to_string(), title: title.to_string() }), line: cut(&line), ..Part::default() });
        }
        let line = if s.starts_with("you started on ") {
            "Helper hasn't started".to_string()
        } else {
            let (key, _) = s.split_once(", which you started on ").filter(|(_, rest)| rest.contains("hasn't shown up"))?;
            format!("{key} didn't appear")
        };
        Some(Part { line, ..Part::default() })
    };
    let parts: Vec<Part> = match text.strip_prefix("Your helper ") {
        Some(s) => vec![one(s)?],
        // Each note starts a line with "- ", its further lines indented under it.
        None => format!("\n{}", text.strip_prefix("About your helpers:\n")?).split("\n- ").skip(1).filter_map(|l| one(l.strip_prefix("The helper ").unwrap_or(l))).collect(),
    };
    (!parts.is_empty()).then_some(Glance { about: About::Helper, parts, ..Glance::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REV: &str = "codex:codex:rev";

    #[test]
    fn its_news_reads_back_in_a_few_words_with_the_helper_as_a_link() {
        let note = |key: &str, title: &str, news: News| Note { helper: key.into(), title: title.into(), news };
        let read = |notes: &[Note]| glance(&words(notes)).unwrap();
        let ended = note("codex:codex:rev", "Review the diff", News::Ended);
        let g = read(std::slice::from_ref(&ended));
        assert_eq!((g.about, g.words().as_str()), (About::Helper, "“Review the diff” finished"));
        assert_eq!(g.parts[0].session, Some(Named { key: "codex:codex:rev".into(), title: "Review the diff".into() }));
        let asks = note("claude:claude:q", "Check staging", News::OnUser(Some("Allow `curl`?".into())));
        assert_eq!(read(std::slice::from_ref(&asks)).parts[0].line, "needs you: Allow `curl`?");
        assert_eq!(read(&[note("claude:claude:q", "Check staging", News::OnUser(None))]).parts[0].line, "needs you");
        let unstarted = note("start@1", "", News::Unstarted { account: "codex".into(), place: "~/app".into(), terminal: "Ghostty".into(), minutes: 4, screen: Some("Update?".into()) });
        assert_eq!(read(std::slice::from_ref(&unstarted)).words(), "Helper hasn't started");
        let unseen = note("claude:claude2:gone", "", News::Unseen { account: "claude2".into(), minutes: 10 });
        assert_eq!(read(std::slice::from_ref(&unseen)).words(), "claude:claude2:gone didn't appear");
        // A title with quotes and parentheses of its own, and one that says what news says.
        let says = note("codex:codex:why", "Why (CI) waits on your user", News::Ended);
        assert_eq!(read(&[says.clone(), says]).parts.iter().map(|p| p.session.as_ref().map(|n| n.title.as_str())).collect::<Vec<_>>(), [Some("Why (CI) waits on your user"); 2]);
        let staging = note("codex:codex:stg", "Why “CI” (staging) waits on your user", News::Ended);
        let g = read(std::slice::from_ref(&staging));
        assert_eq!((g.parts[0].session.as_ref().map(|n| n.key.as_str()), g.parts[0].line.as_str()), (Some("codex:codex:stg"), "finished"));
        let quoted = note("codex:codex:ci", "Check “cache” (CI)", News::Ended);
        assert_eq!(read(std::slice::from_ref(&quoted)).parts[0].session, Some(Named { key: "codex:codex:ci".into(), title: "Check “cache” (CI)".into() }));
        // Several helpers' news, each in a few words and each named helper a link; what one waits
        // on over several lines, a list among them, stays its.
        let listing = note("claude:claude:l", "List", News::OnUser(Some("Pick one:\n- A\n- B".into())));
        let g = read(&[ended, asks, unseen, quoted, listing]);
        assert_eq!(g.words(), "“Review the diff” finished · “Check staging” needs you: Allow `curl`? · claude:claude2:gone didn't appear · “Check “cache” (CI)” finished · “List” needs you: Pick one: - A - B");
        let keys: Vec<Option<&str>> = g.parts.iter().map(|p| p.session.as_ref().map(|n| n.key.as_str())).collect();
        assert_eq!(keys, [Some("codex:codex:rev"), Some("claude:claude:q"), None, Some("codex:codex:ci"), Some("claude:claude:l")]);
    }

    /// A helper's news names it once, by its key, and says what happened: what to do with it (the
    /// commands, marking a turn it changes nothing for seen) is the skill's to say, once, rather
    /// than each message's with the key spelled out three times (2026-12-05). Its card reads it.
    #[test]
    fn a_helpers_news_names_it_once_and_its_card_reads_it() {
        let note = |key: &str, news: News| Note { helper: key.into(), title: "Review the diff".into(), news };
        let one = words(&[note(REV, News::Ended)]);
        assert_eq!(one, format!("Your helper “Review the diff” ({REV}) ended its turn."));
        let two = words(&[note(REV, News::Ended), note("codex:codex:two", News::OnUser(Some("Bash · `gh pr diff 12`".into())))]);
        assert_eq!(two, format!("About your helpers:\n- “Review the diff” ({REV}) ended its turn.\n- “Review the diff” (codex:codex:two) waits on your user: Bash · `gh pr diff 12`"));
        assert_eq!(glance(&one).unwrap().words(), "“Review the diff” finished");
        assert_eq!(glance(&two).unwrap().parts.iter().map(|p| p.session.as_ref().map(|n| n.key.as_str())).collect::<Vec<_>>(), [Some(REV), Some("codex:codex:two")]);
        assert_eq!(glance(&two).unwrap().words(), "“Review the diff” finished · “Review the diff” needs you: Bash · `gh pr diff 12`");
        assert_eq!(glance(&words(&[note(REV, News::OnUser(None))])).unwrap().words(), "“Review the diff” needs you");
        for news in [News::Ended, News::OnUser(None), News::Limited { account: "codex".into(), limit: "5-hour limit".into(), resets_in: None, continues: false }] {
            assert!(!words(&[note(REV, news)]).contains("codealong session"));
        }
        // As worded before 2026-12-05, with the commands after the news.
        let before = format!("About your helpers:\n- “Review the diff” ({REV}) ended its turn: `codealong session wait {REV}` prints its reply, and `codealong session done {REV}` ends it once you have what you need.\n- “Fix” (codex:codex:two) waits on your user: Bash · `ls`. They answer it in Codealong, so you may want to tell them; `codealong session wait codex:codex:two --until-done` waits on to the end of its turn.");
        assert_eq!(glance(&before).unwrap().words(), "“Review the diff” finished · “Fix” needs you: Bash · `ls`");
        // What a helper waits on may name another session's wait: still that helper's (review of #599).
        let waits = words(&[note(REV, News::Ended), note("codex:codex:two", News::OnUser(Some("Bash · `codealong session wait codex:work:child`".into())))]);
        assert_eq!(glance(&waits).unwrap().parts.iter().map(|p| p.session.as_ref().map(|n| n.key.as_str())).collect::<Vec<_>>(), [Some(REV), Some("codex:codex:two")]);
        assert_eq!(glance(&words(&[note("codex:codex:two", News::OnUser(Some("Bash · `codealong session wait codex:work:child`".into())))])).unwrap().about, About::Helper);
        // A title that names another key isn't taken for the helper's, then or now.
        for quoting in [format!("Your helper “Ask “x” (codex:codex:other) ended its turn” ({REV}) ended its turn: `codealong session wait {REV}` prints its reply."), format!("Your helper “Ask “x” (codex:codex:other) ended its turn” ({REV}) ended its turn.")] {
            assert_eq!(glance(&quoting).unwrap().parts[0].session.as_ref().map(|n| n.key.as_str()), Some(REV), "{quoting}");
        }
    }
}
