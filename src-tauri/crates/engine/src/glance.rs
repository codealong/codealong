//! The line a message Codealong sends a session by itself starts with (`header`, `by_codealong`),
//! and what such a message comes to, in a line, for its card in the
//! session's conversation (MessageCard.tsx `CodealongCard`), which a click opens to the whole
//! message. Those messages are written for the agent: session keys, commands to run, what not to
//! do. The card says what it's about (`About`), the PR it names, as a link, and what happened, in
//! a few words, each helper it names as a link too. Each module that writes such messages reads
//! its own back (`nudges::glance`, `helpers::glance`, `schedules::runner::glance`,
//! `autoreview::glance`, `reconnect::glance`), with tests that read back what it writes, so the two
//! can't drift; any other message is its first sentence.

// The line goes to other devices on a conversation's items, so its types are codealong-peer's.
pub use codealong_peer::glance::{About, Glance, Named, Part, Pr};

/// How the line what Codealong sends by itself starts with (`Sender::Codealong`, `header`) begins
/// and ends, as the session reads it and as its conversation is told apart from yours. Brief, as a
/// sender's note is in other agent apps (t3code's `[T3 Code: … sent this, not the user.]`): what
/// it means and what to do with such a message is said once a session, in the codealong skill's
/// *Messages from Codealong* and in what `whoami --context` hands a Claude Code session as it
/// starts, rather than in each message. "Reply here" keeps the answer in the session's reply, as
/// yours does (claude/peer.rs `FROM_YOU`), as send.rs says of `Sender::Codealong`: no session sent it.
const HEADER_OPENS: &str = "[Codealong · ";
const HEADER_ENDS: &str = "not from your user; reply here]";

/// The line a message of Codealong's own starts with, naming what it's about as its card in the
/// conversation reads it (`of`): `[Codealong · PR news · not from your user; reply here]`.
pub fn header(about: About) -> String {
    let what = match about {
        About::Pr => "PR news · ",
        About::Helper => "helper news · ",
        About::Schedule => "schedule · ",
        About::Review => "review · ",
        About::CarryOn => "carry on · ",
        About::Other => "",
    };
    format!("{HEADER_OPENS}{what}{HEADER_ENDS}")
}

/// How the first line was worded before the header (2026-10-14 to 2026-12-05), and before that,
/// which older records start with. The later starts with the earlier, so it's looked for first.
pub(crate) const FROM_CODEALONG_ITSELF_BEFORE: [&str; 2] = [
    "Codealong sent this by itself, as your user set it up to; it isn't something your user wrote. No session sent it either: anything you'd say about it goes in your reply here, where your user reads it.",
    "Codealong sent this by itself, as your user set it up to; it isn't something your user wrote.",
];

/// Text Codealong sends by itself as a session gets it: after the line that says so (`header`),
/// which names what the text is about as the text's own card reads it, so the two agree. For what
/// goes in some other way than a send (a resume's or a start's prompt).
pub fn by_codealong(text: &str) -> String {
    format!("{}\n{}", header(of(text).about), text.trim())
}

/// Text that `by_codealong` led, without its line: what Codealong said. A line as it was worded
/// before (`FROM_CODEALONG_ITSELF_BEFORE`) is read too, which conversations keep. The line ends
/// where its header does: a record that keeps a message on one line has what was said after a
/// space (Claude Code's `last-prompt`, whose line breaks are spaces).
pub fn from_codealong(text: &str) -> Option<&str> {
    let t = text.trim_start();
    if let Some(rest) = t.strip_prefix(HEADER_OPENS) {
        let (line, said) = rest.split_once(HEADER_ENDS)?;
        return (!line.contains('\n') && (said.is_empty() || said.starts_with(char::is_whitespace))).then(|| said.trim());
    }
    FROM_CODEALONG_ITSELF_BEFORE.iter().find_map(|first| t.strip_prefix(first)).map(str::trim)
}

/// Says of a message its session holds (`Session::queued`) that it's Codealong's own, with what its
/// card says and its text past the line it starts with, as the conversation will once it goes in
/// (transcript.rs `shown_in`): a window shows it as Codealong's card, not as a bubble of yours,
/// which is how a PR's news waiting for a turn's end looked on the Mac and the phone (2026-12-05).
/// One a queue lists by its first line alone (Aside's) has its header and nothing to show, so it
/// shows as listed, as another session's does (send.rs `mark_queued`). Not in `said`, which a Mac
/// before 2026-12-05 reads as another session's message.
pub fn mark_held(m: &mut crate::model::QueuedMessage) {
    if let Some(said) = from_codealong(&m.text).filter(|s| !s.is_empty()) {
        m.own = Some(crate::model::OwnMessage { glance: of(said), said: said.to_string() });
    }
}

/// The longest a part gets, in characters: the card shows one line, cut short where it's narrow.
const MOST: usize = 200;

/// A glance of `about` with one part, `line`, about no session.
pub fn line(about: About, line: &str) -> Glance {
    Glance { about, parts: vec![Part { line: cut(line), ..Part::default() }], ..Glance::default() }
}

/// What a message Codealong sent by itself (its text past the line that says so) comes to. One
/// that resumed its session to say it starts with a line saying so, which the card leaves out.
pub fn of(text: &str) -> Glance {
    let text = text.trim();
    let text = text.strip_prefix(crate::send::RESUMED_TO_TELL).map_or(text, str::trim_start);
    crate::acp::glance_batched(text).unwrap_or_else(|| of_single(text))
}

/// Parses a single (non-batched) Codealong message body into a `Glance`.
pub(crate) fn of_single(text: &str) -> Glance {
    let text = text.trim();
    let text = text.strip_prefix(crate::send::RESUMED_TO_TELL).map_or(text, str::trim_start);
    // A schedule's run first: Codealong's line is its last paragraph, where none of the others'
    // is, and its prompt, before that, may start as any of theirs does.
    crate::schedules::runner::glance(text)
        .or_else(|| crate::bots::prompt::glance(text))
        .or_else(|| crate::nudges::glance(text))
        .or_else(|| crate::helpers::glance(text))
        .or_else(|| crate::autoreview::glance(text))
        .or_else(|| crate::reconnect::glance(text))
        .or_else(|| crate::handoff::glance(text))
        .or_else(|| crate::outbox::glance(text))
        .or_else(|| crate::acp::unread::glance(text))
        .unwrap_or_else(|| line(About::Other, first_sentence(text)))
}

/// The first sentence of `text`'s first line with words on it.
pub(crate) fn first_sentence(text: &str) -> &str {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    line.find(". ").map_or(line, |at| &line[..=at])
}

/// Extracts a schedule id from `schedules::runner::prompt_of`'s findings attachment
/// (`[schedule-<id>.md]`) or notes path (`/schedules/<id>/notes.md`), when present.
fn schedule_id_in(rest: &str) -> String {
    if let Some(after) = rest.split_once(". What it found is in ").map(|(_, r)| r) {
        if let Some(id) = after.split_once("[schedule-").and_then(|(_, r)| r.split_once(".md]")).map(|(id, _)| id) {
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return id.to_string();
            }
        }
    }
    if let Some(after) = rest.split_once(". Its notes are in ").map(|(_, r)| r) {
        if let Some(id) = after.split_once("/schedules/").and_then(|(_, r)| r.split_once("/notes.md")).map(|(id, _)| id) {
            if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return id.to_string();
            }
        }
    }
    String::new()
}

/// Shortens one `Cause::said` reason from a schedule run into concise card wording.
fn concise_one_why(w: &str) -> String {
    let w = w.trim().trim_end_matches('.');
    if w == "run because its watch printed something new" {
        return "new output".into();
    }
    if w == "run because its watch's output changed" {
        return "changed".into();
    }
    if let Some(n) = w.strip_prefix("run because its watch printed ").and_then(|r| r.strip_suffix(" new lines")) {
        return format!("{n} new");
    }
    if w == "run by hand" {
        return "manual".into();
    }
    if w == "fired by a script" {
        return "fired".into();
    }
    if let Some(n) = w.strip_prefix("fired ").and_then(|r| r.strip_suffix(" times")) {
        return format!("fired {n}×");
    }
    if let Some(title) = w.strip_prefix("fired for “").and_then(|r| r.strip_suffix('”')) {
        return title.to_string();
    }
    if let Some(what) = w.strip_prefix("run for ") {
        return what.to_string();
    }
    if let Some(rest) = w.strip_prefix("its ") {
        let (base, from) = rest.split_once(", here as ").map_or((rest, None), |(b, f)| (b, f.strip_suffix(" didn't take it")));
        let (at, late) = base.split_once(" run, late:").map_or_else(|| (base.strip_suffix(" run"), false), |(a, _)| (Some(a), true));
        if let Some(at) = at.filter(|a| !a.is_empty()) {
            return match (late, from) {
                (false, None) => at.to_string(),
                (true, None) => format!("{at} (late)"),
                (false, Some(other)) => format!("{at} (from {other})"),
                (true, Some(other)) => format!("{at} (late, from {other})"),
            };
        }
    }
    w.to_string()
}

/// Parses a schedule run's message (`schedules::runner::prompt_of`) into its card glance:
/// the schedule (as a clickable `Glance::schedule` link) and its concise trigger reason.
pub(crate) fn schedule(text: &str) -> Option<Glance> {
    const FROM: &str = "This comes from the schedule “";
    // Codealong's paragraph is the message's last: another message, or the schedule's own
    // prompt, may quote its words.
    // It's one line: one that starts as it does and goes on is someone else's words.
    let line = text.rsplit_once("\n\n").map_or(text, |(_, last)| last).strip_prefix(FROM).filter(|l| !l.contains('\n'))?;
    // The name ends at the first closing quote that what Codealong says after it follows, a name
    // holding quotes of its own.
    const WAITED: &str = ", for runs that waited for your turn to end";
    let after = |rest: &str| {
        rest == "." || rest.starts_with(": ") || rest.starts_with(&format!("{WAITED}: ")) || rest.starts_with(". What it found is in ") || rest.starts_with(". Its notes are in ")
    };
    let end = line.match_indices('”').map(|(at, _)| at).find(|&at| after(&line[at + "”".len()..]))?;
    let (name, rest) = (&line[..end], &line[end + "”".len()..]);
    let id = schedule_id_in(rest);
    // Why it ran, up to what Codealong says of its files and notes.
    let why = rest.trim_start_matches(WAITED).strip_prefix(": ").map(|w| {
        let end = [". What it found is in ", ". Its notes are in "].iter().filter_map(|m| w.find(m)).min().unwrap_or(w.len());
        w[..end].trim().trim_end_matches('.').split("; ").map(concise_one_why).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
    });
    let title = cut(name);
    let line = match why.filter(|w| !w.is_empty()) {
        Some(w) => cut(&format!("{title} · {w}")),
        None => title.clone(),
    };
    let parts = vec![Part { line, ..Part::default() }];
    Some(Glance { about: About::Schedule, schedule: Some(Named { key: id, title }), parts, ..Glance::default() })
}

/// `s` on one line, cut short past `MOST` characters.
pub fn cut(s: &str) -> String {
    crate::util::truncate(&s.split_whitespace().collect::<Vec<_>>().join(" "), MOST)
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
    fn any_other_message_is_its_first_sentence_on_one_line() {
        assert_eq!(of("Check the deploy. Then tell me.").words(), "Check the deploy.");
        assert_eq!(of("\n\nReview pull request #7 in o/r\n\nIts diff is in pr-7.diff.").words(), "Review pull request #7 in o/r");
        assert_eq!(of("Check the deploy.").about, About::Other);
        let long = "word ".repeat(80);
        let line = of(&long).words();
        assert!(line.chars().count() == MOST && line.ends_with('…'), "{line}");
    }

    #[test]
    fn an_items_further_lines_go_under_it() {
        assert_eq!(item("ana commented: “Two:\n- one\n\n- two”"), "- ana commented: “Two:\n  - one\n\n  - two”");
        assert_eq!(item("ken approved it."), "- ken approved it.");
    }

    /// Codealong resuming a stopped session to tell it something says so first (send.rs
    /// `tell_waking`); the card is about what it came to tell.
    #[test]
    fn one_that_resumed_its_session_is_about_what_it_tells() {
        let news = "On your PR #1 “Fix it” (https://github.com/o/r/pull/1):\n- ken approved it.\nIt's ready to merge.";
        let resumed = format!("{}\n\n{news}", crate::send::RESUMED_TO_TELL);
        assert_eq!(of(&resumed), of(news));
        assert_eq!(of(&resumed).about, About::Pr);
    }

    /// Codealong's own message starts with one bracketed line naming what it's about, as its card
    /// reads the text, rather than a paragraph of who sent it (2026-12-05). A line that only
    /// starts as it does, without its end, is someone's words.
    #[test]
    fn what_codealong_sends_by_itself_starts_with_a_line_naming_what_its_about() {
        let news = "On your PR #7 “Fix it” (https://github.com/o/r/pull/7):\n- ken approved it.\nReady to merge. Not a go-ahead to merge.";
        assert_eq!(by_codealong(news), format!("[Codealong · PR news · not from your user; reply here]\n{news}"));
        let helper = "Your helper “Check” (claude:claude:h1) ended its turn.";
        assert!(by_codealong(helper).starts_with("[Codealong · helper news · "), "{}", by_codealong(helper));
        assert!(by_codealong(crate::start::CARRY_ON).starts_with("[Codealong · carry on · "));
        // Resumed to tell it, it's about what it tells.
        assert!(by_codealong(&format!("{}\n\n{news}", crate::send::RESUMED_TO_TELL)).starts_with("[Codealong · PR news · "));
        assert_eq!(from_codealong(&by_codealong(news)), Some(news));
        assert_eq!(from_codealong("[Codealong · draft] notes"), None);
        assert_eq!(from_codealong("[Codealong · draft] notes\nnot from your user; reply here]"), None);
        assert_eq!(from_codealong("[Codealong · PR news · not from your user; reply here]stuck on"), None);
        // On one line, as Claude Code's `last-prompt` keeps it, what was said follows a space.
        let helper_news = by_codealong(helper);
        assert_eq!(from_codealong(&helper_news.replace('\n', " ")), Some(helper));
        assert_eq!(from_codealong(helper_news.lines().next().unwrap()), Some(""));
    }

    /// A PR's news its session held while a turn ran showed on the Mac and the phone as a bubble of
    /// yours (2026-12-05): held, it says it's Codealong's and what its card does, as worded now or
    /// before, and a message of yours stays yours.
    #[test]
    fn a_held_message_of_codealongs_says_what_its_card_does() {
        let news = "On your PR #7 “Fix it” (https://github.com/o/r/pull/7):\n- ken approved it.\nReady to merge. Not a go-ahead to merge.";
        for text in [by_codealong(news), format!("{}\n\n{news}", FROM_CODEALONG_ITSELF_BEFORE[0])] {
            let mut m = crate::model::QueuedMessage::new("q1", 1, text);
            mark_held(&mut m);
            let own = m.own.clone().unwrap();
            assert_eq!((own.said.as_str(), own.glance.words(), own.glance.about), (news, "ken approved it".to_string(), About::Pr));
            // Not as another session's message, which a Mac before 2026-12-05 would take it for
            // (review of #604).
            assert_eq!(m.said, None);
            assert!(serde_json::to_value(&m).unwrap().get("said").is_none());
        }
        let mut yours = crate::model::QueuedMessage::new("q2", 2, "On your PR #7 rename the flag.");
        mark_held(&mut yours);
        assert_eq!(yours.own, None);
        // Listed by its first line alone (Aside's), it has nothing past its header to show.
        let mut listed = crate::model::QueuedMessage::new("q3", 3, header(About::Pr));
        mark_held(&mut listed);
        assert_eq!(listed.own, None);
    }
}
