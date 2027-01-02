//! This machine's bots as another device asks about them (`api::BOT_CONVERSATION`,
//! `api::BOT_SEND`, `api::BOT_ANSWER`, `api::BOT_PAUSE`, `api::BOT_FRESH`, `api::BOT_DISMISS`): a
//! page of one's conversation, what you write to one, pausing it or starting it afresh, and
//! dismissing its ask, as the windows' own `bot_conversation` and `bot_op` (calls.rs) read and send
//! them. The bots themselves go to a device in its feed (peerfeed.rs `bot_cards`).

use std::path::PathBuf;

use codealong_peer::api::{params, BotChanged, BotConversation, BotEntry, BotEntryKind, BotSent};
use serde_json::Value;

use super::{boundary_reader_for, cfg, say_may_keep, to_value, Call, From};
use crate::bots::{self, voice, Item, Op};
use crate::config::{support_dir, Config};
use crate::engine::Handle;
use crate::model::Board;
use crate::sentfile::Cited;
use crate::util::{now_ms, words};

/// The most entries a page of a bot's conversation has, as the windows' own request reads it.
const MOST: u32 = 1_000;

/// What's written to a bot goes as yours (bots/mod.rs `Op::Send` with no session asking), so
/// only you write it: at a window here or on your phone, which runs no agents. Not another
/// machine, where an agent may have asked, nor the command, which writes to a bot with `codealong
/// bot send` and says which session sent it.
fn yours(from: &From) -> Result<(), String> {
    match from {
        From::Here | From::Phone => Ok(()),
        From::Device => Err("What's written to a bot goes to it as yours, so it's written at its machine or from your phone, not from another machine.".into()),
        From::Command(_) => Err(COMMAND_WRITES.into()),
    }
}

const COMMAND_WRITES: &str = "The command writes to a bot with `codealong bot send`, which says who sent it, and only its user answers a bot's question.";

/// The command never asks for these: it has `codealong bot send` of its own (`yours`).
pub(super) fn bot_is_yours(_: &Value) -> Result<(), String> {
    Err(COMMAND_WRITES.into())
}

/// Pausing a bot, resuming it and starting it afresh are yours too, as what's written to one is
/// (`yours`): at a window here or on your phone. Not another machine, where an agent may have
/// asked, nor the command, which has `codealong bot pause`, `bot resume` and `bot fresh`.
fn yours_to_run(from: &From) -> Result<(), String> {
    match from {
        From::Here | From::Phone => Ok(()),
        From::Device => Err("A bot is paused, resumed or started afresh at its machine or from your phone, not from another machine.".into()),
        From::Command(_) => Err(COMMAND_RUNS.into()),
    }
}

/// Merging what a bot's ask offers acts as you on GitHub: at a window here or on your phone. Not another
/// machine, where an agent may have asked, nor the command, which never merges.
fn yours_to_merge(from: &From) -> Result<(), String> {
    match from {
        From::Here | From::Phone => Ok(()),
        From::Device => Err("A PR a bot's ask merges is merged by your click at the bot's machine or on your phone, not from another machine.".into()),
        From::Command(_) => super::merge_is_the_windows(&Value::Null),
    }
}

const COMMAND_RUNS: &str = "The command pauses, resumes and starts a bot afresh with `codealong bot pause`, `bot resume` and `bot fresh`.";

/// The command never asks for these: it has commands of its own for them (`yours_to_run`).
pub(super) fn bot_run_is_yours(_: &Value) -> Result<(), String> {
    Err(COMMAND_RUNS.into())
}

/// Dismissing a bot's ask is yours too, as answering it is (`yours`): at a window here or on your
/// phone. Not another machine, where an agent may have asked, nor the command, which has `codealong
/// bot ask --dismiss`.
fn yours_to_dismiss(from: &From) -> Result<(), String> {
    match from {
        From::Here | From::Phone => Ok(()),
        From::Device => Err("A bot's ask is dismissed at its machine or from your phone, not from another machine.".into()),
        From::Command(_) => Err(COMMAND_DISMISSES.into()),
    }
}

const COMMAND_DISMISSES: &str = "The command dismisses a bot's ask with `codealong bot ask --dismiss`.";

/// The command never asks for it: it has `codealong bot ask --dismiss` (`yours_to_dismiss`).
pub(super) fn bot_dismiss_is_yours(_: &Value) -> Result<(), String> {
    Err(COMMAND_DISMISSES.into())
}

/// The bot `name` names among the board's (its id, slug or name).
fn bot_of<'a>(board: &'a Board, name: &str) -> Result<&'a Item, String> {
    bots::find_item(&board.bots, name).ok_or_else(|| format!("There's no bot named {name} on this machine."))
}

/// What peers/answer.rs adds to the params of a page another device asks for when it doesn't read
/// what a bot says along a turn of yours (`proto::BOT_ALONG`): its pages are cut from the
/// conversation without the updates, so where each starts counts what it's sent, and the next
/// page back starts where it says.
pub(crate) const WITHOUT_UPDATES: &str = "withoutUpdates";

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Reads {
    #[serde(rename = "withoutUpdates")]
    without_updates: bool,
}

pub(super) fn bot_conversation(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::BotPage = c.read()?;
    let reads: Reads = c.read()?;
    let cfg = cfg()?;
    let (board, archived) = engine.snapshot();
    let reader = boundary_reader_for(&cfg, &board, &archived, c.from);
    let page = |reader: Option<&crate::boundary::Reader>| conversation_in(&support_dir(), &cfg, &board, reader, &p, !reads.without_updates);
    // What one from outside every group would be handed is the same page, where it's handed any
    // (`MAY_KEEP`). Read first, so what's added between the two isn't in a page said to be kept.
    let outside = matches!(c.from, From::Phone | From::Device).then(|| page(boundary_reader_for(&cfg, &board, &archived, &From::Device).as_ref()).ok()).flatten();
    let may = outside.is_some();
    Ok(say_may_keep(to_value(outside.map_or_else(|| page(reader.as_ref()), Ok)?)?, c.from, may))
}

/// A page of a bot's conversation, as `reader` may have it: none for you (at a window here or
/// on your phone, or at another machine's: actions.rs `asked_by_window`), as the windows read it.
/// One a boundary group keeps out (another machine's command, which reads as from outside every
/// group: actions.rs `boundary_reader_for`) is refused every page of
/// it where the bot runs in a group or ran in one before (`bots::kept_out`), or any of its
/// conversation is of a session that did: what you wrote to it is noted to no session, and can
/// answer one inside a group word for word. Without `updates`, it's cut from the conversation
/// without what a bot said on the way through a turn of yours but its answers (`WITHOUT_UPDATES`).
pub(crate) fn conversation_in(support: &std::path::Path, cfg: &Config, board: &Board, reader: Option<&crate::boundary::Reader>, p: &params::BotPage, updates: bool) -> Result<BotConversation, String> {
    let item = bot_of(board, &p.bot)?;
    // Read once: what's added to it meanwhile, from a session inside a group, isn't in the page
    // without having been looked at.
    let mut all = voice::read_in(support, &item.bot.id);
    if !updates {
        all.retain(|e| e.along != Some(voice::Along::Update));
    }
    may_read(cfg, item, &all, reader)?;
    let limit = match p.limit {
        0 => codealong_peer::bots::PAGE,
        n => n.min(MOST),
    };
    Ok(voice::page_of(all, p.before, limit))
}

/// Whether `reader` may have what bot `item` said, `all` being its whole conversation
/// (`conversation_in`).
fn may_read(cfg: &Config, item: &Item, all: &[BotEntry], reader: Option<&crate::boundary::Reader>) -> Result<(), String> {
    let Some(r) = reader else { return Ok(()) };
    if bots::says_kept_out(cfg, r, item, all) {
        return Err(format!("{} runs in a boundary, or did, so what it says is read on its own machine or your phone.", item.bot.name));
    }
    Ok(())
}

/// The paths a bot named in what it said at `at` (`api::BOT_SAID`), with the files it put in front
/// of you that go with it (`BotEntry::handed`), and the folders one it wrote without its start is
/// taken from: what another device may read of this machine's files for it, as
/// `transcript::cited_at` says for an item of a session's record. The bot is the one `key` is of
/// (`bots::had`). Only what it said here: a path in what it said before it moved to this machine
/// (its session's key names the one it was on) is a file of that one's. Whoever may not read its
/// conversation has none of its files either.
pub(super) fn said_at(support: &std::path::Path, cfg: &Config, board: &Board, archived: &crate::archived::ArchivedIndex, reader: Option<&crate::boundary::Reader>, key: &str, at: u64) -> Result<(Vec<Cited>, Vec<PathBuf>), String> {
    let Some(item) = bots::had_in(board, archived, key) else { return Ok(Default::default()) };
    let all = voice::read_in(support, &item.bot.id);
    may_read(cfg, item, &all, reader)?;
    let its_own = |e: &&BotEntry| !matches!(e.kind, BotEntryKind::You | BotEntryKind::Dismiss | BotEntryKind::TookOver);
    let here = |e: &&BotEntry| !e.session.is_empty() && crate::peerfeed::split_remote(&e.session).is_none();
    let (mut named, mut roots) = (Vec::new(), Vec::new());
    for e in all.iter().filter(|e| u64::try_from(e.at) == Ok(at)).filter(its_own).filter(here) {
        let folders = board.session(&e.session).or_else(|| archived.get(&e.session)).map(|(l, s)| crate::transcript::folders_of(s, Some(l.path.clone()))).unwrap_or_default();
        // What a window draws of it as Markdown, each on its own: a fence left open in one doesn't
        // take in the next.
        let asked = e.questions.iter().flat_map(|q| std::iter::once(q.question.as_str()).chain(q.options.iter().filter_map(|o| o.description.as_deref())));
        named.extend(std::iter::once(e.text.as_str()).chain(asked).flat_map(|text| crate::transcript::cited_in(text, &folders)));
        named.extend(e.handed.iter().flat_map(|h| &h.sent.files).map(|path| Cited { written: path.clone(), path: path.clone() }));
        roots.extend(folders);
    }
    Ok((named, roots))
}

pub(super) fn bot_send(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours(c.from)?;
    let p: params::BotSend = c.read()?;
    to_value(send_in(&support_dir(), &*cfg()?, &engine.board(), &p, now_ms())?)
}

/// Writes to a bot, as yours: its session gets it once it can, or a session starts for it.
pub(crate) fn send_in(support: &std::path::Path, cfg: &Config, board: &Board, p: &params::BotSend, now: i64) -> Result<BotSent, String> {
    let item = bot_of(board, &p.bot)?;
    bots::apply_op_in(support, Op::Send { id: item.bot.id.clone(), text: p.text.clone() }, None, Some(board), cfg, now).map_err(words)?;
    let name = &item.bot.name;
    let message = if item.session.is_some() || item.starting { format!("Sent to {name}: its session takes it as soon as it can.") } else { format!("Sent to {name}: a session starts for it with what you wrote.") };
    Ok(BotSent { message, entry: yours_said(&p.text, now) })
}

pub(super) fn bot_answer(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours(c.from)?;
    let p: params::BotAnswer = c.read()?;
    let support = support_dir();
    let board = engine.board();
    let passing = bot_of(&board, &p.bot).ok().and_then(|item| for_answer(&support, &board, &item.bot.id, p.ask_id.as_deref(), p.at, p.answers.clone(), &p.text));
    let mut sent = answer_in(&support, &*cfg()?, &board, &p, now_ms())?;
    if let Some(said) = pass_on(engine, &support, passing, now_ms()) {
        sent.message = format!("{} {said}", sent.message);
    }
    to_value(sent)
}

/// Your answer to an ask a bot made for its helpers (`bot ask --for`), as they get it: who to,
/// the bot that asked and its session, and the words.
pub(crate) struct ForHelpers {
    bot: String,
    handle: String,
    /// The bot's session that asked, whose boundary group keeps your answer in (`Sender::Given`).
    from: String,
    helpers: Vec<String>,
    words: String,
}

/// What of your answer to bot `bot_id`'s ask goes on to the helpers it was for (`ForHelpers`),
/// read before it's answered, which closes the ask. None for an ask that's for no helper, that
/// isn't open, or that the answer doesn't answer (it's turned down then).
fn for_answer(support: &std::path::Path, board: &Board, bot_id: &str, ask_id: Option<&str>, at: i64, answers: std::collections::BTreeMap<String, Vec<String>>, text: &str) -> Option<ForHelpers> {
    let item = board.bots.iter().find(|i| i.bot.id == bot_id)?;
    let asked = bots::open_ask_in(support, bot_id, ask_id, at)?;
    if asked.helpers.is_empty() {
        return None;
    }
    let handle = format!("{}{}", bots::PREFIX, item.bot.slug);
    let words = bots::answer_for_helpers(&asked, &handle, answers, text).ok()?;
    Some(ForHelpers { bot: bot_id.to_string(), handle, from: asked.session.clone(), helpers: asked.helpers, words })
}

/// `for_answer` of a bot op, where it's your answer (`Op::Answer`): the windows' and a linked
/// Mac's way to answer, which `bot_answer` shares, so each passes it on.
pub(crate) fn passing_on(support: &std::path::Path, board: &Board, op: &Op) -> Option<ForHelpers> {
    let Op::Answer { id, ask_id, at, answers, text } = op else { return None };
    for_answer(support, board, id, ask_id.as_deref(), *at, answers.clone(), text)
}

/// Passes your answer on (`pass_on_answer`) once it's answered, through `send::tell_waking_as`,
/// and tells the bot of each helper it didn't reach, so it passes it on itself. What came of it,
/// for a reply that says so.
pub(crate) fn pass_on(engine: &Handle, support: &std::path::Path, passing: Option<ForHelpers>, now: i64) -> Option<String> {
    let passing = passing?;
    let bot = passing.bot.clone();
    let (said, missed) = pass_on_answer(passing, |key, words, sender| crate::send::tell_waking_as(engine, key, words, sender).map(|r| r.is_some()));
    if let Some(text) = missed_words(&missed) {
        if let Err(e) = bots::tell_in(support, &bot, "Answer not passed on", text, now) {
            eprintln!("codealong: couldn't tell bot {bot} that its helpers didn't get your answer: {e:#}");
        }
    }
    Some(said)
}

/// A helper your answer didn't reach, and why: outside the bot's boundary group (`boundary`), where
/// passing it on with --yours is turned down too, or for a reason that may pass.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Missed {
    what: String,
    boundary: bool,
}

/// What the bot is told of the helpers your answer didn't reach (`pass_on`): to pass it on itself
/// where it can, and where a boundary group keeps it in, that only you can.
fn missed_words(missed: &[Missed]) -> Option<String> {
    let list = |boundary: bool| missed.iter().filter(|m| m.boundary == boundary).map(|m| m.what.as_str()).collect::<Vec<_>>().join("; ");
    let mut said = Vec::new();
    let retry = list(false);
    if !retry.is_empty() {
        said.push(format!("Codealong couldn't pass your user's answer on to {retry}. Pass it on yourself, as theirs: `codealong session send <its key> --yours \"<their answer, as they wrote it>\"`."));
    }
    let kept = list(true);
    if !kept.is_empty() {
        said.push(format!("Your user's answer can't go to {kept} from you, with --yours or otherwise: your boundary keeps it in. Tell your user that it still waits on their answer, which they give it themselves in Codealong."));
    }
    (!said.is_empty()).then(|| said.join(" "))
}

/// Passes your answer on to each helper its ask was for, as your own words (`Sender::Given`),
/// resuming one that has stopped, through `tell` (Ok(false) where it can't go on without someone
/// at this Mac). What came of it, and the helpers it didn't reach, each with why.
pub(crate) fn pass_on_answer(passing: ForHelpers, mut tell: impl FnMut(&str, &str, crate::send::Sender) -> anyhow::Result<bool>) -> (String, Vec<Missed>) {
    let to = format!("{}, answering its ask for you", passing.handle);
    let mut went = 0;
    let mut missed = Vec::new();
    for h in &passing.helpers {
        match tell(h, &passing.words, crate::send::Sender::Given { to: to.clone(), from: passing.from.clone() }) {
            Ok(true) => went += 1,
            Ok(false) => missed.push(Missed { what: format!("{h} (it can't go on without someone at this Mac)"), boundary: false }),
            Err(e) => {
                let boundary = e.downcast_ref::<crate::letout::LeavesBoundary>().is_some();
                missed.push(Missed { what: format!("{h} ({})", words(e).trim_end_matches('.')), boundary });
            }
        }
    }
    let said = match went {
        0 => String::new(),
        1 => "Your answer went to the helper it was for, as yours.".to_string(),
        n => format!("Your answer went to the {n} helpers it was for, as yours."),
    };
    if missed.is_empty() {
        return (said, missed);
    }
    let list = missed.iter().map(|m| m.what.as_str()).collect::<Vec<_>>().join("; ");
    let said = format!("{said} It couldn't reach {list}, and {} was told.", passing.handle).trim().to_string();
    (said, missed)
}

/// Answers an open ask of a bot, by `ask_id` or `at`: refused once it's been answered or dismissed
/// (bots/mod.rs `answer_in`).
pub(crate) fn answer_in(support: &std::path::Path, cfg: &Config, board: &Board, p: &params::BotAnswer, now: i64) -> Result<BotSent, String> {
    let item = bot_of(board, &p.bot)?;
    bots::apply_op_in(
        support,
        Op::Answer { id: item.bot.id.clone(), ask_id: p.ask_id.clone(), at: p.at, answers: p.answers.clone(), text: p.text.clone() },
        None,
        Some(board),
        cfg,
        now,
    )
    .map_err(words)?;
    let entry = voice::read_in(support, &item.bot.id)
        .into_iter()
        .rev()
        .find(|e| e.kind == BotEntryKind::You && e.at == now)
        .unwrap_or_else(|| yours_said(&p.text, now));
    Ok(BotSent { message: format!("Answered {}'s question.", item.bot.name), entry })
}

pub(super) fn bot_pause(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours_to_run(c.from)?;
    let p: params::BotPause = c.read()?;
    to_value(pause_in(&support_dir(), &*cfg()?, &engine.board(), &p, now_ms())?)
}

/// Pauses a bot, so that only you wake it (`Bot::paused`), or resumes it: in the
/// windows' words for it (bots.ts `botActions`).
fn pause_in(support: &std::path::Path, cfg: &Config, board: &Board, p: &params::BotPause, now: i64) -> Result<BotChanged, String> {
    let item = bot_of(board, &p.bot)?;
    bots::apply_op_in(support, Op::Pause { id: item.bot.id.clone(), paused: p.paused }, None, Some(board), cfg, now).map_err(words)?;
    let name = &item.bot.name;
    let message = if p.paused { format!("{name} is paused: only what you write wakes it. Its schedules are skipped, and what others send it waits.") } else { format!("{name} is resumed: its schedules wake it again, and it gets what waited.") };
    Ok(BotChanged { message })
}

pub(super) fn bot_fresh(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours_to_run(c.from)?;
    let p: params::BotFresh = c.read()?;
    to_value(fresh_in(&support_dir(), &*cfg()?, &engine.board(), &p, now_ms())?)
}

/// Starts a bot's session afresh: a new one takes over, going on from its notes, or with none, one
/// starts. In the windows' words for it (bots.ts `botActions`).
fn fresh_in(support: &std::path::Path, cfg: &Config, board: &Board, p: &params::BotFresh, now: i64) -> Result<BotChanged, String> {
    let item = bot_of(board, &p.bot)?;
    bots::apply_op_in(support, Op::Fresh { id: item.bot.id.clone() }, None, Some(board), cfg, now).map_err(words)?;
    let name = &item.bot.name;
    let message = if item.session.is_some() { format!("A new session takes over for {name}, going on from its notes.") } else { format!("{name} starts a session, from its standing prompt and notes.") };
    Ok(BotChanged { message })
}

pub(super) fn bot_dismiss(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours_to_dismiss(c.from)?;
    let p: params::BotDismiss = c.read()?;
    to_value(dismiss_in(&support_dir(), &*cfg()?, &engine.board(), &p, now_ms())?)
}

/// Archives what a bot's ask offers, of the sessions kept checked, as its card in a window does
/// (calls.rs `bot_archive`): for your phone, whose taps are yours. Another Mac's window asks it as
/// `api::BOT_DESKTOP` (linked.rs `archive_ask_in`), which keeps to what a boundary lets it read.
pub(super) fn bot_ask_archive(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours(c.from)?;
    let p: params::BotAskArchive = c.read()?;
    let id = bot_of(&engine.board(), &p.bot)?.bot.id.clone();
    let picked = bots::archive::pick_in(&support_dir(), engine, &id, &p.ask_id, &p.keys, now_ms())?;
    to_value(BotChanged { message: picked.message })
}

/// Merges the PR a bot's ask offers, as that choice's own button in a window does (calls.rs
/// `bot_merge`): for your phone, whose taps are yours. It's held to the same as a click here is
/// (bots/merge.rs `pick_in`): the commit the ask shows, GitHub's say asked again, and one at a time.
pub(super) fn bot_ask_merge(engine: &Handle, c: &Call) -> Result<Value, String> {
    yours_to_merge(c.from)?;
    let p: params::BotAskMerge = c.read()?;
    let id = bot_of(&engine.board(), &p.bot)?.bot.id.clone();
    to_value(BotChanged { message: crate::bots::merge::merge_for(engine, &id, &p.ask_id, &p.head)?.message })
}

/// Dismisses an open ask of a bot, by `ask_id` or `at`, as yours (bots/mod.rs `dismiss_ask_in` with
/// no session asking): it closes in the conversation, and the bot is told quietly to drop it.
/// Refused once it's been answered or dismissed. The windows say nothing of it but close the ask
/// (BotAsk.tsx), so the sentence is a plain one.
fn dismiss_in(support: &std::path::Path, cfg: &Config, board: &Board, p: &params::BotDismiss, now: i64) -> Result<BotChanged, String> {
    let item = bot_of(board, &p.bot)?;
    let op = Op::DismissAsk { id: item.bot.id.clone(), ask_id: p.ask_id.clone(), at: p.at, reason: p.reason.clone() };
    bots::apply_op_in(support, op, None, Some(board), cfg, now).map_err(words)?;
    Ok(BotChanged { message: format!("Dismissed {}'s ask.", item.bot.name) })
}

/// What writing to a bot puts in its conversation (voice.rs `heard_in`): what you wrote, as yours,
/// to no session yet.
fn yours_said(text: &str, at: i64) -> BotEntry {
    BotEntry { kind: BotEntryKind::You, at, text: text.trim().to_string(), ..BotEntry::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::Bot;
    use crate::fixtures::{lane, session};
    use crate::model::Session;

    fn atlas() -> Config {
        let account = |name: &str| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: format!("/Users/me/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        Config { accounts: vec![account("atlas"), account("work")], ..Config::default() }
    }

    fn walled() -> Config {
        let mut cfg = atlas();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        cfg
    }

    fn security(account: &str) -> Bot {
        Bot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), prompt: "Keep watch.".into(), account: account.into(), ..Bot::default() }
    }

    /// A support folder with the bot saved, and a board that lists it with its session `key`.
    fn mac(name: &str, bot: Bot, key: Option<&str>) -> (crate::fixtures::Scratch, Board) {
        let dir = crate::fixtures::scratch(&format!("bot-requests-{name}"));
        bots::change_in(&dir, |f| {
            f.bots.push(bot.clone());
            Ok(())
        })
        .unwrap();
        let sessions = key.map(|k| vec![Session { bot: Some(crate::model::SessionBot { id: bot.id.clone(), slug: bot.slug.clone(), name: bot.name.clone(), n: 1, current: true, ..Default::default() }), ..session(k) }]).unwrap_or_default();
        let board = Board { lanes: vec![lane("/r", sessions)], bots: vec![Item { bot, session: key.map(str::to_string), kept: key.map(str::to_string), n: 1, ..Item::default() }], ..Board::default() };
        (dir, board)
    }

    fn page(bot: &str, before: Option<u32>, limit: u32) -> params::BotPage {
        params::BotPage { bot: bot.into(), before, limit }
    }

    #[test]
    fn writing_to_a_bot_is_yours_from_a_window_or_your_phone_and_no_one_elses() {
        for from in [From::Here, From::Phone] {
            assert!(yours(&from).is_ok());
        }
        assert!(yours(&From::Device).unwrap_err().contains("your phone"));
        for from in [From::Command(None), From::Command(Some("claude:atlas:s".into()))] {
            assert!(yours(&from).unwrap_err().contains("codealong bot send"));
        }
        assert!(bot_is_yours(&serde_json::json!({ "bot": "b-1", "text": "hi" })).is_err());
        // As each asks it: another machine through peers.rs, the command through the server.
        let engine = Handle::for_tests();
        let asked = serde_json::json!({ "bot": "b-1", "at": 1, "text": "hi", "ask_id": "ask-a", "keys": ["claude:atlas:s"] });
        for name in [codealong_peer::api::BOT_SEND, codealong_peer::api::BOT_ANSWER, codealong_peer::api::BOT_ASK_ARCHIVE] {
            assert!(super::super::answer(&engine, name, asked.clone(), false).unwrap_err().contains("your phone"), "{name}");
            assert!(super::super::local(&engine, &From::Command(Some("claude:atlas:s".into())), name, "", asked.clone()).unwrap_err().contains("codealong bot send"), "{name}");
        }
    }

    #[test]
    fn another_device_opens_what_a_bot_named_by_when_it_said_it_and_nothing_else() {
        use codealong_peer::api::{Choice, Question};
        let key = "claude:atlas:s1";
        let (dir, mut board) = mac("said-at", security("atlas"), Some(key));
        let work = dir.join("app");
        std::fs::create_dir_all(work.join("img")).unwrap();
        std::fs::write(work.join("img/hero.png"), "hero").unwrap();
        board.lanes[0].path = work.to_string_lossy().into_owned();
        board.lanes[0].sessions[0].cwd = work.to_string_lossy().into_owned();
        let entry = |kind, at, session: &str, text: &str| BotEntry { kind, at, session: session.into(), text: text.into(), n: 1, ..BotEntry::default() };
        let handed = |at, file: &str| vec![codealong_peer::bots::BotHanded { at, sent: codealong_peer::api::SentFiles { files: vec![file.into()], caption: None } }];
        let choice = Choice { label: "Light".into(), description: Some("As in `img/light.png`".into()), recommended: false, preview: None };
        let question = Question { question: "Which one? ![Both](/tmp/kestrel/both.png)".into(), header: None, options: vec![choice], multi_select: false, form: None };
        voice::append_in(&dir, "b-1", &[
            entry(BotEntryKind::Post, 10, key, "The first cut: ![Old](/tmp/kestrel/old.png)"),
            // The fence left open in its context doesn't take in its question.
            BotEntry { questions: vec![question], ..entry(BotEntryKind::Ask, 20, key, "Two looks: ![Hero](img/hero.png)\n```\n![no](/tmp/kestrel/fenced.png)") },
            entry(BotEntryKind::You, 30, key, "Like ![this](/tmp/kestrel/yours.png)"),
            BotEntry { handed: handed(35, "/tmp/kestrel/elsewhere.html"), ..entry(BotEntryKind::Reply, 40, "@9f8e7d6c5b:claude:atlas:s0", "There: ![Then](/tmp/kestrel/elsewhere.png)") },
            BotEntry { handed: handed(45, "/tmp/kestrel/tour.html"), ..entry(BotEntryKind::Reply, 50, key, "It's open above.") },
        ]).unwrap();
        let archived = Default::default();
        let at = |cfg: &Config, reader: Option<&crate::boundary::Reader>, key: &str, at: u64| said_at(&dir, cfg, &board, &archived, reader, key, at).map(|(named, roots)| (named.into_iter().map(|c| c.path).collect::<Vec<_>>(), roots));
        let ask = (vec![work.join("img/hero.png"), "/tmp/kestrel/both.png".into(), work.join("img/light.png")].iter().map(|p: &PathBuf| p.to_string_lossy().into_owned()).collect::<Vec<_>>(), vec![work.clone()]);
        // By the bot, whether or not it has a session, or by a session of its.
        for key in ["bot:b-1", key] {
            assert_eq!(at(&atlas(), None, key, 20).unwrap(), ask, "{key}");
        }
        assert_eq!(at(&atlas(), None, "bot:b-1", 10).unwrap().0, ["/tmp/kestrel/old.png"]);
        // What it put in front of you is asked for by the entry that has it.
        assert_eq!(at(&atlas(), None, "bot:b-1", 50).unwrap().0, ["/tmp/kestrel/tour.html"]);
        assert_eq!(at(&atlas(), None, "bot:b-1", 45).unwrap(), Default::default());
        // Not what you wrote, what it said on another machine, a time it said nothing at, nor of another's.
        for (key, when) in [("bot:b-1", 30), ("bot:b-1", 40), ("bot:b-1", 21), ("bot:b-2", 20), ("claude:atlas:other", 20), ("bot:b-1", u64::MAX)] {
            assert_eq!(at(&atlas(), None, key, when).unwrap(), Default::default(), "{key} {when}");
        }
        // Whoever a boundary group keeps its conversation from has none of its files.
        let outside = crate::boundary::Reader { account: String::new(), qualifies: false };
        assert_eq!(at(&atlas(), Some(&outside), "bot:b-1", 20).unwrap(), ask);
        let mut walled = atlas();
        walled.boundaries.push(crate::config::BoundaryCfg { name: "Atlas".into(), accounts: vec!["atlas".into()], ..Default::default() });
        assert!(at(&walled, Some(&outside), "bot:b-1", 20).unwrap_err().contains("boundary"));
        assert_eq!(at(&walled, None, "bot:b-1", 20).unwrap(), ask, "your windows and phone open them");
    }

    #[test]
    fn pausing_a_bot_or_starting_it_afresh_is_yours_from_a_window_or_your_phone_and_no_one_elses() {
        for from in [From::Here, From::Phone] {
            assert!(yours_to_run(&from).is_ok());
        }
        assert!(yours_to_run(&From::Device).unwrap_err().contains("your phone"));
        for from in [From::Command(None), From::Command(Some("claude:atlas:s".into()))] {
            assert!(yours_to_run(&from).unwrap_err().contains("codealong bot pause"));
        }
        assert!(bot_run_is_yours(&serde_json::json!({ "bot": "b-1" })).is_err());
        // As each asks it: another machine through peers.rs, the command through the server.
        let engine = Handle::for_tests();
        let asked = serde_json::json!({ "bot": "b-1", "paused": true });
        for name in [codealong_peer::api::BOT_PAUSE, codealong_peer::api::BOT_FRESH] {
            assert!(super::super::answer(&engine, name, asked.clone(), false).unwrap_err().contains("your phone"), "{name}");
            assert!(super::super::local(&engine, &From::Command(Some("claude:atlas:s".into())), name, "", asked.clone()).unwrap_err().contains("codealong bot pause"), "{name}");
        }
    }

    #[test]
    fn merging_what_a_bot_asks_about_is_yours_from_a_window_or_your_phone_and_no_one_elses() {
        use codealong_peer::api::{reach, Reach, BOT_ASK_MERGE};
        assert_eq!(reach(BOT_ASK_MERGE), Some(Reach::Control), "it acts as you on GitHub");
        let engine = Handle::for_tests();
        let asked = serde_json::json!({ "bot": "b-1", "ask_id": "ask-1", "head": "1a2b3c4d" });
        // Your phone's goes on to look for the bot; no one else's gets as far.
        assert!(super::super::answer(&engine, BOT_ASK_MERGE, asked.clone(), true).unwrap_err().contains("There's no bot named b-1"));
        assert!(super::super::answer(&engine, BOT_ASK_MERGE, asked.clone(), false).unwrap_err().contains("not from another machine"));
        let command = super::super::local(&engine, &From::Command(Some("claude:atlas:s".into())), BOT_ASK_MERGE, "", asked);
        assert!(command.unwrap_err().contains("doesn't merge"));
    }

    #[test]
    fn dismissing_a_bots_ask_is_yours_from_a_window_or_your_phone_and_no_one_elses() {
        for from in [From::Here, From::Phone] {
            assert!(yours_to_dismiss(&from).is_ok());
        }
        assert!(yours_to_dismiss(&From::Device).unwrap_err().contains("your phone"));
        for from in [From::Command(None), From::Command(Some("claude:atlas:s".into()))] {
            assert!(yours_to_dismiss(&from).unwrap_err().contains("codealong bot ask --dismiss"));
        }
        assert!(bot_dismiss_is_yours(&serde_json::json!({ "bot": "b-1", "at": 1 })).is_err());
        // As each asks it: another machine through peers.rs, the command through the server.
        let engine = Handle::for_tests();
        let asked = serde_json::json!({ "bot": "b-1", "ask_id": "ask-1", "at": 1 });
        assert!(super::super::answer(&engine, codealong_peer::api::BOT_DISMISS, asked.clone(), false).unwrap_err().contains("your phone"));
        let command = super::super::local(&engine, &From::Command(Some("claude:atlas:s".into())), codealong_peer::api::BOT_DISMISS, "", asked);
        assert!(command.unwrap_err().contains("codealong bot ask --dismiss"));
    }

    #[test]
    fn your_phone_dismisses_a_bots_ask_which_closes_it_and_tells_the_bot() {
        let (dir, board) = mac("dismiss", security("atlas"), Some("claude:atlas:s1"));
        let cfg = atlas();
        let ask = |question: &str, at: i64| {
            let op = Op::Ask { title: String::new(), text: String::new(), question: question.into(), choices: vec!["Now".into(), "Later".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers: vec![] };
            bots::apply_op_in(&dir, op, Some("claude:atlas:s1"), Some(&board), &cfg, at).unwrap();
            voice::open_asks(&voice::read_in(&dir, "b-1")).into_iter().find(|a| a.at == at).expect("asked")
        };
        let rotate = ask("Rotate the key now?", 20);
        let merge = ask("Merge PR #7?", 21);
        let dismiss = |ask_id: Option<&str>, at: i64, reason: &str, now: i64| {
            let p = params::BotDismiss { bot: "security".into(), ask_id: ask_id.map(str::to_string), at, reason: reason.into() };
            dismiss_in(&dir, &cfg, &board, &p, now)
        };
        // By its id, with a reason: it closes in the conversation as yours, the other stays open.
        assert_eq!(dismiss(Some(&rotate.id), 0, "Done by hand", 30).unwrap().message, "Dismissed Security's ask.");
        let said = voice::read_in(&dir, "b-1");
        let closed = said.iter().rev().find(|e| e.kind == voice::Kind::Dismiss).expect("a Dismiss entry");
        assert_eq!((closed.at, closed.text.as_str(), closed.session.as_str(), closed.reply_to.as_deref()), (30, "Done by hand", "", Some(rotate.id.as_str())));
        assert_eq!(voice::open_asks(&said).iter().map(|a| a.at).collect::<Vec<_>>(), [21]);
        // The bot is told, quietly, as Codealong's: never a turn you started.
        let runs = crate::schedules::load_runs_in(&dir).unwrap();
        let told = runs.fired.iter().find(|f| f.schedule == "b-1" && f.title == "Ask dismissed").expect("the bot is told");
        assert!(told.codealong && !told.by_hand && told.at == 30 && told.text.contains("dismissed your ask") && told.text.contains("Done by hand"), "{told:?}");
        // Dismissed already: refused in the engine's words.
        let again = dismiss(Some(&rotate.id), 0, "", 31).unwrap_err();
        assert!(again.contains("isn't open any more: it's already answered or dismissed"), "{again}");
        // By when it was asked, as a phone names one from before asks had ids.
        assert!(dismiss(None, 19, "", 32).unwrap_err().contains("isn't open any more"), "an ask it didn't make");
        assert!(dismiss(None, merge.at, "", 32).is_ok());
        assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).is_empty());
        // An answered ask is closed too, and a bot that isn't there is refused.
        let later = ask("Ship it?", 40);
        answer_in(&dir, &cfg, &board, &params::BotAnswer { bot: "b-1".into(), ask_id: Some(later.id.clone()), text: "Now".into(), ..Default::default() }, 41).unwrap();
        assert!(dismiss(Some(&later.id), 0, "", 42).unwrap_err().contains("isn't open any more"));
        let p = params::BotDismiss { bot: "b-9".into(), ask_id: Some(later.id), ..Default::default() };
        assert!(dismiss_in(&dir, &cfg, &board, &p, 43).unwrap_err().contains("no bot named b-9"));
    }

    #[test]
    fn your_phone_pauses_a_bot_and_resumes_it() {
        let (dir, board) = mac("pause", security("atlas"), Some("claude:atlas:s1"));
        let cfg = atlas();
        let paused = pause_in(&dir, &cfg, &board, &params::BotPause { bot: "b-1".into(), paused: true }, 50).unwrap();
        assert_eq!(paused.message, "Security is paused: only what you write wakes it. Its schedules are skipped, and what others send it waits.");
        let saved = bots::load_in(&dir).unwrap().find("b-1").cloned().unwrap();
        assert!(saved.paused && saved.updated_at == 50, "{saved:?}");
        // By its slug too, as the card names it; and resumed.
        assert_eq!(pause_in(&dir, &cfg, &board, &params::BotPause { bot: "security".into(), paused: false }, 60).unwrap().message, "Security is resumed: its schedules wake it again, and it gets what waited.");
        assert!(!bots::load_in(&dir).unwrap().find("b-1").unwrap().paused);
        assert!(pause_in(&dir, &cfg, &board, &params::BotPause { bot: "b-9".into(), paused: true }, 70).unwrap_err().contains("no bot named b-9"));
    }

    #[test]
    fn your_phone_starts_a_bots_session_afresh_or_wakes_one_with_none() {
        let (dir, board) = mac("fresh", security("atlas"), Some("claude:atlas:s1"));
        let cfg = atlas();
        let fresh = fresh_in(&dir, &cfg, &board, &params::BotFresh { bot: "b-1".into() }, 50).unwrap();
        assert_eq!(fresh.message, "A new session takes over for Security, going on from its notes.");
        // It's asked of the bot as the windows' Start afresh is: by hand, afresh, at once.
        let runs = crate::schedules::load_runs_in(&dir).unwrap();
        let asked = runs.fired.iter().find(|f| f.schedule == "b-1").expect("asked of the bot");
        assert!(asked.by_hand && asked.fresh && asked.at == 50 && !asked.codealong, "{asked:?}");
        // With no session, one starts; a bot that isn't there is refused.
        let (dir, board) = mac("fresh-none", security("atlas"), None);
        assert_eq!(fresh_in(&dir, &cfg, &board, &params::BotFresh { bot: "b-1".into() }, 60).unwrap().message, "Security starts a session, from its standing prompt and notes.");
        assert!(fresh_in(&dir, &cfg, &board, &params::BotFresh { bot: "b-9".into() }, 60).unwrap_err().contains("no bot named b-9"));
    }

    #[test]
    fn what_your_phone_writes_to_a_bot_goes_to_it_as_yours_and_into_its_conversation() {
        let (dir, board) = mac("send", security("atlas"), Some("claude:atlas:s1"));
        let cfg = atlas();
        let sent = send_in(&dir, &cfg, &board, &params::BotSend { bot: "b-1".into(), text: " Look at PR #7 ".into() }, 50).unwrap();
        assert_eq!(sent.message, "Sent to Security: its session takes it as soon as it can.");
        assert_eq!(sent.entry, BotEntry { kind: BotEntryKind::You, at: 50, text: "Look at PR #7".into(), ..BotEntry::default() });
        // It's what the conversation has from then on, as yours, and a page of it reads it.
        let read = conversation_in(&dir, &cfg, &board, None, &page("security", None, 0), true).unwrap();
        assert_eq!((read.entries.last(), read.start), (Some(&sent.entry), 0));
        // It's asked of the bot as yours, never as Codealong's.
        let runs = crate::schedules::load_runs_in(&dir).unwrap();
        let asked = runs.fired.iter().find(|f| f.schedule == "b-1").expect("asked of the bot");
        assert!(asked.by_hand && !asked.codealong && asked.title == "From you" && asked.text == "Look at PR #7", "{asked:?}");
        // With no session yet, one starts for it; a bot that isn't there, or nothing to say, is refused.
        let (dir, board) = mac("send-none", security("atlas"), None);
        assert_eq!(send_in(&dir, &cfg, &board, &params::BotSend { bot: "b-1".into(), text: "Wake up".into() }, 60).unwrap().message, "Sent to Security: a session starts for it with what you wrote.");
        assert!(send_in(&dir, &cfg, &board, &params::BotSend { bot: "b-9".into(), text: "Hi".into() }, 60).unwrap_err().contains("no bot named b-9"));
        assert!(send_in(&dir, &cfg, &board, &params::BotSend { bot: "b-1".into(), text: "  ".into() }, 60).is_err());
    }

    #[test]
    fn your_phone_answers_a_bots_open_question_and_a_stale_answer_is_refused() {
        let (dir, board) = mac("answer", security("atlas"), Some("claude:atlas:s1"));
        let cfg = atlas();
        let ask = |question: &str, at: i64| {
            bots::apply_op_in(
                &dir,
                Op::Ask { title: String::new(), text: String::new(), question: question.into(), choices: vec!["Upgrade now".into(), "Pin v4".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers: vec![] },
                Some("claude:atlas:s1"),
                Some(&board),
                &cfg,
                at,
            )
            .unwrap()
        };
        ask("Upgrade to v5 now, or pin v4?", 20);
        let answer = |at: i64, text: &str| answer_in(&dir, &cfg, &board, &params::BotAnswer { bot: "b-1".into(), at, text: text.into(), ..Default::default() }, 30);
        assert!(answer(19, "Pin v4").unwrap_err().contains("isn't open any more"), "a question it didn't ask");
        let sent = answer(20, "Pin v4").unwrap();
        assert_eq!((sent.message.as_str(), sent.entry.text.as_str(), sent.entry.kind), ("Answered Security's question.", "Pin v4", BotEntryKind::You));
        assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).is_empty(), "answered");
        assert!(answer(20, "Upgrade now").unwrap_err().contains("isn't open any more"), "answered already");
        // Asked twice: both ID-keyed asks stay open independently; each can be answered once.
        ask("Which branch?", 40);
        ask("Which branch, main or release?", 41);
        assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).len(), 2);
        assert!(answer(40, "main").is_ok());
        assert!(answer(40, "main").unwrap_err().contains("isn't open any more"), "answered already");
        assert!(answer(41, "main").is_ok());
        assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).is_empty());
    }

    #[test]
    fn a_page_of_a_bots_conversation_goes_back_from_where_the_last_one_started() {
        let (dir, board) = mac("page", security("atlas"), Some("claude:atlas:s1"));
        let cfg = atlas();
        let entries: Vec<BotEntry> = (0..5).map(|i| BotEntry { kind: BotEntryKind::Post, at: i, text: format!("Post {i}"), session: "claude:atlas:s1".into(), n: 1, ..BotEntry::default() }).collect();
        voice::append_in(&dir, "b-1", &entries).unwrap();
        let last = conversation_in(&dir, &cfg, &board, None, &page("b-1", None, 2), true).unwrap();
        assert_eq!((last.entries.iter().map(|e| e.at).collect::<Vec<_>>(), last.start), (vec![3, 4], 3));
        let before = conversation_in(&dir, &cfg, &board, None, &page("b-1", Some(last.start), 2), true).unwrap();
        assert_eq!((before.entries.iter().map(|e| e.at).collect::<Vec<_>>(), before.start), (vec![1, 2], 1));
        let first = conversation_in(&dir, &cfg, &board, None, &page("bot:security", Some(before.start), 2), true).unwrap();
        assert_eq!((first.entries.len(), first.start), (1, 0));
        // No limit is the windows' page; a bot that isn't there is refused, and its id never names a
        // folder of its own: only a bot of the board's is read.
        assert_eq!(conversation_in(&dir, &cfg, &board, None, &page("b-1", None, 0), true).unwrap().entries.len(), 5);
        assert!(conversation_in(&dir, &cfg, &board, None, &page("../b-1", None, 0), true).unwrap_err().contains("no bot named"));
    }

    /// A device that doesn't read what a bot said along a turn of yours has its pages cut from the
    /// conversation without the updates: each starts where the one after it says it does, however
    /// many updates there were, and a page asked for again ends where it did.
    #[test]
    fn a_page_without_a_bots_updates_is_cut_after_they_are_left_out() {
        let (dir, board) = mac("page-along", security("atlas"), Some("claude:atlas:s1"));
        let cfg = atlas();
        let said = |at: i64, along: Option<voice::Along>| BotEntry { kind: BotEntryKind::Reply, at, text: format!("Said {at}"), session: "claude:atlas:s1".into(), n: 1, along, ..BotEntry::default() };
        let update = Some(voice::Along::Update);
        let entries = vec![said(0, None), said(1, update), said(2, Some(voice::Along::Answer)), said(3, update), said(4, update), said(5, None), said(6, None)];
        voice::append_in(&dir, "b-1", &entries).unwrap();
        let at = |p: &BotConversation| p.entries.iter().map(|e| e.at).collect::<Vec<_>>();
        let last = conversation_in(&dir, &cfg, &board, None, &page("b-1", None, 2), false).unwrap();
        assert_eq!((at(&last), last.start), (vec![5, 6], 2));
        let before = conversation_in(&dir, &cfg, &board, None, &page("b-1", Some(last.start), 2), false).unwrap();
        assert_eq!((at(&before), before.start), (vec![0, 2], 0));
        assert_eq!(before.start as usize + before.entries.len(), last.start as usize, "the pages meet");
        assert_eq!(at(&conversation_in(&dir, &cfg, &board, None, &page("b-1", None, 0), false).unwrap()), [0, 2, 5, 6]);
        // One that reads them has them all, where they are.
        let all = conversation_in(&dir, &cfg, &board, None, &page("b-1", None, 2), true).unwrap();
        assert_eq!((at(&all), all.start), (vec![5, 6], 5));
    }

    #[test]
    fn a_machine_outside_a_boundary_group_reads_no_conversation_of_a_bot_inside_it_and_your_phone_does() {
        let cfg = walled();
        let outside = crate::boundary::Reader { account: String::new(), qualifies: false };
        // A bot that starts inside the group.
        let (dir, board) = mac("walled", security("work"), Some("claude:work:s1"));
        voice::append_in(&dir, "b-1", &[BotEntry { kind: BotEntryKind::Post, at: 1, text: "The key is in vault/prod.".into(), session: "claude:work:s1".into(), ..BotEntry::default() }]).unwrap();
        assert!(conversation_in(&dir, &cfg, &board, Some(&outside), &page("b-1", None, 0), true).unwrap_err().contains("boundary"));
        assert_eq!(conversation_in(&dir, &cfg, &board, None, &page("b-1", None, 0), true).unwrap().entries.len(), 1, "your phone reads it");
        // An Auto bot outside every group now, whose earlier session ran inside one and asked
        // something you answered: no page of it is read, not even one holding only your answer,
        // which is noted to no session and says one of that question's choices word for word.
        let (dir, board) = mac("auto", security(""), Some("claude:atlas:s2"));
        let said = [
            BotEntry { kind: BotEntryKind::Ask, at: 1, text: "Rotate the vault/prod key?".into(), choices: vec!["Rotate vault/prod".into()], session: "claude:work:s1".into(), ..BotEntry::default() },
            BotEntry { kind: BotEntryKind::You, at: 2, text: "Rotate vault/prod".into(), ..BotEntry::default() },
            BotEntry { kind: BotEntryKind::Post, at: 3, text: "All quiet.".into(), session: "claude:atlas:s2".into(), ..BotEntry::default() },
        ];
        voice::append_in(&dir, "b-1", &said).unwrap();
        for asked in [page("b-1", None, 0), page("b-1", None, 1), page("b-1", Some(2), 1)] {
            assert!(conversation_in(&dir, &cfg, &board, Some(&outside), &asked, true).unwrap_err().contains("boundary"), "{asked:?}");
        }
        assert_eq!(conversation_in(&dir, &cfg, &board, None, &page("b-1", Some(2), 1), true).unwrap().entries[0].text, "Rotate vault/prod", "your phone reads it");
        // One whose earlier session ran inside a group, though its conversation says nothing of it.
        let (dir, mut board) = mac("past", security(""), Some("claude:atlas:s2"));
        voice::append_in(&dir, "b-1", &said[2..]).unwrap();
        board.bots[0].past = vec![crate::schedules::PastSession { key: "claude:work:s1".into(), n: 1, ..Default::default() }];
        assert!(conversation_in(&dir, &cfg, &board, Some(&outside), &page("b-1", None, 0), true).is_err());
        // One that never ran inside a group is read from outside.
        let (dir, board) = mac("open", security(""), Some("claude:atlas:s2"));
        voice::append_in(&dir, "b-1", &said[2..]).unwrap();
        assert_eq!(conversation_in(&dir, &cfg, &board, Some(&outside), &page("b-1", None, 0), true).unwrap().entries.len(), 1);
        // Through the request, as each device asks it: the reader is the asker's.
        let (board, archived) = (board, crate::archived::ArchivedIndex::default());
        assert!(boundary_reader_for(&cfg, &board, &archived, &From::Phone).is_none());
        assert!(boundary_reader_for(&cfg, &board, &archived, &From::Device).is_some());
    }

    /// An answer as the windows and a linked Mac send it (`Op::Answer`, through `bot_op` and
    /// `linked::desktop`) has what goes on to the helpers read from it as `bot_answer`'s does,
    /// before it closes the ask; another op, or an ask for no helper, has nothing to pass on.
    #[test]
    fn an_answer_from_any_window_has_what_goes_on_to_the_helpers_read_from_it() {
        let (dir, mut board) = mac("answer-for-helpers", security("atlas"), Some("claude:atlas:s1"));
        let helper = Session { helper: Some(crate::model::Helper { parent: Some("claude:atlas:s1".into()), report: true, ..Default::default() }), ..session("claude:atlas:h1") };
        board.lanes[0].sessions.push(helper);
        let cfg = atlas();
        let ask = |helpers: Vec<String>, at: i64| {
            let op = Op::Ask { title: String::new(), text: String::new(), question: "Spend $3 on the test?".into(), choices: vec!["Yes".into(), "No".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers };
            bots::apply_op_in(&dir, op, Some("claude:atlas:s1"), Some(&board), &cfg, at).unwrap();
            voice::open_asks(&voice::read_in(&dir, "b-1")).into_iter().find(|a| a.at == at).expect("asked")
        };
        let for_it = ask(vec!["claude:atlas:h1".into()], 20);
        let plain = ask(vec![], 21);
        let answer = |id: &str| Op::Answer { id: "b-1".into(), ask_id: Some(id.into()), at: 0, answers: Default::default(), text: "Yes".into() };
        let passing = passing_on(&dir, &board, &answer(&for_it.id)).expect("it goes on");
        assert_eq!((passing.helpers.as_slice(), passing.handle.as_str(), passing.from.as_str()), (["claude:atlas:h1".to_string()].as_slice(), "bot:security", "claude:atlas:s1"));
        assert_eq!(passing.words, format!("Your user answered “Spend $3 on the test?” ({}), which bot:security asked them for you:\n\nYes", for_it.id));
        assert!(passing_on(&dir, &board, &answer(&plain.id)).is_none(), "an ask for no helper");
        assert!(passing_on(&dir, &board, &Op::Pause { id: "b-1".into(), paused: true }).is_none());
        // Answered, it's closed: nothing more goes on.
        bots::apply_op_in(&dir, answer(&for_it.id), None, Some(&board), &cfg, 30).unwrap();
        assert!(passing_on(&dir, &board, &answer(&for_it.id)).is_none());
    }

    /// Your answer to an ask a bot made for its helpers goes to each as yours, given to the bot
    /// that asked and from its session, and what you're told says which it couldn't reach and why.
    #[test]
    fn your_answer_to_an_ask_for_helpers_goes_to_each_as_yours() {
        let passing = |helpers: &[&str]| ForHelpers { bot: "b-1".into(), handle: "bot:review".into(), from: "claude:work:asker".into(), helpers: helpers.iter().map(|h| h.to_string()).collect(), words: "Your user answered “Finish it?”".into() };
        let mut told = Vec::new();
        let (said, missed) = pass_on_answer(passing(&["claude:c:a", "claude:c:b", "claude:c:c"]), |key, words, sender| {
            told.push((key.to_string(), words.to_string(), sender));
            match key {
                "claude:c:b" => Ok(false),
                "claude:c:c" => Err(anyhow::anyhow!("It's archived.")),
                _ => Ok(true),
            }
        });
        assert_eq!(told.len(), 3);
        let given = crate::send::Sender::Given { to: "bot:review, answering its ask for you".into(), from: "claude:work:asker".into() };
        assert_eq!(told[0], ("claude:c:a".to_string(), "Your user answered “Finish it?”".to_string(), given));
        assert_eq!(said, "Your answer went to the helper it was for, as yours. It couldn't reach claude:c:b (it can't go on without someone at this Mac); claude:c:c (It's archived), and bot:review was told.");
        assert_eq!(missed.iter().map(|m| m.boundary).collect::<Vec<_>>(), [false, false]);
        let told = missed_words(&missed).unwrap();
        assert!(told.contains("claude:c:b (it can't go on without someone at this Mac); claude:c:c (It's archived). Pass it on yourself") && told.contains("--yours"), "{told}");
        // One outside the bot's boundary group: --yours would be turned down too, so only you can.
        let (_, kept) = pass_on_answer(passing(&["claude:c:out"]), |key, _, _| Err(crate::letout::LeavesBoundary { to: key.into(), title: "Outside".into(), group: "Work".into() }.into()));
        assert!(kept[0].boundary);
        let told = missed_words(&kept).unwrap();
        assert!(told.starts_with("Your user's answer can't go to claude:c:out (") && told.contains("in Codealong") && !told.contains("`codealong session send"), "{told}");
        assert_eq!(missed_words(&[]), None);
        let (all, none) = pass_on_answer(passing(&["claude:c:a", "claude:c:d"]), |_, _, _| Ok(true));
        assert_eq!((all.as_str(), none.len()), ("Your answer went to the 2 helpers it was for, as yours.", 0));
    }
}
