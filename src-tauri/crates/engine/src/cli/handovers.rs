//! `codealong bot hand-over`, `hand-back` and `hand-overs`: work one bot hands another to see
//! through (bots/handover.rs), given, handed back and listed. The first two are a bot session's, or
//! your own terminal's for work you hand over yourself, and go the way every change to a bot does
//! (cli/bot.rs, `Op::HandOver`).

use anyhow::{bail, Result};

use super::bot::message_of;
use super::*;
use crate::bots::handover::{self, Do, State};
use crate::bots::{self, Op};
use crate::util::now_ms;

#[derive(Args, Debug)]
pub(super) struct HandOverArgs {
    /// The bot to hand it to: `bot:<slug>`, its slug, its name or its id. `bot list` has them, with what each takes.
    #[arg(required_unless_present = "withdraw")]
    pub(super) bot: Option<String>,
    /// What's wanted, with all the bot needs to know to do it; `-` reads it from stdin.
    #[arg(allow_hyphen_values = true)]
    pub(super) brief: Option<String>,
    /// What's wanted, from a file.
    #[arg(long, conflicts_with = "brief")]
    pub(super) brief_file: Option<String>,
    /// The PR (`owner/name#12` or its URL), todo, session or schedule it's about. A PR or a todo is with one bot at a time: another hand-over about it is turned down until this one is back. Give it more than once for more.
    #[arg(long)]
    pub(super) about: Vec<String>,
    /// From a bot's session, send your user's own words along, quoted as theirs: what they wrote you last, or with `--yours="<their message>"` that one, whole, as they wrote it in the last two days. Codealong checks they did. Without it, the bot is told no go-ahead of theirs came with it.
    #[arg(long, value_name = "MESSAGE", num_args = 0..=1, require_equals = true, default_missing_value = "", allow_hyphen_values = true)]
    pub(super) yours: Option<String>,
    /// Take one back from the bot that has it, by its id (`ho-…`), which is told to stop.
    #[arg(long, value_name = "ID", conflicts_with_all = ["bot", "brief", "brief_file", "about", "yours"])]
    pub(super) withdraw: Option<String>,
    /// Why it's taken back.
    #[arg(long, requires = "withdraw", allow_hyphen_values = true)]
    pub(super) reason: Option<String>,
}

#[derive(Args, Debug)]
pub(super) struct HandBackArgs {
    /// Its id (`ho-…`), as the message that brought it says.
    pub(super) id: String,
    /// What came of it, or with `--not-mine` whose it is; `-` reads it from stdin.
    #[arg(allow_hyphen_values = true)]
    pub(super) message: Option<String>,
    /// The same, from a file.
    #[arg(long, conflicts_with = "message")]
    pub(super) message_file: Option<String>,
    /// It isn't yours to do: the bot that handed it over is told so, with whose you say it is.
    #[arg(long)]
    pub(super) not_mine: bool,
}

#[derive(Args, Debug)]
pub(super) struct HandOversArgs {
    /// A bot, for what it has and what it handed over. Left out in a bot's session, that bot; in your own terminal, every bot.
    pub(super) bot: Option<String>,
    /// Those that are over too, for the month they're kept.
    #[arg(long)]
    pub(super) all: bool,
}

/// A hand-over as its command prints it for an agent: with what it came to in words, which say
/// what's left to it when the bot at the other end wasn't told.
#[derive(Serialize)]
pub(super) struct Printed<'a> {
    #[serde(flatten)]
    hand_over: &'a handover::HandOver,
    note: String,
}

impl<'a> Printed<'a> {
    pub(super) fn of(h: &'a handover::HandOver, bots: &bots::File) -> Printed<'a> {
        Printed { hand_over: h, note: handover::done_words(h, bots) }
    }
}

pub(super) fn over(a: HandOverArgs) -> Result<Op> {
    let hand = match a.withdraw {
        Some(id) => Do::Withdraw { id, reason: a.reason.unwrap_or_default() },
        None => Do::Give { to: a.bot.unwrap_or_default(), brief: message_of(a.brief, a.brief_file)?, about: a.about, yours: a.yours },
    };
    Ok(Op::HandOver { hand })
}

pub(super) fn back(a: HandBackArgs) -> Result<Op> {
    Ok(Op::HandOver { hand: Do::Back { id: a.id, text: message_of(a.message, a.message_file)?, not_mine: a.not_mine } })
}

/// Lists hand-overs, the words of those a boundary group keeps from this session left out.
pub(super) fn list(c: &mut Client, a: HandOversArgs, json: bool) -> Result<()> {
    let of = match a.bot {
        Some(name) => match bots::load()?.find(&name) {
            Some(b) => Some(b.id.clone()),
            None => bail!("There's no bot named {name}. `codealong bot list` lists them."),
        },
        None => match find_me(c)?.0 {
            Some(me) => c.board()?.session(&me).and_then(|(_, s)| s.bot.as_ref()).map(|b| b.id.clone()),
            None => None,
        },
    };
    let cfg = c.cfg()?.clone();
    let reader = c.reader()?;
    let shown = handover::shown_in(&crate::config::support_dir(), &cfg, reader.as_ref(), of.as_deref(), a.all)?;
    if json {
        return print_json(&shown);
    }
    if shown.is_empty() {
        println!("{}", if a.all { "No hand-overs in the last month." } else { "No open hand-overs." });
    }
    let now = now_ms();
    for s in &shown {
        print!("{}", lines(s, now));
    }
    Ok(())
}

/// One hand-over in a terminal: who has it and from whom, then its words.
fn lines(s: &handover::Shown, now: i64) -> String {
    let h = &s.hand_over;
    let to = s.to_bot.as_deref().unwrap_or("a bot that's gone");
    let from = match (&s.from_bot, h.from.is_empty()) {
        (Some(b), _) => b.as_str(),
        (None, true) => "you",
        (None, false) => "a bot that's gone",
    };
    let stands = match h.state {
        State::Open => "open",
        State::Done => "done",
        State::Returned => "handed back, not its own",
        State::Withdrawn => "taken back",
    };
    let about = if h.about.is_empty() { String::new() } else { format!(" · {}", h.about.join(", ")) };
    let mut out = format!("{}  {from} → {to} · {stands} · {} ago{about}\n", h.id, ago(now - h.at));
    let said = [Some(h.brief.as_str()), h.yours.as_deref(), h.back.as_ref().map(|b| b.text.as_str())];
    for text in said.into_iter().flatten().filter(|t| !t.trim().is_empty()) {
        for l in text.trim().lines() {
            out.push_str(&format!("    {l}\n"));
        }
    }
    if s.cut {
        out.push_str("    (Some of what was said stays in its boundary.)\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(args: &[&str]) -> std::result::Result<Cmd, clap::Error> {
        Cli::try_parse_from(["codealong", "bot"].iter().chain(args)).map(|c| c.cmd)
    }

    #[test]
    fn a_hand_over_takes_your_words_only_by_an_equals_sign_so_the_brief_is_never_one() {
        let give = |args: &[&str]| match cmd(args) {
            Ok(Cmd::Bot { cmd: bot::BotCmd::HandOver(a) }) => over(a).unwrap(),
            other => panic!("{other:?}"),
        };
        let of = |yours: Option<&str>, about: &[&str]| Op::HandOver { hand: Do::Give { to: "ops".into(), brief: "Ship it.".into(), about: about.iter().map(|a| a.to_string()).collect(), yours: yours.map(str::to_string) } };
        assert_eq!(give(&["hand-over", "ops", "Ship it."]), of(None, &[]));
        assert_eq!(give(&["hand-over", "ops", "--yours", "Ship it.", "--about", "northwind/web#12", "--about", "t-1"]), of(Some(""), &["northwind/web#12", "t-1"]));
        assert_eq!(give(&["hand-over", "ops", "Ship it.", "--yours=yes, go"]), of(Some("yes, go"), &[]));
        assert_eq!(give(&["hand-over", "--withdraw", "ho-1", "--reason", "No need."]), Op::HandOver { hand: Do::Withdraw { id: "ho-1".into(), reason: "No need.".into() } });
        assert!(cmd(&["hand-over"]).is_err(), "a bot, or one to take back");
        assert!(cmd(&["hand-over", "ops", "x", "--withdraw", "ho-1"]).is_err());
        let Ok(Cmd::Bot { cmd: bot::BotCmd::HandBack(a) }) = cmd(&["hand-back", "ho-1", "--not-mine", "It's security's."]) else { panic!() };
        assert_eq!(back(a).unwrap(), Op::HandOver { hand: Do::Back { id: "ho-1".into(), text: "It's security's.".into(), not_mine: true } });
    }

    /// An agent reads the JSON alone, so what's left for it to do is in there.
    #[test]
    fn an_agent_is_told_when_what_came_of_it_reached_nobody() {
        let back = handover::Back { text: "Out.".into(), ..Default::default() };
        let h = handover::HandOver { id: "ho-1".into(), from: "b-1".into(), state: State::Done, back: Some(back), ..Default::default() };
        let printed = serde_json::to_value(Printed::of(&h, &bots::File::default())).unwrap();
        assert_eq!((printed["id"].as_str(), printed["back"]["told"].as_bool()), (Some("ho-1"), Some(false)));
        assert!(printed["note"].as_str().is_some_and(|n| n.contains("tell your user what came of it")), "{printed}");
    }

    #[test]
    fn a_list_says_who_has_each_and_where_it_stands() {
        let hand_over = handover::HandOver { id: "ho-1".into(), to: "b-2".into(), from: "b-1".into(), brief: "Ship it.\nWatch the rollout.".into(), about: vec!["northwind/web#12".into()], at: 0, ..Default::default() };
        let shown = handover::Shown { hand_over: hand_over.clone(), from_bot: Some("bot:lead".into()), to_bot: Some("bot:ops".into()), cut: false };
        assert_eq!(lines(&shown, 120_000), "ho-1  bot:lead → bot:ops · open · 2m ago · northwind/web#12\n    Ship it.\n    Watch the rollout.\n");
        let back = handover::Back { at: 60_000, text: String::new(), ..Default::default() };
        let cut = handover::Shown { hand_over: handover::HandOver { from: String::new(), about: vec![], brief: "Ship it.".into(), state: State::Done, back: Some(back), ..hand_over }, from_bot: None, to_bot: None, cut: true };
        assert_eq!(lines(&cut, 120_000), "ho-1  you → a bot that's gone · done · 2m ago\n    Ship it.\n    (Some of what was said stays in its boundary.)\n");
    }
}
