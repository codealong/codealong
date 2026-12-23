//! A bot's next session that would start outside a boundary group its sessions ran in (boundary.rs)
//! waits for you to say where it starts (asked 2026-12-11). That session would be pointed to the
//! last one's conversation and the bot's notes (run.rs `start_prompt`), and would take over its
//! status line and its open questions (`bots::mark_status`, engine/sessions.rs `with_bot_asks`):
//! that's how what was said inside would get out, and it happens at one moment Codealong controls.
//! So there, and only there (`hold`), you're asked, with a question of the bot's own that Codealong
//! writes for it (voice.rs, its id `cross-…`) on the session inside, so that a reader outside never
//! sees it (`bots::veil`). Keep it inside starts the session on an account in the group whose
//! sign-in qualifies, offered only where the bot's group has one; Allow starts it where it was
//! going, and later starts aren't asked again about what was there when you allowed it
//! (`State::let_out`). Until you answer, what's sent to the bot waits (run.rs `fire`, runner.rs
//! `takes_waiting`), and after a day it's dropped, as what waits for a busy session is. Dismissing
//! the question keeps it waiting, for a start inside the group or for the next message, which goes
//! with it inside or asks again, and it's still dropped a day on (asked 2026-12-11). What it's
//! asked and what you said are kept in the bot's folder (`crossing.json`).
//!
//! A bot's next session keeps to its last one's side of the boundary while an account there has
//! room (start.rs `rotated`), so the question comes only once none has.
//!
//! What it doesn't hold: the bot's notes, which every session of it reads and writes; and Allow
//! lets out everything the new session is pointed to, not only what the question shows.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use codealong_peer::api;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::model::Board;
use crate::schedules::runner::Step;
use crate::schedules::{self, Outcome, RunRecord, Schedule, Track};

use super::{voice, Bot, Item};

/// What Codealong's question about a crossing is named by in a bot's conversation.
pub const PREFIX: &str = "cross-";
const FILE: &str = "crossing.json";
const WHAT: &str = "a bot's question about crossing a boundary";

/// What a bot keeps of its sessions crossing a boundary, in its folder.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    /// Its next session that would cross, which you're asked about or have answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crossing: Option<Crossing>,
    /// Its sessions inside whose work you let out (Allow): a start outside isn't asked about them
    /// again.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub let_out: Vec<String>,
}

/// A bot's next session that would take its work out of a boundary group.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Crossing {
    /// The question's id in the bot's conversation.
    pub ask: String,
    pub at: i64,
    /// The boundary groups it would leave, each named on the question (`group`, one, as the first
    /// builds that asked wrote it).
    #[serde(alias = "group", deserialize_with = "names")]
    pub groups: Vec<String>,
    /// The sessions inside whose work it would take out, latest first (`bots::crossing`).
    pub sessions: Vec<String>,
    /// Where it would start, outside: Allow's.
    pub outside: On,
    /// Where it would start on an account of the bot's group inside, whose sign-in qualifies and
    /// that can start where its sessions run: Keep it inside's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inside: Option<On>,
    /// What you said: where it starts. None while you're asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<On>,
    /// You dismissed the question: what waited waits on for a start inside, or the next message,
    /// which asks again where it would still cross (`dismissed_in`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dismissed: bool,
}

/// An account a bot's session would start on, with the model and effort its pick gave it (a
/// routing group's member's), which a start where you said keeps. Read from its name alone too,
/// as the first builds that asked wrote it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", from = "Written")]
pub struct On {
    pub account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// `On` as a file has it: written whole, or, by the first builds that asked, its account's name.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Name(String),
    Whole {
        account: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        effort: Option<String>,
    },
}

impl From<Written> for On {
    fn from(w: Written) -> On {
        match w {
            Written::Name(account) => On { account, ..On::default() },
            Written::Whole { account, model, effort } => On { account, model, effort },
        }
    }
}

/// Group names as a file has them: a list, or one name, as the first builds that asked wrote it.
fn names<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Names {
        One(String),
        Many(Vec<String>),
    }
    Ok(match Names::deserialize(d)? {
        Names::One(name) => vec![name],
        Names::Many(names) => names,
    })
}

fn path_in(support: &Path, id: &str) -> PathBuf {
    super::folder_in(support, id).join(FILE)
}

/// What bot `id` keeps of crossings. One that doesn't read is none: a start that crosses is asked
/// about, and nothing's let out.
pub fn read_in(support: &Path, id: &str) -> State {
    crate::store::read(&path_in(support, id), WHAT).ok().flatten().unwrap_or_default()
}

/// Changes what bot `id` keeps of crossings, under its lock: `f` says whether it changed.
fn change_in(support: &Path, id: &str, f: impl FnOnce(&mut State) -> bool) -> Result<State> {
    let path = path_in(support, id);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::store::change(&path, WHAT, f)
}

/// Whether a bot's question is Codealong's about a crossing, by its id.
pub fn is_question(id: &str) -> bool {
    id.starts_with(PREFIX)
}

/// Whether the bot asks you whether its next session may cross: what's sent to it waits.
pub fn asks(st: &State) -> bool {
    st.crossing.as_ref().is_some_and(|c| c.to.is_none() && !c.dismissed)
}

/// Whether what waits for the bot stays put, for a day: it asks you (`asks`), or you dismissed its
/// question, and what waited waits for a start inside or the next message.
pub fn holds(st: &State) -> bool {
    st.crossing.as_ref().is_some_and(|c| c.to.is_none())
}

/// What holds what waits (`holds`), for its run's words.
pub fn held(st: &State) -> Option<Held> {
    st.crossing.as_ref().filter(|_| holds(st)).map(|c| Held { groups: c.groups.clone(), dismissed: c.dismissed })
}

/// Whether what's settled of a crossing is done with once a run goes on (`went_in`): a start where
/// you said, or a question you dismissed.
pub fn settles(st: &State) -> bool {
    st.crossing.as_ref().is_some_and(|c| c.to.is_some() || c.dismissed)
}

/// While the bot asks you (`asks`), what its runs wait on: any of them, whatever it would do, as
/// while you're asked to move its session (run.rs `fire`), since its question has the session it's
/// on waiting on you, which a message would otherwise go to.
pub fn waiting(st: &State) -> Option<Held> {
    held(st).filter(|_| asks(st))
}

/// Whether what waits for bot `id` stays put now, as its folder has it (`holds`): it isn't handed
/// over meanwhile (runner.rs `Cx::crossing`).
pub fn holding(id: &str) -> bool {
    holds(&read_in(&crate::config::support_dir(), id))
}

/// The account you said its next session starts on.
pub fn decided(st: &State) -> Option<&str> {
    Some(st.crossing.as_ref()?.to.as_ref()?.account.as_str())
}

/// The bot's schedule as its next session starts: on the account you said, on the model and
/// effort its pick gave it, where you've said.
pub fn pinned<'a>(s: &'a Schedule, st: &State) -> Cow<'a, Schedule> {
    match st.crossing.as_ref().and_then(|c| c.to.as_ref()) {
        Some(to) => {
            let mut p = s.clone();
            p.run.account = to.account.clone();
            p.run.model = to.model.clone().or(p.run.model);
            p.run.effort = to.effort.clone().or(p.run.effort);
            Cow::Owned(p)
        }
        None => Cow::Borrowed(s),
    }
}

/// A run of the bot's went on past what was settled (`settles`; `started` its session, `went` what
/// waited, there or to the session it had). The session you said where to start has started, or
/// couldn't (its run says why): what you said is done with, so a start inside that failed (Keep it
/// inside) asks you again, rather than fail the same way at every message. What you let out
/// (Allow) stays let out: a start that failed goes again wherever the bot's next pick is, unasked,
/// as a later start does. A question you dismissed is done with once what waited has gone.
pub(crate) fn went_in(support: &Path, id: &str, started: bool, went: bool) {
    if let Err(e) = change_in(support, id, |st| st.crossing.take_if(|c| c.to.is_some() || (c.dismissed && went)).is_some()) {
        let what = if started { "started" } else { "went on" };
        eprintln!("codealong: couldn't note that a bot's session {what} past its question about a boundary: {e:#}");
    }
}

/// The boundary groups named, in words: "Northwind", "Northwind and Atlas".
fn named(groups: &[String]) -> String {
    match groups {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// "the boundary group Northwind", or "the boundary groups Northwind and Atlas".
fn the_groups(groups: &[String]) -> String {
    let word = if groups.len() > 1 { "groups" } else { "group" };
    format!("the boundary {word} {}", named(groups))
}

/// Keep it inside's words, on `inside`.
pub fn keep_label(inside: &str) -> String {
    format!("Keep it inside · {inside}")
}

/// Allow's words, on `outside`.
pub fn allow_label(outside: &str) -> String {
    format!("Allow on {outside}")
}

/// A run held while you're asked, or after you dismissed the question: the groups its next session
/// would leave.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub groups: Vec<String>,
    pub dismissed: bool,
}

impl Held {
    /// What the run's record says while it waits.
    pub fn waits(&self) -> String {
        format!("Its next session would start outside {}: you're asked first, and it gets this once you've answered.", the_groups(&self.groups))
    }

    /// What it says once it has waited a day for you, or for a start inside, and is dropped.
    pub fn dropped(&self) -> String {
        match self.dismissed {
            true => format!("What waited for a start inside {} once you dismissed the question waited a day, so it was dropped.", the_groups(&self.groups)),
            false => format!("You were asked for a day whether its next session may start outside {}, so what waited for it was dropped.", the_groups(&self.groups)),
        }
    }
}

/// Whether bot `s`'s run waits on you rather than take `step`: a start on an account that would
/// take its work out of a boundary group (`bots::crossing`, less what you let out, `st`), which
/// you're asked about, the question written here the first time; or any start while you're asked.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hold(board: &Board, cfg: &Config, s: &Schedule, track: &Track, st: &State, step: &Step, now: i64, support: &Path) -> Option<Held> {
    let Step::Start { spec } = step else { return None };
    if let Some(held) = waiting(st) {
        return Some(held);
    }
    // As the board shows the bot, else as its folder and runs have it: a bot it doesn't show yet
    // is checked all the same.
    let shown = board.bots.iter().find(|b| b.bot.id == s.id);
    let kept = shown.is_none().then(|| stand_in(s, track, support));
    let item = shown.or(kept.as_ref())?;
    let sessions = crossed(board, cfg, item, track, st, &spec.account, now);
    let mut groups: Vec<String> = Vec::new();
    for g in sessions.iter().filter_map(|k| crate::boundary::account_of_key(k)).filter_map(|a| crate::boundary::group_of(cfg, a)) {
        if !groups.iter().any(|x| x == g.name.trim()) {
            groups.push(g.name.trim().to_string());
        }
    }
    if groups.is_empty() {
        return None;
    }
    let crossing = Crossing {
        ask: format!("{PREFIX}{}", &crate::start::new_session_id()[..8]),
        at: now,
        groups: groups.clone(),
        inside: inside_account(board, cfg, s, item, track, st, &spec.lane_id, now),
        outside: On { account: spec.account.clone(), model: spec.model.clone(), effort: spec.effort.clone() },
        sessions,
        to: None,
        dismissed: false,
    };
    if let Err(e) = ask_in(support, item, track, &crossing) {
        // Held all the same: the next look asks again.
        eprintln!("codealong: couldn't ask whether {}'s next session may cross a boundary: {e:#}", item.bot.name);
    }
    Some(Held { groups, dismissed: false })
}

/// Bot `s` as its folder and runs have it, for a board that doesn't show it yet.
fn stand_in(s: &Schedule, track: &Track, support: &Path) -> Item {
    Item {
        bot: Bot { id: s.id.clone(), name: s.name.clone(), slug: s.bot.clone().unwrap_or_default(), account: s.run.account.clone(), ..Bot::default() },
        kept: track.thread.clone(),
        n: track.n,
        past: track.was.iter().rev().cloned().collect(),
        status: voice::status_in(support, &s.id),
        asks: voice::open_asks(&voice::read_in(support, &s.id)),
        ..Item::default()
    }
}

/// What a start on `account` would take out of a boundary group for bot `i`, less what you let
/// out: as the bot shows it (`bots::crossing`), and the session before it as its runs have it,
/// which the new session is pointed to (run.rs `start_prompt`), though the board may not show
/// it yet.
fn crossed(board: &Board, cfg: &Config, i: &Item, track: &Track, st: &State, account: &str, now: i64) -> Vec<String> {
    let qualifies = cfg.accounts.iter().find(|a| a.name == account).is_some_and(|a| crate::start::qualifies_on(Some(board), a, now));
    let before = handed_over(track).map(|(k, _)| k);
    let mut out = super::crossing(cfg, i, account, qualifies);
    if let Some(k) = before.filter(|k| !out.contains(k) && crate::boundary::account_of_key(k).is_some_and(|a| !crate::boundary::may_send(cfg, a, account, qualifies))) {
        out.insert(0, k);
    }
    out.retain(|k| !st.let_out.contains(k));
    out
}

/// An account of the bot's group (its routing group's members, or Auto's) that keeps its work
/// inside, its sign-in qualifying, as the group would pick among those that can start where its
/// sessions run, else out of sight, as its starts go (runner.rs `pick_for`), with the model and
/// effort that pick gives it. None for a bot on one account.
#[allow(clippy::too_many_arguments)]
fn inside_account(board: &Board, cfg: &Config, s: &Schedule, i: &Item, track: &Track, st: &State, lane: &str, now: i64) -> Option<On> {
    let on = Some(s.run.account.trim()).filter(|a| !a.is_empty()).unwrap_or("auto");
    let project = crate::start::project_at(board, lane);
    let inside = |a: &crate::config::AccountCfg| crossed(board, cfg, i, track, st, &a.name, now).is_empty();
    let found = |places: &[crate::start::Place]| crate::start::resolve_group(cfg, Some(board), on, project, places, s.run.model.as_deref(), None, false, now, &inside)?.ok();
    let p = s.run.place.and_then(|p| found(&[p])).or_else(|| found(&crate::start::OUT_OF_SIGHT))?;
    Some(On { model: s.run.model.clone().or(p.model), effort: s.run.effort.clone().or(p.effort), account: p.account })
}

/// Notes the crossing in the bot's folder, then writes its question: that first, so an answer finds
/// what it answers. One asked already isn't asked again.
fn ask_in(support: &Path, i: &Item, track: &Track, c: &Crossing) -> Result<()> {
    let id = &i.bot.id;
    let mut asking = false;
    change_in(support, id, |st| {
        asking = !asks(st);
        if asking {
            st.crossing = Some(c.clone());
        }
        asking
    })?;
    if !asking {
        return Ok(());
    }
    let written = voice::append_in(support, id, &[question(i, track, c)]);
    if written.is_err() {
        // Not asked after all: the next look asks again, rather than wait on a question nobody sees.
        let _ = change_in(support, id, |st| st.crossing.take_if(|x| x.ask == c.ask).is_some());
    }
    written
}

/// The question, as the bot's conversation has it: on the session inside, whose open questions
/// and status line it lists, for its session that would start outside.
pub(crate) fn question(i: &Item, track: &Track, c: &Crossing) -> voice::Entry {
    let name = i.bot.name.trim();
    let next = schedules::next_n(track);
    let (group, outside) = (named(&c.groups), &c.outside.account);
    let inside_key = c.sessions.first().cloned().unwrap_or_default();
    let last = handed_over(track).filter(|(k, _)| c.sessions.contains(k));
    let mut open: Vec<String> = i.asks.iter().filter(|a| !is_question(&a.id) && c.sessions.contains(&a.session)).map(|a| format!("- Its question to you: “{}”", a.headline())).collect();
    if let Some(st) = i.status.as_ref().filter(|st| !st.line.trim().is_empty() && c.sessions.contains(&st.session)) {
        open.push(format!("- Its status: “{}”", st.line.trim()));
    }
    let mut text = format!("Session {next} would start on {outside}, which isn't in {}.", the_groups(&c.groups));
    match &last {
        Some((_, n)) => {
            let take = if open.is_empty() { "." } else { ", and would take over what's open:" };
            text.push_str(&format!(" {} ran inside it, so session {next} would be pointed to its conversation and the bot's notes{take}", numbered(*n)));
        }
        None => text.push_str(" It would take over what a session inside it left open:"),
    }
    if !open.is_empty() {
        text.push_str(&format!("\n\n{}", open.join("\n")));
    }
    text.push_str(&format!("\n\nUntil you answer, what's sent to {name} waits."));
    let mut options: Vec<api::Choice> = c.inside.iter().map(|a| api::Choice { label: keep_label(&a.account), description: Some(format!("Session {next} starts on {}, inside {group}.", a.account)), recommended: false, preview: None }).collect();
    options.push(api::Choice { label: allow_label(outside), description: Some(format!("Session {next} starts on {outside}, and the conversation it's pointed to and the bot's notes leave {group}, not only what's shown here.")), recommended: false, preview: None });
    voice::Entry {
        kind: voice::Kind::Ask,
        at: c.at,
        id: c.ask.clone(),
        title: format!("{name}'s next session would start outside {group}"),
        text,
        n: last.filter(|(k, _)| *k == inside_key).map_or_else(|| number(i, &inside_key), |(_, n)| n),
        session: inside_key,
        about: c.sessions.clone(),
        questions: vec![api::Question { question: format!("Where should session {next} start?"), header: None, options, multi_select: false, form: None }],
        ..voice::Entry::default()
    }
}

/// The session a bot's next one is pointed to, as its runs have it (run.rs `start_prompt`), with
/// its number among the bot's sessions.
fn handed_over(track: &Track) -> Option<(String, u32)> {
    match &track.thread {
        Some(k) => Some((k.clone(), track.n.max(1))),
        None => track.was.last().map(|p| (p.key.clone(), p.n)),
    }
}

/// A session of the bot's by its number ("Session 5"), or "Its last session" without one.
fn numbered(n: u32) -> String {
    match n {
        0 => "Its last session".to_string(),
        n => format!("Session {n}"),
    }
}

/// A session's number among the bot's: the one it keeps going is its latest, the rest its list.
fn number(i: &Item, key: &str) -> u32 {
    match i.past.iter().find(|p| p.key == key) {
        Some(p) => p.n,
        None if i.kept.as_deref() == Some(key) || i.session.as_deref() == Some(key) => i.n,
        None => 0,
    }
}

/// Your answer to the question (`bots::answer_in`, `answers` as it read them): its next session
/// starts where you said once the scheduler next looks, with what waited for it. Allow lets out
/// the work of the sessions it names, which later starts aren't asked about again.
pub(crate) fn answer_in(support: &Path, bot: &Bot, asked: &voice::OpenAsk, answers: BTreeMap<String, Vec<String>>, now: i64) -> Result<voice::Entry> {
    let picked = answers.values().flatten().next().map(|a| a.trim().to_string()).unwrap_or_default();
    let mut said = Ok(());
    change_in(support, &bot.id, |st| {
        said = decide(st, &asked.id, &picked, &bot.name).map_err(anyhow::Error::msg);
        said.is_ok()
    })?;
    said?;
    let entry = voice::answered_in(support, &bot.id, asked.target_key(), &picked, answers, now)?;
    schedules::runner::poke();
    Ok(entry)
}

/// What your answer `picked` to question `ask` says of bot `name`'s next session, noted in `st`:
/// the account it starts on, and for Allow, the sessions whose work it lets out. Why not, else.
fn decide(st: &mut State, ask: &str, picked: &str, name: &str) -> std::result::Result<(), String> {
    let State { crossing, let_out } = st;
    let Some(c) = crossing.as_mut().filter(|c| c.ask == ask && c.to.is_none()) else {
        return Err(format!("{name}'s next session isn't waiting on that question any more."));
    };
    let keep = c.inside.clone().filter(|a| picked == keep_label(&a.account));
    let allow = (picked == allow_label(&c.outside.account)).then(|| c.outside.clone());
    let Some(to) = keep.clone().or(allow) else {
        let mut labels: Vec<String> = c.inside.iter().map(|a| keep_label(&a.account)).collect();
        labels.push(allow_label(&c.outside.account));
        return Err(format!("Answer it with one of its choices: {}.", labels.join(" or ")));
    };
    c.to = Some(to);
    if keep.is_none() {
        let_out.retain(|k| !c.sessions.contains(k));
        let_out.extend(c.sessions.iter().cloned());
        let extra = let_out.len().saturating_sub(super::KEEP_PAST);
        let_out.drain(..extra);
    }
    Ok(())
}

/// You dismissed the question: the session it was for doesn't start outside, and what waited for
/// it waits on (asked 2026-12-11), its runs saying so: for a start inside, or the next message,
/// which goes with it inside or asks again; and it's dropped a day on, as what waits for a busy
/// session is (run.rs `deliver`).
pub(crate) fn dismissed_in(support: &Path, bot: &str, ask: &str, now: i64) -> Result<()> {
    let mut groups = None;
    change_in(support, bot, |st| {
        groups = st.crossing.as_mut().filter(|c| c.ask == ask && c.to.is_none()).map(|c| {
            c.dismissed = true;
            c.groups.clone()
        });
        groups.is_some()
    })?;
    let Some(groups) = groups else { return Ok(()) };
    schedules::change_runs_in(support, |r| {
        let Some(t) = r.of.get_mut(bot) else { return };
        let Some(q) = t.queued.as_ref() else { return };
        let count = q.messages.len().max(q.why.len());
        let why = if count == 1 { q.why.first().cloned().unwrap_or_default() } else { format!("{count} messages that waited") };
        let said = format!("You dismissed the question whether its next session may start outside {}: what waited for it waits for a start inside, or the next message, which asks again, and is dropped after a day.", the_groups(&groups));
        schedules::note_run(t, RunRecord { at: now, why, outcome: Outcome::Queued, said, ..RunRecord::default() });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::{apply_op_in, change_in as change_bots_in, schedule, Op, OpResult};
    use crate::config::{AccountCfg, GroupMemberCfg, RoutingGroupCfg};
    use crate::schedules::{runner, Queued};
    use crate::util::DAY_MS;

    const HOME: &str = "/Users/me";
    /// The bot's fifth session, which ran inside Northwind's boundary.
    const INSIDE: &str = "claude:kestrel-team:s5";
    const NOW: i64 = 10 * DAY_MS;

    fn account(name: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: "claude".into(), home: format!("{HOME}/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    /// kestrel outside every boundary, kestrel-team inside Northwind's, and the bot on the routing
    /// group of both; without `boundary`, Northwind keeps nothing in.
    fn cfg(boundary: bool) -> Config {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("kestrel"), account("kestrel-team")], ..Config::default() };
        if boundary {
            cfg.boundaries = vec![crate::config::BoundaryCfg { name: "Northwind".into(), accounts: vec!["kestrel-team".into()], ..Default::default() }];
        }
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "Northwind".into(), members: vec![member("kestrel-team")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "crew".into(), members: vec![member("kestrel"), GroupMemberCfg { model: "opus".into(), ..member("kestrel-team") }], ..RoutingGroupCfg::default() },
        ];
        cfg
    }

    fn security() -> Bot {
        Bot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), prompt: "Keep watch.".into(), account: "crew".into(), ..Bot::default() }
    }

    /// The bot as its fifth session left it, inside: its question to you and its status line
    /// open; `qualifies` says whether kestrel-team's sign-in qualifies now.
    fn board(qualifies: bool) -> Board {
        let question = api::Question { question: "Rotate the vault key?".into(), header: None, options: vec![], multi_select: false, form: None };
        let ask = voice::OpenAsk { id: "ask-1".into(), at: 2, session: INSIDE.into(), questions: vec![question], ..Default::default() };
        let status = voice::StatusLine { line: "Rotating keys".into(), at: 1, session: INSIDE.into() };
        let item = Item { bot: security(), kept: Some(INSIDE.into()), n: 5, status: Some(status), asks: vec![ask], ..Item::default() };
        let signed = |a: &str, ok: bool| crate::signin::SignIn { account: a.into(), commercial: ok, verified: ok, ..Default::default() };
        Board { bots: vec![item], sign_ins: vec![signed("kestrel-team", qualifies), signed("kestrel", false)], ..Board::default() }
    }

    /// Its runs, with what was sent to it waiting since `NOW`.
    fn track() -> Track {
        let queued = Queued { at: NOW, why: vec!["From you".into()], messages: vec!["Check the vault.".into()], ..Queued::default() };
        Track { armed_at: 1, thread: Some(INSIDE.into()), n: 5, queued: Some(queued), ..Track::default() }
    }

    /// A folder of the test's own with the bot and its runs in it.
    fn support(name: &str) -> crate::fixtures::Scratch {
        let dir = crate::fixtures::scratch(&format!("bots-cross-{name}"));
        change_bots_in(&dir, |f| {
            f.bots.push(security());
            Ok(())
        })
        .unwrap();
        schedules::change_runs_in(&dir, |r| r.of.insert("b-1".into(), track())).unwrap();
        dir
    }

    fn state(dir: &Path) -> State {
        read_in(dir, "b-1")
    }

    fn start_on(account: &str) -> Step {
        Step::Start { spec: crate::start::StartSpec { lane_id: "/chats".into(), account: account.into(), place: crate::start::Place::Background, prompt: String::new(), model: Some("sonnet".into()), effort: Some("high".into()), worktree: false, todos: vec![], from: None, helper: false, report: false } }
    }

    /// The bot's run, on `board`, taking `step` as the bot's folder now stands.
    fn held(dir: &Path, board: &Board, step: &Step, now: i64) -> Option<Held> {
        hold(board, &cfg(true), &schedule(&security()), &track(), &state(dir), step, now, dir)
    }

    fn answer(dir: &Path, ask: &str, picked: &str) -> Result<OpResult> {
        apply_op_in(dir, Op::Answer { id: "b-1".into(), ask_id: Some(ask.into()), at: 0, answers: BTreeMap::new(), text: picked.into() }, None, Some(&board(true)), &cfg(true), NOW + 5)
    }

    /// Where the bot's next session starts once you've answered (runner.rs `start_step`).
    fn starts_on(dir: &Path) -> String {
        let s = schedule(&security());
        match runner::start_step(&board(true), &cfg(true), &pinned(&s, &state(dir)), "", &[], NOW + 6, Path::new(HOME)) {
            Step::Start { spec } => spec.account,
            other => panic!("{other:?}"),
        }
    }

    /// A bot whose next session would start outside the boundary its last ran in is held, and asks
    /// you, once, on the session inside, in the question's plain words; what's sent to it waits
    /// until you answer, or for a day; and a reader outside the boundary doesn't see the question.
    #[test]
    fn a_start_that_would_cross_a_boundary_waits_for_you() {
        let (cfg, board) = (cfg(true), board(true));
        let dir = support("held");
        assert!(super::super::crosses(&cfg, &board.bots[0], "kestrel", false));
        assert!(!super::super::crosses(&cfg, &board.bots[0], "kestrel-team", true));
        assert_eq!(held(&dir, &board, &start_on("kestrel-team"), NOW), None, "inside, it goes");
        assert_eq!(held(&dir, &board, &start_on("kestrel"), NOW), Some(Held { groups: vec!["Northwind".into()], dismissed: false }));
        let st = state(&dir);
        let c = st.crossing.clone().expect("noted");
        assert!(c.ask.starts_with(PREFIX) && asks(&st));
        assert_eq!((c.outside.account.as_str(), c.inside.map(|o| o.account), c.sessions.as_slice()), ("kestrel", Some("kestrel-team".to_string()), &[INSIDE.to_string()][..]));
        let open = voice::open_asks(&voice::read_in(&dir, "b-1"));
        let [q] = open.as_slice() else { panic!("{open:?}") };
        assert_eq!((q.id.as_str(), q.session.as_str()), (c.ask.as_str(), INSIDE));
        assert_eq!(q.title, "Security's next session would start outside Northwind");
        assert_eq!(
            q.text,
            "Session 6 would start on kestrel, which isn't in the boundary group Northwind. Session 5 ran inside it, so session 6 would be pointed to its conversation and the bot's notes, and would take over what's open:\n\n- Its question to you: “Rotate the vault key?”\n- Its status: “Rotating keys”\n\nUntil you answer, what's sent to Security waits."
        );
        let labels: Vec<&str> = q.questions[0].options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Keep it inside · kestrel-team", "Allow on kestrel"]);
        // Every run waits while you're asked, whatever it would do: the question has the session
        // inside waiting on you, which a message would otherwise go to.
        assert_eq!(waiting(&st), Some(Held { groups: vec!["Northwind".into()], dismissed: false }));
        // Asked again while you're asked: held, and not asked twice.
        assert!(held(&dir, &board, &start_on("kestrel"), NOW + 1).is_some());
        assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).len(), 1);
        // What waits stays put meanwhile (runner.rs `takes_waiting`).
        assert!(asks(&read_in(&dir, "b-1")));
        // A reader outside the boundary isn't shown it; one inside is.
        let reader = |account: &str| crate::boundary::Reader { account: account.into(), qualifies: true };
        assert!(super::super::visible_asks_in(&dir, &cfg, Some(&reader("kestrel")), "b-1").unwrap().is_empty());
        assert_eq!(super::super::visible_asks_in(&dir, &cfg, Some(&reader("kestrel-team")), "b-1").unwrap().len(), 1);
        // Keep it inside is offered only where an account inside qualifies.
        let other = support("unqualified");
        held(&other, &self::board(false), &start_on("kestrel"), NOW).expect("held");
        let open = voice::open_asks(&voice::read_in(&other, "b-1"));
        assert_eq!(open[0].questions[0].options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(), ["Allow on kestrel"]);
    }

    /// Keep it inside starts the bot's next session on the account inside, and what waited goes
    /// with it.
    #[test]
    fn keep_it_inside_starts_on_the_account_inside() {
        let board = board(true);
        let dir = support("keep");
        held(&dir, &board, &start_on("kestrel"), NOW).expect("held");
        let ask = state(&dir).crossing.unwrap().ask;
        assert!(answer(&dir, &ask, "Somewhere else").is_err(), "one of its choices");
        assert!(matches!(answer(&dir, &ask, "Keep it inside · kestrel-team").unwrap(), OpResult::Said(e) if e.reply_to.as_deref() == Some(ask.as_str())));
        assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).iter().all(|a| a.id != ask), "answered");
        let st = state(&dir);
        assert_eq!((decided(&st), asks(&st), waiting(&st), st.let_out.len()), (Some("kestrel-team"), false, None, 0));
        assert!(!asks(&read_in(&dir, "b-1")), "what waited goes");
        assert_eq!(starts_on(&dir), "kestrel-team");
        assert_eq!(pinned(&schedule(&security()), &st).run.model.as_deref(), Some("opus"), "its member's model, as its group gives it");
        assert_eq!(held(&dir, &board, &start_on("kestrel-team"), NOW + 6), None);
        assert!(answer(&dir, &ask, "Keep it inside · kestrel-team").is_err(), "answered already");
        // Once it has started there, what you said is done with.
        went_in(&dir, "b-1", true, true);
        assert_eq!(state(&dir), State::default());
    }

    /// Allow starts it outside, where it was going, and lets out the work you were shown: what
    /// waited goes, and a later start isn't asked about it again.
    #[test]
    fn allow_starts_it_outside_and_isnt_asked_again() {
        let board = board(true);
        let dir = support("allow");
        held(&dir, &board, &start_on("kestrel"), NOW).expect("held");
        let ask = state(&dir).crossing.unwrap().ask;
        answer(&dir, &ask, "Allow on kestrel").unwrap();
        let st = state(&dir);
        assert_eq!((decided(&st), st.let_out.as_slice()), (Some("kestrel"), &[INSIDE.to_string()][..]));
        assert!(!asks(&read_in(&dir, "b-1")), "what waited goes");
        assert_eq!(starts_on(&dir), "kestrel");
        let run = pinned(&schedule(&security()), &st).run.clone();
        assert_eq!((run.model.as_deref(), run.effort.as_deref()), (Some("sonnet"), Some("high")), "as it was picked");
        assert_eq!(held(&dir, &board, &start_on("kestrel"), NOW + 6), None);
        // Once that session started, a later start outside isn't asked about what you let out,
        // though the status line it took over is still the one set inside.
        went_in(&dir, "b-1", true, true);
        assert!(state(&dir).crossing.is_none());
        assert_eq!(held(&dir, &board, &start_on("kestrel"), NOW + 7), None);
        assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).len(), 0);
    }

    /// Dismissing the question keeps what waited (asked 2026-12-11), its runs saying so, without
    /// telling the bot; only you may, not the bot's session. It stays put for a day, and the next
    /// message isn't held by it: one that would still cross asks again, what waited going with it.
    #[test]
    fn dismissing_the_question_keeps_what_waited() {
        let board = board(true);
        let dir = support("dismiss");
        held(&dir, &board, &start_on("kestrel"), NOW).expect("held");
        let ask = state(&dir).crossing.unwrap().ask;
        let of = crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), n: 5, current: true, ..Default::default() };
        let sessions = Board { lanes: vec![crate::fixtures::lane("/r", vec![crate::model::Session { bot: Some(of), ..crate::fixtures::session(INSIDE) }])], ..board.clone() };
        let dismiss = |by: Option<&str>| apply_op_in(&dir, Op::DismissAsk { id: "b-1".into(), ask_id: Some(ask.clone()), at: 0, reason: String::new() }, by, Some(&sessions), &cfg(true), NOW + 5);
        assert!(dismiss(Some(INSIDE)).is_err(), "the bot's session doesn't dismiss Codealong's question");
        dismiss(None).unwrap();
        let st = state(&dir);
        assert!(st.crossing.as_ref().is_some_and(|c| c.dismissed) && !asks(&st) && holds(&st), "{st:?}");
        assert_eq!(super::held(&st), Some(Held { groups: vec!["Northwind".into()], dismissed: true }));
        assert_eq!(waiting(&st), None, "the next message isn't held by it");
        let runs = schedules::load_runs_in(&dir).unwrap();
        let t = &runs.of["b-1"];
        assert_eq!(t.queued.as_ref().map(|q| q.messages.clone()), Some(vec!["Check the vault.".to_string()]), "kept");
        assert_eq!(t.runs.last().map(|r| (r.outcome, r.said.as_str())), Some((Outcome::Queued, "You dismissed the question whether its next session may start outside the boundary group Northwind: what waited for it waits for a start inside, or the next message, which asks again, and is dropped after a day.")));
        assert!(runs.fired.is_empty(), "the bot isn't told");
        assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).is_empty(), "dismissed");
        // The next message, still crossing, asks again.
        let again = held(&dir, &board, &start_on("kestrel"), NOW + 6).expect("asked again");
        assert!(!again.dismissed && asks(&state(&dir)));
        let open = voice::open_asks(&voice::read_in(&dir, "b-1"));
        assert!(open.len() == 1 && open[0].id != ask, "{open:?}");
    }

    /// What waited after you dismissed the question goes with a later start inside, and the
    /// dismissal is done with once it has.
    #[test]
    fn a_start_inside_after_a_dismissal_takes_what_waited() {
        let board = board(true);
        let dir = support("dismiss-inside");
        held(&dir, &board, &start_on("kestrel"), NOW).expect("held");
        let ask = state(&dir).crossing.unwrap().ask;
        dismissed_in(&dir, "b-1", &ask, NOW + 5).unwrap();
        assert_eq!(held(&dir, &board, &start_on("kestrel-team"), NOW + 6), None, "inside, it goes");
        assert!(settles(&state(&dir)));
        went_in(&dir, "b-1", false, false);
        assert!(holds(&state(&dir)), "what waited hasn't gone yet");
        went_in(&dir, "b-1", true, true);
        assert_eq!(state(&dir), State::default());
        assert_eq!(schedules::load_runs_in(&dir).unwrap().of["b-1"].queued.as_ref().map(|q| q.messages.len()), Some(1), "the start takes it (run.rs `fire`)");
    }

    /// The question names every boundary group the start would take work out of, since Allow lets
    /// all of it out.
    #[test]
    fn every_group_it_would_leave_is_named() {
        let mut cfg = cfg(true);
        cfg.accounts.push(account("atlas-team"));
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "Atlas".into(), accounts: vec!["atlas-team".into()], ..Default::default() });
        let mut board = board(true);
        board.bots[0].asks[0].session = "claude:atlas-team:s4".into();
        let dir = support("two-groups");
        let s = schedule(&security());
        let held = hold(&board, &cfg, &s, &track(), &state(&dir), &start_on("kestrel"), NOW, &dir).expect("held");
        assert_eq!(held.groups, ["Northwind", "Atlas"]);
        assert!(held.waits().starts_with("Its next session would start outside the boundary groups Northwind and Atlas:"), "{}", held.waits());
        let open = voice::open_asks(&voice::read_in(&dir, "b-1"));
        assert_eq!(open[0].title, "Security's next session would start outside Northwind and Atlas");
        assert!(open[0].text.starts_with("Session 6 would start on kestrel, which isn't in the boundary groups Northwind and Atlas."), "{}", open[0].text);
    }

    /// The session before, as the bot's runs have it, is what its next session is pointed to:
    /// checked though the board still shows the one before it, or doesn't show the bot at all.
    #[test]
    fn the_session_its_runs_hand_over_is_checked_whatever_the_board_shows() {
        let dir = support("stale-board");
        let mut stale = board(true);
        let item = &mut stale.bots[0];
        (item.kept, item.status, item.asks) = (Some("claude:kestrel:s4".into()), None, vec![]);
        assert_eq!(held(&dir, &stale, &start_on("kestrel"), NOW), Some(Held { groups: vec!["Northwind".into()], dismissed: false }));
        assert_eq!(state(&dir).crossing.unwrap().sessions, [INSIDE]);
        let open = voice::open_asks(&voice::read_in(&dir, "b-1"));
        assert!(open[0].text.starts_with("Session 6 would start on kestrel, which isn't in the boundary group Northwind. Session 5 ran inside it, so session 6 would be pointed to its conversation and the bot's notes."), "{}", open[0].text);
        let asked = voice::read_in(&dir, "b-1").pop().unwrap();
        assert_eq!((asked.session.as_str(), asked.n), (INSIDE, 5));
        let dir = support("no-item");
        assert!(held(&dir, &Board::default(), &start_on("kestrel"), NOW).is_some());
        assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1"))[0].title, "Security's next session would start outside Northwind");
    }

    /// A start where you said that fails asks you again at the next look, what waited for it
    /// handed back (run.rs `deliver`), rather than fail the same way at every message.
    #[test]
    fn a_start_where_you_said_that_fails_asks_again() {
        let board = board(true);
        let dir = support("failed");
        held(&dir, &board, &start_on("kestrel"), NOW).expect("held");
        let ask = state(&dir).crossing.unwrap().ask;
        answer(&dir, &ask, "Keep it inside · kestrel-team").unwrap();
        went_in(&dir, "b-1", false, false);
        assert!(state(&dir).crossing.is_none());
        assert!(held(&dir, &board, &start_on("kestrel"), NOW + 10).is_some());
        let open = voice::open_asks(&voice::read_in(&dir, "b-1"));
        assert!(open.len() == 1 && open[0].id != ask, "asked again: {open:?}");
    }

    /// What the first builds that asked wrote (an account by its name, one group) still reads: a
    /// question waiting is answered by its id, and one answered keeps where it starts and what
    /// you let out.
    #[test]
    fn what_the_first_builds_wrote_still_reads() {
        let dir = support("first-builds");
        let path = path_in(&dir, "b-1");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let waiting = r#"{"crossing":{"ask":"cross-1","at":1,"group":"Northwind","sessions":["claude:kestrel-team:s5"],"outside":"kestrel","inside":"kestrel-team"}}"#;
        std::fs::write(&path, waiting).unwrap();
        let c = state(&dir).crossing.unwrap();
        assert_eq!((c.groups.as_slice(), c.outside.account.as_str(), c.inside.map(|o| o.account)), (&["Northwind".to_string()][..], "kestrel", Some("kestrel-team".to_string())));
        let mut said = Ok(());
        change_in(&dir, "b-1", |st| {
            said = decide(st, "cross-1", "Keep it inside · kestrel-team", "Security");
            said.is_ok()
        })
        .unwrap();
        assert!(said.is_ok() && decided(&state(&dir)) == Some("kestrel-team"));
        let answered = r#"{"crossing":{"ask":"cross-2","at":1,"group":"Northwind","sessions":[],"outside":"kestrel","to":"kestrel"},"letOut":["claude:kestrel-team:s5"]}"#;
        std::fs::write(&path, answered).unwrap();
        let st = state(&dir);
        assert_eq!((decided(&st), st.let_out.as_slice()), (Some("kestrel"), &[INSIDE.to_string()][..]));
    }

    /// With no boundary in play, nothing waits and nothing's asked.
    #[test]
    fn a_bot_with_no_boundary_in_play_is_unaffected() {
        let (cfg, board) = (cfg(false), board(true));
        let dir = support("none");
        let s = schedule(&security());
        assert!(!super::super::crosses(&cfg, &board.bots[0], "kestrel", false));
        assert_eq!(hold(&board, &cfg, &s, &track(), &state(&dir), &start_on("kestrel"), NOW, &dir), None);
        assert_eq!(state(&dir), State::default());
        assert!(voice::read_in(&dir, "b-1").is_empty());
        assert!(matches!(pinned(&s, &state(&dir)), Cow::Borrowed(_)));
    }
}
