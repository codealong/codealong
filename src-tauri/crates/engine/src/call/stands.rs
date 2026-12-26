//! Where things stand with who you called, as their voice is told it before anything is said
//! (`Dial::prompt`): the voice is a model of its own that has none of their work, and it's what
//! answers “what's going on?”. So it's told what you'd see if you looked: what a bot looks after,
//! its status line and what it asks you, or what a session is on, with the last of what the two of
//! you said. It's a start, not all they know: what isn't here the voice passes on (`prompt`).
//!
//! Only what the call's voice may have (`Reader`, boundary.rs) is in it, and a bot's conversation
//! whole or not at all (`actions::bots::conversation_in`).

use codealong_peer::api::Question;
use codealong_peer::bots::{BotAsk, BotEntry, BotEntryKind as Kind};

use crate::boundary::Reader;
use crate::config::Config;
use crate::model::{Board, Lane, Session, Status};
use crate::transcript::Item;
use crate::util;

/// How much of what was said the voice is told, the latest of it, and of any one thing in that; the
/// last thing of all is what you're likeliest to ask about, and has more. Codex takes about 32,000
/// characters before a call (codex/voice.rs).
const SAID_CHARS: usize = 7_000;
const ONE_CHARS: usize = 600;
const LAST_CHARS: usize = 1_800;
/// How much of a bot's standing prompt says what it looks after.
const ROLE_CHARS: usize = 600;
/// How many of the questions a bot has open it's told of, the latest.
const ASKS: usize = 6;
/// How many entries of a bot's conversation, and items of a session's, that's looked for in: a
/// session's are mostly its calls.
const ENTRIES: u32 = 40;
const ITEMS: usize = 200;

/// One thing said, and by whom, as the voice is told it.
struct Said {
    at: i64,
    who: String,
    text: String,
}

/// `text` as someone would hear it: on one line, its links by their words and its code left out.
fn plain(text: &str, max: usize) -> String {
    let (prose, _) = super::without_code(text);
    util::clip(&util::strip_links(&prose).replace("**", ""), max)
}

/// The latest of what was said that fits, oldest first.
fn lately(said: Vec<Said>, now: i64) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut left = SAID_CHARS;
    for s in said.into_iter().rev() {
        let text = plain(&s.text, if lines.is_empty() { LAST_CHARS } else { ONE_CHARS });
        if text.is_empty() {
            continue;
        }
        let line = format!("- {}, {}: {text}", util::ago_words(s.at, now), s.who);
        let long = line.chars().count();
        if long > left {
            break;
        }
        left -= long;
        lines.push(line);
    }
    lines.reverse();
    (!lines.is_empty()).then(|| format!("What was said lately, oldest first:\n{}", lines.join("\n")))
}

const YOU: &str = "your user";
const ME: &str = "you";

/// What of a bot's conversation the voice is told: what you wrote, what it answered and said by
/// itself, and what its other turns came to.
fn of_entries(entries: Vec<BotEntry>) -> Vec<Said> {
    let said = |e: BotEntry| {
        let who = match e.kind {
            Kind::You => YOU.to_string(),
            Kind::Reply | Kind::Post => ME.to_string(),
            Kind::Ask => "you, asking your user".to_string(),
            Kind::Turn if e.cause.is_empty() => "you, working by yourself".to_string(),
            Kind::Turn => format!("you, working by yourself ({})", util::clip(&e.cause, 80)),
            Kind::TookOver | Kind::Dismiss => return None,
        };
        // The question itself, with its choices, says more than all that's written above it.
        let text = if e.kind == Kind::Ask && !e.questions.is_empty() { asked(&e.title, "", &e.questions) } else { e.text };
        Some(Said { at: e.at, who, text })
    };
    entries.into_iter().filter_map(said).collect()
}

/// What a session's conversation has of the two of you, on calls before this one too: not its
/// tools' calls, nor what others sent it.
fn of_items(items: Vec<Item>) -> Vec<Said> {
    let said = |i: Item| {
        let (who, text) = match i.kind {
            "you" => (YOU, i.text),
            "agent" => (ME, i.text),
            "codealong" => (YOU, super::said_on_call(&i.text)?.to_string()),
            _ => return None,
        };
        Some(Said { at: i.at, who: who.into(), text })
    };
    items.into_iter().filter(|i| !i.withdrawn).filter_map(said).collect()
}

/// What a bot asked you, in a line: what it's about, and each question with its choices.
fn asked(title: &str, text: &str, questions: &[Question]) -> String {
    let each = questions.iter().map(|q| {
        let choices: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
        if choices.is_empty() { q.question.clone() } else { format!("{} ({})", q.question, choices.join(" / ")) }
    });
    let about = [title, text].into_iter().filter(|t| !t.is_empty()).map(|t| format!("{}.", t.trim().trim_end_matches('.')));
    about.chain(each).collect::<Vec<_>>().join(" ")
}

/// What a bot asks you that you haven't answered.
fn asking(asks: &[BotAsk]) -> Option<String> {
    let latest = &asks[asks.len().saturating_sub(ASKS)..];
    let lines: Vec<String> = latest.iter().map(|a| format!("- {}", plain(&asked(&a.title, &a.text, &a.questions), LAST_CHARS))).collect();
    (!lines.is_empty()).then(|| format!("Waiting on your user's answer:\n{}", lines.join("\n")))
}

/// What it's at as the call begins.
fn at(s: &Session) -> String {
    let what = s.excerpt.as_deref().map(|e| plain(e, 200)).filter(|e| !e.is_empty());
    let is = match s.status {
        Status::Working => "At work now",
        _ if crate::send::waits_on_you(s) => "Waiting on your user at a prompt, on screen",
        _ => return "Not at work on anything just now.".into(),
    };
    what.map_or_else(|| format!("{is}."), |what| format!("{is}: {what}"))
}

/// What a session is and where it works.
fn about(lane: &Lane, s: &Session) -> String {
    let named = [("called", s.title.as_str()), ("project", lane.project.as_str()), ("branch", s.branch.as_deref().unwrap_or_default())];
    let named: Vec<String> = named.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k} “{v}”")).collect();
    let mut out = format!("You're a session of a coding agent, {}.", named.join(", "));
    if let Some(first) = s.first_prompt.as_deref().map(|p| plain(p, ONE_CHARS)).filter(|p| !p.is_empty()) {
        out.push_str(&format!("\nYour user started you with: {first}"));
    }
    out
}

/// Where things stand with who's called, for `reader`'s voice: "" when there's nothing it's told.
pub(super) fn of(board: &Board, archived: &crate::archived::ArchivedIndex, cfg: &Config, support: &std::path::Path, reader: &Reader, found: Option<(&Lane, &Session)>, bot: Option<&crate::bots::Item>, now: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(item) = bot {
        let page = codealong_peer::api::params::BotPage { bot: item.bot.id.clone(), before: None, limit: ENTRIES };
        // What it's kept from having of the conversation, it's kept from having of the bot.
        let Ok(said) = crate::actions::bots::conversation_in(support, cfg, board, Some(reader), &page, false) else { return String::new() };
        let role = item.bot.prompt.trim().split("\n\n").next().unwrap_or_default();
        parts.extend(Some(plain(role, ROLE_CHARS)).filter(|r| !r.is_empty()).map(|r| format!("What you look after: {r}")));
        parts.extend(item.status.as_ref().map(|s| format!("Your status line, from {}: {}", util::ago_words(s.at, now), plain(&s.line, ONE_CHARS))));
        parts.extend(found.map(|(_, s)| at(s)));
        parts.extend(asking(&item.asks));
        parts.extend(lately(of_entries(said.entries), now));
    } else if let Some((lane, s)) = found.filter(|(_, s)| crate::boundary::may_read(cfg, Some(reader), &s.account)) {
        parts.push(about(lane, s));
        parts.push(at(s));
        let may_read = |k: &str| {
            let acc = board.session(k).or_else(|| archived.get(k)).map(|(_, x)| x.account.as_str()).or_else(|| crate::boundary::account_of_key(k));
            if acc.is_some_and(|a| crate::boundary::may_read(cfg, Some(reader), a)) { Ok(()) } else { Err(String::new()) }
        };
        let said = crate::transcript::page_with(board, archived, cfg, &s.key, None, ITEMS, may_read).map(|p| of_items(p.items)).unwrap_or_default();
        // A record that doesn't read still has the end of its last reply on the board.
        let tail = || s.reply_tail.iter().map(|t| Said { at: s.last_activity, who: ME.into(), text: t.clone() }).collect();
        parts.extend(lately(if said.is_empty() { tail() } else { said }, now));
    }
    parts.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AccountCfg, BoundaryCfg};
    use codealong_peer::api::Choice;

    const NOW: i64 = 1_800_000_000_000;
    const MIN: i64 = 60_000;

    fn entry(kind: Kind, ago: i64, text: &str) -> BotEntry {
        BotEntry { kind, at: NOW - ago * MIN, text: text.into(), session: "claude:claude:s1".into(), ..Default::default() }
    }

    fn question(question: &str, choices: &[&str]) -> Question {
        let options = choices.iter().map(|l| Choice { label: l.to_string(), description: None, recommended: false, preview: None }).collect();
        Question { question: question.into(), header: None, options, multi_select: false, form: None }
    }

    fn reader() -> Reader {
        Reader { account: "codex".into(), qualifies: true }
    }

    fn cfg() -> Config {
        let account = |name: &str, harness: &str| AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        Config { accounts: vec![account("claude", "claude"), account("codex", "codex")], ..Config::default() }
    }

    /// A bot with a conversation, on a board of its own, in the data folder `dir`.
    fn bot(dir: &std::path::Path) -> Board {
        crate::bots::voice::append_in(dir, "b-1", &[
            entry(Kind::You, 90, "Is the importer done?"),
            entry(Kind::Reply, 89, "It's merged: [#212](https://github.com/northwind/shop/pull/212).\n\n```sh\ngit log\n```\n\nIt skipped **14** rows."),
            BotEntry { title: "Rows".into(), questions: vec![question("Import them anyway?", &["Yes", "No"])], ..entry(Kind::Ask, 88, "Fourteen rows have no SKU.") },
            BotEntry { cause: "the morning watch".into(), ..entry(Kind::Turn, 5, "Nothing changed overnight.") },
            entry(Kind::TookOver, 4, "Session 2 took over"),
        ])
        .unwrap();
        let ask = BotAsk { id: "ask-1".into(), title: "Checkout redirect".into(), questions: vec![question("Merge it now?", &["Merge now", "Hold it"])], ..Default::default() };
        let item = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), slug: "northwind".into(), name: "Northwind".into(), prompt: "You keep the shop's pull requests\nmoving.\n\n## How\n\nRead your notes first.".into(), account: "claude".into(), ..Default::default() },
            status: Some(crate::bots::voice::StatusLine { line: "2 sessions need you".into(), at: NOW - 10 * MIN, ..Default::default() }),
            asks: vec![ask],
            ..Default::default()
        };
        Board { bots: vec![item], ..Board::default() }
    }

    #[test]
    fn a_bots_voice_starts_from_what_it_looks_after_and_said_last() {
        let dir = crate::store::test_dir("call-stands-bot");
        let board = bot(&dir);
        let told = of(&board, &crate::archived::ArchivedIndex::default(), &cfg(), &dir, &reader(), None, board.bots.first(), NOW);
        assert_eq!(
            told,
            "What you look after: You keep the shop's pull requests moving.\n\nYour status line, from 10 minutes ago: 2 sessions need you\n\nWaiting on your user's answer:\n- Checkout redirect. Merge it now? (Merge now / Hold it)\n\nWhat was said lately, oldest first:\n- an hour ago, your user: Is the importer done?\n- an hour ago, you: It's merged: #212. It skipped 14 rows.\n- an hour ago, you, asking your user: Rows. Import them anyway? (Yes / No)\n- 5 minutes ago, you, working by yourself (the morning watch): Nothing changed overnight."
        );
    }

    #[test]
    fn a_voice_a_boundary_keeps_out_is_told_nothing_of_a_bot() {
        let dir = crate::store::test_dir("call-stands-kept");
        let mut board = bot(&dir);
        let mut cfg = cfg();
        cfg.boundaries = vec![BoundaryCfg { name: "work".into(), accounts: vec!["claude".into()], require_commercial: false, ..Default::default() }];
        assert_eq!(of(&board, &crate::archived::ArchivedIndex::default(), &cfg, &dir, &reader(), None, board.bots.first(), NOW), "");
        // Nor of one that has left the group, while its conversation is still what it said there.
        board.bots[0].bot.account = "codex".into();
        assert_eq!(of(&board, &crate::archived::ArchivedIndex::default(), &cfg, &dir, &reader(), None, board.bots.first(), NOW), "");
    }

    #[test]
    fn a_sessions_voice_is_told_what_its_on_and_the_two_of_you_said() {
        let item = |kind: &'static str, text: &str| crate::transcript::item(NOW - 3 * MIN, kind, text);
        let said = lately(of_items(vec![item("you", "Fix the redirect"), item("tool", "Bash · `npm test`"), item("peer", "Heads up"), item("codealong", "CI failed on #212"), item("agent", "Fixed. Shall I push?"), item("codealong", &crate::call::told(&crate::call::Asked { words: vec!["Yes, push it".into()], before: vec![] }, false))]), NOW);
        assert_eq!(said.unwrap(), "What was said lately, oldest first:\n- 3 minutes ago, your user: Fix the redirect\n- 3 minutes ago, you: Fixed. Shall I push?\n- 3 minutes ago, your user: Yes, push it");
        // One whose record isn't there to read has what the board does.
        let mut s = Session { title: "Checkout redirect".into(), status: Status::Working, excerpt: Some("Running `npm test`".into()), first_prompt: Some("Fix the redirect".into()), reply_tail: Some("Fixed. Shall I push?".into()), last_activity: NOW, branch: Some("redirect".into()), ..crate::fixtures::session("claude:claude:s9") };
        let lane = Lane { project: "Northwind".into(), ..crate::fixtures::lane("/tmp/northwind", vec![]) };
        let told = |s: &Session| of(&Board::default(), &crate::archived::ArchivedIndex::default(), &cfg(), std::path::Path::new("/nonexistent"), &reader(), Some((&lane, s)), None, NOW);
        assert_eq!(
            told(&s),
            "You're a session of a coding agent, called “Checkout redirect”, project “Northwind”, branch “redirect”.\nYour user started you with: Fix the redirect\n\nAt work now: Running `npm test`\n\nWhat was said lately, oldest first:\n- just now, you: Fixed. Shall I push?"
        );
        s.status = Status::Idle;
        assert!(told(&s).contains("Not at work on anything just now."));
        let mut kept = cfg();
        kept.boundaries = vec![BoundaryCfg { name: "work".into(), accounts: vec!["claude".into()], require_commercial: false, ..Default::default() }];
        assert_eq!(of(&Board::default(), &crate::archived::ArchivedIndex::default(), &kept, std::path::Path::new("/nonexistent"), &reader(), Some((&lane, &s)), None, NOW), "", "a boundary keeps it from this voice");
    }

    #[test]
    fn a_long_conversation_is_told_from_its_end() {
        let said = |n: usize, long: usize| (0..n).map(|i| Said { at: NOW, who: ME.into(), text: format!("{i}: {}", "word ".repeat(long)) }).collect::<Vec<_>>();
        let told = lately(said(60, 400), NOW).unwrap();
        assert!(told.chars().count() < SAID_CHARS + 100, "{}", told.chars().count());
        let lines: Vec<&str> = told.lines().skip(1).collect();
        assert!(lines.last().unwrap().contains("you: 59: ") && lines.last().unwrap().chars().count() > LAST_CHARS, "the last is there, and at more length");
        assert!(lines.len() > 5 && lines[0].chars().count() < ONE_CHARS + 40);
        assert_eq!(lately(said(0, 0), NOW), None);
    }
}
