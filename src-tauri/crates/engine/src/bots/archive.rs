//! A bot never archives sessions directly (`bots/mod.rs` `refused`), but it can put an archive
//! card (`AskArchive`) on one choice of a single-question ask when suggesting idle sessions to
//! clean up.
//!
//! - As the bot asks (`resolve`), Codealong checks every listed session against the live board: it
//!   exists on this machine, is not already archived, is neither a bot nor an orchestrator, passes
//!   `agentdone::may_archive_from_command` (idle/stopped, nothing running, no unfinished helpers),
//!   and is readable by the calling bot across boundaries. Each entry's title, `last_activity` and
//!   whether a worktree may go with it (`may_take_its_worktree`) come from the board (never the
//!   bot's claim), and the choice's description becomes Codealong's words for what it does
//!   (`described`), which older devices show in place of the card.
//! - At your click (`pick_in`; calls.rs `bot_archive`, guarded by `app_only`, locally or across a
//!   linked desktop via `api::BOT_DESKTOP` / `proto::BOT_ARCHIVE`), Codealong re-checks
//!   each selected session on the live board: still listed, still idle, still safe to archive, and
//!   no new activity since the bot asked (`s.last_activity <= item.at`). Eligible ones are archived
//!   in one batch (and cleaned up as Archive in a window does), the ask is answered in the bot's
//!   conversation naming what was archived and what was kept, and the bot is told.
//! - Nothing else picks it: answering the ask with the archive choice's label any other way (the
//!   command, an agent, or an older build) is refused (`refuses_answer`).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use codealong_peer::bots::{AskArchive, AskArchiveSession};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::voice;
use crate::engine::Handle;
use crate::model::Board;
use crate::schedules::{self, Fired};

/// At most this many sessions in one archive ask: a card meant to scan and confirm at a glance.
pub const MAX_SESSIONS: usize = 20;
/// At most this many characters in a per-session reason note.
pub const REASON_LONGEST: usize = 200;

/// Guidance shared by the MCP `ask` schema and refusal messages.
pub(crate) const GUIDANCE: &str = concat!(
    "To let your user archive idle sessions with one click from an ask, put `archive` ",
    "(`{\"sessions\": [{\"key\": \"<session key>\", \"reason\": \"<brief why>\"}]}`) on one option ",
    "of a single-question ask alongside a non-archiving option like “Keep open”. ",
    "Only include idle or stopped non-bot sessions whose work is finished; Codealong verifies each ",
    "on click and archives only the ones your user keeps checked.",
);

/// Parses the `archive` object on one option of a bot's ask (`options[].archive` or top-level
/// `archive` beside `choices`): `{"sessions": ["<key>", ...]}` or
/// `{"sessions": [{"key": "<key>", "reason": "<brief why>"}, ...]}`.
pub fn wanted(label: &str, v: &Value) -> Result<AskArchive, String> {
    let arr = v
        .get("sessions")
        .and_then(Value::as_array)
        .ok_or_else(|| "An archive choice names its sessions as `sessions`: a list of session keys or `{key, reason}` objects.".to_string())?;
    let mut seen = HashSet::new();
    let mut sessions = Vec::new();
    for entry in arr {
        let (raw_key, raw_reason) = if let Some(s) = entry.as_str() {
            (s.trim(), "")
        } else if let Some(obj) = entry.as_object() {
            let k = obj.get("key").and_then(Value::as_str).map(str::trim).unwrap_or_default();
            let r = obj.get("reason").and_then(Value::as_str).map(str::trim).unwrap_or_default();
            (k, r)
        } else {
            return Err("Each entry in `archive.sessions` must be a session key or `{key, reason}`.".into());
        };
        let key = raw_key
            .strip_prefix("codealong://session/")
            .unwrap_or(raw_key)
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
            .trim()
            .to_string();
        if key.is_empty() {
            return Err("Each entry in `archive.sessions` needs a non-empty `key`.".into());
        }
        if !seen.insert(key.clone()) {
            continue;
        }
        let reason: String = raw_reason.split_whitespace().collect::<Vec<_>>().join(" ");
        if reason.chars().count() > REASON_LONGEST {
            return Err(format!("Each archive reason is at most {REASON_LONGEST} characters."));
        }
        sessions.push(AskArchiveSession { key, reason, ..Default::default() });
    }
    if sessions.is_empty() {
        return Err("An archive choice needs at least one session in `sessions`.".into());
    }
    if sessions.len() > MAX_SESSIONS {
        return Err(format!("An archive choice can offer at most {MAX_SESSIONS} sessions at once."));
    }
    Ok(AskArchive { option: label.trim().to_string(), sessions })
}

/// Whether the archive card rides on a choice of a single-question ask that takes one pick.
pub fn fits(a: &AskArchive, questions: &[codealong_peer::api::Question], choices: &[String]) -> Result<(), String> {
    let labels: Vec<&str> = match questions {
        [] => choices.iter().map(|c| c.trim()).collect(),
        [q] if !q.multi_select => q.options.iter().map(|o| o.label.trim()).collect(),
        [_] => return Err("An archive card goes on a choice of a question that takes one pick.".into()),
        _ => return Err("An archive card goes on a choice of an ask with one question: ask the others on their own.".into()),
    };
    if !labels.contains(&a.option.as_str()) {
        return Err(format!("The archive choice “{}” isn't among the question's choices.", a.option));
    }
    Ok(())
}

/// Why `s` is currently held back (snoozed, set aside, reading) or has queued messages and
/// shouldn't be archived from an ask.
fn held_reason(s: &crate::model::Session) -> Option<&'static str> {
    if s.snoozed_until.is_some() {
        return Some("is snoozed");
    }
    if s.held_back() {
        return Some("is held back");
    }
    if s.queued_at.is_some() || !s.queued.is_empty() {
        return Some("has a queued message");
    }
    None
}

/// Verifies every session in `a` against `board` as the bot asks, returning an `AskArchive` with
/// authoritative titles and `last_activity` timestamps from the board.
pub fn resolve(a: &AskArchive, board: &Board, cfg: &crate::config::Config, by: Option<&str>, now: i64) -> Result<AskArchive, String> {
    let reader = by.and_then(|k| board.session(k)).map(|(_, caller)| {
        let qualifies = cfg
            .accounts
            .iter()
            .find(|acc| acc.name == caller.account)
            .is_some_and(|acc| crate::signin::current(acc, now, crate::signin::Ask::Never).qualifies());
        crate::boundary::Reader { account: caller.account.clone(), qualifies }
    });
    let mut resolved = Vec::with_capacity(a.sessions.len());
    for item in &a.sessions {
        if crate::peerfeed::split_remote(&item.key).is_some() {
            return Err("An ask can only offer to archive sessions on this machine.".into());
        }
        let Some((_, s)) = board.session(&item.key) else {
            return Err(format!("Codealong doesn't list the session {}: leave it out.", item.key));
        };
        if let Some(r) = reader.as_ref() {
            if !crate::boundary::may_read(cfg, Some(r), &s.account) {
                return Err(format!("{} is inside a boundary you can't read: leave it out.", item.key));
            }
        }
        if s.archived {
            return Err(format!("“{}” is archived already: leave it out.", s.title));
        }
        if s.bot.is_some() || s.orchestrator.is_some() {
            return Err(format!("“{}” is a bot's or orchestrator's session and can't be archived from an ask.", s.title));
        }
        if let Some(why) = held_reason(s) {
            return Err(format!("“{}” {why}: leave it out.", s.title));
        }
        crate::agentdone::may_archive_from_command(board, by, s)?;
        resolved.push(AskArchiveSession { key: s.key.clone(), title: s.title.clone(), reason: item.reason.clone(), at: s.last_activity, worktree: may_take_its_worktree(board, s) });
    }
    Ok(AskArchive { option: a.option.clone(), sessions: resolved })
}

/// Whether archiving `s` may remove a worktree with it (`actions::clean_up_archived`): only the one
/// made for it (`Session::own_worktree`), where it's still there, and not one you reuse for new
/// work. A main checkout, a folder in no repo and a worktree made by hand are never a session's
/// own. One the board doesn't list counts: its harness's exit can still take it (`idle::Ending`).
fn may_take_its_worktree(board: &Board, s: &crate::model::Session) -> bool {
    s.own_worktree.as_deref().is_some_and(|w| Path::new(w).exists()) && !crate::idle::holds_a_reusable(board, s)
}

/// Codealong's own words for what picking the archive choice does, replacing the bot's description
/// so older devices show what it actually does.
pub fn described(a: &AskArchive) -> String {
    let what = match a.sessions.as_slice() {
        [one] => format!("“{}”", one.title),
        many => {
            let shown: Vec<String> = many.iter().take(3).map(|s| format!("“{}”", s.title)).collect();
            let tail = if many.len() > 3 { format!(", and {} more", many.len() - 3) } else { String::new() };
            format!("{} sessions ({}{tail})", many.len(), shown.join(", "))
        }
    };
    let worktrees = worktrees_said(&a.sessions).map(|w| format!(" {w}")).unwrap_or_default();
    format!("Codealong archives {what}, picked in Codealong.{worktrees}")
}

/// What `described` says of the worktrees that may go with `sessions`, and of which sessions it's
/// true; nothing where none may. The card in the app says the same (src/botArchive.ts
/// `worktreesSaid`).
fn worktrees_said(sessions: &[AskArchiveSession]) -> Option<String> {
    let theirs: Vec<&AskArchiveSession> = sessions.iter().filter(|s| s.worktree).collect();
    match theirs.as_slice() {
        [] => None,
        [_] if sessions.len() == 1 => Some("Its worktree is removed only if nothing in it would be lost.".into()),
        [one] => Some(format!("The worktree of “{}” is removed only if nothing in it would be lost.", one.title)),
        all if all.len() == sessions.len() => Some("Each one's worktree is removed only if nothing in it would be lost.".into()),
        some => Some(format!("{} of them have a worktree made for them, each removed only if nothing in it would be lost.", some.len())),
    }
}

/// Confirmation printed back to the bot once its archive ask is posted.
pub fn asked_line(a: &AskArchive) -> String {
    let n = a.sessions.len();
    let noun = if n == 1 { "1 session".to_string() } else { format!("{n} sessions") };
    format!("Its choice “{}” offers to archive {noun}: picked in Codealong, Codealong archives the checked sessions that are still idle and unchanged, and tells you what came of it.", a.option)
}

/// Asks currently archiving on a click, as `bot:ask`: prevents concurrent double-clicks.
static ARCHIVING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

struct Claim(String);

impl Claim {
    fn take(bot: &str, ask: &str) -> Option<Claim> {
        let key = format!("{bot}:{ask}");
        let fresh = ARCHIVING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(key.clone());
        fresh.then(|| Claim(key))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if let Some(held) = ARCHIVING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            held.remove(&self.0);
        }
    }
}

/// Whether a click is archiving sessions from ask `ask` of bot `bot` right now.
pub fn under_way(bot: &str, ask: &str) -> bool {
    ARCHIVING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|h| h.contains(&format!("{bot}:{ask}")))
}

/// Why answering ask `asked` with `answers` via plain `Op::Answer` is refused: picking the archive
/// choice's label only works from its card's button in Codealong (`pick_in`).
pub fn refuses_answer(bot: &str, asked: &voice::OpenAsk, answers: &BTreeMap<String, Vec<String>>) -> Option<String> {
    let a = asked.archive.as_ref()?;
    if under_way(bot, &asked.id) {
        return Some("Codealong is archiving sessions from that ask now.".into());
    }
    answers
        .values()
        .flatten()
        .any(|v| v.trim() == a.option)
        .then(|| format!("“{}” archives sessions: it's picked on the ask's own card in Codealong. Nothing else picks it.", a.option))
}

/// What a click on the archive card came to, as the window that asked shows it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotArchived"))]
#[serde(default, rename_all = "camelCase")]
pub struct Picked {
    /// One sentence to show on the card.
    pub message: String,
    /// Keys archived by this click.
    pub archived: Vec<String>,
    /// Keys that were already archived before this click.
    pub already: Vec<String>,
    /// Keys that were left open (active, moved on, or failed to archive).
    pub kept: Vec<String>,
}

/// Looks up bot `name` and its open archive ask `ask`.
fn found(support: &Path, name: &str, ask: &str) -> Result<(super::Bot, voice::OpenAsk, AskArchive), String> {
    let bot = super::load_in(support).map_err(crate::util::words)?.find(name).cloned().ok_or_else(|| format!("There's no bot named {name} on this machine."))?;
    let asked = voice::open_asks(&voice::read_in(support, &bot.id))
        .into_iter()
        .find(|a| a.id == ask || a.target_key() == ask)
        .ok_or_else(|| format!("That ask of {}'s isn't open any more: it's been answered or dismissed.", bot.name))?;
    let archive = asked.archive.clone().ok_or_else(|| "That ask archives no sessions.".to_string())?;
    Ok((bot, asked, archive))
}

/// Your click on the archive card of bot `name`'s ask `ask` with the checked session `keys`:
/// re-checks every selected session on the live board, archives eligible ones in one batch, cleans
/// up after them as Archive in a window does, records your answer, and notifies the bot.
pub fn pick_in(support: &Path, engine: &Handle, name: &str, ask: &str, keys: &[String], now: i64) -> Result<Picked, String> {
    let (bot, asked, a) = found(support, name, ask)?;
    super::available(&bot).map_err(crate::util::words)?;
    let Some(_claim) = Claim::take(&bot.id, &asked.id) else {
        return Err("Codealong is archiving sessions from this ask already.".into());
    };
    let wanted_set: HashSet<&str> = keys.iter().map(|k| k.trim()).filter(|k| !k.is_empty()).collect();
    if wanted_set.is_empty() {
        return Err("Pick at least one session to archive.".into());
    }
    let offered: HashSet<&str> = a.sessions.iter().map(|s| s.key.as_str()).collect();
    if let Some(extra) = wanted_set.iter().find(|k| !offered.contains(**k)) {
        return Err(format!("{extra} wasn't among the sessions offered by this ask."));
    }
    // Lock briefly to make sure the bot isn't mid-move before mutating board state.
    {
        let _held = super::home::lock(support).map_err(crate::util::words)?;
        super::home::stationary(support, &bot.id).map_err(crate::util::words)?;
    }

    let board = engine.board();
    let selected: Vec<&AskArchiveSession> = a.sessions.iter().filter(|s| wanted_set.contains(s.key.as_str())).collect();
    let unchecked: Vec<&AskArchiveSession> = a.sessions.iter().filter(|s| !wanted_set.contains(s.key.as_str())).collect();

    let mut ready: Vec<(&AskArchiveSession, String, Option<crate::dismissed::Leaving>)> = Vec::new();
    let mut already: Vec<(String, String)> = Vec::new();
    let mut kept: Vec<(String, String, String)> = Vec::new();

    for item in selected {
        let Some((_, s)) = engine.find_session(&item.key) else {
            kept.push((item.key.clone(), item.title.clone(), "it is no longer listed".into()));
            continue;
        };
        if s.archived {
            already.push((s.key.clone(), s.title.clone()));
            continue;
        }
        if s.bot.is_some() || s.orchestrator.is_some() {
            kept.push((s.key.clone(), s.title.clone(), "bots and orchestrators aren't archived from an ask".into()));
            continue;
        }
        if s.last_activity > item.at {
            kept.push((s.key.clone(), s.title.clone(), "it had new activity since it was asked about".into()));
            continue;
        }
        if let Some(why) = held_reason(&s) {
            kept.push((s.key.clone(), s.title.clone(), format!("it {why}")));
            continue;
        }
        if let Err(why) = crate::agentdone::may_archive_from_command(&board, None, &s) {
            kept.push((s.key.clone(), s.title.clone(), why));
            continue;
        }
        let leaving = crate::dismissed::leaving(&board, &s, crate::dismissed::What::Archive, &crate::actions::From::Here);
        ready.push((item, s.title.clone(), leaving));
    }

    if ready.is_empty() && already.is_empty() {
        return Err(nothing_archived_words(&kept));
    }

    let mut archived: Vec<(String, String)> = Vec::new();
    if !ready.is_empty() {
        let batch_keys: Vec<String> = ready.iter().map(|(item, _, _)| item.key.clone()).collect();
        let results = engine.archive_batch(&batch_keys, true);
        let who = "your click on a bot's ask";
        for ((item, title, leaving), res) in ready.into_iter().zip(results) {
            match res {
                Ok(_) => {
                    if let Some(l) = leaving {
                        l.note();
                    }
                    let _ = crate::actions::clean_up_archived(engine, &item.key, who);
                    archived.push((item.key.clone(), title));
                }
                Err(e) => kept.push((item.key.clone(), title, crate::util::words(e))),
            }
        }
        if archived.is_empty() && already.is_empty() {
            return Err(nothing_archived_words(&kept));
        }
    }

    let message = card_message(&archived, &already, &kept);
    let bot_line = bot_summary(&archived, &already, &kept, &unchecked);
    record_answer(support, &bot, &asked, &a, &bot_line, now)?;

    Ok(Picked {
        message,
        archived: archived.into_iter().map(|(k, _)| k).collect(),
        already: already.into_iter().map(|(k, _)| k).collect(),
        kept: kept.into_iter().map(|(k, _, _)| k).collect(),
    })
}

fn nothing_archived_words(kept: &[(String, String, String)]) -> String {
    match kept {
        [(_, title, why)] => format!("Nothing was archived: “{title}” stayed open ({why})."),
        many => format!("Nothing was archived: {} sessions stayed open ({}).", many.len(), many.iter().map(|(_, t, w)| format!("“{t}”: {w}")).collect::<Vec<_>>().join("; ")),
    }
}

fn card_message(archived: &[(String, String)], already: &[(String, String)], kept: &[(String, String, String)]) -> String {
    let mut notes = Vec::new();
    if !already.is_empty() {
        notes.push(format!("{} already archived", already.len()));
    }
    if !kept.is_empty() {
        notes.push(format!("{} kept open", kept.len()));
    }
    let tail = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join(", ")) };
    match archived {
        [(_, title)] => format!("Archived “{title}”{tail}."),
        many if !many.is_empty() => format!("Archived {} sessions{tail}.", many.len()),
        _ => match already {
            [(_, title)] => format!("“{title}” was archived already{}.", if kept.is_empty() { "" } else { " (others kept open)" }),
            many => format!("{} sessions were archived already{}.", many.len(), if kept.is_empty() { "" } else { " (others kept open)" }),
        },
    }
}

fn bot_summary(archived: &[(String, String)], already: &[(String, String)], kept: &[(String, String, String)], unchecked: &[&AskArchiveSession]) -> String {
    let named = |items: &[(String, String)]| items.iter().map(|(_, t)| format!("“{t}”")).collect::<Vec<_>>().join(", ");
    let mut parts = Vec::new();
    if !archived.is_empty() {
        parts.push(format!("Codealong archived {} on your user's click: {}.", if archived.len() == 1 { "1 session".to_string() } else { format!("{} sessions", archived.len()) }, named(archived)));
    }
    if !already.is_empty() {
        parts.push(format!("Already archived: {}.", named(already)));
    }
    if !unchecked.is_empty() {
        let names = unchecked.iter().map(|s| format!("“{}”", s.title)).collect::<Vec<_>>().join(", ");
        parts.push(format!("Your user chose to keep open: {names}."));
    }
    if !kept.is_empty() {
        let names = kept.iter().map(|(_, t, w)| format!("“{t}” ({w})")).collect::<Vec<_>>().join(", ");
        parts.push(format!("Left open because state changed: {names}."));
    }
    parts.join(" ")
}

fn record_answer(support: &Path, bot: &super::Bot, asked: &voice::OpenAsk, a: &AskArchive, line: &str, now: i64) -> Result<(), String> {
    let question = asked.questions.first().map(|q| q.question.clone()).unwrap_or_else(|| asked.headline().to_string());
    let prompt = format!("Your user answered your question “{}” ({}):\n\n{}\n\n{line}", question.trim(), asked.id, a.option);
    let _held = super::home::lock(support).map_err(crate::util::words)?;
    let fired = Fired { id: schedules::fired_id(), schedule: bot.id.clone(), at: now, title: "From you".into(), text: prompt, by_hand: true, codealong: false, ..Fired::default() };
    super::post_locked(support, fired).map_err(crate::util::words)?;
    voice::answered_in(support, &bot.id, asked.target_key(), line, BTreeMap::from([(question, vec![a.option.clone()])]), now).map_err(crate::util::words)?;
    Ok(())
}

#[cfg(test)]
mod tests;
