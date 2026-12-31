//! A bot's voice: what it says to you, kept apart from what its sessions record. Everything that
//! wakes a bot (a schedule, a helper's report, another session) is a prompt in its session, and a
//! turn the agent takes for each; read as a conversation, that's noise. So a bot's conversation is a
//! log of its own, `conversation.jsonl` in the bot's folder, that lasts across its sessions:
//!
//! - what you wrote to it, noted as it's sent (`heard`: from a window's box to its session, or
//!   `bot send` from you), so a turn is yours by what you sent, not by how its prompt reads: an agent's
//!   bot sends even your words with Codealong's line (runner.rs `sender_for`);
//! - its reply to each turn of yours: its last words in that turn, which a window shows as they're
//!   written while the turn goes on;
//! - what it said along a turn of yours before those (`Entry::along`): its answer to each message
//!   you sent into the turn while it went on, and its other updates on the way, which a window
//!   folds. These go in as it moves on from them, a look reading the turn every so often while it
//!   goes on (`Job::Along`), so what a window showed as it was written is still there afterwards;
//! - the files it put in front of you in any of its turns (`hand_over`), which show as the card its
//!   session's record has, where it handed them over;
//! - what it says by itself (`codealong bot say`), which is how a turn you didn't start speaks;
//! - a note of each turn you didn't start, with what woke it and its last words in brief, which a
//!   window folds away unless the turn failed;
//! - where another of its sessions took over.
//!
//! A turn that says nothing to you is no news: its session is quiet (`Voice`, through the engine's
//! quiet), so it's idle rather than Your turn, whatever the bot's own quiet says. A reply, a post or
//! a turn that failed is news: its session isn't, so it's Your turn. Its one-line status
//! (`codealong bot status`) is kept beside the log (`status.json`).
//!
//! The log is only ever added to, a line at a time (a line that doesn't read, half written, is
//! passed over and never rewritten), from the server and the `codealong` command alike.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::{Board, Status};
use crate::transcript::Item;

/// How many items of a session's record a page of a look reads: the turns since the last look.
const LIMIT: usize = 400;
/// How many pages back a look reads at most, for a turn longer than a page.
const PAGES: usize = 10;
/// How long before its prompt shows in the session's record a message you sent can have been sent
/// and still be the one it answers: a harness writes the prompt as it takes it, a moment on.
const SLACK_MS: i64 = 2_000;
/// How much of its last words a turn's note keeps.
const NOTE_CHARS: usize = 240;
/// How often a turn going on is read for what it's said along the way (`Job::Along`), at most.
const ALONG_EVERY: i64 = 10_000;

// What a bot's conversation and status line are, as its windows and your other devices read them,
// are codealong-peer's (peer/types/src/bots.rs): kept here in those shapes, under the names this
// module has always given them.
pub use codealong_peer::bots::{legacy_ask_key as legacy_key, BotAlong as Along, BotAsk as OpenAsk, BotConversation as Conversation, BotEntry as Entry, BotEntryKind as Kind, BotHanded as Handed, BotStatusLine as StatusLine, BotWrote};

/// A bot's conversation, where `support` is Codealong's data folder.
/// A bot's conversation and its status line, in its folder.
const LOG: &str = "conversation.jsonl";
const STATUS: &str = "status.json";
const QUEUED: &str = "queued.json";

pub fn path_in(support: &Path, id: &str) -> PathBuf {
    super::folder_in(support, id).join(LOG)
}

fn status_path_in(support: &Path, id: &str) -> PathBuf {
    super::folder_in(support, id).join(STATUS)
}

fn queued_path_in(support: &Path, id: &str) -> PathBuf {
    super::folder_in(support, id).join(QUEUED)
}

/// Whether `path` is a bot's conversation or its status line, which a window shows as they
/// change: the server watches the bots' folders for them (engine/watch.rs), and not for what else
/// a bot keeps there.
pub fn is_said(support: &Path, path: &Path) -> bool {
    matches!(path.file_name().and_then(|n| n.to_str()), Some(LOG | STATUS)) && path.parent().and_then(Path::parent) == Some(super::folders_in(support).as_path())
}

/// One writer at a time in this process; each entry is one write of one line, which another
/// process's appends don't break into.
static WRITING: Mutex<()> = Mutex::new(());

/// Adds entries to a bot's conversation.
pub fn append_in(support: &Path, id: &str, entries: &[Entry]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    super::home::can_post(support, id)?;
    let path = path_in(support, id);
    let _held = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).with_context(|| format!("Couldn't open {}", path.display()))?;
    for e in entries {
        let mut line = serde_json::to_string(e)?;
        line.push('\n');
        f.write_all(line.as_bytes()).with_context(|| format!("Couldn't write to {}", path.display()))?;
    }
    Ok(())
}

/// A bot's conversation, oldest first; none before anything's in it.
pub fn read_in(support: &Path, id: &str) -> Vec<Entry> {
    // A file that can't be read yet has nothing to show; it's never written over.
    let Ok(text) = std::fs::read_to_string(path_in(support, id)) else { return Vec::new() };
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// All asks in `entries` still open, oldest first.
///
/// ID-keyed asks stay open across later asks and regular chat messages (`Kind::You` with no
/// `reply_to`) until a `Kind::You` or `Kind::Dismiss` targets their `id`. Legacy asks (no `id`)
/// keep their original rule: closed by any later regular `Kind::You`, later legacy `Kind::Ask`,
/// or a targeted `Kind::You`/`Kind::Dismiss` naming `at:<ms>`.
pub fn open_asks(entries: &[Entry]) -> Vec<OpenAsk> {
    let closed: HashSet<&str> = entries
        .iter()
        .filter(|e| matches!(e.kind, Kind::You | Kind::Dismiss))
        .filter_map(|e| e.reply_to.as_deref())
        .collect();
    let mut out = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if e.kind != Kind::Ask {
            continue;
        }
        let open = if !e.id.is_empty() {
            !closed.contains(e.id.as_str())
        } else {
            let key = legacy_key(e.at);
            !closed.contains(key.as_str()) && !entries[i + 1..].iter().any(|later| (later.kind == Kind::You && later.reply_to.is_none()) || (later.kind == Kind::Ask && later.id.is_empty()))
        };
        if open {
            if let Some(ask) = OpenAsk::from_entry(e) {
                out.push(ask);
            }
        }
    }
    out
}

/// When a bot last asked you about each PR, or you last answered or dismissed an ask of its about
/// one, by the PR's key in lower case.
pub fn asked_about(entries: &[Entry]) -> BTreeMap<String, i64> {
    let prs = |e: &Entry| e.about.iter().filter_map(|a| super::handover::named(a).ok()).filter(|a| a.contains('#')).map(|a| crate::prlinks::pr_key(&a)).collect::<Vec<_>>();
    let asks: HashMap<&str, Vec<String>> = entries.iter().filter(|e| e.kind == Kind::Ask && !e.id.is_empty()).map(|e| (e.id.as_str(), prs(e))).collect();
    let mut out: BTreeMap<String, i64> = BTreeMap::new();
    for e in entries {
        let about = match e.kind {
            Kind::Ask => prs(e),
            Kind::You | Kind::Dismiss => e.reply_to.as_deref().and_then(|id| asks.get(id)).cloned().unwrap_or_default(),
            _ => continue,
        };
        for pr in about {
            let at = out.entry(pr).or_insert(e.at);
            *at = e.at.max(*at);
        }
    }
    out
}

/// How often you write to a bot: when you last did, or answered it, and how many times you had in
/// the month up to then. It needs no clock, so it only changes as the conversation does; whoever
/// reads it judges how long ago that is. None before you have.
pub fn wrote(entries: &[Entry]) -> Option<BotWrote> {
    let yours = || entries.iter().filter(|e| e.kind == Kind::You).map(|e| e.at);
    let at = yours().max()?;
    let times = yours().filter(|t| *t > at - 30 * crate::util::DAY_MS).count();
    Some(BotWrote { at, times: u32::try_from(times).unwrap_or(u32::MAX) })
}

/// The `limit` entries of bot `id`'s conversation before its `before`th, or its last ones. An
/// entry keeps its place: the log is only added to, and a line torn at its end is one that's
/// still being written.
pub fn page_in(support: &Path, id: &str, before: Option<u32>, limit: u32) -> Conversation {
    page_of(read_in(support, id), before, limit)
}

/// `page_in` of a conversation read already (`read_in`), for a reader that looks at all of it
/// first: the page is cut from what it looked at, not from the log read again. What you wrote that
/// tells its session of a command you ran in a terminal (terminal.rs `report_text`) carries the
/// command and what it printed (`Entry::ran`), which a window shows as the session's record does.
pub fn page_of(mut all: Vec<Entry>, before: Option<u32>, limit: u32) -> Conversation {
    let end = before.map_or(all.len(), |b| (b as usize).min(all.len()));
    let start = end.saturating_sub(limit as usize);
    all.truncate(end);
    let mut entries = all.split_off(start);
    for e in entries.iter_mut().filter(|e| e.kind == Kind::You) {
        e.ran = crate::terminal::parse_ran_it(&e.text).map(crate::transcript::ran_shown);
        if crate::peerfeed::split_remote(&e.session).is_some() {
            ran_elsewhere(e);
        }
    }
    Conversation { entries, start: start as u32 }
}

/// A command an entry says you ran for a session on another machine (its key names the machine:
/// a bot that moved here, or one read from there) shows as it ran but doesn't run again here, as
/// a session's record from another machine offers no folder to run one in (transcript.rs
/// `WireItem`): its folder was that machine's.
pub fn ran_elsewhere(e: &mut Entry) {
    if let Some(r) = &mut e.ran {
        r.shell = false;
        r.cwd = None;
    }
}

/// Notes what you wrote to a bot, as it's sent: to its session `session` (its `n`th), or to the
/// bot with none there yet.
pub fn heard_in(support: &Path, id: &str, session: &str, n: u32, text: &str, at: i64) -> Result<()> {
    append_in(support, id, &[Entry { kind: Kind::You, at, text: text.trim().to_string(), session: session.to_string(), n, ..Entry::default() }])
}

/// Notes your answer to a bot's open ask (`reply_to`), with both formatted text (matched by
/// `closing` against the prompt sent to the bot) and structured `answers` per question.
pub fn answered_in(support: &Path, id: &str, reply_to: String, text: &str, answers: BTreeMap<String, Vec<String>>, at: i64) -> Result<Entry> {
    let entry = Entry { kind: Kind::You, at, text: text.trim().to_string(), reply_to: Some(reply_to), answers, ..Entry::default() };
    append_in(support, id, std::slice::from_ref(&entry))?;
    Ok(entry)
}

/// Notes that an open ask (`reply_to`) was dismissed by you (empty `session`) or withdrawn by the
/// bot (`session`, `n`), with an optional reason in `text`.
pub fn dismissed_in(support: &Path, id: &str, session: &str, n: u32, reply_to: String, reason: &str, at: i64) -> Result<Entry> {
    let entry = Entry { kind: Kind::Dismiss, at, text: reason.trim().to_string(), session: session.to_string(), n, reply_to: Some(reply_to), ..Entry::default() };
    append_in(support, id, std::slice::from_ref(&entry))?;
    Ok(entry)
}

/// The bot whose session `key` is now, on `board`: what you write to it goes in its conversation
/// (`heard`). Not a session it had before, which nothing reads into its conversation.
pub fn speaks_for(board: &Board, key: &str) -> Option<crate::model::SessionBot> {
    board.session(key).and_then(|(_, s)| s.bot.clone()).filter(|b| b.current)
}

/// `heard_in` for what you wrote to `bot`'s session `key` from a window, sent at `at`: taken as
/// it's sent, since a resume can write its prompt long after. What can't be noted is said on
/// stderr; the message has gone either way.
pub fn heard(support: &Path, bot: &crate::model::SessionBot, key: &str, text: &str, at: i64) {
    if let Err(e) = heard_in(support, &bot.id, key, bot.n, text, at) {
        eprintln!("codealong: couldn't note what you wrote to {} in its conversation: {e:#}", bot.name);
    }
}

/// A bot's status line, once it has written one.
pub fn status_in(support: &Path, id: &str) -> Option<StatusLine> {
    crate::store::read(&status_path_in(support, id), "a bot's status").ok().flatten()
}

/// Writes a bot's status line.
pub fn set_status_in(support: &Path, id: &str, status: &StatusLine) -> Result<()> {
    let path = status_path_in(support, id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::store::change(&path, "a bot's status", |s: &mut StatusLine| {
        *s = status.clone();
        true
    })
    .map(|_| ())
}

/// What a look at a bot session's record adds to its conversation. `items` are what it recorded
/// since the last look, oldest first, its turns all ended; `yours` when each of your messages still
/// to be answered was sent; `posts` when it said something by itself in this session. The first
/// turn that could take what you sent (`answers`) whose prompts came once it was sent is yours,
/// closed by its reply; any other is closed by a note of what woke it. `failed` says the last of
/// them ended in an error.
pub fn closing(items: &[Item], yours: &[(i64, String)], posts: &[i64], session: &str, n: u32, failed: bool) -> Vec<Entry> {
    read_turns(items, yours, posts, session, n, failed, None, false).into_iter().filter(|e| e.along.is_none()).collect()
}

/// What a look at `items` adds, as `closing` says, with what each turn of yours said along the
/// way before its last words (`along`), oldest first. A promptless continuation at the start of
/// `items` (a background shell or agent waking Claude Code via `<task-notification>`, which makes
/// no prompt item) is closed too when `prior` names the kind of the last turn already logged for
/// this session (`Kind::Reply` or `Kind::Turn`). With `open`, the last turn is still going on, and
/// only what it's said along the way goes in, not its latest words: those are its last if it ends
/// now, and its reply as it's written shows them meanwhile (BotConversation.tsx `Answering`).
/// Nothing is closed, the turns before it being the end of the turn's look's (`take_in_seen`).
#[allow(clippy::too_many_arguments)]
fn read_turns(items: &[Item], yours: &[(i64, String)], posts: &[i64], session: &str, n: u32, failed: bool, prior: Option<Kind>, open: bool) -> Vec<Entry> {
    let first_prompt = items.iter().position(is_prompt).unwrap_or(items.len());
    let turns = turns(&items[first_prompt..]);
    let mut out = Vec::new();
    if let Some(entry) = prior.filter(|_| !open).and_then(|kind| continuation(&items[..first_prompt], posts, session, n, failed && turns.is_empty(), kind)) {
        out.push(entry);
    }
    let mut unheard = yours.iter().peekable();
    let mut before = prior;
    let last = turns.len().saturating_sub(1);
    for (i, t) in turns.iter().enumerate() {
        let going_on = open && i == last;
        let began = t.prompts[0].at;
        let asked = t.prompts.iter().map(|p| p.at).max().unwrap_or(began);
        let ended = t.done.last().map_or(asked, |d| d.at.max(asked));
        let claimed_later = |y: i64, text: &str| {
            !t.prompts.iter().any(|p| y <= p.at + SLACK_MS && holds(&p.text, text))
                && turns[i + 1..].iter().any(|later| later.prompts.iter().any(|p| y <= p.at + SLACK_MS && holds(&p.text, text)))
        };
        let mut taken = Vec::new();
        while let Some(y) = unheard.next_if(|(y, text)| takes(t, *y, text) && !claimed_later(*y, text)) {
            taken.push(y);
        }
        if open && !going_on {
            continue;
        }
        let heard = taken.last().map(|(y, _)| *y);
        let last_words = t.done.iter().rev().find(|d| d.kind == "agent").copied();
        out.extend(along(t, &taken, last_words, session, n));
        if going_on {
            continue;
        }
        let words = last_words.map(|d| d.text.trim().to_string()).unwrap_or_default();
        let made = posts.iter().filter(|&&p| p + SLACK_MS >= began && p <= ended + SLACK_MS).count() as u32;
        let base = Entry { at: ended, session: session.to_string(), n, from: Some(began), to: Some(ended), failed: failed && i == last, posts: made, ..Entry::default() };
        let kind = if heard.is_some() || (before == Some(Kind::Reply) && carries_on(t)) { Kind::Reply } else { Kind::Turn };
        before = Some(kind);
        out.push(match kind {
            Kind::Reply => Entry { kind, text: words, heard, ..base },
            // A dash in a turn you didn't start says nothing (an orchestrator's run with nothing
            // new answered with one, as it was once asked to: listen.rs `says_nothing`); your
            // reply is what it said, whatever it was.
            _ => Entry { kind, text: if crate::listen::says_nothing(&words) { String::new() } else { brief(&words) }, cause: woke_by(&t.prompts), ..base },
        });
    }
    out
}

/// Whether Codealong had `t` carry on what stopped the turn before it (a usage limit its session
/// moved away from or waited out, a lost connection, a turn cut off), in a word or, where its
/// session moved to another harness, in a handoff's packet: it goes on with that turn, so where
/// that one was yours, this one's last words are your reply.
fn carries_on(t: &Turn) -> bool {
    t.prompts.iter().any(|p| crate::handoff::carries_on(&p.text) || p.kind == "codealong" && p.glance.as_ref().map_or_else(|| crate::glance::of(&p.text).about, |g| g.about) == crate::glance::About::CarryOn)
}

/// What turn `t` said along the way once it had taken the first of what you sent (`taken`, oldest
/// first, each found by the prompt it came in as), before its last words (`last`, which close it,
/// or its latest in a turn going on): for each message that came while the turn went on, its first
/// words after it, before the next prompt, are its answer (`Along::Answer`); anything else it said
/// is an update on the way (`Along::Update`). A dash says nothing.
fn along(t: &Turn, taken: &[&(i64, String)], last: Option<&Item>, session: &str, n: u32) -> Vec<Entry> {
    let all = &t.all;
    let mut yours = Vec::new();
    let mut next = 0;
    for (y, text) in taken.iter().map(|m| (m.0, m.1.as_str())) {
        if let Some(i) = (next..all.len()).find(|&i| is_prompt(all[i]) && y <= all[i].at + SLACK_MS && answers(all[i], text)) {
            yours.push(i);
            next = i + 1;
        }
    }
    let Some(&first) = yours.first() else { return Vec::new() };
    let answered: HashSet<usize> = yours
        .iter()
        .filter(|&&i| all[..i].iter().any(|it| !is_prompt(it)))
        .filter_map(|&i| (i + 1..all.len()).take_while(|&j| !is_prompt(all[j])).find(|&j| all[j].kind == "agent"))
        .collect();
    (first + 1..all.len())
        .filter(|&j| all[j].kind == "agent" && !last.is_some_and(|l| std::ptr::eq(l, all[j])))
        .filter_map(|j| {
            let text = all[j].text.trim();
            let kind = if answered.contains(&j) { Along::Answer } else { Along::Update };
            (!text.is_empty() && !crate::listen::says_nothing(text)).then(|| Entry { kind: Kind::Reply, at: all[j].at, text: text.to_string(), session: session.to_string(), n, along: Some(kind), ..Entry::default() })
        })
        .collect()
}

/// Closes leading non-prompt items (`leading`) as a continuation of `prior` when they contain
/// real agent work (`agent`, `tool`, or `result`) rather than notes alone (such as `Compacted`).
fn continuation(leading: &[Item], posts: &[i64], session: &str, n: u32, failed: bool, prior: Kind) -> Option<Entry> {
    let first_work = leading.iter().find(|it| matches!(it.kind, "agent" | "tool" | "result"))?;
    let began = first_work.at;
    let ended = leading.last().map_or(began, |d| d.at.max(began));
    let words = leading.iter().rev().find(|d| d.kind == "agent").map(|d| d.text.trim().to_string()).unwrap_or_default();
    let made = posts.iter().filter(|&&p| p + SLACK_MS >= began && p <= ended + SLACK_MS).count() as u32;
    let base = Entry { at: ended, session: session.to_string(), n, from: Some(began), to: Some(ended), failed, posts: made, ..Entry::default() };
    Some(match prior {
        Kind::Reply => Entry { kind: Kind::Reply, text: words, ..base },
        _ => Entry { kind: Kind::Turn, text: if crate::listen::says_nothing(&words) { String::new() } else { brief(&words) }, cause: "Background task".to_string(), ..base },
    })
}

/// The bot's sessions, by number, whose last turn in its log is one you didn't start: its last
/// words are a note you aren't shown as a message, whatever it posted or asked along the way.
pub fn silent(log: &[Entry]) -> HashSet<u32> {
    let last: HashMap<u32, Kind> = log.iter().filter(|e| e.along.is_none() && matches!(e.kind, Kind::Reply | Kind::Turn)).map(|e| (e.n, e.kind)).collect();
    last.into_iter().filter(|(_, kind)| *kind == Kind::Turn).map(|(n, _)| n).collect()
}

/// Kind of the last turn (`Reply` or `Turn`) recorded in `log` for session `(key, n)`.
fn last_turn_kind(log: &[Entry], key: &str, n: u32) -> Option<Kind> {
    log.iter().rev().find(|e| same_session(e, key, n) && e.along.is_none() && matches!(e.kind, Kind::Reply | Kind::Turn)).map(|e| e.kind)
}

/// One turn of a session's record: the prompts that began it, and what the agent did; and all of
/// it in the record's order (`all`), the prompts it took in while it went on among what it did.
struct Turn<'a> {
    prompts: Vec<&'a Item>,
    done: Vec<&'a Item>,
    all: Vec<&'a Item>,
}

fn is_prompt(it: &Item) -> bool {
    matches!(it.kind, "you" | "codealong" | "peer")
}

/// Whether prompt `p` can be what you wrote (`text`): it has your words whole (`holds`: a new
/// session's first prompt has what was sent with it word for word, prompt.rs `start`, and an
/// agent's bot sends yours with Codealong's line), or it goes as yours (a window's box sends so).
/// Not a schedule's run, though one you made goes as yours, nor a session that a schedule or a
/// helper's report started.
fn answers(p: &Item, text: &str) -> bool {
    holds(&p.text, text) || (p.kind == "you" && crate::schedules::runner::glance(&p.text).is_none() && super::prompt::glance(&p.text).is_none())
}

/// Whether turn `t` takes what you sent at `y` (`text`): by one of its prompts that came after it
/// was sent (a moment before, as a harness writes its prompt) and can be it (`answers`), not by an
/// earlier prompt of the turn while what you sent waited for it to end.
fn takes(t: &Turn, y: i64, text: &str) -> bool {
    t.prompts.iter().any(|p| y <= p.at + SLACK_MS && answers(p, text))
}

/// Whether a prompt has `text` as paragraphs of its own, as a send puts what's sent (prompt.rs
/// `send`, `start`): not words of it within another's, such as a bot's own instructions naming
/// `codealong bot status` when what you wrote was "status". Codealong's messages that waited for a
/// turn together go as one, each indented under a heading of its own (acp/queue.rs
/// `format_batch`): what you wrote is one of them, or paragraphs of one.
fn holds(prompt: &str, text: &str) -> bool {
    let (prompt, text) = (prompt.trim(), text.trim());
    let prompt = prompt.strip_prefix(crate::send::RESUMED_TO_TELL).map_or(prompt, str::trim_start);
    if let Some(bodies) = crate::acp::batched(prompt) {
        return bodies.iter().any(|body| holds(body, text));
    }
    if paragraphs_in(prompt, text) {
        return true;
    }
    // A harness that takes images by themselves (Codex, ACP, OpenCode's service) is sent the words
    // without them, and its record has the images after the words (transcript.rs `shown_in_at`),
    // perhaps made over: what you wrote with images is its words, and one of images alone is a
    // prompt that came with them.
    let pictures = crate::attachments::images_in(text);
    if pictures == 0 {
        return false;
    }
    let words = crate::attachments::without_images(text);
    if words.is_empty() {
        return crate::attachments::images_in(prompt) >= pictures;
    }
    paragraphs_in(&crate::attachments::without_images(prompt), &words)
}

/// Whether `prompt` has `text` as paragraphs of its own (`holds`).
fn paragraphs_in(prompt: &str, text: &str) -> bool {
    !text.is_empty() && (prompt == text || prompt.starts_with(&format!("{text}\n\n")) || prompt.ends_with(&format!("\n\n{text}")) || prompt.contains(&format!("\n\n{text}\n\n")))
}

/// A record's items as turns: prompts in a row begin one (what waited for a turn to end goes in
/// together), and what follows them till the next prompt is its. A prompt the session took in
/// while its turn went on goes into that turn: one its record marks so (`Item::queued`: Claude
/// Code hands a message sent mid-turn, a helper's report with the output of the call that waited
/// on it, to the turn), or one that came while the agent's last call had no words after it. That
/// turn's last words are still its reply. What comes before the first prompt ended a turn read
/// before.
fn turns(items: &[Item]) -> Vec<Turn<'_>> {
    let mut out: Vec<Turn> = Vec::new();
    for it in items {
        let prompt = is_prompt(it);
        match out.last_mut() {
            Some(t) if prompt && (t.done.is_empty() || it.queued || at_work(&t.done)) => {
                t.prompts.push(it);
                t.all.push(it);
            }
            Some(t) if !prompt => {
                t.done.push(it);
                t.all.push(it);
            }
            _ if prompt => out.push(Turn { prompts: vec![it], done: Vec::new(), all: vec![it] }),
            _ => {}
        }
    }
    out
}

/// Whether the agent is still at work in a turn that's done `done` so far: its last call, past any
/// note but a stop (a compaction goes on with the turn; a stop ends it), has no words after it.
fn at_work(done: &[&Item]) -> bool {
    done.iter().rev().find(|d| d.kind != "note" || d.stop).is_some_and(|d| matches!(d.kind, "tool" | "result"))
}

/// What woke a turn, in a few words: each distinct prompt's, joined.
fn woke_by(prompts: &[&Item]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for p in prompts {
        let w = woke_by_one(p);
        if !w.is_empty() && !seen.contains(&w) {
            seen.push(w);
        }
    }
    seen.join(" · ")
}

fn woke_by_one(it: &Item) -> String {
    match it.kind {
        "codealong" => it.glance.as_ref().map_or_else(|| crate::glance::of(&it.text).words(), |g| g.words()),
        "peer" => format!("A message from {}", it.from.as_deref().unwrap_or("another session")),
        // A schedule you made goes as yours, its line saying which (runner.rs `prompt_of`).
        _ => crate::schedules::runner::glance(&it.text).or_else(|| super::prompt::glance(&it.text)).map_or_else(|| crate::glance::first_sentence(&it.text).to_string(), |g| g.words()),
    }
}

/// Its last words in brief: their first paragraph, cut short.
fn brief(text: &str) -> String {
    let first = text.trim().split("\n\n").next().unwrap_or_default().trim();
    if first.chars().count() <= NOTE_CHARS {
        return first.to_string();
    }
    let cut: String = first.chars().take(NOTE_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// What a bot's log knows of one of its sessions, for a look at it seen for the first time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Known {
    /// Read through this time.
    Read(i64),
    /// Nothing of it, but of the bot's other sessions: a new session, read from its start.
    New,
    /// Nothing of the bot at all: its conversation starts now, not from what came before.
    Nothing,
}

/// What a bot's log knows of session `key`: how far it read it, or that it's new to a bot whose
/// log has begun (another session's entries, or a message of yours it's still to answer).
pub fn known(entries: &[Entry], key: &str, n: u32) -> Known {
    let answered = entries.iter().filter_map(|e| e.heard).max().unwrap_or(i64::MIN);
    match entries.iter().filter(|e| same_session(e, key, n)).filter_map(|e| e.to).max() {
        Some(to) => Known::Read(to),
        None if entries.iter().any(|e| !e.session.is_empty()) => Known::New,
        // What you wrote to a bot with no session yet started this one: its first reply is yours,
        // whenever it's first seen.
        None if entries.iter().any(|e| e.kind == Kind::You && e.at > answered) => Known::New,
        None => Known::Nothing,
    }
}

/// Whether an entry is of session `key`, the bot's `n`th: a copy a stopped session was resumed as
/// (runner.rs `follow_copy`) has a key of its own and keeps its number, and its record reads on
/// back into its original's, so it's the same session going on.
fn same_session(e: &Entry, key: &str, n: u32) -> bool {
    e.session == key || (n > 0 && e.n == n && !e.session.is_empty())
}

/// What bot `bot` last said to you from its session `key`, and when.
pub fn last_said(support: &Path, bot: &str, key: &str) -> Option<(String, i64)> {
    let last = read_in(support, bot).into_iter().rev().find(|e| matches!(e.kind, Kind::Post | Kind::Reply) && e.session == key && !e.text.trim().is_empty())?;
    Some((last.text, last.at))
}

/// The session a bot's log names last, with its number: the one it had when last looked at.
pub fn last_session(entries: &[Entry]) -> Option<(String, u32)> {
    entries.iter().rev().find(|e| !e.session.is_empty()).map(|e| (e.session.clone(), e.n))
}

/// What's to do for bots' conversations, as a board shows their sessions.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// A turn began: its session is quiet till it's said something.
    Hush { key: String },
    /// Its turns since `from` ended: read them into its conversation. `last` is its last activity
    /// as the board had it, which a read reads through, though its record's last item can be
    /// earlier (a line that makes no item: Codex's `task_complete`). `still_queued` and
    /// `board_at` let `take_in` reconcile durable non-hosted queued entries against real
    /// transcript prompts (distinguishing actual delivery from native removal like `popAll`).
    Read { bot: String, key: String, n: u32, from: i64, last: i64, failed: bool, still_queued: HashSet<String>, board_at: i64 },
    /// Its turn goes on: read what it's said along the way since `from` into its conversation
    /// (`take_along`), closing nothing, and reconcile durable non-hosted queued entries that left
    /// `still_queued` (delivered mid-turn or natively removed).
    Along { bot: String, key: String, n: u32, from: i64, still_queued: HashSet<String>, board_at: i64 },
    /// Session `key` took over for the bot, said as `text` (`took_over_words`).
    TookOver { bot: String, key: String, n: u32, at: i64, text: String },
}

/// A message you sent to a non-hosted bot session that its harness queued (`Sent::queued`), stored
/// durably in `bots/<id>/queued.json` so it survives server replacement, kept out of
/// `conversation.jsonl` while queued so Remove/Edit or native cancellation (`popAll`) leaves no
/// ghost entry, and confirmed against real transcript prompts (or explicit `session_steer`) before
/// logging `Kind::You`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct QueuedUser {
    id: String,
    session: String,
    n: u32,
    text: String,
    at: i64,
    #[serde(default)]
    seen: bool,
    /// When `id` was first noticed missing from `Session::queued` at turn end with no matching
    /// transcript prompt yet; gives slow transcript flushes (`rollout.jsonl`) a `SLACK_MS` grace
    /// window before pruning natively removed entries (`Up`/`popAll`, Codex delete) from
    /// `queued.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gone_at: Option<i64>,
    /// Set after one mid-turn `Job::Along` check saw this entry missing from `Session::queued`
    /// without a transcript prompt yet (e.g. a Codex steer taking tens of seconds to reach
    /// `rollout.jsonl`, or a native `popAll`). Kept out of `gone_at` until the turn ends so a
    /// slow mid-turn prompt is never dropped, while preventing a read on every board tick.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mid_turn_checked: bool,
}

fn read_queued_in(support: &Path, bot: &str) -> Vec<QueuedUser> {
    let path = queued_path_in(support, bot);
    if !path.exists() {
        return Vec::new();
    }
    crate::store::read(&path, "a bot's queued messages").ok().flatten().unwrap_or_default()
}

fn change_queued_in<R>(support: &Path, bot: &str, f: impl FnOnce(&mut Vec<QueuedUser>) -> (bool, R)) -> Option<R> {
    let path = queued_path_in(support, bot);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut out = None;
    let res = crate::store::change(&path, "a bot's queued messages", |list: &mut Vec<QueuedUser>| {
        let (dirty, val) = f(list);
        out = Some(val);
        dirty
    });
    if let Err(e) = res {
        eprintln!("codealong: couldn't update queued messages for bot {bot}: {e:#}");
    }
    out
}

/// Persists a user message queued on non-hosted bot session `key` under `id`, to be logged in
/// `bot`'s conversation only once confirmed delivered rather than removed or edited.
pub fn note_queued_in(support: &Path, bot: &str, key: &str, id: &str, n: u32, text: &str, at: i64) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    change_queued_in(support, bot, |list| {
        list.push(QueuedUser { id: id.to_string(), session: key.to_string(), n, text: trimmed.to_string(), at, seen: false, gone_at: None, mid_turn_checked: false });
        (true, ())
    });
}

/// Drops a removed/edited queued message `id` from `bot`'s durable queue store and updates IDs of
/// any sibling messages that the harness popped and re-queued (`requeued`).
pub fn drop_queued_in(support: &Path, bot: &str, key: &str, id: &str, requeued: &[codealong_peer::api::Requeued]) {
    if !queued_path_in(support, bot).exists() {
        return;
    }
    change_queued_in(support, bot, |list| {
        let before = list.len();
        list.retain(|q| !(q.session == key && q.id == id));
        let mut changed = list.len() != before;
        for q in list.iter_mut().filter(|q| q.session == key) {
            if let Some(r) = requeued.iter().find(|r| r.was == q.id) {
                q.id = r.now.clone();
                q.seen = false;
                q.gone_at = None;
                q.mid_turn_checked = false;
                changed = true;
            }
        }
        (changed, ())
    });
}

/// Notes a queued user message `id` on non-hosted bot session `key` in `bot`'s conversation once
/// `session_steer` (Send now) succeeds, removing it from `queued.json`.
pub fn take_queued_in(support: &Path, bot: &str, key: &str, id: &str, at: i64) {
    if !queued_path_in(support, bot).exists() {
        return;
    }
    let taken = change_queued_in(support, bot, |list| {
        if let Some(pos) = list.iter().position(|q| q.session == key && q.id == id) {
            (true, Some(list.remove(pos)))
        } else {
            (false, None)
        }
    })
    .flatten();
    if let Some(q) = taken {
        if let Err(e) = heard_in(support, bot, key, q.n, &q.text, at) {
            eprintln!("codealong: couldn't note what you wrote to {bot} in its conversation: {e:#}");
        }
    }
}

/// Marks queued messages currently visible on `board` as `seen` and reports whether `s` has any
/// pending non-hosted queued message that has left `s.queued` and needs transcript reconciliation
/// (either delivered — including mid-turn — or natively removed).
fn sync_queued_seen_in(support: &Path, bot: &str, s: &crate::model::Session, in_turn: bool, prev_along_prompt: Option<i64>, board_at: i64) -> bool {
    let key = s.key.as_str();
    let current = read_queued_in(support, bot);
    if !current.iter().any(|q| q.session == key) {
        return false;
    }
    let ids: HashSet<&str> = s.queued.iter().map(|m| m.id.as_str()).collect();
    let needs_seen = current.iter().any(|q| q.session == key && ids.contains(q.id.as_str()) && (!q.seen || q.gone_at.is_some() || q.mid_turn_checked));
    let list = if needs_seen {
        change_queued_in(support, bot, |list| {
            let mut changed = false;
            for q in list.iter_mut().filter(|q| q.session == key && ids.contains(q.id.as_str())) {
                if !q.seen || q.gone_at.is_some() || q.mid_turn_checked {
                    q.seen = true;
                    q.gone_at = None;
                    q.mid_turn_checked = false;
                    changed = true;
                }
            }
            (changed, list.clone())
        })
        .unwrap_or(current)
    } else {
        current
    };
    let prompt_moved = |q: &QueuedUser| s.last_prompt_at >= q.at - SLACK_MS && prev_along_prompt.is_none_or(|prev| s.last_prompt_at > prev);
    list.iter().filter(|q| q.session == key && !ids.contains(q.id.as_str())).any(|q| {
        if in_turn {
            (q.seen && !q.mid_turn_checked) || prompt_moved(q)
        } else {
            match q.gone_at {
                Some(since) => board_at >= since + SLACK_MS,
                None => q.seen || s.last_activity > q.at || board_at > q.at + 5_000,
            }
        }
    })
}

/// The first of `prompts` not `used` yet that came from `from` on with `text` whole (`holds`),
/// which is then used.
fn taken_prompt<'a>(prompts: &[&'a Item], used: &mut HashSet<usize>, from: i64, text: &str) -> Option<&'a Item> {
    let i = (0..prompts.len()).find(|&i| !used.contains(&i) && prompts[i].at >= from && holds(&prompts[i].text, text))?;
    used.insert(i);
    Some(prompts[i])
}

/// Reconciles pending non-hosted queued messages for `(bot, key)` against real transcript `items`:
/// - Prompts already claimed by messages still `awaiting` a reply (`awaiting(&log)`) are excluded
///   first so a queued duplicate cannot steal an unanswered turn's prompt, while already-answered
///   historical `Kind::You` entries never steal a repeated message in a later turn.
/// - A queued entry matched by an unclaimed non-withdrawn prompt in `items` is confirmed delivered,
///   returned as a `Kind::You` entry at `p.at`, and removed from `queued.json`.
/// - While the turn is still running (`ended_at` is `None`, called from `take_along`), unmatched
///   entries are always kept (never dropped mid-turn, because e.g. a steered Codex prompt can
///   leave the queue tens of seconds before reaching `rollout.jsonl`), marking `mid_turn_checked`
///   so `sync_queued_seen_in` doesn't re-read on every board tick.
/// - Once the turn has ended (`ended_at` is `Some(last)`, called from `take_in_seen`), a queued
///   entry missing from `still_queued` with no matching prompt gets a `SLACK_MS` grace window
///   (`gone_at`) for delayed transcript flushes, then drops cleanly without logging.
#[allow(clippy::too_many_arguments)]
fn reconcile_queued_in(support: &Path, bot: &str, key: &str, n: u32, awaiting_you: &[(i64, String)], items: &[Item], still_queued: &HashSet<String>, ended_at: Option<i64>, board_at: i64) -> Vec<Entry> {
    if !queued_path_in(support, bot).exists() {
        return Vec::new();
    }
    let prompts: Vec<&Item> = items.iter().filter(|it| is_prompt(it) && !it.withdrawn).collect();
    change_queued_in(support, bot, |list| {
        if !list.iter().any(|q| q.session == key) {
            return (false, Vec::new());
        }
        let mut used: HashSet<usize> = HashSet::new();
        for (at, text) in awaiting_you {
            taken_prompt(&prompts, &mut used, at - SLACK_MS, text);
        }
        let mut delivered = Vec::new();
        let mut keep = Vec::with_capacity(list.len());
        let mut changed = false;
        for mut q in list.drain(..) {
            if q.session != key {
                keep.push(q);
                continue;
            }
            let min_at = if still_queued.contains(&q.id) { q.at } else { q.at - SLACK_MS };
            if let Some(p) = taken_prompt(&prompts, &mut used, min_at, &q.text) {
                delivered.push(Entry { kind: Kind::You, at: p.at, text: q.text, session: key.to_string(), n: if q.n > 0 { q.n } else { n }, ..Entry::default() });
                changed = true;
                continue;
            }
            let Some(last) = ended_at else {
                if !still_queued.contains(&q.id) && !q.mid_turn_checked {
                    q.mid_turn_checked = true;
                    changed = true;
                }
                keep.push(q);
                continue;
            };
            let gone = !still_queued.contains(&q.id) && (q.seen || last > q.at || board_at > q.at + 5_000);
            if !gone {
                changed |= q.gone_at.take().is_some();
                keep.push(q);
            } else if q.gone_at.is_some_and(|since| board_at >= since + SLACK_MS) {
                changed = true;
            } else {
                if q.gone_at.is_none() {
                    q.gone_at = Some(board_at);
                    changed = true;
                }
                keep.push(q);
            }
        }
        *list = keep;
        (changed, delivered)
    })
    .unwrap_or_default()
}

/// Where each bot's session stood at the last look: the engine's side of their conversations.
#[derive(Default)]
pub struct Voice {
    /// Bot sessions in a turn on the last board.
    working: HashSet<String>,
    /// Each bot's session on the last board, with its number, by the bot's id.
    current: HashMap<String, (String, u32)>,
    /// How far each bot session's record has been read (ms), by its key.
    read: HashMap<String, i64>,
    /// Sessions being read now.
    reading: HashSet<String>,
    /// When each bot session in a turn was last read along the way (`Job::Along`), by the board's
    /// clock, with its `last_activity` and `last_prompt_at` then, by its key.
    along: HashMap<String, (i64, i64, i64)>,
}

impl Voice {
    /// What's due on `board` (at `now`): `known(bot, key, n)` says what a bot's log knows of a
    /// session, and `last(bot)` the session its log names last, with its number, each asked once
    /// for a session or a bot. A copy that takes its session's place (the same number) goes on
    /// from where its original was read, and isn't a session taking over.
    pub fn due(&mut self, board: &Board, known: impl Fn(&str, &str, u32) -> Known, last: impl Fn(&str) -> Option<(String, u32)>) -> Vec<Job> {
        self.due_with(board, None, known, last, |_, _, _, _, _| false)
    }

    /// `due` backed by Codealong's data folder `support`, also syncing `seen` flags on durable
    /// non-hosted queued user entries (`queued.json`) and requesting a transcript read whenever
    /// one leaves `Session::queued` so delivery can be distinguished from native removal.
    pub fn due_in(&mut self, support: &Path, board: &Board, archived: Option<&crate::archived::ArchivedIndex>, known: impl Fn(&str, &str, u32) -> Known, last: impl Fn(&str) -> Option<(String, u32)>) -> Vec<Job> {
        self.due_with(board, archived, known, last, |bot, s, in_turn, prev_along_prompt, board_at| sync_queued_seen_in(support, bot, s, in_turn, prev_along_prompt, board_at))
    }

    fn due_with(
        &mut self,
        board: &Board,
        archived: Option<&crate::archived::ArchivedIndex>,
        known: impl Fn(&str, &str, u32) -> Known,
        last: impl Fn(&str) -> Option<(String, u32)>,
        check_queued: impl Fn(&str, &crate::model::Session, bool, Option<i64>, i64) -> bool,
    ) -> Vec<Job> {
        let mut jobs = Vec::new();
        // The last reply can land on the same board update that hides the bot's session.
        // Read it from the archive, using the same cursor and in-flight checks as a live one.
        let live = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none() && !s.archived);
        let hidden = board.bots.iter().filter(|b| b.bot.archived_at.is_some() && b.session.is_none())
            .filter_map(|b| archived?.get(b.kept.as_deref()?).map(|(_, s)| s));
        for s in live.chain(hidden) {
            let Some(bot) = s.bot.as_ref().filter(|b| b.current) else { continue };
            let before = match self.current.get(&bot.id) {
                Some(k) => Some(k.clone()),
                None => last(&bot.id),
            };
            match &before {
                Some((k, n)) if *k != s.key && *n == bot.n => {
                    if let Some(&read) = self.read.get(k) {
                        self.read.entry(s.key.clone()).or_insert(read);
                    }
                }
                Some((k, _)) if *k != s.key => jobs.push(Job::TookOver { bot: bot.id.clone(), key: s.key.clone(), n: bot.n, at: s.started_at.unwrap_or(s.last_activity), text: took_over_words(board, &bot.id, k, bot.n) }),
                _ => {}
            }
            self.current.insert(bot.id.clone(), (s.key.clone(), bot.n));
            // A turn that ended leaving background work running (`left_running`: a background
            // shell, background agents, or a command you ran for it) shows as Working — or
            // Needs (`Stuck polling`) once stale — even though its reply is already written.
            // Read it into the conversation rather than hushing until the background work ends.
            let in_turn = crate::automate::in_turn(s) && !s.left_running();
            let prev_along_prompt = self.along.get(&s.key).map(|&(_, _, prompt)| prompt);
            let queued_vanished = check_queued(&bot.id, s, in_turn, prev_along_prompt, board.generated_at);
            // Read from where its log left off; a new session from its start; and a bot whose
            // conversation begins now from this turn, or from now if it's not in one.
            let read = *self.read.entry(s.key.clone()).or_insert_with(|| match known(&bot.id, &s.key, bot.n) {
                Known::Read(to) => to,
                Known::New => 0,
                Known::Nothing if in_turn => s.status_since.unwrap_or(s.last_activity) - 1,
                Known::Nothing => s.last_activity,
            });
            if in_turn {
                if self.working.insert(s.key.clone()) {
                    jobs.push(Job::Hush { key: s.key.clone() });
                    // A turn just begun has said nothing yet: its first look comes as later ones do.
                    self.along.insert(s.key.clone(), (board.generated_at, s.last_activity, s.last_prompt_at));
                }
                // What it says along a turn of yours goes in as it's said, not once the turn's
                // over: a look every so often, once it's done something since the last, and right
                // away when a queued message of yours leaves the queue so it's logged as delivered.
                let due = self.along.get(&s.key).is_none_or(|&(at, last, _)| s.last_activity > last && board.generated_at - at >= ALONG_EVERY);
                if ((s.last_activity > read && due) || queued_vanished) && self.reading.insert(s.key.clone()) {
                    self.along.insert(s.key.clone(), (board.generated_at, s.last_activity, s.last_prompt_at));
                    let still_queued = s.queued.iter().map(|m| m.id.clone()).collect();
                    jobs.push(Job::Along { bot: bot.id.clone(), key: s.key.clone(), n: bot.n, from: read, still_queued, board_at: board.generated_at });
                }
                continue;
            }
            self.working.remove(&s.key);
            self.along.remove(&s.key);
            if (s.last_activity <= read && !queued_vanished) || !self.reading.insert(s.key.clone()) {
                continue;
            }
            let still_queued = s.queued.iter().map(|m| m.id.clone()).collect();
            jobs.push(Job::Read { bot: bot.id.clone(), key: s.key.clone(), n: bot.n, from: read, last: s.last_activity, failed: s.status == Status::Error, still_queued, board_at: board.generated_at });
        }
        jobs
    }

    /// A look at `key` is over, its record read through `to` (none for one that couldn't be read,
    /// which the next board looks at again).
    pub fn looked(&mut self, key: &str, to: Option<i64>) {
        self.reading.remove(key);
        if let Some(to) = to {
            let read = self.read.entry(key.to_string()).or_default();
            *read = (*read).max(to);
        }
    }
}

/// What a bot's conversation says as its session `n` takes over from `before`: why, where the one
/// before had grown past the context a bot's session goes on with (runner.rs `full`), since nobody
/// asked for that one; the bot's list of its earlier sessions says why for the rest.
fn took_over_words(board: &Board, bot: &str, before: &str, n: u32) -> String {
    let past = board.bots.iter().find(|i| i.bot.id == bot).and_then(|i| i.past.iter().find(|p| p.key == before));
    match past {
        Some(p) if p.full => format!("Session {n} took over: session {} had grown past {}k tokens of context", p.n, super::CONTEXT_CAP / 1000),
        _ => format!("Session {n} took over"),
    }
}

/// Does `jobs`, from a worker: reads what each session recorded into its bot's conversation, and
/// makes a session quiet or not by whether its turns said something to you.
pub fn run(engine: &crate::engine::Handle, voice: &Mutex<Voice>, jobs: Vec<Job>) {
    let support = crate::config::support_dir();
    for job in jobs {
        // A delayed transcript read must finish before a move snapshots the log, or skip
        // the old copy after the snapshot. Hushing doesn't write to the bot folder.
        let _guard = match &job {
            Job::Read { bot, .. } | Job::Along { bot, .. } | Job::TookOver { bot, .. } => {
                let Ok(guard) = super::home::lock(&support) else { continue };
                if super::home::can_post(&support, bot).is_err() {
                    if let Job::Read { key, .. } | Job::Along { key, .. } = &job {
                        voice.lock().unwrap_or_else(|e| e.into_inner()).looked(key, None);
                    }
                    continue;
                }
                Some(guard)
            }
            Job::Hush { .. } => None,
        };
        match job {
            Job::Hush { key } => {
                engine.quiet(vec![key], true);
            }
            Job::TookOver { bot, key, n, at, text } => {
                let entry = Entry { kind: Kind::TookOver, at, session: key, n, text, ..Entry::default() };
                if let Err(e) = append_in(&support, &bot, &[entry]) {
                    eprintln!("codealong: couldn't note a bot's new session in its conversation: {e:#}");
                }
            }
            Job::Read { bot, key, n, from, last, failed, still_queued, board_at } => {
                let to = look(engine, &support, &bot, &key, n, from, last, failed, &still_queued, board_at).map(|to| to.max(last));
                voice.lock().unwrap_or_else(|e| e.into_inner()).looked(&key, to);
            }
            Job::Along { bot, key, n, from, still_queued, board_at } => {
                look_along(engine, &support, &bot, &key, n, from, &still_queued, board_at);
                // Read no further: the look once the turn's over reads it whole.
                voice.lock().unwrap_or_else(|e| e.into_inner()).looked(&key, None);
            }
        }
    }
}

/// What a session recorded after `from`, oldest first: its pages back, from the newest, till one
/// reaches `from` or its start, so a turn whose prompt is pages back is read whole (`PAGES` at
/// most: a turn longer than that is read from where they reach). `read` reads the page before a
/// place, the newest with none.
fn since(mut read: impl FnMut(Option<u64>) -> Result<crate::transcript::Page>, from: i64) -> Result<Vec<Item>> {
    let mut items: Vec<Item> = Vec::new();
    let mut before = None;
    for _ in 0..PAGES {
        let page = read(before)?;
        let reached = page.items.first().is_none_or(|i| i.at <= from);
        let mut newer = std::mem::take(&mut items);
        items = page.items.into_iter().filter(|i| i.at > from).collect();
        items.append(&mut newer);
        match page.before {
            Some(b) if !reached => before = Some(b),
            _ => break,
        }
    }
    Ok(items)
}

/// The board can show the last turn finished before the voice worker has seen it. Catch
/// up from the same cursor while holding the move lock, before sealing the conversation.
pub(super) fn before_move(engine: &crate::engine::Handle, support: &Path, board: &Board, item: &super::Item) -> Result<()> {
    let Some((_, s)) = item.session.as_deref().and_then(|k| board.session(k)) else { return Ok(()) };
    let bot = &item.bot.id;
    let from = match known(&read_in(support, bot), &s.key, item.n) {
        Known::Read(to) => to,
        Known::New => 0,
        Known::Nothing => return Ok(()),
    };
    if s.last_activity > from {
        look(engine, support, bot, &s.key, item.n, from, s.last_activity, s.status == Status::Error, &HashSet::new(), board.generated_at)
            .context("Couldn’t read the bot’s last turn. The bot stayed here.")?;
    }
    Ok(())
}

/// Reads session `key`'s turns since `from` into bot `bot`'s conversation: how far it read, none
/// when it couldn't.
#[allow(clippy::too_many_arguments)]
fn look(engine: &crate::engine::Handle, support: &Path, bot: &str, key: &str, n: u32, from: i64, last: i64, failed: bool, still_queued: &HashSet<String>, board_at: i64) -> Option<i64> {
    let cfg = crate::config::current().ok()?;
    let archived = engine.archived();
    let seen_at = engine.seen_at(key);
    let (to, speaks) = take_in_seen(support, bot, key, n, from, last, failed, still_queued, board_at, seen_at, pages(|f| engine.read(f), &archived, &cfg, key))?;
    if let Some(speaks) = speaks {
        engine.quiet(vec![key.to_string()], !speaks);
    }
    Some(to)
}

/// A look along a turn of session `key` going on (`Job::Along`).
#[allow(clippy::too_many_arguments)]
fn look_along(engine: &crate::engine::Handle, support: &Path, bot: &str, key: &str, n: u32, from: i64, still_queued: &HashSet<String>, board_at: i64) {
    let Ok(cfg) = crate::config::current() else { return };
    let archived = engine.archived();
    if let Err(e) = take_along(support, bot, key, n, from, still_queued, board_at, pages(|f| engine.read(f), &archived, &cfg, key)) {
        eprintln!("codealong: {e:#}");
    }
}

/// Session `key`'s pages as its bot reads them, `on` reading by the board: back past a copy's
/// start into the session it was copied from (`page_with`), since a copy goes on from where its
/// original was read (`Voice::due`), and the original's record can hold the prompt of a turn the
/// copy ended.
fn pages<'a>(on: impl Fn(&dyn Fn(&Board) -> Result<crate::transcript::Page>) -> Result<crate::transcript::Page> + 'a, archived: &'a crate::archived::ArchivedIndex, cfg: &'a crate::config::Config, key: &'a str) -> impl FnMut(Option<u64>) -> Result<crate::transcript::Page> + 'a {
    move |before| on(&|b: &Board| crate::transcript::page_with(b, archived, cfg, key, before, LIMIT, |_| Ok(())))
}

/// Entries you wrote that haven't been answered yet (excluding Codealong's crossing-boundary
/// answers, which go to no session).
fn awaiting_entries(log: &[Entry]) -> impl Iterator<Item = &Entry> {
    let answered = log.iter().filter_map(|e| e.heard).max().unwrap_or(i64::MIN);
    log.iter().filter(move |e| e.kind == Kind::You && e.at > answered && !e.reply_to.as_deref().is_some_and(super::cross::is_question))
}

/// What you wrote that its sessions are still to answer, with when each was sent: not your
/// answer to Codealong's own question about a crossing (cross.rs), which went to no session, and
/// would otherwise stand before what you wrote after it, which `closing` takes in order.
fn awaiting(log: &[Entry]) -> Vec<(i64, String)> {
    awaiting_entries(log).map(|e| (e.at, e.text.clone())).collect()
}

/// Leaves out of `entries` what a look along its turn put in the log already (`take_along`).
fn unsaid(entries: &mut Vec<Entry>, log: &[Entry], key: &str, n: u32) {
    let said: HashSet<(i64, &str)> = log.iter().filter(|e| e.along.is_some() && same_session(e, key, n)).map(|e| (e.at, e.text.as_str())).collect();
    entries.retain(|e| e.along.is_none() || !said.contains(&(e.at, e.text.as_str())));
}

/// Gives `entries`, what a look at `items` adds to `log` (oldest first, and none of them yours),
/// the files the bot put in front of you there (`Item::sent`), each call to the first entry written
/// after it, unless the log has it already. A call in a turn going on that nothing's been written
/// after waits for the look that writes something, which reads it again. One that failed or was
/// refused put nothing in front of you, and a reply's links to files are its words, not handed over.
fn hand_over(entries: &mut [Entry], items: &[Item], log: &[Entry], key: &str, n: u32) {
    let came = crate::presented::outcomes(items);
    let had: Vec<&Handed> = log.iter().filter(|e| same_session(e, key, n)).flat_map(|e| &e.handed).collect();
    for it in items.iter().filter(|i| i.kind == "tool" && !i.failed) {
        let Some(sent) = it.sent.clone().filter(|_| !it.id.as_ref().and_then(|id| came.get(id)).is_some_and(|o| o.failed)) else { continue };
        let handed = Handed { at: it.at, sent };
        if had.contains(&&handed) {
            continue;
        }
        if let Some(e) = entries.iter_mut().find(|e| e.at >= it.at) {
            e.handed.push(handed);
        }
    }
}

/// Reads what session `key` has said along the turn it's taking, of what it recorded since `from`,
/// `read` reading its pages, into bot `bot`'s conversation, leaving the turn and any before it to
/// be closed once it's over (`take_in_seen`, which reads from `from` again). Also reconciles
/// durable non-hosted queued entries (`queued.json`) against the transcript so messages taken
/// mid-turn are logged as `Kind::You` right away rather than waiting until the turn ends. Only
/// runs while something you wrote is awaiting a reply or queued. Its session stays quiet: it's
/// at work, and the look once the turn's over says whether it spoke.
#[allow(clippy::too_many_arguments)]
fn take_along(
    support: &Path,
    bot: &str,
    key: &str,
    n: u32,
    from: i64,
    still_queued: &HashSet<String>,
    board_at: i64,
    read: impl FnMut(Option<u64>) -> Result<crate::transcript::Page>,
) -> Result<()> {
    let log = read_in(support, bot);
    let mut yours = awaiting(&log);
    if yours.is_empty() && !read_queued_in(support, bot).iter().any(|q| q.session == key) {
        return Ok(());
    }
    let items = since(read, from).context("couldn't read a bot's session for its conversation")?;
    let session_awaiting: Vec<(i64, String)> = awaiting_entries(&log)
        .filter(|e| e.session.is_empty() || same_session(e, key, n))
        .map(|e| (e.at, e.text.clone()))
        .collect();
    let confirmed = reconcile_queued_in(support, bot, key, n, &session_awaiting, &items, still_queued, None, board_at);
    yours.extend(confirmed.iter().map(|e| (e.at, e.text.clone())));
    yours.sort_by_key(|(at, _)| *at);
    let mut along = read_turns(&items, &yours, &[], key, n, false, None, true);
    unsaid(&mut along, &log, key, n);
    hand_over(&mut along, &items, &log, key, n);
    let mut entries = confirmed;
    entries.extend(along);
    entries.sort_by_key(|e| (e.at, e.kind != Kind::You));
    append_in(support, bot, &entries).context("couldn't write a bot's conversation")
}

/// Reads session `key`'s turns since `from`, `read` reading its pages, into bot `bot`'s
/// conversation: how far it read, and whether what it added speaks to you (none when it added
/// nothing). None when it couldn't.
#[cfg(test)]
fn take_in(support: &Path, bot: &str, key: &str, n: u32, from: i64, failed: bool, read: impl FnMut(Option<u64>) -> Result<crate::transcript::Page>) -> Option<(i64, Option<bool>)> {
    take_in_with(support, bot, key, n, from, from, failed, &HashSet::new(), from, read)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn take_in_with(
    support: &Path,
    bot: &str,
    key: &str,
    n: u32,
    from: i64,
    last: i64,
    failed: bool,
    still_queued: &HashSet<String>,
    board_at: i64,
    read: impl FnMut(Option<u64>) -> Result<crate::transcript::Page>,
) -> Option<(i64, Option<bool>)> {
    take_in_seen(support, bot, key, n, from, last, failed, still_queued, board_at, None, read)
}

#[allow(clippy::too_many_arguments)]
fn take_in_seen(
    support: &Path,
    bot: &str,
    key: &str,
    n: u32,
    from: i64,
    last: i64,
    failed: bool,
    still_queued: &HashSet<String>,
    board_at: i64,
    seen_at: Option<i64>,
    read: impl FnMut(Option<u64>) -> Result<crate::transcript::Page>,
) -> Option<(i64, Option<bool>)> {
    let items = match since(read, from) {
        Ok(items) => items,
        Err(e) => {
            eprintln!("codealong: couldn't read a bot's session for its conversation: {e:#}");
            return None;
        }
    };
    let log = read_in(support, bot);
    let session_awaiting: Vec<(i64, String)> = awaiting_entries(&log)
        .filter(|e| e.session.is_empty() || same_session(e, key, n))
        .map(|e| (e.at, e.text.clone()))
        .collect();
    let confirmed = reconcile_queued_in(support, bot, key, n, &session_awaiting, &items, still_queued, Some(last), board_at);
    let mut yours = awaiting(&log);
    yours.extend(confirmed.iter().map(|e| (e.at, e.text.clone())));
    yours.sort_by_key(|(at, _)| *at);
    let posts: Vec<i64> = log.iter().filter(|e| matches!(e.kind, Kind::Post | Kind::Ask) && same_session(e, key, n)).map(|e| e.at).collect();
    let prior = last_turn_kind(&log, key, n);
    let mut closed = read_turns(&items, &yours, &posts, key, n, failed, prior, false);
    unsaid(&mut closed, &log, key, n);
    hand_over(&mut closed, &items, &log, key, n);
    // An earlier reply or post you haven't seen yet must survive a subsequent `Job::Hush` even if
    // the woken turn says nothing or records no new items. Writing to the bot or dismissing its
    // ask (empty `session`, unlike a bot's own withdrawal) means you've dealt with what came
    // before, so a dismissed ask doesn't keep later silent turns in Your turn.
    let dealt_with = log
        .iter()
        .filter(|e| e.kind == Kind::You || (e.kind == Kind::Dismiss && e.session.is_empty()))
        .map(|e| e.at)
        .max()
        .unwrap_or(i64::MIN);
    let unseen_earlier = seen_at.is_some_and(|seen| {
        let floor = seen.max(dealt_with);
        log.iter().any(|e| same_session(e, key, n) && e.speaks() && e.at > floor)
    });
    let speaks = if unseen_earlier {
        Some(true)
    } else {
        (!closed.is_empty()).then(|| closed.iter().any(Entry::speaks))
    };
    let mut entries = confirmed;
    entries.extend(closed);
    entries.sort_by_key(|e| (e.at, e.kind != Kind::You));
    if let Err(e) = append_in(support, bot, &entries) {
        eprintln!("codealong: couldn't write a bot's conversation: {e:#}");
        return None;
    }
    Some((items.iter().map(|i| i.at).max().unwrap_or(from).max(from), speaks))
}

#[cfg(test)]
mod tests;
