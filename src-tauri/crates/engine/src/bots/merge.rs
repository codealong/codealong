//! A bot normally asks about a PR with plain choices and merges it itself on your say-so.
//! For a merge queue it offers a choice that has Codealong enqueue just the commit you saw.
//! An explicit merge choice (`AskMerge`) also works for a direct merge. Both use your GitHub
//! sign-in and the merge box's mutations (prmerge.rs `act`).
//!
//! - As the bot asks (`resolved`), GitHub is asked where the PR stands: it's open, not a draft,
//!   at the head the bot judged (a prefix of it will do; it's kept whole), you can write to its
//!   repo, and the method is one the repo allows. Where it isn't, the bot is told, not you. A base
//!   that merges through a queue picks the method itself, and the choice adds the PR to the queue.
//!   The title is GitHub's, and the choice's description becomes Codealong's words for what it
//!   does (`described`), which a device that doesn't know a merge shows in its place.
//! - At your click (`pick_in`; calls.rs `bot_merge`, refused to an agent's session), your tap on your
//!   phone (actions/bots.rs `bot_ask_merge`), or your word for it
//!   on a talk with your queue, with its time to stop it over (call/queue.rs), GitHub is
//!   asked again, not a kept board, and it merges only while the PR is open, not a draft, at that
//!   head, with no changes asked for and no review still required, its required checks passed
//!   (`decide`): never past the rules, even where your sign-in may go past them.
//! - Nothing else picks it: answering the ask with the merge's choice any other way (the command,
//!   an agent, another device, a phone that doesn't know a merge) is refused (`refuses_answer`).
//! - A refusal merges nothing, leaves the ask open and is said in it; it goes to the bot and the
//!   PR's primary session, as a merge does. An answer from GitHub that isn't sure (`gh` giving up
//!   waiting, a merge it took without saying the PR merged) is checked against its box again
//!   (`settled_by`), and what still can't be told is said as that, the note kept for the next look. One click at a time goes on an ask (`MERGING`), and a
//!   note in the bot's folder (`merging.json`, `Pending`) says one was under way, so a server that
//!   stopped between GitHub's merge and the answer being kept finds it merged next time
//!   (`follow_up_in`) rather than trying again; a PR put in a queue is followed the same way until
//!   it merges or is put out.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Result;
use codealong_peer::bots::AskMerge;
use codealong_peer::pr::Method as PeerMethod;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{voice, Op};
use crate::model::Board;
use crate::prmerge::{self, Acted, Commit, MergeBox, Method};
use crate::schedules::{self, Fired};

/// Keep the bot's prompt, its ask tool and the refusal of a direct merge request in step.
/// The question goes back to the bot with the answer, even if a new session has taken over.
pub(crate) const GUIDANCE: &str = concat!(
    "Before asking to merge a PR and again before merging it, check the queue and head with ",
    r#"`gh api graphql -f query='{repository(owner:"<owner>",name:"<name>"){pullRequest(number:<n>){isMergeQueueEnabled headRefOid}}}'`. "#,
    "If you can't verify both, stop and say why. ",
    "Without a queue, ask with plain choices like “Merge now” and “Wait”, omitting `merge` so your user can answer on any device. ",
    "Name the repo, PR, method and commit in the question and keep the full head SHA in your notes. ",
    "Only if your user picks merging it, recheck the head, queue, reviews and required checks. ",
    "If the head changed, a queue is now required or the PR isn't ready, stop and say why. ",
    "Otherwise merge that commit yourself (`gh pr merge <n> --repo <owner/name> --match-head-commit <sha> --squash`, ",
    "or the repo's `--merge` or `--rebase`, never `--auto` or `--admin`) and report the result. ",
    "With a merge queue, always put `merge` (PR and head, no method) on one choice instead. ",
    "Your user's click queues just that commit through Codealong. Never run `gh pr merge` there as it can enable auto-merge for later pushes.",
);

/// Where a merge picked and not yet settled is noted, in the bot's folder.
pub const FILE: &str = "merging.json";
const WHAT: &str = "the merges a bot's asks are making";

fn short(oid: &str) -> &str {
    oid.get(..7).unwrap_or(oid)
}

fn engine_method(m: PeerMethod) -> Method {
    match m {
        PeerMethod::Merge => Method::Merge,
        PeerMethod::Squash => Method::Squash,
        PeerMethod::Rebase => Method::Rebase,
    }
}

/// How a method is written in a bot's ask (`merge`, `squash`, `rebase`), and in a sentence.
fn method_named(name: &str) -> Option<PeerMethod> {
    match name.trim().to_ascii_lowercase().as_str() {
        "merge" | "merge-commit" | "merge commit" => Some(PeerMethod::Merge),
        "squash" => Some(PeerMethod::Squash),
        "rebase" => Some(PeerMethod::Rebase),
        _ => None,
    }
}

fn method_word(m: PeerMethod) -> &'static str {
    match m {
        PeerMethod::Merge => "merge commit",
        PeerMethod::Squash => "squash",
        PeerMethod::Rebase => "rebase",
    }
}

fn methods_allowed(b: &MergeBox) -> String {
    let words: Vec<&str> = b.methods.iter().map(|m| match m {
        Method::Merge => "merge commit",
        Method::Squash => "squash",
        Method::Rebase => "rebase",
    }).collect();
    if words.is_empty() { "none".into() } else { words.join(", ") }
}

/// The merge one choice of a bot's ask carries, as the bot wrote it (`options[].merge` of an MCP
/// `ask` or `bot ask --file`): `{"pr": "owner/name#12" or its URL, "head": "<sha>", "method":
/// "merge" | "squash" | "rebase"}`, on the choice labelled `label`. What it says of the PR past
/// that is GitHub's, filled in by `resolved`.
pub fn wanted(label: &str, v: &Value) -> Result<AskMerge, String> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
    let pr = s("pr");
    let key = crate::prlinks::from_url(&pr).unwrap_or_else(|| pr.clone());
    let (repo, number) = key
        .rsplit_once('#')
        .and_then(|(slug, n)| Some((slug.to_string(), n.parse::<u64>().ok()?)))
        .filter(|(slug, _)| slug.split('/').count() == 2 && !slug.contains(' '))
        .ok_or_else(|| format!("A merge names its PR as `pr`: owner/name#number or its URL, not {pr:?}."))?;
    let head = s("head");
    if head.len() < 7 || !head.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("A merge names the head commit you judged {repo}#{number} at as `head`: its sha, seven characters or more."));
    }
    let method = match s("method") {
        m if m.is_empty() => None,
        m => Some(method_named(&m).ok_or_else(|| format!("A merge's `method` is merge, squash or rebase, not {m:?}."))?),
    };
    Ok(AskMerge { option: label.trim().to_string(), repo, number, head: head.to_ascii_lowercase(), method, ..AskMerge::default() })
}

/// What GitHub says of the PR an ask would merge, checked as the bot asks: the merge as the ask
/// keeps it, its title and whole head GitHub's, or why it can't be asked, which the bot is told.
pub fn offer(w: &AskMerge, b: &MergeBox) -> Result<AskMerge, String> {
    let (key, n) = (w.key(), w.number);
    match b.state.as_str() {
        "MERGED" => return Err(format!("{key} has merged already: there's nothing to ask.")),
        "CLOSED" => return Err(format!("{key} is closed.")),
        _ => {}
    }
    if !b.head.to_ascii_lowercase().starts_with(&w.head) {
        return Err(format!("{key}'s head is {} now, not {}: look at it again at that commit before asking to merge it.", short(&b.head), short(&w.head)));
    }
    if b.draft {
        return Err(format!("#{n} is a draft: it can't merge until it's marked ready for review."));
    }
    if !b.can_merge {
        return Err(format!("Your user's GitHub sign-in can't write to {}, so it couldn't merge #{n}.", w.repo));
    }
    let method = if b.queue {
        // The queue picks how it merges, whatever the bot said.
        None
    } else {
        let m = w.method.ok_or_else(|| format!("{key} has no merge queue. Ask with plain choices and omit `merge` so your user can answer on any device. Only for an explicit merge card, include `method` ({} allows {}).", w.repo, methods_allowed(b)))?;
        if !b.methods.contains(&engine_method(m)) {
            return Err(format!("{} doesn't allow {} merges: it allows {}.", w.repo, method_word(m), methods_allowed(b)));
        }
        Some(m)
    };
    Ok(AskMerge { title: b.title.clone(), head: b.head.clone(), method, queue: b.queue, no_review: b.review_decision.is_none(), ..w.clone() })
}

/// What the merge's choice says it does, in Codealong's words, in place of the bot's description:
/// what a device that doesn't know a merge shows (`AskMerge`'s header).
pub fn described(m: &AskMerge) -> String {
    let what = match m.method {
        _ if m.queue => "adds",
        Some(PeerMethod::Squash) => "squash-merges",
        Some(PeerMethod::Rebase) => "rebases and merges",
        _ => "merges",
    };
    let into = if m.queue { " to its merge queue" } else { "" };
    format!("Codealong {what} {} “{}” at {}{into} under your GitHub sign-in, picked in Codealong on the bot's machine or on your phone.", m.key(), m.title, short(&m.head))
}

/// What the bot is told as its ask goes: what its merge's choice does once picked.
pub fn asked_line(m: &AskMerge) -> String {
    let how = match m.method {
        _ if m.queue => "adds it to its base's merge queue (which picks how it merges)".to_string(),
        Some(x) => format!("merges it by {}", method_word(x)),
        None => "merges it".to_string(),
    };
    let review = if m.no_review { " The repo asks no review of it." } else { "" };
    format!("Its choice “{}” is {} (“{}”) at {}: picked, Codealong {how} under your user's GitHub sign-in, if it's still at that commit with its reviews and required checks as GitHub needs them, and you're told what came of it.{review}", m.option, m.key(), m.title, short(&m.head))
}

/// Whether the merge rides on a choice of a one-question ask that takes one pick: with more, a
/// click on it couldn't answer the rest. `questions` as the ask has them, or `choices` for its
/// one question written short.
pub fn fits(m: &AskMerge, questions: &[codealong_peer::api::Question], choices: &[String]) -> Result<(), String> {
    let labels: Vec<&str> = match questions {
        [] => choices.iter().map(|c| c.trim()).collect(),
        [q] if !q.multi_select => q.options.iter().map(|o| o.label.trim()).collect(),
        [_] => return Err("A merge goes on a choice of a question that takes one pick.".into()),
        _ => return Err("A merge goes on a choice of an ask with one question: ask the others on their own.".into()),
    };
    if !labels.contains(&m.option.as_str()) {
        return Err(format!("The merge's choice “{}” isn't among the question's choices.", m.option));
    }
    Ok(())
}

/// An `Op::Ask` whose choice carries a merge, with what GitHub says of its PR (`offer`), read with
/// `read`; any other op as it is. Done before the bots' lock is taken: GitHub can take a while.
pub fn resolved_with(op: Op, read: &dyn Fn(&str, u64) -> Result<MergeBox>) -> Result<Op> {
    let Op::Ask { title, text, question, choices, questions, about, merge: Some(w), archive, helpers } = op else { return Ok(op) };
    fits(&w, &questions, &choices).map_err(anyhow::Error::msg)?;
    let b = read(&w.repo, w.number).map_err(|e| anyhow::anyhow!("Couldn't ask GitHub where {} stands: {e:#}", w.key()))?;
    let merge = Some(offer(&w, &b).map_err(anyhow::Error::msg)?);
    Ok(Op::Ask { title, text, question, choices, questions, about, merge, archive, helpers })
}

pub fn resolved(op: Op) -> Result<Op> {
    resolved_with(op, &prmerge::merge_box)
}

/// What a click finds on GitHub: the PR merged already, in its queue already, why it won't merge
/// now, or what to ask of GitHub.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Merged { by: Option<String> },
    Queued,
    Refused(String),
    Go(prmerge::Op),
}

/// What's done at your click, by what GitHub says of the PR now (`b`): it goes only while the PR
/// is open, not a draft, at the head the bot judged, writable by you, with no changes asked for
/// and no review still required, and its required checks passed (`mergeStateStatus` clean, with
/// hooks, or unstable, whose failing checks aren't required). Blocked and behind are GitHub
/// saying a rule isn't met, so it never goes past the rules where your sign-in could. A queue
/// runs the checks itself and never lets a PR past them: one that's behind or still blocked goes
/// to it, and GitHub says if it won't take it.
pub fn decide(m: &AskMerge, b: &MergeBox) -> Decision {
    let n = m.number;
    let no = |why: String| Decision::Refused(why);
    if b.state == "MERGED" {
        return Decision::Merged { by: b.merged_by.clone() };
    }
    if b.state == "CLOSED" {
        return no(format!("#{n} was closed."));
    }
    if !b.head.eq_ignore_ascii_case(&m.head) {
        return no(format!("#{n} has moved on to {} since it was asked about at {}.", short(&b.head), short(&m.head)));
    }
    if b.queue && b.queued.is_some() {
        return Decision::Queued;
    }
    if b.draft {
        return no(format!("#{n} is a draft."));
    }
    if !b.can_merge {
        return no(format!("Your GitHub sign-in can't write to {}.", m.repo));
    }
    if b.queue != m.queue {
        let now = if b.queue { "merges through a queue now" } else { "no longer merges through a queue" };
        return no(format!("{}'s base {now}: the bot has to ask again.", m.repo));
    }
    if let Some(method) = m.method.filter(|x| !b.methods.contains(&engine_method(*x))) {
        return no(format!("{} no longer allows {} merges.", m.repo, method_word(method)));
    }
    match b.review_decision.as_deref() {
        Some("CHANGES_REQUESTED") => return no(format!("Changes are requested on #{n}.")),
        Some("REVIEW_REQUIRED") => return no(format!("#{n} still needs an approving review.")),
        _ => {}
    }
    if b.mergeable == "CONFLICTING" || b.merge_state == "DIRTY" {
        return no(format!("#{n} conflicts with its base."));
    }
    match (b.merge_state.as_str(), m.queue) {
        ("CLEAN" | "HAS_HOOKS" | "UNSTABLE", _) | ("BEHIND" | "BLOCKED", true) => {}
        ("BEHIND", false) => return no(format!("#{n}'s branch is behind its base, which {} requires to be up to date.", m.repo)),
        ("BLOCKED", false) => return no(format!("GitHub says #{n} is blocked: a required check hasn't passed, or another of the repo's rules isn't met.")),
        _ => return no(format!("GitHub hasn't worked out yet whether #{n} can merge: try again in a moment.")),
    }
    Decision::Go(op_for(m))
}

/// What GitHub is asked: a merge by the method, naming the head the bot judged, so GitHub refuses
/// one whose branch moved meanwhile; or a place in the queue, for that head too. The commit's title
/// and message are GitHub's own, and the branch is left to the repo's setting.
fn op_for(m: &AskMerge) -> prmerge::Op {
    match m.method.filter(|_| !m.queue) {
        Some(method) => prmerge::Op::Merge { commit: Commit { method: engine_method(method), title: None, body: None, email: None }, head: m.head.clone(), delete_branch: None },
        None => prmerge::Op::Enqueue { head: m.head.clone() },
    }
}

/// A merge picked and not yet settled, in the bot's folder (`FILE`): noted before GitHub is asked,
/// and gone once what came of it is kept, so a server that stopped between finds out
/// (`follow_up_in`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Pending {
    /// The ask, by its id.
    pub ask: String,
    pub merge: AskMerge,
    pub at: i64,
    /// What came of it is kept (the ask answered): what's left is to see it merge, from its queue.
    pub answered: bool,
}

fn file_in(support: &Path, bot: &str) -> PathBuf {
    super::folder_in(support, bot).join(FILE)
}

fn note(support: &Path, bot: &str, p: Pending) -> Result<()> {
    crate::store::change(&file_in(support, bot), WHAT, |all: &mut Vec<Pending>| {
        all.retain(|x| x.ask != p.ask);
        all.push(p);
        true
    })?;
    Ok(())
}

fn settle(support: &Path, bot: &str, ask: &str) {
    let path = file_in(support, bot);
    if !path.exists() {
        return;
    }
    let done = crate::store::change(&path, WHAT, |all: &mut Vec<Pending>| {
        let was = all.len();
        all.retain(|x| x.ask != ask);
        all.len() != was
    });
    // A note that stays is looked at again (`follow_up_in`), which finds the PR as GitHub has it.
    if let Err(e) = done {
        eprintln!("codealong: couldn't clear the note of a merge from {bot}'s ask {ask}: {e:#}");
    }
}

/// The asks a click is merging from now, as `bot:ask`: a second click, from another window or
/// device, waits for the first's outcome rather than asking GitHub again.
static MERGING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

struct Claim(String);

impl Claim {
    fn take(bot: &str, ask: &str) -> Option<Claim> {
        let key = format!("{bot}:{ask}");
        // The lock is let go before a claim is made: one dropped under it would wait on itself, and
        // only a claim that was taken lets its ask go.
        let fresh = MERGING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(key.clone());
        fresh.then(|| Claim(key))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(held) = MERGING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            held.remove(&self.0);
        }
    }
}

/// Whether a click is merging from ask `ask` of bot `bot` now: it's answered or dismissed only once
/// that's done.
pub fn under_way(bot: &str, ask: &str) -> bool {
    MERGING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|h| h.contains(&format!("{bot}:{ask}")))
}

/// Why answering ask `asked` with `answers` is refused: they pick its merge's choice, which only
/// its own click does (`pick_in`), or a click is merging from it now.
pub fn refuses_answer(bot: &str, asked: &voice::OpenAsk, answers: &BTreeMap<String, Vec<String>>) -> Option<String> {
    let m = asked.merge.as_ref()?;
    if under_way(bot, &asked.id) {
        return Some(format!("Codealong is merging {} from that ask now.", m.key()));
    }
    answers
        .values()
        .flatten()
        .any(|v| v.trim() == m.option)
        .then(|| format!("“{}” merges {}: it's picked on the ask's own card in Codealong, on the bot's machine or on your phone, which merges it as you. Nothing else picks it.", m.option, m.key()))
}

/// What a click came to, as the window that asked shows it.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotMerged"))]
#[serde(rename_all = "camelCase")]
pub struct Picked {
    /// One sentence to show.
    pub message: String,
    /// The PR: its repo, `owner/name`, and number.
    pub repo: String,
    pub number: u64,
    pub merged: bool,
    pub queued: bool,
    /// The commit it merged as, where GitHub said.
    pub commit: Option<String>,
}

/// What a pick asks of GitHub and of the PR's primary session: GitHub's merge box (prmerge.rs
/// `merge_box`, `act`) and `send::tell`, or a test's stand-ins.
pub struct Hands<'a> {
    pub read: &'a dyn Fn(&str, u64) -> Result<MergeBox>,
    pub act: &'a dyn Fn(u64, &str, &prmerge::Op) -> Result<Acted>,
    pub tell: &'a dyn Fn(&str, &str) -> Result<(), String>,
}

/// What came of a merge, for each who's told of it.
enum Came {
    /// Codealong merged it now.
    Merged { commit: Option<String> },
    /// It had merged before the click, by `by`: nothing more was done.
    Already { by: Option<String> },
    /// It merged while a server that had asked GitHub to merge it stopped (`follow_up_in`).
    Found { by: Option<String> },
    /// Codealong put it in its queue now, or found it there.
    Queued { already: bool },
}

impl Came {
    fn line(&self, m: &AskMerge) -> String {
        let key = m.key();
        let by = |who: &Option<String>| who.as_deref().map(|w| format!(", by {w}")).unwrap_or_default();
        match self {
            Came::Merged { commit: Some(c) } => format!("Codealong merged {key} (“{}”) at {} under your user's GitHub sign-in: merge commit {}.", m.title, short(&m.head), short(c)),
            Came::Merged { commit: None } => format!("Codealong merged {key} (“{}”) at {} under your user's GitHub sign-in.", m.title, short(&m.head)),
            Came::Already { by: who } => format!("{key} had merged already{}: Codealong did nothing more.", by(who)),
            Came::Found { by: who } => format!("{key} has merged{}.", by(who)),
            Came::Queued { already: false } => format!("Codealong added {key} (“{}”) at {} to its merge queue under your user's GitHub sign-in. You'll be told when it merges or is put out of the queue.", m.title, short(&m.head)),
            Came::Queued { already: true } => format!("{key} was in its merge queue already. You'll be told when it merges or is put out of the queue."),
        }
    }

    /// What the window that asked says.
    fn said(&self, m: &AskMerge) -> String {
        let n = m.number;
        match self {
            Came::Merged { commit: Some(c) } => format!("Merged #{n} as {}.", short(c)),
            Came::Merged { commit: None } | Came::Found { .. } => format!("Merged #{n}."),
            Came::Already { .. } => format!("#{n} had merged already."),
            Came::Queued { already: false } => format!("Added #{n} to the merge queue."),
            Came::Queued { already: true } => format!("#{n} was in the merge queue already."),
        }
    }
}

/// The bot `name` names, and its open ask `ask` that carries a merge.
fn found(support: &Path, name: &str, ask: &str) -> Result<(super::Bot, voice::OpenAsk, AskMerge), String> {
    let bot = super::load_in(support).map_err(crate::util::words)?.find(name).cloned().ok_or_else(|| format!("There's no bot named {name} on this machine."))?;
    let asked = voice::open_asks(&voice::read_in(support, &bot.id)).into_iter().find(|a| a.id == ask || a.target_key() == ask).ok_or_else(|| format!("That ask of {}'s isn't open any more: it's been answered or dismissed.", bot.name))?;
    let merge = asked.merge.clone().ok_or_else(|| "That ask merges nothing.".to_string())?;
    Ok((bot, asked, merge))
}

/// Your click on the merge's choice of bot `name`'s ask `ask`, shown at head `shown`: asks GitHub
/// where the PR stands, merges it (or puts it in its queue) when `decide` says it may, keeps your
/// answer and tells the bot and the PR's primary session. A refusal is the error, said to them
/// too, and leaves the ask open.
pub fn pick_in(support: &Path, board: &Board, hands: &Hands, name: &str, ask: &str, shown: &str, now: i64) -> Result<Picked, String> {
    let (bot, asked, m) = found(support, name, ask)?;
    super::available(&bot).map_err(crate::util::words)?;
    if !shown.eq_ignore_ascii_case(&m.head) {
        return Err("The ask has changed since it was shown: look at it again.".into());
    }
    let Some(_claim) = Claim::take(&bot.id, &asked.id) else { return Err(format!("Codealong is merging #{} from this ask already.", m.number)) };
    {
        let _held = super::home::lock(support).map_err(crate::util::words)?;
        super::home::stationary(support, &bot.id).map_err(crate::util::words)?;
        note(support, &bot.id, Pending { ask: asked.id.clone(), merge: m.clone(), at: now, answered: false }).map_err(crate::util::words)?;
    }
    let b = match (hands.read)(&m.repo, m.number) {
        Ok(b) => b,
        Err(e) => {
            settle(support, &bot.id, &asked.id);
            return Err(format!("Couldn't ask GitHub where #{} stands, so nothing was merged: {e:#}", m.number));
        }
    };
    let came = match decide(&m, &b) {
        Decision::Merged { by } => Came::Already { by },
        Decision::Queued => Came::Queued { already: true },
        Decision::Refused(why) => return refused(support, board, hands, &bot, &asked, &m, &why, now),
        Decision::Go(op) => match settled_by(hands, &m, (hands.act)(m.number, &b.id, &op)) {
            Settled::Came(came) => came,
            Settled::Refused(why) => return refused(support, board, hands, &bot, &asked, &m, &format!("GitHub refused it: {why}"), now),
            Settled::Unknown(why) => {
                // The note stays, for the next look to find what GitHub did (`follow_up_in`).
                return Err(format!("Couldn't tell yet whether GitHub merged #{} ({why}). Codealong looks again within two minutes and tells {} what came of it; the ask stays open meanwhile.", m.number, bot.name));
            }
        },
    };
    let queued = matches!(came, Came::Queued { .. });
    kept(support, board, hands, &bot, Some(&asked), &m, &came, now)?;
    if queued {
        // Followed until it merges or is put out.
        let _ = note(support, &bot.id, Pending { ask: asked.id.clone(), merge: m.clone(), at: now, answered: true });
    } else {
        settle(support, &bot.id, &asked.id);
    }
    let commit = match &came {
        Came::Merged { commit } => commit.clone(),
        _ => None,
    };
    Ok(Picked { message: came.said(&m), repo: m.repo.clone(), number: m.number, merged: !queued, queued, commit })
}

/// What GitHub's answer to the act came to, once it's sure.
enum Settled {
    Came(Came),
    /// GitHub turned it down, in its words: nothing merged.
    Refused(String),
    /// What GitHub did can't be told yet: `gh` gave up waiting on it, or it took the merge without
    /// saying the PR merged, and the box doesn't say either.
    Unknown(String),
}

/// What an act's answer (`acted`) came to. A merge GitHub took and said merged is merged, and one
/// put in the queue is queued. Anything less sure is asked of GitHub's box again: a PR that shows
/// merged (or queued) is so, whatever came back; one that shows open after GitHub turned it down
/// is refused; and one that shows open after `gh` gave up waiting, which can be after GitHub took
/// it, or that couldn't be read, isn't known yet.
fn settled_by(hands: &Hands, m: &AskMerge, acted: Result<Acted>) -> Settled {
    let (commit, why) = match acted {
        Ok(_) if m.queue => return Settled::Came(Came::Queued { already: false }),
        Ok(a) if a.merged => return Settled::Came(Came::Merged { commit: a.commit }),
        Ok(a) => (a.commit, None),
        Err(e) => (None, Some(e.to_string())),
    };
    let why = why.map(|w| w.strip_prefix(&format!("Couldn't merge #{}: ", m.number)).or_else(|| w.strip_prefix(&format!("Couldn't queue #{}: ", m.number))).unwrap_or(&w).to_string());
    match ((hands.read)(&m.repo, m.number), why) {
        (Ok(b), _) if b.state == "MERGED" => Settled::Came(Came::Merged { commit }),
        (Ok(b), _) if m.queue && b.queued.is_some() => Settled::Came(Came::Queued { already: false }),
        // `procs::run`'s words for one it gave up waiting on.
        (Ok(_), Some(why)) if !why.contains("timed out") => Settled::Refused(why),
        (_, why) => Settled::Unknown(why.unwrap_or_else(|| "GitHub took it without saying it merged".into())),
    }
}

/// A refusal: nothing merged, the ask stays open, and the bot and the PR's primary session are
/// told why, as the window is.
#[allow(clippy::too_many_arguments)]
fn refused(support: &Path, board: &Board, hands: &Hands, bot: &super::Bot, asked: &voice::OpenAsk, m: &AskMerge, why: &str, now: i64) -> Result<Picked, String> {
    settle(support, &bot.id, &asked.id);
    let text = format!(
        "Your user picked “{}” on your ask “{}” ({}), but Codealong didn't merge {}: {why} Nothing was merged, and the ask stays open for them to try again or answer otherwise.",
        m.option,
        asked.headline(),
        asked.id,
        m.key()
    );
    tell_bot(support, bot, "Merge not done", &text, true, now);
    tell_primary(board, hands, bot, m, &format!("Your user picked {}'s ask to merge {}, and Codealong didn't merge it: {why}", bot.name, m.key()));
    Err(format!("{why} Nothing was merged."))
}

/// Keeps what came of a merge: your answer to the ask while it's open (`asked`), which goes to the
/// bot as yours with Codealong's line on the merge; else that line alone, as Codealong's. And the
/// PR's primary session is told.
#[allow(clippy::too_many_arguments)]
fn kept(support: &Path, board: &Board, hands: &Hands, bot: &super::Bot, asked: Option<&voice::OpenAsk>, m: &AskMerge, came: &Came, now: i64) -> Result<(), String> {
    let line = came.line(m);
    match asked {
        Some(a) => {
            let question = a.questions.first().map(|q| q.question.clone()).unwrap_or_else(|| a.headline().to_string());
            let prompt = format!("Your user answered your question “{}” ({}):\n\n{}\n\n{line}", question.trim(), a.id, m.option);
            let _held = super::home::lock(support).map_err(crate::util::words)?;
            let fired = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, title: "From you".into(), text: prompt, by_hand: true, codealong: false, ..Fired::default() };
            super::post_locked(support, fired).map_err(crate::util::words)?;
            // What's kept as yours is a paragraph of what the bot is sent, as `answer_in` keeps its
            // picks: a bot an agent made is sent it as Codealong's, and its reply is told for yours
            // by finding it there (voice.rs `holds`).
            voice::answered_in(support, &bot.id, a.target_key(), &line, BTreeMap::from([(question, vec![m.option.clone()])]), now).map_err(crate::util::words)?;
        }
        None => tell_bot(support, bot, "Merge", &line, true, now),
    }
    let to_primary = match came {
        Came::Merged { .. } | Came::Found { .. } => format!("Your user merged {} from {}'s ask. {line}", m.key(), bot.name),
        Came::Queued { already: false } => format!("Your user put {} in its merge queue from {}'s ask.", m.key(), bot.name),
        Came::Already { .. } | Came::Queued { already: true } => return Ok(()),
    };
    tell_primary(board, hands, bot, m, &to_primary);
    Ok(())
}

/// Tells the bot `text` as Codealong's message (`codealong`) or yours.
fn tell_bot(support: &Path, bot: &super::Bot, title: &str, text: &str, codealong: bool, now: i64) {
    let fired = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, title: title.into(), text: text.into(), by_hand: !codealong, codealong, ..Fired::default() };
    let told = super::home::lock(support).and_then(|_held| super::post_locked(support, fired));
    // What was done stands; the bot not hearing of it is said where the server logs.
    if let Err(e) = told {
        eprintln!("codealong: couldn't tell {} what came of its ask to merge: {e:#}", bot.name);
    }
}

/// The session the PR's news goes to (`PrItem::primary`) when it isn't the bot's own, which is
/// told already.
pub fn primary_to_tell(board: &Board, bot: &str, m: &AskMerge) -> Option<String> {
    let pr = board.prs.iter().find(|p| p.key.eq_ignore_ascii_case(&m.key()))?;
    let primary = pr.primary.clone()?;
    let own = board.bots.iter().find(|b| b.bot.id == bot).and_then(|b| b.session.clone());
    (own.as_deref() != Some(primary.as_str())).then_some(primary)
}

fn tell_primary(board: &Board, hands: &Hands, bot: &super::Bot, m: &AskMerge, text: &str) {
    let Some(key) = primary_to_tell(board, &bot.id, m) else { return };
    // A session that isn't running isn't woken for it: GitHub and the bot have it, and the PR's
    // own news reaches it as its nudge says.
    if let Err(e) = (hands.tell)(&key, text) {
        eprintln!("codealong: {key} wasn't told what came of {}'s ask to merge {}: {e}", bot.name, m.key());
    }
}

/// Looks again at each merge picked and not settled (`Pending`): one a server stopped in the middle
/// of is kept as merged once GitHub says so, or let go, the ask still open, when it didn't merge; one
/// put in a queue is told of once it merges, closes or leaves the queue. Run as the server starts
/// and every few minutes after (serve.rs); asks GitHub only while there's one.
pub fn follow_up_in(support: &Path, board: &Board, hands: &Hands, now: i64) {
    let Ok(file) = super::load_in(support) else { return };
    for bot in &file.bots {
        let path = file_in(support, &bot.id);
        if !path.exists() {
            continue;
        }
        let all: Vec<Pending> = crate::store::read_or_default(&path);
        for p in all {
            if under_way(&bot.id, &p.ask) {
                continue;
            }
            let Ok(b) = (hands.read)(&p.merge.repo, p.merge.number) else { continue };
            follow_one(support, board, hands, bot, &p, &b, now);
        }
    }
}

fn follow_one(support: &Path, board: &Board, hands: &Hands, bot: &super::Bot, p: &Pending, b: &MergeBox, now: i64) {
    let m = &p.merge;
    let key = m.key();
    let open = || voice::open_asks(&voice::read_in(support, &bot.id)).into_iter().find(|a| a.id == p.ask);
    match (p.answered, b.state.as_str()) {
        // It merged while the server was away from it: kept as yours, once.
        (false, "MERGED") => {
            let came = Came::Found { by: b.merged_by.clone() };
            let _ = kept(support, board, hands, bot, open().as_ref(), m, &came, now);
        }
        // It went into its queue before the server stopped: kept, and followed from here.
        (false, "OPEN") if b.queued.is_some() && b.head.eq_ignore_ascii_case(&m.head) => {
            let _ = kept(support, board, hands, bot, open().as_ref(), m, &Came::Queued { already: false }, now);
            let _ = note(support, &bot.id, Pending { answered: true, ..p.clone() });
            return;
        }
        // Nothing came of it: the ask is still open, to pick again.
        (false, _) => {}
        (true, "MERGED") => tell_both(support, board, hands, bot, m, &format!("{key} (“{}”), which your user put in its merge queue from your ask {}, has merged.", m.title, p.ask), now),
        (true, "CLOSED") => tell_both(support, board, hands, bot, m, &format!("{key}, which your user put in its merge queue from your ask {}, was closed without merging.", p.ask), now),
        (true, _) if b.queued.is_none() => tell_both(support, board, hands, bot, m, &format!("{key}, which your user put in its merge queue from your ask {}, was put out of the queue without merging: its page on GitHub says why.", p.ask), now),
        (true, _) => return,
    }
    settle(support, &bot.id, &p.ask);
}

fn tell_both(support: &Path, board: &Board, hands: &Hands, bot: &super::Bot, m: &AskMerge, text: &str, now: i64) {
    tell_bot(support, bot, "Merge queue", text, true, now);
    tell_primary(board, hands, bot, m, text);
}

/// `bot_merge`, once it's known to be yours: your click on the ask, or your word for it on a talk with your
/// queue, its time to be stopped over (call/queue.rs).
pub(crate) fn merge_for(on: &crate::engine::Handle, bot: &str, ask: &str, head: &str) -> Result<Picked, String> {
    if crate::peerfeed::split_remote(bot).is_some() {
        return Err("That bot runs on another machine: pick its merge in Codealong there.".into());
    }
    let board = on.board();
    let engine = on.clone();
    let tell = |key: &str, text: &str| crate::send::tell(&engine, key, text).map(|_| ()).map_err(crate::util::words);
    let hands = Hands { read: &prmerge::merge_box, act: &prmerge::act, tell: &tell };
    let picked = pick_in(&crate::config::support_dir(), &board, &hands, bot, ask, head, crate::util::now_ms());
    match &picked {
        Ok(p) if p.merged => {
            on.merged(&p.repo, p.number);
        }
        _ => on.pr_changed(),
    }
    picked
}

#[cfg(test)]
mod tests;
