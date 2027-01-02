//! Schedules: work Codealong starts, or a message it sends a session, when a time comes or
//! something happens. Each schedule says when (`When`): at times on the clock (rule.rs), when a
//! command it runs every so often prints something new (a watch), when something happens on the
//! board (a PR merges, a PR's checks fail, a todo is ready), or only when it's fired, by
//! `codealong schedule fire` from a script or Run now in the Schedules view. And what it does
//! (`Run`): start a new session each time; keep one session going, its first run starting it
//! and the rest sent to it (its thread); send to a session that's already there; or run a shell
//! command directly, with no agent session. A new
//! session starts on an account, a routing group or Auto, picked again at each run, as a start
//! from the quick panel is.
//!
//! What's detected is detected without an agent: a time, a command's output, the board. An
//! agent runs only once something has happened, so a schedule that watches costs no usage while
//! nothing does. What a run was for (a watch's new lines, the PR that merged) goes to the agent
//! as a file it's pointed at, as data rather than instructions, never typed into its prompt.
//!
//! The schedules are kept in schedules.json next to the config, written by the Schedules view,
//! `codealong schedule` and an editor alike (store.rs `change`, under its lock), and read again
//! when it changes. What happened to each, its runs, the session it keeps going, what its watch
//! saw, is in schedule-runs.json, which only the scheduler writes, but for the runs asked for
//! (`Runs::fired`), which `codealong schedule fire` and Run now add to; what a look leaves that
//! nothing came of is in a small file beside it (looks.rs). The scheduler (runner.rs)
//! runs in the app: with the app closed nothing runs, and a time missed meanwhile runs once when
//! it's back, unless the schedule says to skip it (`CatchUp`).
//!
//! One an agent gives a shell command to run waits for you to allow it first (asks.rs).
//!
//! A schedule runs on this machine alone, or on your machines (`RunsOn`): on one of them, the one
//! it prefers while it's around and can, else the next, or on each of them. Every machine keeps a
//! copy of the ones they share, from the others' feeds (machines.rs).

pub mod asks;
pub mod harnesses;
pub mod kept;
mod looks;
pub mod machines;
pub mod orchestrate;
pub use crate::rule;
pub mod runner;
mod shell;
pub mod spare;
mod succession;
pub mod target;
pub mod unread;

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use crate::config::{support_dir, Config};
use crate::model::{Board, PrState, Status};
use crate::sharing::team::TeamSessionSummary;

use rule::Zone;
pub use codealong_model::schedules::{CatchUp, Check, Checkout, CommandAsk, Event, Item, Outcome, Overlap, Pending, Queued, Run, RunRecord, RunsOn, Schedule, To, WatchMode, When};
pub use succession::{confirmed_successor, keeps_going, kept, next_n, successor, took_over, watched, Ended, PastSession};
pub use target::{targeting, targeting_note, targeting_note_many};

/// The schedules, as written.
pub fn path() -> PathBuf {
    support_dir().join("schedules.json")
}

/// What happened to each schedule, and the runs asked for.
pub fn runs_path() -> PathBuf {
    support_dir().join("schedule-runs.json")
}

/// What their looks left that nothing came of, read over the runs (looks.rs).
pub fn looks_path() -> PathBuf {
    looks::path(&support_dir())
}

/// A schedule's own folder: where its watch keeps what it likes between checks
/// (`CODEALONG_STATE_DIR`), and its notes between runs. One that wakes a bot is told the bot's
/// folder as well (`CODEALONG_BOT_DIR`, `bots::dir_of_wake`).
pub fn folder(id: &str) -> PathBuf {
    support_dir().join("schedules").join(id)
}

/// What schedules.json holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of schedules";
const WHAT_RUNS: &str = "the schedules' runs";
/// How many runs of each schedule are kept.
const KEEP_RUNS: usize = 30;
/// How long a session a schedule started is noted as one (`Runs::started`): well past how far back
/// your words are passed on (passon.rs `WITHIN_MS`), as an app's start gets its prompt only once
/// you send it.
const KEEP_STARTED_MS: i64 = 7 * crate::util::DAY_MS;
const _: () = assert!(KEEP_STARTED_MS > crate::passon::WITHIN_MS);
/// How many ids of what a schedule has run for (a watch's lines, PRs, todos) are kept, so it
/// never runs twice for one.
const KEEP_SEEN: usize = 1000;
/// A watch is checked no more often than this.
pub const MIN_WATCH_MS: i64 = 60_000;
/// A start whose session hasn't shown by now (one an app or a terminal UI names itself) is
/// given up on.
pub const PENDING_MS: i64 = 30 * 60_000;
/// How long after its prompt a run's session is named after its schedule (runner.rs `Job::Name`).
/// A harness can miss a name written while its first prompt's writes pour out: Claude Code reads a
/// name only from the last 64 KB of its transcript, and of three runs named at once, two never took
/// it up (2026-11-09; claude-transcript.md). Those writes were over within 15 seconds.
pub const NAME_AFTER_MS: i64 = 30 * 1000;

/// What schedules.json holds. Each schedule in it is read by itself, and one this version can't
/// read is kept aside as it is, written back where it was, and not run (unread.rs, which reads and
/// writes the file). One it reads runs without the fields it doesn't know, which are kept too
/// (kept.rs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub schedules: Vec<Schedule>,
    /// Schedules your machines shared that were removed, or made one machine's, and when: the
    /// other machines drop their copies from before then too (machines.rs `merged`).
    pub gone: Vec<codealong_peer::schedules::Gone>,
    /// The ones this version can't read.
    pub unread: Vec<unread::Unread>,
    /// The text of each of `schedules` as it was read, for what this version doesn't know of it.
    pub as_read: Vec<kept::AsRead>,
}

impl File {
    /// The schedule a name or id names: its id exactly, else its name, whatever its case.
    pub fn find(&self, name: &str) -> Option<&Schedule> {
        let name = wanted(name)?;
        self.schedules.iter().find(|s| s.id == name).or_else(|| self.schedules.iter().find(|s| s.name.trim().eq_ignore_ascii_case(name)))
    }
}

/// The name or id a schedule is asked for by, as given or in its link; none when it's empty.
fn wanted(name: &str) -> Option<&str> {
    let name = name.trim();
    let scheme = "codealong://schedule/";
    let name = match name.get(..scheme.len()) {
        Some(start) if start.eq_ignore_ascii_case(scheme) => name[scheme.len()..].split(['?', '#']).next().unwrap_or_default().trim_end_matches('/'),
        _ => name,
    };
    (!name.is_empty()).then_some(name)
}

/// What schedule-runs.json holds.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Runs {
    /// Each schedule's, by its id.
    pub of: BTreeMap<String, Track>,
    /// What sessions of bots since deleted kept watch over, by key (bots/mod.rs `watched_of`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub kept_watched: BTreeMap<String, Vec<Option<String>>>,
    /// The sessions bots since deleted kept going or were starting, each to be marked done as Mark
    /// as done does once its turn is over (bots/mod.rs `Op::Remove`, runner.rs `leaving`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub leaving: Vec<Leaving>,
    /// The sessions schedules and bots started, by key, and when (`note_started`): a session's first
    /// prompt is its schedule's rather than yours (passon.rs) however often that has run since, and
    /// with it deleted. Kept apart from `of`, which keeps each one's latest runs and goes with it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub started: BTreeMap<String, i64>,
    /// Runs asked for and not yet taken up, oldest first.
    pub fired: Vec<Fired>,
}

/// A session of a bot since deleted, still to be marked done (`Runs::leaving`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Leaving {
    /// Its bot moved to another machine and still listens for its helpers.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_helpers: bool,
    /// Its key; empty for a start that hasn't shown yet, whose harness didn't name it as it
    /// started (`pending`), until it shows.
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    /// When its bot was deleted. One that isn't on the board, not shown yet or archived already
    /// (the board keeps no archived sessions), is waited for as a start is (`PENDING_MS`), then
    /// let go of.
    pub at: i64,
}

/// A run asked for: by `codealong schedule fire`, or Run now.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleFired"))]
#[serde(default, rename_all = "camelCase")]
pub struct Fired {
    /// The request's own id, to take it off the list once it's run.
    pub id: String,
    pub schedule: String,
    pub at: i64,
    /// What it's for, so one thing runs once however often it's fired (`--key`): a deploy's id.
    pub key: String,
    pub title: String,
    pub text: String,
    /// Asked for in the Schedules view: it runs even while the schedule is paused.
    pub by_hand: bool,
    /// Its session is started afresh (`Op::Fresh`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub fresh: bool,
    /// For a bot: what's sent is Codealong's, not yours (another session's words, a schedule an
    /// agent made, a helper's report), and goes to its session as such.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub codealong: bool,
    /// For a bot: a run of a schedule that wakes it (bots/run.rs `post_from`), which is skipped
    /// while the bot is paused, where others' words wait (`waits_out_a_pause`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub scheduled: bool,
}

impl Fired {
    /// Whether it waits while its bot is paused (`Bot::paused`): what others sent the bot, not
    /// what you did, which goes, nor a schedule's run.
    pub fn waits_out_a_pause(&self) -> bool {
        self.codealong && !self.scheduled
    }
}

/// What happened to a schedule.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Track {
    /// When the scheduler first had it: what was already there then (PRs merged, todos ready,
    /// a watch's lines) isn't run for.
    pub armed_at: i64,
    /// The latest of its times that's been run, skipped or missed.
    pub last_due: Option<i64>,
    /// The latest of its times this machine took a run of, for a schedule your machines share:
    /// the others don't run it again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took: Option<i64>,
    /// The session it keeps going (`To::Thread`), and since when; for `To::Session`, the copy
    /// the session it sends to went on as (`follows` says which session that was).
    pub thread: Option<String>,
    pub thread_since: Option<i64>,
    /// What the session it keeps going (a bot's) has kept watch over, each a project or None for
    /// All projects (`watched`): what it said of each stays under that project's word on decision
    /// models (decisions.rs `projects_of`), its watch moved or gone. A session that takes over
    /// keeps it too (`took_over`): it goes on from the notes of the one before, and may be the
    /// one a look queued for that one reaches.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub watched: Vec<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// The session its latest new-session run started: while it works or waits on you, the next
    /// run is skipped (`Overlap::Skip`). Kept apart from `runs`, which only keeps the latest few.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
    /// Only a key returned by the launcher can carry a paging grant. A session matched later
    /// by account, folder and time (runner::shown) is a guess, even once it is in the history.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_start: Option<String>,
    /// How many runs went on which day (days since 1970 on this Mac's clock), for `per_day`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<RunDay>,
    /// A run waiting for the session it goes to to end its turn.
    pub queued: Option<Queued>,
    /// Its latest runs, oldest first.
    pub runs: Vec<RunRecord>,
    /// The ids of what it has run for, or saw there as it was armed.
    pub seen: Vec<String>,
    /// A watch's last output, in `WatchMode::Value`.
    pub value: Option<String>,
    /// A watch has had its first look, which only notes what's there.
    pub seeded: bool,
    /// How its watch's latest check went.
    pub check: Option<Check>,
    /// When its watch last looked and the command worked: what it's told as `CODEALONG_SINCE`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_ok: Option<i64>,
    /// The lines its watch's last good look printed, every one: a line is new only when it's
    /// neither here nor in `seen`, which keeps only the latest it ran for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub looked: Vec<String>,
    /// When its watch's last look printed something other than the one before, for the machine
    /// that looks next (machines.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<i64>,
    /// When it was last resumed: another machine's watch from before then doesn't count here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<i64>,
    /// Its notes as your machines last had them, for a schedule they share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<KeptNotes>,
    /// How many sessions it has started to keep going (`To::Thread`, a bot's): the one it keeps
    /// going now is the latest, numbered this.
    #[serde(skip_serializing_if = "is_zero")]
    pub n: u32,
    /// The sessions it kept going before the one it has, the latest last, a bot's earlier sessions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<PastSession>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub next_wake: Vec<crate::bots::PendingNotice>,
    /// The session it keeps going was one of yours, made a bot's (`bots::Op::Adopt`), and hasn't
    /// been told so: the next of what's sent to it says who it is now (bots/run.rs `words_for`),
    /// and goes to it however full it is, since no other can take over before it has written notes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub adopted: bool,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A shared schedule's notes, as they were when this machine last read or wrote them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct KeptNotes {
    pub text: String,
    /// When they were written, wherever that was.
    pub at: i64,
    /// The notes file's time here once they were read or written, so a change made here is told
    /// from one that came from another machine.
    pub mtime: i64,
}

/// The runs that went on one day.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleRunDay"))]
#[serde(default)]
pub struct RunDay {
    pub day: i64,
    pub runs: u32,
}

/// Something a run is for: a watch's line, a PR, a todo.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleFound"))]
#[serde(default, rename_all = "camelCase")]
pub struct Found {
    pub id: String,
    pub title: String,
    pub url: String,
    pub text: String,
    /// The todo it is, which a new session is linked to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub todo: Option<String>,
    /// Noted as seen without a run of its own: an orchestrator's PR moving to a state that isn't
    /// for you (orchestrate.rs `found`), noted so that what it moves to next is told against it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
}

/// The schedules, or why schedules.json doesn't read. No file is no schedules.
pub fn load() -> Result<File> {
    load_in(&support_dir())
}

pub(crate) fn load_in(support: &std::path::Path) -> Result<File> {
    Ok(crate::store::read(&support.join("schedules.json"), WHAT)?.unwrap_or_default())
}

/// The schedules and the bots, which the scheduler runs as schedules of their own (bots.rs
/// `schedule`): what it plans and runs from.
pub fn load_all() -> Result<File> {
    load_all_in(&support_dir())
}

pub(crate) fn load_all_in(support: &std::path::Path) -> Result<File> {
    Ok(crate::bots::with_bots(load_in(support)?, &crate::bots::load_in(support)?))
}

/// What happened to them. A file that doesn't read is none, and the scheduler won't write over it.
pub fn load_runs() -> Result<Runs> {
    load_runs_in(&support_dir())
}

pub(crate) fn load_runs_in(support: &std::path::Path) -> Result<Runs> {
    looks::read(support).map(|runs| (*runs).clone())
}

/// Changes the schedules under the file's lock: `f` says what it did, or why it didn't.
pub fn change<R>(f: impl FnOnce(&mut File) -> Result<R>) -> Result<R> {
    change_in(&support_dir(), f)
}

pub(crate) fn change_in<R>(support: &std::path::Path, f: impl FnOnce(&mut File) -> Result<R>) -> Result<R> {
    let mut out = None;
    crate::store::change(&support.join("schedules.json"), WHAT, |file: &mut File| {
        let r = f(file);
        let changed = r.is_ok();
        out = Some(r);
        changed
    })?;
    out.unwrap_or_else(|| bail!("Couldn't change the schedules."))
}

/// Changes what happened to them, under the runs file's lock.
pub fn change_runs<R>(f: impl FnOnce(&mut Runs) -> R) -> Result<R> {
    change_runs_in(&support_dir(), f)
}

pub(crate) fn change_runs_in<R>(support: &std::path::Path, f: impl FnOnce(&mut Runs) -> R) -> Result<R> {
    let mut out = None;
    looks::change(support, |runs| {
        out = Some(f(runs));
        note_started(runs, crate::util::now_ms());
        true
    })?;
    out.ok_or_else(|| anyhow::anyhow!("Couldn't note the schedule's run."))
}

/// A new schedule's id.
pub fn new_id() -> String {
    let id = crate::start::new_session_id();
    format!("s-{}", &id[..8])
}

/// A run asked for's id.
pub(crate) fn fired_id() -> String {
    let id = crate::start::new_session_id();
    format!("f-{}", &id[..8])
}

/// A length of time as written: `90s`, `5m`, `2h`, `1d`.
pub fn duration_ms(text: &str) -> Option<i64> {
    let t = text.trim().to_lowercase();
    let split = t.find(|c: char| !c.is_ascii_digit())?;
    let (n, unit) = t.split_at(split);
    let n: i64 = n.parse().ok().filter(|&n| n > 0)?;
    let unit_ms = match unit.trim() {
        "s" | "sec" | "secs" | "second" | "seconds" => 1000,
        "m" | "min" | "mins" | "minute" | "minutes" => 60_000,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000,
        "d" | "day" | "days" => crate::util::DAY_MS,
        _ => return None,
    };
    Some(n * unit_ms)
}

/// Adds a run to a schedule's record, keeping the latest few, times skipped for the same reason as
/// one (`fold`). One that reached a session made a bot's has told it so (`Track::adopted`).
pub fn note_run(track: &mut Track, run: RunRecord) {
    if matches!(run.outcome, Outcome::Sent | Outcome::Resumed | Outcome::Started) {
        track.adopted = false;
    }
    track.runs.push(run);
    fold(&mut track.runs);
    let extra = track.runs.len().saturating_sub(KEEP_RUNS);
    track.runs.drain(..extra);
}

/// Makes times in a row that were skipped for the same reason one record, the latest's, which says
/// how many they were and since when. A schedule that asks every five minutes whether a PR is merged
/// is skipped until it is, and a record each left nothing else in its runs within three hours.
fn fold(runs: &mut Vec<RunRecord>) {
    runs.dedup_by(|next, last| {
        if !skipped_again(last, next) {
            return false;
        }
        let (times, since) = (last.times.unwrap_or(1) + next.times.unwrap_or(1), last.since.unwrap_or(last.at));
        *last = RunRecord { times: Some(times), since: Some(since), ..std::mem::take(next) };
        true
    });
}

/// Whether `next` is another of its times skipped for the reason `last` was. Only times on the
/// clock: what a watch or an event found and was skipped for is a thing of its own each time.
fn skipped_again(last: &RunRecord, next: &RunRecord) -> bool {
    let skip = |r: &RunRecord| r.outcome == Outcome::Skipped && r.due.is_some() && r.session.is_none();
    skip(last) && skip(next) && last.said == next.said
}

/// Notes the sessions the runs kept say they started (`Runs::started`): at each write of the runs
/// (`change_runs_in`), so whichever way a run got its session, it's noted before the run goes.
fn note_started(runs: &mut Runs, now: i64) {
    let kept = runs.of.values().flat_map(|t| &t.runs).filter(|r| r.outcome == Outcome::Started);
    runs.started.extend(kept.filter_map(|r| Some((r.session.clone()?, r.at))));
    runs.started.retain(|_, at| now - *at < KEEP_STARTED_MS);
}

/// Whether a schedule or a bot started session `key`, not only sent to it: as noted (`Runs::started`),
/// or for one not noted yet, by its latest start or a run still kept.
pub fn started(runs: &Runs, key: &str) -> bool {
    let by = |t: &Track| t.confirmed_start.as_deref() == Some(key) || t.runs.iter().any(|r| r.outcome == Outcome::Started && r.session.as_deref() == Some(key));
    runs.started.contains_key(key) || runs.of.values().any(by)
}

/// Notes ids as seen, keeping the latest few, and never the ones given now: a watch whose output
/// holds more lines than are kept would otherwise forget one of them each look and run for it again.
pub fn note_seen(track: &mut Track, ids: impl IntoIterator<Item = String>) {
    let given: Vec<String> = ids.into_iter().collect();
    let mut had: std::collections::HashSet<String> = track.seen.iter().cloned().collect();
    for id in &given {
        if had.insert(id.clone()) {
            track.seen.push(id.clone());
        }
    }
    let given: std::collections::HashSet<String> = given.into_iter().collect();
    let keep = KEEP_SEEN.max(given.len());
    let mut extra = track.seen.len().saturating_sub(keep);
    track.seen.retain(|id| {
        let drop = extra > 0 && !given.contains(id);
        if drop {
            extra -= 1;
        }
        !drop
    });
}

/// The schedules whose noted runs have outlived them (`Runs::of`, and the runs asked of them): gone,
/// and the word they went forgotten too. What happened to one, and what was asked of it, are kept
/// while the word is (`File::gone`), as it may come back newer, a word an older machine passed on as
/// it's told of one that runs once (`schedules::for_older`).
pub fn outlived(runs: &Runs, file: &File) -> std::collections::BTreeSet<String> {
    let here = |id: &str| file.holds(id) || file.gone.iter().any(|g| g.id == id);
    runs.of.keys().cloned().chain(runs.fired.iter().map(|f| f.schedule.clone())).filter(|id| !here(id)).collect()
}

/// Drops what's noted of `ids` alone: a schedule saved since they were found, and what's asked of
/// it, are under another id.
pub fn drop_runs(runs: &mut Runs, ids: &std::collections::BTreeSet<String>) {
    runs.of.retain(|id, _| !ids.contains(id));
    runs.fired.retain(|f| !ids.contains(&f.schedule));
}

/// Days since 1970 of a time's date on a clock.
pub fn day_of(ms: i64, zone: &dyn Zone) -> i64 {
    let c = zone.civil(ms);
    crate::util::days_from_civil(c.year, c.month, c.day)
}

/// Why a schedule can't be saved as it is: what each part must be on its own, whatever the
/// board has. `now` is for its time's rule, which must still run after it.
pub fn check(s: &Schedule, cfg: &Config, now: i64, zone: &dyn Zone) -> std::result::Result<(), String> {
    checked(s, cfg, Some(now), zone)
}

/// `check`, its time's rule checked to still run after `at`, or only read when there's none: for a
/// schedule whose times were said before and haven't changed, or that's finished, the time having
/// passed is no fault.
pub fn checked(s: &Schedule, cfg: &Config, at: Option<i64>, zone: &dyn Zone) -> std::result::Result<(), String> {
    if s.name.trim().is_empty() {
        return Err("Give it a name.".into());
    }
    match &s.when {
        When::Time { rule } => {
            let parsed = rule::parse_checked(rule)?;
            if at.is_some_and(|at| rule::next_after(&parsed, at, s.created_at, zone).is_none()) {
                return Err("That time has passed.".into());
            }
        }
        When::Watch { command, every, .. } => {
            if command.trim().is_empty() {
                return Err("Say what command it runs to look.".into());
            }
            match duration_ms(every) {
                Some(ms) if ms >= MIN_WATCH_MS => {}
                Some(_) => return Err("A watch looks at most once a minute.".into()),
                None => return Err(format!("Couldn't read “{every}” as how often it looks: write “5m” or “1h”.")),
            }
        }
        When::Spare { left, before } => spare_check(*left, before)?,
        When::Event { .. } | When::Fired => {}
    }
    let run = &s.run;
    match run.to {
        To::Session if run.session.trim().is_empty() => return Err("Pick the session it sends to.".into()),
        To::Bot if run.bot.trim().is_empty() => return Err("Pick the bot it wakes.".into()),
        To::Command if run.command.trim().is_empty() => return Err("Say what command it runs.".into()),
        To::Command => {}
        _ if run.prompt.trim().is_empty() => return Err("Say what it's told.".into()),
        _ => {}
    }
    if matches!(run.to, To::New | To::Thread) {
        let account = run.account.trim();
        if !account.is_empty() && account != "auto" && !crate::config::valid_reviewer(cfg, account) {
            return Err(format!("{account} isn't one of the accounts or routing groups."));
        }
        if let Some(m) = run.model.as_deref().filter(|m| !crate::start::valid_model(m)) {
            return Err(format!("{m} isn't a model name Codealong can start a session on."));
        }
    }
    if run.to == To::Thread && !run.fresh_after.trim().is_empty() && duration_ms(&run.fresh_after).is_none() {
        return Err(format!("Couldn't read “{}” as how long its session goes on: write “1d” or “12h”.", run.fresh_after));
    }
    // A bot runs on the machine it's on, which another machine's copy would have no bot of.
    if run.to == To::Bot && s.runs_on.shared() {
        return Err("A schedule that wakes a bot runs on this machine alone, where its bot is.".into());
    }
    if s.per_day == Some(0) {
        return Err("A limit of no runs a day would never run it; pause it instead.".into());
    }
    if matches!(s.when, When::Spare { .. }) {
        spare_runs(s, cfg)?;
    }
    orchestrate::check(s, cfg)?;
    if s.orchestrates.is_none() && matches!(s.when, When::Event { event: Event::Changes, .. }) {
        return Err("Only an orchestrator runs when something needs a look.".into());
    }
    Ok(())
}

/// Why a schedule on spare usage's numbers can't be: how much of a limit is left, from 5% to all of
/// it; and how long before its reset, from two hours (an hour past the last a run starts,
/// spare.rs `FLOOR_MS`) to three days.
fn spare_check(left: u8, before: &str) -> std::result::Result<(), String> {
    if !(spare::LEAST_LEFT..=100).contains(&left) {
        return Err(format!("Say how much of its limit is left, from {}% to 100%.", spare::LEAST_LEFT));
    }
    match duration_ms(before) {
        Some(ms) if (spare::LEAST_BEFORE_MS..=spare::MOST_BEFORE_MS).contains(&ms) => Ok(()),
        Some(_) => Err("Say how long before the reset from 2h to 3d.".into()),
        None => Err(format!("Couldn't read “{}” as how long before the reset: write “8h” or “1d”.", before.trim())),
    }
}

/// Why a schedule on spare usage can't run as it is: it starts a new session on the account whose
/// room set it off, which a session kept going, one that's there, a bot and a command don't; it
/// runs on one machine at a time, as each of them running it would spend one subscription's room
/// as many times; and an account it watches has to keep limits Codealong can read.
fn spare_runs(s: &Schedule, cfg: &Config) -> std::result::Result<(), String> {
    if s.run.to != To::New {
        return Err("A schedule on spare usage starts a new session each time.".into());
    }
    if s.runs_on == RunsOn::Every {
        return Err("A schedule on spare usage runs on one machine at a time: pick This machine or One of my machines.".into());
    }
    let watched = spare::watched(cfg, &s.run.account, None, |_| true);
    let no_limits = |a: &crate::config::AccountCfg| crate::harness::of(a).is_some_and(|h| h.no_limits(a).is_some());
    match watched.as_slice() {
        [one] if no_limits(one.account) => Err(format!("{} keeps no limits Codealong can read, so this would never run.", one.account.name)),
        [_, _, ..] if watched.iter().all(|w| no_limits(w.account)) => Err("None of its accounts keeps limits Codealong can read, so this would never run.".into()),
        _ => Ok(()),
    }
}

/// Why a schedule can't run on this board now, past what `check` says of it: its folder or its
/// session isn't there.
fn board_problem(s: &Schedule, board: &Board) -> Option<String> {
    board_problem_at(s, board, &crate::archived::ArchivedIndex::default(), || place(s, board))
}

fn board_problem_at<'a>(s: &Schedule, board: &'a Board, archived: &crate::archived::ArchivedIndex, lane: impl FnOnce() -> Option<&'a crate::model::Lane>) -> Option<String> {
    let run = &s.run;
    match run.to {
        // A `To::Session` schedule running on this machine wakes its target (even archived) or
        // starts a replacement in a surviving checkout or a chat (`target::in_place_of`), so a
        // removed worktree doesn't block it. Shared across machines, a machine still needs the
        // session (live or archived) or the worktree here to claim it can run.
        To::Session if !s.runs_on.shared() || target::find(board, archived, run.session.trim()).is_some() => None,
        _ if run.folder.trim().is_empty() => None,
        _ if lane().is_some() => None,
        _ => Some(match &s.checkout {
            Some(c) => format!("There's no checkout of {}{} here.", c.repo, c.branch.as_deref().map(|b| format!(" on {b}")).unwrap_or_default()),
            None => format!("{} isn't a worktree Codealong knows.", run.folder.trim()),
        }),
    }
}

/// Where a schedule's new sessions start from, as a start picks (start/groups.rs `resolve_group`).
pub(crate) struct StartsFrom<'a> {
    /// It's Auto's: `run.account` is empty or `auto`.
    pub auto: bool,
    /// The account or routing group it names, or the group Auto starts from (its project's
    /// `default`, else `[routing] auto`); empty for Auto with none.
    pub named: &'a str,
    /// The routing group of that name, where there's one.
    pub group: Option<&'a crate::config::RoutingGroupCfg>,
}

/// Where new sessions on `account` (a schedule's `run.account`) start from, for one in `project`.
pub(crate) fn starts_from<'a>(cfg: &'a Config, account: &'a str, project: Option<&str>) -> StartsFrom<'a> {
    let account = account.trim();
    let auto = account.is_empty() || account == "auto";
    let named = if auto { crate::config::auto_group(cfg, project) } else { account };
    let group = (!named.is_empty()).then(|| cfg.routing.groups.iter().find(|g| g.name.trim() == named)).flatten();
    StartsFrom { auto, named, group }
}

/// The worktree a schedule runs in on this machine: its folder, when that's a worktree here, else,
/// for one your machines share, this machine's checkout of its repo (`Schedule::checkout`): the
/// main checkout, or a worktree on its branch, the one used last when there are several. One that
/// runs here alone goes by its folder alone, as it was made. None for one in no folder, or with no
/// checkout here.
pub fn place<'a>(s: &Schedule, board: &'a Board) -> Option<&'a crate::model::Lane> {
    let folder = s.run.folder.trim();
    if folder.is_empty() {
        return None;
    }
    worktree(board, folder).or_else(|| {
        let c = s.checkout.as_ref().filter(|_| s.runs_on.shared())?;
        board.lanes.iter().filter(|l| c.is(l)).max_by_key(|l| l.last_activity)
    })
}

/// The worktree a schedule's folder names: that worktree itself, never one that holds the folder
/// (`start::lane_at` falls back to that), which on a machine without it would be your home folder,
/// or a repo's checkout, and a run would start there instead.
pub fn worktree<'a>(board: &'a Board, folder: &str) -> Option<&'a crate::model::Lane> {
    let dir = crate::util::expand(folder);
    // Exact path match first without touching the filesystem; only fall back to canonicalizing
    // symlinks when the folder exists on disk and didn't match any lane verbatim.
    if let Some(lane) = board.lanes.iter().find(|l| std::path::Path::new(&l.path) == dir || std::path::Path::new(&l.id) == dir) {
        return Some(lane);
    }
    let Ok(want) = dunce::canonicalize(&dir) else { return None };
    board.lanes.iter().find(|l| dunce::canonicalize(&l.path).is_ok_and(|p| p == want))
}

/// When a schedule's watch looks next: `every` after its last look, or now when it hasn't.
pub fn next_check(every: &str, track: Option<&Track>) -> Option<i64> {
    let every = duration_ms(every)?.max(MIN_WATCH_MS);
    // Its first look is as soon as the scheduler has it: a look an `every` later would take what
    // happened meanwhile for what was there already, and never run for it.
    let track = track.filter(|t| t.armed_at > 0)?;
    Some(track.check.as_ref().map_or(track.armed_at, |c| c.at + every))
}

/// The next time a schedule's rule names after the last it ran (or was armed), which may have
/// passed if it's due now. None when it has no times, or they're over.
pub fn next_due(s: &Schedule, track: Option<&Track>, now: i64, zone: &dyn Zone) -> Option<i64> {
    let When::Time { rule } = &s.when else { return None };
    let parsed = rule::parse(rule).ok()?;
    // From the last it ran, else from when it was made: one added while Codealong was closed, its
    // time passing before the scheduler first had it, still runs then (or is noted as missed).
    // Never from before it was last resumed or said to run at other times, which its record goes
    // from once the scheduler next looks (`resumed`), and the Schedules view and `schedule edit`
    // say at once.
    let made = Some(s.created_at).filter(|&c| c > 0).or_else(|| track.map(|t| t.armed_at).filter(|&a| a > 0));
    let since = track.and_then(|t| t.last_due).or(made).unwrap_or(now).max(s.resumed_at.unwrap_or(0));
    rule::next_after(&parsed, since, s.created_at, zone)
}

/// When it runs, in words.
pub fn when_words(when: &When) -> String {
    match when {
        When::Time { rule } => rule::parse(rule).map(|r| rule::words(&r)).unwrap_or_else(|_| rule.trim().to_string()),
        When::Watch { command, every, mode } => {
            let what = match mode {
                WatchMode::Lines => "new lines",
                WatchMode::Value => "a change",
            };
            format!("When `{}` prints {what}, every {}", crate::util::one_line(command, 60), every.trim())
        }
        When::Event { event, repo, label, mine } => {
            let whose = if *mine { "a PR of yours" } else { "a PR" };
            let place = if repo.trim().is_empty() { String::new() } else { format!(" in {}", repo.trim()) };
            match event {
                Event::PrMerged => format!("When {whose} merges{place}"),
                Event::ChecksFailed => format!("When {whose}'s checks fail{place}"),
                Event::TodoReady if label.trim().is_empty() => "When a todo is ready".to_string(),
                Event::TodoReady => format!("When a todo labeled {} is ready", label.trim()),
                Event::Changes => "When something needs a look".to_string(),
            }
        }
        When::Fired => "When it's fired".to_string(),
        When::Spare { left, before } => format!("When its account has {left}% left, up to {} before it resets", before.trim()),
    }
}

/// What a schedule does, in a few words: "New session in web on claude-work", "Sends to “Fix
/// the header”".
pub fn does_words(s: &Schedule, board: &Board) -> String {
    does_words_with(s, None, board, |_| None)
}

/// `does_words`, following `resolved` (from `Item::thread` after a move or replacement) and asking
/// `archived_title` when a `To::Session` target isn't on the live `board`.
pub fn does_words_with(s: &Schedule, resolved: Option<&str>, board: &Board, archived_title: impl FnOnce(&str) -> Option<(String, bool)>) -> String {
    let run = &s.run;
    let place = || {
        let folder = run.folder.trim();
        let name = if folder.is_empty() { "a chat".to_string() } else { crate::util::file_name(&crate::util::expand(folder)) };
        let on = Some(run.account.trim()).filter(|a| !a.is_empty() && *a != "auto").unwrap_or("Auto");
        format!("in {name}{} on {on}", if run.worktree { ", a new worktree each time," } else { "" })
    };
    match run.to {
        To::New => format!("New session {}", place()),
        To::Thread => format!("Keeps one session going {}", place()),
        To::Session => {
            let key = resolved.filter(|k| !k.trim().is_empty()).unwrap_or_else(|| run.session.trim());
            match board.session(key) {
                Some((_, s)) if s.archived => format!("Sends to “{}” (archived)", s.title),
                Some((_, s)) => format!("Sends to “{}”", s.title),
                None => match archived_title(key) {
                    Some((title, true)) => format!("Sends to “{title}” (archived)"),
                    Some((title, false)) => format!("Sends to “{title}”"),
                    None => format!("Sends to a session that's gone, so a new one starts {}", place()),
                },
            }
        }
        // The board's bots, or the file's where the board was read without them (the command with
        // no server).
        To::Bot => match board.bots.iter().find(|b| b.bot.id == run.bot).map(|b| b.bot.name.clone()).or_else(|| crate::bots::load().ok()?.bots.into_iter().find(|b| b.id == run.bot).map(|b| b.name)) {
            Some(name) => format!("Wakes the bot “{name}”"),
            None => "Wakes a bot that's gone".to_string(),
        },
        To::Command => {
            let cmd = crate::util::one_line(&run.command, 60);
            let folder = run.folder.trim();
            if folder.is_empty() {
                format!("Runs `{cmd}`")
            } else {
                format!("Runs `{cmd}` in {}", crate::util::file_name(&crate::util::expand(folder)))
            }
        }
    }
}

/// A time on this Mac's clock, as the command prints it: `Tue 2026-10-21 9:00`.
pub fn clock_text(ms: i64, zone: &dyn Zone) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let c = zone.civil(ms);
    let wday = (crate::util::days_from_civil(c.year, c.month, c.day) + 4).rem_euclid(7) as usize;
    format!("{} {}-{:02}-{:02} {}", DAYS[wday], c.year, c.month, c.day, rule::clock(c.hour * 60 + c.minute))
}

/// Each schedule's own sessions on this machine's board, by its id: those its runs started, the one
/// it keeps going, each followed to where it moved, and the one a start waiting for its session
/// would take. Not a session it sends to, or sent to before it was told otherwise: that one was
/// there before it, and goes on being itself.
pub fn own_sessions(file: &File, runs: &Runs, board: &Board) -> BTreeMap<String, Vec<String>> {
    let here: std::collections::HashSet<&str> = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).map(|s| s.key.as_str()).collect();
    let origins = crate::origins::current();
    let moves = origins.move_index();
    let claimed = || runs.of.values().flat_map(|t| t.runs.iter().filter_map(|r| r.session.clone())).collect();
    let claimed: std::collections::HashSet<String> = if runs.of.values().any(|t| t.runs.iter().any(|r| r.pending.is_some())) { claimed() } else { Default::default() };
    file.schedules
        .iter()
        .filter(|s| matches!(s.run.to, To::New | To::Thread))
        .filter_map(|s| {
            let t = runs.of.get(&s.id)?;
            let noted = t.runs.iter().filter(|r| r.outcome == Outcome::Started).filter_map(|r| r.session.clone().or_else(|| runner::shown(board, r.pending.as_ref()?, &claimed)));
            let thread = t.thread.clone().filter(|_| s.run.to == To::Thread && t.follows.is_none());
            let mut keys: Vec<String> = noted.chain(thread).chain(t.started.clone()).map(|k| moves.moved_to(&k, |m| here.contains(m)).unwrap_or(k)).filter(|k| here.contains(k.as_str())).collect();
            keys.sort();
            keys.dedup();
            Some((s.id.clone(), keys))
        })
        .collect()
}

/// Whether this machine asks for a schedule's emblem while it has none. Not for a finished one, or
/// a paused one with no sessions here, which nothing shows it for. Of your machines that share
/// one, the one to run it next asks, so they don't each spend a drawing on it, and any with a
/// session of it, which that one may not be able to give it.
pub fn asks_emblem(item: &Item, own: &[String], board: &Board, cfg: &Config, now: i64, zone: &dyn Zone) -> bool {
    let s = &item.schedule;
    if item.finished.is_some() || !matches!(s.run.to, To::New | To::Thread) {
        return false;
    }
    !own.is_empty() || (!s.paused && (!s.runs_on.shared() || machines::line(s, &board.machines, machines::able(s, board, cfg, zone).is_ok(), now).first().is_some_and(|seat| seat.me)))
}

/// The schedules as the Schedules view shows them: one your machines share with where it runs,
/// and with their runs of it among its own.
pub fn items(file: &File, runs: &Runs, board: &Board, cfg: &Config, now: i64, zone: &dyn Zone) -> Vec<Item> {
    items_in(file, runs, board, &crate::archived::ArchivedIndex::default(), cfg, now, zone)
}

pub fn items_in(file: &File, runs: &Runs, board: &Board, archived: &crate::archived::ArchivedIndex, cfg: &Config, now: i64, zone: &dyn Zone) -> Vec<Item> {
    let origins = crate::origins::current();
    let moves = origins.move_index();
    file.schedules
        .iter()
        .map(|s| {
            let track = runs.of.get(&s.id);
            // Where it runs here, found once: it may read the disk (`worktree`).
            let lane = place(s, board);
            // Checked as it was when its times were said: a time once that has since run isn't a
            // problem, and a finished one has none, as nothing will run it.
            let held = s.command_ask.is_some();
            let finished = s.finished_at.or_else(|| spent(s, track, now, zone).filter(|_| !held));
            let saved = checked(s, cfg, finished.is_none().then(|| timed_at(s)), zone).err();
            // Whether its watch looks from this machine: what it last saw, and when it looks next,
            // are another's to say once that one looks.
            let mut looks_here = true;
            let (mut problem, mut here, runs_on_words) = match &s.runs_on {
                RunsOn::This => (saved.or_else(|| board_problem_at(s, board, archived, || lane)), None, None),
                // One this machine can't run, the others still do: it's said of this machine alone.
                RunsOn::Every => match machines::able_at(s, board, archived, cfg, zone, lane).err() {
                    Some(here) if saved.is_none() && !board.machines.others.is_empty() => (None, Some(here), Some("On every machine".to_string())),
                    here => (saved.or(here), None, Some("On every machine".to_string())),
                },
                RunsOn::One { .. } => {
                    let here = machines::able_at(s, board, archived, cfg, zone, lane).err();
                    let line = machines::line(s, &board.machines, here.is_none(), now);
                    let words = machines::words(s, &line, &board.machines);
                    looks_here = line.first().is_none_or(|seat| seat.me);
                    match line.is_empty() {
                        true => (here.or_else(|| Some("None of your machines can run it now.".to_string())), None, Some(words)),
                        false => (saved, here, Some(words)),
                    }
                }
            };
            // Nor has one whose commands wait for you, or that you turned down: that's what's said.
            if finished.is_some() || held {
                (problem, here) = (None, None);
            }
            let mut shown: Vec<RunRecord> = track.map(|t| t.runs.iter().rev().take(20).cloned().collect()).unwrap_or_default();
            if s.runs_on.shared() {
                shown.extend(machines::their_runs(&s.id, &board.machines));
                shown.sort_by(|a, b| b.at.cmp(&a.at));
                shown.truncate(20);
            }
            let next_at = match (&s.when, s.paused || held || finished.is_some()) {
                (_, true) => None,
                (When::Time { .. }, _) => next_due(s, track, now, zone),
                (When::Watch { every, .. }, _) => track.filter(|_| looks_here).and_then(|t| runner::next_watch(every, t)),
                (When::Spare { .. }, _) => spare::next_chance(s, track, cfg, board, now, zone),
                _ => None,
            };
            Item {
                schedule: s.clone(),
                when_words: s.orchestrates.as_ref().map_or_else(|| when_words(&s.when), orchestrate::when_words),
                problem,
                next_at,
                bot_paused: s.run.to == To::Bot && board.bots.iter().any(|b| b.bot.id == s.run.bot && (b.bot.paused || b.bot.archived_at.is_some())),
                thread: match s.run.to {
                    To::Thread => runner::target_in_index(board, archived, s, track, &moves),
                    To::Session => {
                        let session = s.run.session.trim();
                        runner::target_in_index(board, archived, s, track, &moves)
                            .filter(|k| k != session)
                            .or_else(|| track.filter(|t| t.follows.as_deref() == Some(session)).and_then(|t| t.thread.clone()))
                    }
                    _ => track.and_then(|t| t.thread.clone()),
                },
                queued: track.and_then(|t| t.queued.clone()),
                check: track.filter(|_| looks_here).and_then(|t| t.check.clone()),
                runs: shown,
                asked: runs.fired.iter().filter(|f| f.schedule == s.id).count(),
                runs_on_words,
                here,
                runs_in: lane.map(|l| l.path.clone()).filter(|p| std::path::Path::new(p) != crate::util::expand(s.run.folder.trim())),
                worktree: lane.map(|l| l.id.clone()),
                finished,
                asks: asks::shown(s, board),
                asks_on: asks::asks_on(s, runs, &moves, board),
                emblem: None,
            }
        })
        .collect()
}

/// When a schedule at times finished because its times are over (a `once <date>` time that ran,
/// was skipped or was missed): its last run's time, else that time's. None while one is still to
/// come, a run still waits for its session, or the scheduler hasn't had it yet.
pub fn spent(s: &Schedule, track: Option<&Track>, now: i64, zone: &dyn Zone) -> Option<i64> {
    let When::Time { rule } = &s.when else { return None };
    rule::parse(rule).ok()?;
    let track = track.filter(|t| t.armed_at > 0 && t.queued.is_none())?;
    if next_due(s, Some(track), now, zone).is_some() {
        return None;
    }
    track.runs.last().map(|r| r.at).or(track.last_due)
}

/// What on the board a schedule's event is for now: each PR merged, PR whose checks fail at its
/// commit, ready todo, or what an orchestrator keeps watch over that needs a look, by an id of its
/// own. `file` says which orchestrator keeps watch over what, and `seen` what it was told of
/// already (a PR's state is told again only once it moved). `team` is teammates' shared sessions,
/// for an orchestrator alone.
pub fn found_on(board: &Board, file: &File, s: &Schedule, team: &[TeamSessionSummary], since: i64, now: i64, seen: &[String]) -> Vec<Found> {
    let When::Event { event, repo, label, mine } = &s.when else { return Vec::new() };
    let repo = repo.trim();
    let in_repo = |slug: &str| repo.is_empty() || slug.eq_ignore_ascii_case(repo);
    match event {
        Event::PrMerged => board
            .prs
            .iter()
            .filter(|p| p.state == PrState::Merged && p.merged_at.is_some_and(|at| at > since) && in_repo(&p.repo_slug) && (!mine || p.mine))
            .map(|p| Found { id: format!("pr-merged:{}", p.key), title: format!("#{} {} merged in {}", p.number, p.title, p.repo_slug), url: p.url.clone(), text: String::new(), todo: None, ..Found::default() })
            .collect(),
        Event::ChecksFailed => board
            .prs
            .iter()
            .filter(|p| p.state.is_open() && p.checks.failed > 0 && in_repo(&p.repo_slug) && (!mine || p.mine))
            .map(|p| Found {
                id: format!("checks:{}@{}", p.key, p.head_oid.as_deref().unwrap_or(&p.head)),
                title: format!("#{} {} in {}: checks failing", p.number, p.title, p.repo_slug),
                url: p.url.clone(),
                text: if p.checks.failing.is_empty() { String::new() } else { format!("Failing: {}", p.checks.failing.join(", ")) },
                todo: None,
                ..Found::default()
            })
            .collect(),
        Event::TodoReady => board
            .todos
            .iter()
            .filter(|t| t.status == crate::todos::TodoStatus::Todo && crate::todos::is_ready(t, &board.todos))
            // A todo keeps its labels' ids; the schedule may name one by its name.
            .filter(|t| label.trim().is_empty() || t.labels.iter().any(|id| id.eq_ignore_ascii_case(label.trim()) || board.labels.iter().any(|l| &l.id == id && l.name.trim().eq_ignore_ascii_case(label.trim()))))
            .map(|t| Found { id: format!("todo:{}", t.id), title: t.title.clone(), url: String::new(), text: String::new(), todo: Some(t.id.clone()), ..Found::default() })
            .collect(),
        Event::Changes => orchestrate::found(board, file, s, team, now, seen),
    }
}

/// What a watch printed, in `WatchMode::Lines`: each line one thing. A line that's a JSON object
/// with an `id` is that thing (`title`, `url` and `text` too, where it has them); any other line
/// is itself, by its words.
pub fn found_in(output: &str) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for line in output.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let parsed = serde_json::from_str::<serde_json::Value>(line).ok().filter(|v| v.get("id").is_some_and(|id| !id.is_null()));
        let found = match parsed {
            Some(v) => {
                let text = |k: &str| v.get(k).map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).unwrap_or_default();
                let id = text("id");
                let title = Some(text("title")).filter(|t| !t.is_empty()).unwrap_or_else(|| id.clone());
                Found { id, title, url: text("url"), text: text("text"), todo: None, ..Found::default() }
            }
            None => Found { id: line_id(line), title: crate::util::one_line(line, 200), url: String::new(), text: line.to_string(), todo: None, ..Found::default() },
        };
        if !out.iter().any(|f| f.id == found.id) {
            out.push(found);
        }
    }
    out
}

/// A line's id: the line itself, or a hash of a long one.
fn line_id(line: &str) -> String {
    if line.len() <= 200 {
        return line.to_string();
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(line.as_bytes());
    format!("sha256:{}", digest.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>())
}

/// A change to the schedules, as the Schedules view, `codealong schedule` and the snapshot ask
/// for it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleOp"))]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum Op {
    /// Adds a schedule, or replaces the one with its id.
    Save { schedule: Schedule },
    Remove { id: String },
    /// Removes the one of this id this version can't read (unread.rs), and never one it can, though
    /// a copy made by hand may have the same id.
    RemoveUnread { id: String },
    Pause { id: String, paused: bool },
    /// Runs it now, as its time coming would, paused or not and past the day's limit.
    Run { id: String },
    /// Runs it now in a new session, for one that keeps a session going: the one it had is marked
    /// done once the new one starts (runner.rs `retire`, for an orchestrator).
    Fresh { id: String },
    /// Asks for a run, as a script does when something happened: `key` says what it's for, so
    /// it runs once for it however often it's fired.
    Fire {
        id: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        key: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        title: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        text: String,
    },
    /// Sends what waits for its session's turn to end into the session now (under its box, Send
    /// now), a schedule's or a bot's, by its id.
    SendWaiting { id: String },
    /// Drops what waits for its session's turn to end (under its box, Drop), noted in its runs.
    DropWaiting { id: String },
    /// Allows the shell commands an agent gave a schedule, or doesn't, by their ask's id
    /// (`Schedule::command_ask`): only Codealong's windows do (asks.rs `answer_in_panel`).
    Answer { ask: String, allow: bool },
    /// Has a bot keep watch over a project, or over All projects with none (`orchestrate_op`): the
    /// bot named (`bot`), which takes the watch over from the one that kept it and keeps no other,
    /// else the one that keeps watch now, resumed, else a new one made from the template
    /// (orchestrate.rs `bot`); the bot on the account and model given, where they're given. It
    /// takes its first look now.
    Orchestrate {
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        project: Option<String>,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        account: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        model: Option<String>,
        /// Lets it message sessions, or stops it; as it was when not given.
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        send: Option<bool>,
        /// Lets it start sessions, or stops it; as it was when not given.
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        start: Option<bool>,
        /// The bot that keeps watch: its id, `bot:<slug>`, slug or name. Without it, the one that
        /// keeps watch now, or one made for it.
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
        bot: Option<String>,
    },
}

/// The repo a schedule saved here is a checkout of, and whether it goes by its folder alone. A
/// folder picked now is what its worktree here is. One kept as it was keeps the repo it has,
/// refreshed only from a checkout of that same repo here (a branch it moved to), never from
/// another in that folder (a fork), so a save of something else on another machine doesn't send
/// its runs elsewhere; one saved before schedules said their repo is said now.
pub fn checkout_for(s: &Schedule, was: Option<&Schedule>, board: Option<&Board>) -> (Option<Checkout>, bool) {
    let folder = s.run.folder.trim();
    if folder.is_empty() {
        return (None, false);
    }
    let local = board.and_then(|b| worktree(b, folder));
    let here = || match local {
        Some(lane) => Checkout::of(lane).map_or((None, true), |c| (Some(c), false)),
        None => (None, false),
    };
    match was.filter(|w| w.run.folder.trim() == folder) {
        None => here(),
        Some(w) => match &w.checkout {
            Some(c) => match local.filter(|l| Checkout::of_repo(l, &c.repo)).and_then(Checkout::of) {
                Some(mine) => (Some(mine), false),
                None => (Some(c.clone()), false),
            },
            None if w.folder_only => (None, true),
            None => here(),
        },
    }
}

/// What `apply_op` came to, serialized in the exact untagged shape the Schedules view and
/// `codealong schedule --json` expect.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleOpResult"))]
#[serde(untagged)]
pub enum OpResult {
    /// `Op::Save` and `Op::Pause`.
    Schedule(Schedule),
    /// `Op::Remove` and `Op::RemoveUnread`.
    Removed { removed: String },
    /// `Op::Run`, `Op::Fresh` and `Op::Fire`.
    Fired(Fired),
    /// `Op::Orchestrate`.
    Orchestrated { schedule: Schedule, added: bool },
    /// `Op::SendWaiting` and `Op::DropWaiting`: what waited.
    Waiting(Queued),
}

/// Makes a change to the schedules. `by` is the session whose agent asked, none for you: a
/// schedule it adds is its own, and a shell command it gives one waits for you (asks.rs). `board`
/// says which worktree its folder is (`checkout_for`). What
/// the change came to, for its window or command to show.
pub fn apply_op(op: Op, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64, zone: &dyn Zone) -> Result<OpResult> {
    let _guard = crate::bots::home::schedule_edit(&support_dir(), &op)?;
    apply_locked(op, by, board, cfg, now, zone)
}

pub(crate) fn apply_locked(op: Op, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64, zone: &dyn Zone) -> Result<OpResult> {
    let found = |file: &File, id: &str| -> Result<String> {
        match file.find(id) {
            Some(s) => Ok(s.id.clone()),
            None => Err(file.missing(id)),
        }
    };
    // One to run now, which one whose commands wait for you isn't.
    let runs_now = |file: &File, id: &str| -> Result<String> {
        let id = found(file, id)?;
        match file.schedules.iter().find(|s| s.id == id).and_then(asks::held) {
            Some(why) => bail!("{why}"),
            None => Ok(id),
        }
    };
    let out = match op {
        Op::Save { schedule } => OpResult::Schedule(save_in(&support_dir(), schedule, by, board, cfg, now, zone)?),
        Op::Remove { id } if load()?.find(&id).is_none() => OpResult::Removed { removed: unread::remove_in(&support_dir(), &id, now)? },
        Op::RemoveUnread { id } => OpResult::Removed { removed: unread::remove_in(&support_dir(), &id, now)? },
        Op::Remove { id } => {
            let (removed, watch) = change(|file| {
                let id = found(file, &id)?;
                // Your other machines drop their copies of one they share.
                if file.schedules.iter().any(|s| s.id == id && s.runs_on.shared()) {
                    file.gone.push(codealong_peer::schedules::Gone { id: id.clone(), at: now });
                }
                let watch = file.schedules.iter().find(|s| s.id == id && s.run.to == To::Bot).and_then(|s| Some((s.run.bot.clone(), s.orchestrates.clone()?)));
                file.schedules.retain(|s| s.id != id);
                Ok((id, watch))
            })?;
            change_runs(|r| {
                r.of.remove(&removed);
                r.fired.retain(|f| f.schedule != removed);
                // A watch gone: what its bot's session said of it stays under its word.
                if let Some((bot, scope)) = &watch {
                    watched(r, bot, scope);
                }
            })?;
            OpResult::Removed { removed }
        }
        Op::Pause { id, paused } => {
            // Resuming notes where its times go on from before it's let run, so the scheduler,
            // reading between the two files, can't run a time that passed while it was paused;
            // `resumed_at` is the same time, so it isn't resumed again (runner.rs `Note::Resumed`).
            // One unpaused by a save goes by `resumed_at` alone.
            if !paused {
                let id = found(&load()?, &id)?;
                change_runs(|r| resumed(r.of.entry(id.clone()).or_default(), now))?;
            }
            let s = change(|file| {
                let id = found(file, &id)?;
                let s = file.schedules.iter_mut().find(|s| s.id == id).expect("found");
                if s.paused && !paused {
                    s.resumed_at = Some(now);
                }
                s.paused = paused;
                s.updated_at = now;
                Ok(s.clone())
            })?;
            OpResult::Schedule(s)
        }
        Op::Run { id } => {
            let id = runs_now(&load()?, &id)?;
            let asked = Fired { id: fired_id(), schedule: id, at: now, by_hand: true, ..Fired::default() };
            change_runs(|r| r.fired.push(asked.clone()))?;
            OpResult::Fired(asked)
        }
        Op::Fresh { id } => {
            let file = load()?;
            let id = found(&file, &id)?;
            // One that wakes a bot (an orchestrator's) starts the bot's afresh: the session is the bot's.
            match file.schedules.iter().find(|s| s.id == id && s.run.to == To::Bot) {
                Some(s) => match crate::bots::apply_locked(&support_dir(), crate::bots::Op::Fresh { id: s.run.bot.clone() }, None, board, cfg, now)? {
                    crate::bots::OpResult::Sent(asked) => OpResult::Fired(asked),
                    _ => unreachable!("Op::Fresh always yields OpResult::Sent"),
                },
                None => {
                    let id = runs_now(&file, &id)?;
                    let asked = Fired { id: fired_id(), schedule: id, at: now, by_hand: true, fresh: true, ..Fired::default() };
                    change_runs(|r| r.fired.push(asked.clone()))?;
                    OpResult::Fired(asked)
                }
            }
        }
        Op::Fire { id, key, title, text } => {
            let id = runs_now(&load()?, &id)?;
            let key = key.trim().to_string();
            let asked = Fired { id: fired_id(), schedule: id.clone(), at: now, key: key.clone(), title: title.trim().to_string(), text: text.trim().to_string(), by_hand: false, ..Fired::default() };
            let ran = change_runs(|r| {
                let ran = !key.is_empty() && (r.of.get(&id).is_some_and(|t| t.seen.contains(&key)) || r.fired.iter().any(|f| f.schedule == id && f.key == key));
                if !ran {
                    r.fired.push(asked.clone());
                }
                ran
            })?;
            if ran {
                bail!("It has run for {key} already, or is about to.");
            }
            OpResult::Fired(asked)
        }
        Op::SendWaiting { id } => waiting(&id, true, now)?,
        Op::DropWaiting { id } => waiting(&id, false, now)?,
        Op::Answer { .. } => bail!("A schedule's commands are allowed or denied in Codealong."),
        Op::Orchestrate { project, account, model, send, start, bot } => orchestrate_in(&support_dir(), Watch { project, account, model, send, start, bot }, by, board, cfg, now, zone)?,
    };
    runner::poke();
    Ok(out)
}

/// What `Op::Orchestrate` asks: what to keep watch over, which bot keeps it, and what that bot
/// starts on and may do, where they're given.
#[derive(Default)]
struct Watch {
    project: Option<String>,
    account: String,
    model: Option<String>,
    send: Option<bool>,
    start: Option<bool>,
    bot: Option<String>,
}

/// `Op::Orchestrate`, under `support`: the scope's schedule (one to a project, and one for All
/// projects) wakes the bot named, which takes it over with the runs it had and what it has seen, a
/// name it had as an orchestrator's becoming the watch's (orchestrate.rs `watch_name`), and that
/// bot keeps no other watch; with no bot named it wakes the one it did, resumed, or one made from
/// the template. The bot gets the account, model and leave given, and the watch takes its first
/// look now, unless the bot's schedules are paused. The watch and its bot are both checked before
/// either is saved, so one turned down leaves the watch as it was. `by` is the session whose agent
/// asked, from the command: never one that lets a bot's messages go as yours (`bots::lets_wake`).
/// Never an agent's own, though an agent may ask for it: what it starts is yours.
fn orchestrate_in(support: &std::path::Path, w: Watch, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64, zone: &dyn Zone) -> Result<OpResult> {
    // As Settings › Projects spells it, so it's listed under that project.
    let scope = orchestrate::Orchestrates::of(orchestrate::spelled(cfg, w.project.as_deref()).as_deref());
    let bots = crate::bots::load_in(support)?;
    let named = match w.bot.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        Some(name) => Some(bots.find(name).cloned().ok_or_else(|| anyhow!("There's no bot named {name}. `codealong bot list` lists them."))?),
        None => None,
    };
    // What's asked of who keeps watch: the account it starts on and what it may do, and, made or
    // started as an orchestrator, its schedules wake it again. Checked, not saved.
    let fit = |had: &crate::bots::Bot, resume: bool| -> Result<crate::bots::Bot> {
        crate::bots::available(had)?;
        let mut b = had.clone();
        b.paused &= !resume;
        if !w.account.trim().is_empty() {
            b.account = w.account.trim().to_string();
        }
        if let Some(m) = w.model.clone().filter(|m| !m.trim().is_empty()) {
            b.model = Some(m);
        }
        b.may.send = w.send.unwrap_or(b.may.send);
        b.may.start = w.start.unwrap_or(b.may.start);
        if by.is_some() && crate::bots::lets_wake(Some(had), &b) {
            bail!("Only your user can let {}'s messages go as theirs: letting it message sessions again would, as it may wake them. They can in its settings, or in their own terminal. Nothing was changed.", b.name);
        }
        crate::bots::check(&b, cfg).map_err(|e| anyhow!(e))?;
        Ok(b)
    };
    let file = load_in(support)?;
    // Its runs are noted as it's moved: a runs file that can't be read is said before anything
    // changes, so a move never leaves a bot with neither watch.
    load_runs_in(support)?;
    // With no bot named, one is made to keep it (`made`), saved only once nothing below turns the
    // watch down, so a watch refused leaves no bot behind without one.
    let (watch, keeper, added, made) = match (orchestrate::find(&file, &scope).cloned(), &named) {
        (Some(mut s), _) => {
            s.paused = false;
            if let Some(b) = named.as_ref().filter(|b| s.run.to != To::Bot || s.run.bot != b.id) {
                if s.name == orchestrate::name(&scope) {
                    s.name = orchestrate::watch_name(&scope);
                }
                (s.run.to, s.run.bot) = (To::Bot, b.id.clone());
            }
            let keeper = match bots.bots.iter().find(|b| s.run.to == To::Bot && b.id == s.run.bot) {
                Some(had) => Some((had.clone(), fit(had, named.is_none())?)),
                None => None,
            };
            (s, keeper, false, None)
        }
        (None, Some(b)) => (orchestrate::schedule(scope.clone(), &b.id), Some((b.clone(), fit(b, false)?)), true, None),
        (None, None) => {
            let may = crate::bots::May { send: w.send.unwrap_or(false), start: w.start.unwrap_or(false), wake: false };
            let made = orchestrate::bot(&scope, &w.account, w.model.clone(), may, &bots);
            crate::bots::check(&made, cfg).map_err(|e| anyhow!(e))?;
            // Its id now, kept as it's saved (bots.rs `save_in`), so its watch can name it.
            let made = crate::bots::Bot { id: crate::bots::unused_id(&bots, crate::bots::new_id), ..made };
            (orchestrate::schedule(scope.clone(), &made.id), None, true, Some(made))
        }
    };
    check(&watch, cfg, now, zone).map_err(|e| anyhow!(e))?;
    // A bot keeps watch over one thing: what else it kept watch over, it stops.
    let others = |o: &Schedule| named.is_some() && o.id != watch.id && o.orchestrates.is_some() && o.run.to == To::Bot && o.run.bot == watch.run.bot;
    let gone: Vec<&Schedule> = file.schedules.iter().filter(|o| others(o)).collect();
    // Named as another schedule is, it wouldn't save: said before anything goes.
    if let Some(o) = file.schedules.iter().find(|o| o.id != watch.id && !gone.iter().any(|g| g.id == o.id) && o.name.eq_ignore_ascii_case(&watch.name)) {
        bail!("There's a schedule named {} already.", o.name);
    }
    // Who kept watch over this before, and what this bot kept watch over: their sessions' words
    // of it stay under its word (`watched`).
    let before = file.schedules.iter().find(|s| s.id == watch.id).filter(|s| s.run.to == To::Bot && s.run.bot != watch.run.bot).map(|s| s.run.bot.clone());
    let left: Vec<(String, orchestrate::Orchestrates)> = gone.iter().filter_map(|o| Some((o.run.bot.clone(), o.orchestrates.clone()?))).chain(before.map(|b| (b, scope.clone()))).collect();
    let gone: Vec<String> = gone.into_iter().map(|o| o.id.clone()).collect();
    // What the bots it leaves watched is noted before the watch changes hands, so a runs file that
    // can't be written stops the move, a first watch too, before anything changes: no session's
    // word of it left unnoted, nor a watch saved without the settings asked of its bot.
    change_runs_in(support, |r| {
        for (bot, over) in &left {
            watched(r, bot, over);
        }
    })?;
    let made = match made {
        Some(b) => Some(crate::bots::save_in(support, b, None, cfg, now)?.id),
        None => None,
    };
    // What it stops watching goes as its new watch is saved, in one change.
    let was = file.schedules.iter().find(|s| s.id == watch.id);
    let saved = if was != Some(&watch) || !gone.is_empty() { save_replacing_in(support, watch, &gone, None, board, cfg, now, zone) } else { Ok(watch) };
    let schedule = match saved {
        Ok(s) => s,
        Err(e) => {
            // The bot made for it goes with it. Where that can't be done either, it's left, and
            // what stopped the watch is what's said.
            if let Some(id) = &made {
                let _ = crate::bots::change_in(support, |f| {
                    f.bots.retain(|b| &b.id != id);
                    Ok(())
                });
            }
            return Err(e);
        }
    };
    // The bot that keeps it is noted once it does (and as each look reaches it, bots/run.rs
    // `post_from`); the runs of what it stopped watching go, which the scheduler does itself where
    // this can't (`outlived`).
    change_runs_in(support, |r| {
        watched(r, &schedule.run.bot, &scope);
        r.of.retain(|id, _| !gone.contains(id));
        r.fired.retain(|f| !gone.contains(&f.schedule));
    })?;
    if let Some((_, b)) = keeper.filter(|(had, b)| had != b) {
        crate::bots::save_in(support, b, None, cfg, now)?;
    }
    // Its first look, as `Op::Run` asks one.
    if !crate::bots::load_in(support)?.bots.iter().any(|b| b.id == schedule.run.bot && b.paused) {
        let asked = Fired { id: fired_id(), schedule: schedule.id.clone(), at: now, by_hand: true, ..Fired::default() };
        change_runs_in(support, |r| r.fired.push(asked))?;
    }
    Ok(OpResult::Orchestrated { schedule, added })
}

/// What waits for a schedule's or a bot's session, sent into it now (`send`, `Op::SendWaiting`) or
/// dropped and noted in its runs (`Op::DropWaiting`): what that was.
fn waiting(id: &str, send: bool, now: i64) -> Result<OpResult> {
    // A bot's waits on its own track, among the scheduler's list (`load_all`).
    let all = load_all()?;
    let Some(s) = all.schedules.iter().find(|s| !id.trim().is_empty() && s.id == id.trim()) else { bail!("There's no schedule or bot named {id}.") };
    let waited = change_runs(|r| {
        let t = r.of.get_mut(&s.id)?;
        if send {
            let q = t.queued.as_mut()?;
            q.now = true;
            return Some(q.clone());
        }
        let q = t.queued.take()?;
        let why = if q.why.len() == 1 { q.why[0].clone() } else { format!("{} runs that waited", q.why.len().max(q.messages.len())) };
        note_run(t, RunRecord { at: now, why, outcome: Outcome::Skipped, said: "Dropped from under its session's box.".into(), ..RunRecord::default() });
        Some(q)
    })?;
    match waited {
        Some(q) => Ok(OpResult::Waiting(q)),
        None => bail!("Nothing waits for {}'s session now.", s.name.trim()),
    }
}

/// Saves a schedule under `support`. When editing an existing schedule to `To::Command`, commits
/// `schedules.json` first (so a failed schedule write never erases an existing queued prompt) and
/// then performs best-effort immediate cleanup of any stale queued prompt in `schedule-runs.json`
/// tied to `saved.updated_at`; if that secondary cleanup fails, the error is logged rather than
/// failing the already-committed save because the scheduler (`Note::ClearQueue` and
/// `deliver_queued`) recovers automatically from the committed schedule state.
pub(crate) fn save_in(support: &std::path::Path, schedule: Schedule, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64, zone: &dyn Zone) -> Result<Schedule> {
    save_replacing_in(support, schedule, &[], by, board, cfg, now, zone)
}

/// Saves a schedule as `save_in` does, taking out the schedules `gone` names in the same change:
/// both happen, or neither does.
#[allow(clippy::too_many_arguments)]
fn save_replacing_in(support: &std::path::Path, mut schedule: Schedule, gone: &[String], by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64, zone: &dyn Zone) -> Result<Schedule> {
    schedule.name = schedule.name.trim().to_string();
    // The bot it wakes, by its id, however it was named (`bot:security`, its name).
    if schedule.run.to == To::Bot {
        let bots = crate::bots::load_in(support)?;
        match bots.find(&schedule.run.bot) {
            Some(b) => schedule.run.bot = b.id.clone(),
            None if schedule.run.bot.trim().is_empty() => bail!("Pick the bot it wakes."),
            None => bail!("There's no bot named {}. `codealong bot list` lists them.", schedule.run.bot.trim()),
        }
    } else {
        schedule.run.bot.clear();
    }
    let (saved, was_existing) = change_in(support, |file| {
        if let Some(u) = file.unread.iter().find(|u| !schedule.id.is_empty() && u.id.as_deref() == Some(schedule.id.as_str())) {
            bail!("{}", u.refusal());
        }
        file.schedules.retain(|o| !gone.contains(&o.id));
        let old = file.schedules.iter().position(|s| !schedule.id.is_empty() && s.id == schedule.id);
        let unread_named = file.unread.iter().any(|u| u.id.as_deref() != Some(schedule.id.as_str()) && u.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&schedule.name)));
        if unread_named || file.schedules.iter().any(|s| s.id != schedule.id && s.name.eq_ignore_ascii_case(&schedule.name)) {
            bail!("There's a schedule named {} already.", schedule.name);
        }
        if let Some(why) = orchestrate::clash(file, &schedule) {
            bail!("{why}");
        }
        match old.map(|i| &file.schedules[i]) {
            Some(was) => {
                schedule.created_at = was.created_at;
                schedule.created_by = was.created_by.clone();
                let resumed = was.paused && !schedule.paused;
                schedule.resumed_at = if resumed || starts_afresh(was, &schedule) { Some(now) } else { was.resumed_at };
                schedule.finished_at = kept_finished(was, &schedule);
                // Made this machine's alone: the other machines drop their copies.
                if was.runs_on.shared() && !schedule.runs_on.shared() {
                    file.gone.push(codealong_peer::schedules::Gone { id: schedule.id.clone(), at: now });
                }
            }
            None => {
                if schedule.id.is_empty() {
                    schedule.id = new_id();
                }
                schedule.created_at = now;
                schedule.created_by = by.map(str::to_string);
                schedule.finished_at = None;
            }
        }
        schedule.updated_at = now;
        // Who saves it says whether its shell commands wait for you, whatever was sent.
        schedule.command_ask = asks::on_save(old.map(|i| &file.schedules[i]), &schedule, by, now)?;
        (schedule.checkout, schedule.folder_only) = checkout_for(&schedule, old.map(|i| &file.schedules[i]), board);
        // A time that's the same as it was isn't checked again: one whose `once` time has run
        // can still be renamed, told something else, paused and resumed.
        let same = old.is_some_and(|i| file.schedules[i].when == schedule.when);
        if let Err(why) = checked(&schedule, cfg, (!same).then_some(now), zone) {
            bail!("{why}");
        }
        if schedule.runs_on.shared() {
            file.gone.retain(|g| g.id != schedule.id);
        }
        match old {
            Some(i) => file.schedules[i] = schedule.clone(),
            None => file.schedules.push(schedule.clone()),
        }
        Ok((schedule, old.is_some()))
    })?;
    if was_existing && saved.run.to == To::Command {
        let cleaned = looks::change(support, |r| {
            if r.of.get(&saved.id).and_then(|t| t.queued.as_ref()).is_none() {
                return false;
            }
            let still_cmd = load_in(support).ok().and_then(|f| f.schedules.into_iter().find(|s| s.id == saved.id)).is_some_and(|s| s.run.to == To::Command && s.updated_at == saved.updated_at);
            if !still_cmd {
                return false;
            }
            let Some(t) = r.of.get_mut(&saved.id) else { return false };
            if t.queued.as_ref().is_some_and(|q| q.at <= saved.updated_at) {
                t.queued = None;
                return true;
            }
            false
        });
        if let Err(e) = cleaned {
            eprintln!("codealong: saved schedule {} as command, but couldn't clear its old queued prompt yet (will clear on next tick): {e:#}", saved.id);
        }
    }
    Ok(saved)
}

/// When a schedule's times were last said: as it was made, told to run at other times, or resumed.
/// Its time is checked as of then (`check`), not as of its latest change, which a rename after its
/// `once` time ran would have put past it.
pub fn timed_at(s: &Schedule) -> i64 {
    s.resumed_at.unwrap_or(0).max(s.created_at)
}

/// Whether a run of `ran` (the schedule as its run read it) finishes the schedule as it is `now`:
/// one that runs once and hasn't finished, not told meanwhile to run at other times or on
/// something else, which a run of the old trigger doesn't use up.
pub fn finishes(ran: &Schedule, now: &Schedule) -> bool {
    now.id == ran.id && now.once && now.finished_at.is_none() && !starts_afresh(ran, now)
}

/// When a schedule saved as `now` where it was `was` finished: finished is the scheduler's to say,
/// whatever a window that read it before sends, so it stays finished until it's told to run at
/// other times or on something else, or more than once.
pub fn kept_finished(was: &Schedule, now: &Schedule) -> Option<i64> {
    if starts_afresh(was, now) || !now.once {
        return None;
    }
    was.finished_at
}

/// Whether a schedule saved as `now` where it was `was` goes on as one just made would, as it
/// does once resumed (`resumed`): another time from now, not one that passed under the old (8:00
/// changed to 7:00 at 7:30 isn't a 7:00 missed), and only what happens on the board or what a
/// watch prints from now on, not what's there already, which the old event or command didn't
/// cover, nor the old worktree, where a command such as `gh issue list` looked at another repo.
/// How often a watch looks changes nothing of what it saw.
pub fn starts_afresh(was: &Schedule, now: &Schedule) -> bool {
    match (&was.when, &now.when) {
        (When::Watch { command: a, mode: ma, .. }, When::Watch { command: b, mode: mb, .. }) => a.trim() != b.trim() || ma != mb || was.run.folder.trim() != now.run.folder.trim(),
        (When::Time { rule: a }, When::Time { rule: b }) => a.trim() != b.trim(),
        (a, b) => a != b,
    }
}

/// A schedule resumed, or said to run otherwise (`starts_afresh`): what passed while it was paused
/// isn't run, though Codealong was closed meanwhile and never saw it pass. Its times go on from
/// now, it's armed again (what's on the board now isn't new), and its watch looks as soon as it's
/// armed, a look that only notes what's there: the last check was the old one's, whose time to
/// look again and failures would put that look off and take what came meanwhile for what was
/// there. A time it took a run of since (a resume on another machine heard late) stays run; one
/// it let pass, on a copy still paused here, runs.
pub fn resumed(t: &mut Track, now: i64) {
    t.last_due = Some(t.took.map_or(now, |d| d.max(now)));
    t.armed_at = 0;
    t.seeded = false;
    t.check = None;
    t.reset_at = Some(now);
}

/// A schedule's time as the Schedules view previews it while it's written: in words, and its
/// next few times; or why it can't be read.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleTimes"))]
#[serde(default, rename_all = "camelCase")]
pub struct Times {
    pub words: String,
    pub next: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub problem: Option<String>,
}

pub fn times(text: &str, now: i64, zone: &dyn Zone) -> Times {
    match rule::parse_checked(text) {
        Ok(r) => {
            let mut next = Vec::new();
            let mut at = now;
            while next.len() < 3 {
                match rule::next_after(&r, at, now, zone) {
                    Some(t) => {
                        next.push(t);
                        at = t;
                    }
                    None => break,
                }
            }
            let problem = next.is_empty().then(|| "That time has passed.".to_string());
            Times { words: rule::words(&r), next, problem }
        }
        Err(why) => Times { problem: Some(why), ..Times::default() },
    }
}

/// What tells you that what waited for a session was dropped after a day (`RunRecord::dropped`):
/// a notice for each schedule or bot whose latest run was one, under two days old, until it runs
/// again. `file` is the scheduler's list, the bots among it (`load_all`).
pub fn dropped_notices(file: &File, runs: &Runs, now: i64) -> Vec<crate::model::Notice> {
    file.schedules
        .iter()
        .filter_map(|s| {
            let r = runs.of.get(&s.id)?.runs.last().filter(|r| r.dropped && now - r.at < 2 * crate::util::DAY_MS)?;
            let who = if s.bot.is_some() { format!("The bot “{}”", s.name.trim()) } else { format!("The schedule “{}”", s.name.trim()) };
            Some(crate::model::Notice { key: format!("dropped:{}", s.id), title: "A run was dropped".into(), text: format!("{who}: {} What it was is in its runs.", r.said), ..Default::default() })
        })
        .collect()
}

/// What tells you that a schedule's or a bot's latest run failed (`Outcome::Failed`, not dropped,
/// under two days old), so a missed follow-up or broken command isn't silent until you open
/// Schedules. Clears once a later run succeeds/skips or after two days.
pub fn failed_run_notices(file: &File, runs: &Runs, now: i64) -> Vec<crate::model::Notice> {
    file.schedules
        .iter()
        .filter(|s| !s.bot_archived)
        .filter_map(|s| {
            let r = runs.of.get(&s.id)?.runs.last().filter(|r| r.outcome == Outcome::Failed && !r.dropped && now - r.at < 2 * crate::util::DAY_MS)?;
            let (title, who) = if s.bot.is_some() {
                ("A bot's run failed", format!("The bot “{}”", s.name.trim()))
            } else {
                ("A schedule's run failed", format!("The schedule “{}”", s.name.trim()))
            };
            let why = if r.said.trim().is_empty() { "It couldn't run." } else { r.said.trim() };
            Some(crate::model::Notice { key: format!("failed:{}", s.id), title: title.into(), text: format!("{who}: {why}"), ..Default::default() })
        })
        .collect()
}

/// How long a watch fails before you're told: an outage of a few minutes puts itself right.
const FAILING_MS: i64 = 3_600_000;

/// What tells you that a schedule's watch keeps failing, so nothing it's for would run it: a notice
/// for each whose looks have all failed for an hour (two at least, so one that looks once a day has
/// failed twice), until one works, or it's paused or has finished, or the bot it wakes is paused or
/// archived, when a look that worked would run nothing.
pub fn failing_notices(items: &[Item], now: i64, zone: &dyn Zone) -> Vec<crate::model::Notice> {
    items
        .iter()
        .filter(|i| !i.schedule.paused && i.schedule.command_ask.is_none() && !i.bot_paused && i.finished.is_none() && matches!(i.schedule.when, When::Watch { .. }))
        .filter_map(|i| {
            let c = i.check.as_ref().filter(|c| !c.ok)?;
            let since = c.since.filter(|since| c.at - since >= FAILING_MS)?;
            let from = crate::snoozewhen::words_at(since, now, zone);
            Some(crate::model::Notice {
                key: format!("failing:{}", i.schedule.id),
                title: "A schedule's watch keeps failing".into(),
                text: format!("“{}” hasn't been able to look since {from}: {}", i.schedule.name.trim(), c.said),
                ..Default::default()
            })
        })
        .collect()
}

/// Whether a session is busy: at work, or waiting on you for anything. A session kept going isn't
/// taken over from meanwhile, so nothing it asked you is put away unanswered (runner.rs `step`),
/// and a new run isn't started beside one (`Overlap::Skip`).
pub fn busy(board: &Board, key: &str) -> bool {
    board.session(key).is_some_and(|(_, s)| s.live && (s.status == Status::Working || s.status == Status::Needs))
}

/// Whether a session holds a schedule's run back (runner.rs `can_take`, `step`): while its turn goes
/// on, or while it waits on you at a prompt (a call to allow, a question asked through its harness,
/// a form, a command waiting on input, which nothing is typed into meanwhile, send.rs
/// `ensure_not_waiting`) or says it's at work and has stopped moving. A reply that reads as asking
/// you something (Jev's read, an agent's tag) holds nothing, nor does a helper's start screen: its
/// turn has ended, and the run goes, as what you'd type would. Nor does another session's message
/// held for your OK where that's all it waits on (`board::holds_only_a_message`) and the run
/// `passes` it (`takes_past_a_held_message`): the run goes in past it, which stays held for you
/// (asked 2026-12-05). Where it can't, the run waits for your answer. Nor does what its turn left
/// running in the background (`turn_over`): one hung there would otherwise hold all that's sent to a
/// bot for a day, and then have it dropped.
pub fn holds_runs(board: &Board, key: &str, passes: impl Fn(&crate::model::Session) -> bool) -> bool {
    holds_runs_in(board, &crate::archived::ArchivedIndex::default(), key, passes)
}

pub(crate) fn holds_runs_in(board: &Board, archived: &crate::archived::ArchivedIndex, key: &str, passes: impl Fn(&crate::model::Session) -> bool) -> bool {
    use crate::model::Need;
    target::find(board, archived, key).is_some_and(|(_, s)| {
        s.live
            && match s.status {
                Status::Working => !turn_over(s),
                Status::Needs => match s.need() {
                    Some(Need::Reply | Need::Start) => false,
                    _ if crate::board::only_schedule_asks(s) => false,
                    Some(Need::Stuck) => !turn_over(s),
                    Some(Need::Message) if crate::board::holds_only_a_message(s) => !passes(s),
                    _ => true,
                },
                _ => false,
            }
    })
}

/// Whether a session shown at work, or stuck, is only waiting on what its turn left running
/// (`Session::left_running`): what's sent starts a turn there at once, as what you'd type does
/// (harness.rs `steerable`), and what it left goes on beside it. Not one Codealong runs whose adapter
/// is in a turn all the same, behind which it would only queue (`acp::taking_turn`).
fn turn_over(s: &crate::model::Session) -> bool {
    s.left_running() && !crate::acp::taking_turn(s)
}

/// Whether a run sending `text` goes into `session` past a message it holds for your OK, as
/// runner.rs `act` sends it (send.rs `send_run`; yours and Codealong's claim the session's class,
/// `Message::new_with_origins`). Not a command of yours for its shell, which only typing runs
/// there (send.rs `shell_routes`): that waits for your answer, as before.
pub fn takes_past_a_held_message(cfg: &crate::config::Config, session: &crate::model::Session, text: &str) -> bool {
    let adapter = crate::harness::adapter(session.harness);
    !crate::send::shell_command(text) && crate::harness::account_of(cfg, session).is_some_and(|a| crate::send::past_held_routes(adapter, &a, session, true).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Checks, Merge, PrItem};
    use crate::start::Place;

    pub(super) fn pr(key: &str, state: PrState, merged_at: Option<i64>) -> PrItem {
        let (slug, number) = key.split_once('#').unwrap();
        PrItem {
            key: key.into(),
            repo_slug: slug.into(),
            repo: "web".into(),
            project: "Acme".into(),
            number: number.parse().unwrap(),
            title: "Add teams".into(),
            url: format!("https://github.com/{slug}/pull/{number}"),
            state,
            author: Some("ana".into()),
            mine: false,
            review_requested: false,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None, snoozed_wake: None,
            nudge: false,
            nudge_by_default: false,
            watched: false,
            review_first: false,
            waits_to_merge: false,
            taken_over: false,
            primary: None,
            primary_by: None,
            head: "teams".into(),
            base: Some("main".into()),
            checks: Checks::default(),
            merge: Merge::Unknown,
            additions: 1,
            deletions: 0,
            changed_files: 1,
            created_at: 0,
            updated_at: 0,
            merged_at,
            closed_at: None,
            lanes: Vec::new(),
            sessions: Vec::new(),
            head_oid: None,
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            deploy: None,
            shared_review: Default::default(),
        }
    }

    #[test]
    fn reads_what_a_watch_printed() {
        let found = found_in("deploy 41 done\n\n{\"id\": 42, \"title\": \"Deploy 42\", \"url\": \"https://example.com/42\"}\ndeploy 41 done\n{\"title\": \"no id\"}\n");
        let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["deploy 41 done", "42", "{\"title\": \"no id\"}"]);
        assert_eq!(found[1].title, "Deploy 42");
        assert_eq!(found[1].url, "https://example.com/42");
        let long = "x".repeat(300);
        assert!(found_in(&long)[0].id.starts_with("sha256:"));
    }

    #[test]
    fn finds_what_an_event_is_for() {
        let mut board = Board::default();
        board.prs = vec![pr("acme/web#1", PrState::Merged, Some(50)), pr("acme/web#2", PrState::Merged, Some(200)), pr("acme/api#3", PrState::Merged, Some(300)), pr("acme/web#4", PrState::Open, None)];
        board.prs[3].checks.failed = 1;
        board.prs[3].head_oid = Some("abc".into());
        let on = |when: When| Schedule { when, ..Schedule::default() };
        let file = File::default();
        let merged = on(When::Event { event: Event::PrMerged, repo: "acme/web".into(), label: String::new(), mine: false });
        let ids: Vec<String> = found_on(&board, &file, &merged, &[], 100, 0, &[]).into_iter().map(|f| f.id).collect();
        assert_eq!(ids, ["pr-merged:acme/web#2"]);
        let failing = on(When::Event { event: Event::ChecksFailed, repo: String::new(), label: String::new(), mine: false });
        assert_eq!(found_on(&board, &file, &failing, &[], 0, 0, &[])[0].id, "checks:acme/web#4@abc");
        let mine = on(When::Event { event: Event::ChecksFailed, repo: String::new(), label: String::new(), mine: true });
        assert!(found_on(&board, &file, &mine, &[], 0, 0, &[]).is_empty());
    }

    #[test]
    fn keeps_the_latest_runs_and_ids() {
        let mut t = Track::default();
        for i in 0..40 {
            note_run(&mut t, RunRecord { at: i, ..Default::default() });
        }
        assert_eq!(t.runs.len(), KEEP_RUNS);
        assert_eq!(t.runs[0].at, 10);
        note_seen(&mut t, (0..KEEP_SEEN + 5).map(|i| i.to_string()));
        note_seen(&mut t, ["7".to_string()]);
        assert_eq!(t.seen.len(), KEEP_SEEN);
        assert_eq!(t.seen[0], "5");
    }

    #[test]
    fn times_skipped_for_the_same_reason_are_one_record() {
        let skip = |at: i64, said: &str| RunRecord { at, due: Some(at - 1), why: format!("at {at}"), outcome: Outcome::Skipped, said: said.into(), ..RunRecord::default() };
        let nothing = "Its check printed nothing.";
        let mut t = Track::default();
        note_run(&mut t, RunRecord { at: 1, outcome: Outcome::Sent, ..RunRecord::default() });
        for at in 2..200 {
            note_run(&mut t, skip(at, nothing));
        }
        assert_eq!(t.runs.len(), 2, "the run that went is still there");
        assert_eq!(t.runs[1], RunRecord { times: Some(198), since: Some(2), ..skip(199, nothing) }, "the latest's, whose time its check is told");
        // Another reason, and a run that went, each start anew.
        note_run(&mut t, skip(200, "Its check failed: no network"));
        note_run(&mut t, skip(201, nothing));
        note_run(&mut t, RunRecord { at: 202, outcome: Outcome::Sent, ..RunRecord::default() });
        note_run(&mut t, skip(203, nothing));
        assert_eq!(t.runs.iter().map(|r| (r.at, r.times)).collect::<Vec<_>>(), [(1, None), (199, Some(198)), (200, None), (201, None), (202, None), (203, None)]);
        // What a watch found is a thing of its own each time, though it's skipped for the same reason.
        let found = |at: i64| RunRecord { due: None, ..skip(at, "The bot “Scout” is paused.") };
        note_run(&mut t, found(204));
        note_run(&mut t, found(205));
        assert_eq!(t.runs.len(), 8);
        // Those noted one by one before this are one from the next run on.
        let mut before = Track { runs: (1..=30).map(|at| skip(at, nothing)).collect(), ..Track::default() };
        note_run(&mut before, skip(31, nothing));
        assert_eq!(before.runs, [RunRecord { times: Some(31), since: Some(1), ..skip(31, nothing) }]);
    }

    #[test]
    fn never_forgets_what_it_was_given() {
        let mut t = Track::default();
        let lines: Vec<String> = (0..KEEP_SEEN + 1).map(|i| format!("line {i}")).collect();
        note_seen(&mut t, lines.clone());
        note_seen(&mut t, lines.clone());
        assert!(lines.iter().all(|l| t.seen.contains(l)));
        // Fewer later: the oldest that aren't given go.
        note_seen(&mut t, ["new".to_string()]);
        assert_eq!(t.seen.len(), KEEP_SEEN);
        assert!(t.seen.contains(&"new".to_string()));
    }

    #[test]
    fn a_time_before_it_was_armed_still_runs() {
        let z = rule::tests::Fake::utc();
        let made = rule::tests::ms(&z, 2026, 10, 20, 8, 0);
        let s = Schedule { created_at: made, when: When::Time { rule: "once 2026-10-20 9:00".into() }, ..Default::default() };
        // Codealong opened at 9:30: the scheduler armed it then.
        let armed = rule::tests::ms(&z, 2026, 10, 20, 9, 30);
        let track = Track { armed_at: armed, ..Track::default() };
        assert_eq!(next_due(&s, Some(&track), armed, &z), Some(rule::tests::ms(&z, 2026, 10, 20, 9, 0)));
    }

    #[test]
    fn resuming_skips_what_passed_while_paused() {
        let mut t = Track { armed_at: 5, last_due: Some(10), seeded: true, check: Some(Check { at: 400, ok: false, failures: 3, ..Check::default() }), ..Track::default() };
        resumed(&mut t, 500);
        assert_eq!((t.last_due, t.armed_at, t.seeded, t.reset_at, t.check.is_none()), (Some(500), 0, false, Some(500), true));
        // Its watch looks as soon as it's armed again, not an hour after the old one's last look.
        assert_eq!(next_check("1h", Some(&Track { armed_at: 520, ..t.clone() })), Some(520));
        // Heard late, after it ran a later time: that time stays run.
        let mut ran = Track { last_due: Some(900), took: Some(900), armed_at: 5, ..Track::default() };
        resumed(&mut ran, 845);
        assert_eq!((ran.last_due, ran.reset_at), (Some(900), Some(845)));
        // Heard late, after its copy here, still paused, let that time pass: it runs.
        let mut passed = Track { last_due: Some(900), took: Some(600), armed_at: 5, ..Track::default() };
        resumed(&mut passed, 845);
        assert_eq!(passed.last_due, Some(845));
    }

    /// A daily schedule moved from 15:00 to 14:00 at 14:40 ran a 14:00 it took as missed: its
    /// times went on from its last run, yesterday's 15:00 (2026-10-31).
    #[test]
    fn a_schedule_said_to_run_otherwise_starts_afresh() {
        let on = |when: When| Schedule { when, run: Run { folder: "/work/atlas".into(), ..Run::default() }, ..Schedule::default() };
        let afresh = |a: When, b: When| starts_afresh(&on(a), &on(b));
        let at = |rule: &str| When::Time { rule: rule.into() };
        let watch = |command: &str, every: &str, mode| When::Watch { command: command.into(), every: every.into(), mode };
        let merged = |repo: &str| When::Event { event: Event::PrMerged, repo: repo.into(), label: String::new(), mine: false };
        assert!(afresh(at("daily 15:00"), at("daily 14:00")));
        assert!(!afresh(at("daily 15:00"), at(" daily 15:00")));
        assert!(afresh(watch("./deploys", "5m", WatchMode::Lines), watch("./releases", "5m", WatchMode::Lines)));
        assert!(afresh(watch("./deploys", "5m", WatchMode::Lines), watch("./deploys", "5m", WatchMode::Value)));
        assert!(!afresh(watch("./deploys", "5m", WatchMode::Lines), watch("./deploys", "1h", WatchMode::Lines)), "what it saw still stands");
        // Its command looks at another repo from another worktree; a time doesn't care where.
        let moved = |s: Schedule| Schedule { run: Run { folder: "/work/northwind".into(), ..s.run.clone() }, ..s };
        assert!(starts_afresh(&on(watch("gh issue list", "5m", WatchMode::Lines)), &moved(on(watch("gh issue list", "5m", WatchMode::Lines)))));
        assert!(!starts_afresh(&on(at("daily 9:00")), &moved(on(at("daily 9:00")))));
        // Any repo now: the PRs merged in the others already aren't new.
        assert!(afresh(merged("northwind/web"), merged("")));
        assert!(afresh(at("daily 9:00"), When::Fired));
        assert!(!afresh(When::Fired, When::Fired));
        // Its next time is tomorrow's 14:00 from the moment it's saved, before the scheduler notes it.
        let z = rule::tests::Fake::utc();
        let ran = Track { armed_at: 1, last_due: Some(rule::tests::ms(&z, 2026, 10, 30, 15, 0)), ..Track::default() };
        let saved = rule::tests::ms(&z, 2026, 10, 31, 14, 40);
        let s = Schedule { created_at: 1, resumed_at: Some(saved), when: at("daily 14:00"), ..Schedule::default() };
        assert_eq!(next_due(&s, Some(&ran), saved, &z), Some(rule::tests::ms(&z, 2026, 11, 1, 14, 0)));
    }

    /// A follow-up made as `once 2026-11-07 16:30` stayed in the list after it ran, with no next
    /// time and nothing to say it was done (2026-11-06).
    #[test]
    fn a_schedule_whose_times_are_over_is_finished() {
        let z = rule::tests::Fake::utc();
        let made = rule::tests::ms(&z, 2026, 11, 6, 12, 0);
        let due = rule::tests::ms(&z, 2026, 11, 7, 16, 30);
        let s = Schedule { id: "s-1".into(), name: "Atlas follow-up".into(), created_at: made, updated_at: made, when: When::Time { rule: "once 2026-11-07 16:30".into() }, run: Run { prompt: "Did it deploy?".into(), ..Run::default() }, ..Schedule::default() };
        let armed = Track { armed_at: made, ..Track::default() };
        assert_eq!(spent(&s, Some(&armed), made + 1000, &z), None, "still to come");
        assert_eq!(spent(&s, Some(&armed), due + 60_000, &z), None, "due, and not run yet");
        assert_eq!(spent(&s, None, due + 60_000, &z), None, "not armed yet");
        let ran = Track { last_due: Some(due), runs: vec![RunRecord { at: due + 4000, outcome: Outcome::Started, ..RunRecord::default() }], ..armed.clone() };
        assert_eq!(spent(&s, Some(&ran), due + 60_000, &z), Some(due + 4000));
        // Its run waits for its session: not over until it goes.
        let waiting = Track { queued: Some(Queued::default()), ..ran.clone() };
        assert_eq!(spent(&s, Some(&waiting), due + 60_000, &z), None);
        // Missed, with the Mac off for more than a week: over too, at its time.
        let missed = Track { last_due: Some(due), ..armed.clone() };
        assert_eq!(spent(&s, Some(&missed), due + 8 * crate::util::DAY_MS, &z), Some(due));
        // Times that come again never are.
        let daily = Schedule { when: When::Time { rule: "daily 16:30".into() }, ..s.clone() };
        assert_eq!(spent(&daily, Some(&ran), due + 60_000, &z), None);
        // The view lists it as finished, with no next time and nothing wrong with it.
        let runs = Runs { of: [("s-1".to_string(), ran)].into(), ..Runs::default() };
        let file = File { schedules: vec![s.clone()], ..File::default() };
        let item = &items(&file, &runs, &Board::default(), &Config::default(), due + 60_000, &z)[0];
        assert_eq!((item.finished, item.next_at, item.problem.as_deref()), (Some(due + 4000), None, None));
        // One that ran once is finished from when it did, though the scheduler wrote it after its time.
        let once = Schedule { once: true, finished_at: Some(due + 5000), updated_at: due + 5000, ..s.clone() };
        let file = File { schedules: vec![once], ..File::default() };
        let item = &items(&file, &Runs::default(), &Board::default(), &Config::default(), due + 60_000, &z)[0];
        assert_eq!((item.finished, item.next_at, item.problem.as_deref()), (Some(due + 5000), None, None));
        // Renamed after it ran, and again: its time is checked as of when it was said, not the rename.
        let renamed = Schedule { name: "Atlas check".into(), updated_at: due + 3_600_000, ..s.clone() };
        assert_eq!(check(&renamed, &Config::default(), timed_at(&renamed), &z), Ok(()));
        let file = File { schedules: vec![renamed], ..File::default() };
        assert_eq!(items(&file, &runs, &Board::default(), &Config::default(), due + 7_200_000, &z)[0].problem, None);
        // Told another time that has passed, it's said to have.
        let moved = Schedule { when: When::Time { rule: "once 2026-11-06 9:00".into() }, resumed_at: Some(due + 3_600_000), ..s.clone() };
        assert_eq!(check(&moved, &Config::default(), timed_at(&moved), &z), Err("That time has passed.".into()));
        // Finished, then paused and resumed after its time: still nothing wrong with it, and it
        // can be saved again as it is.
        let resumed = Schedule { once: true, finished_at: Some(due + 5000), resumed_at: Some(due + 3_600_000), ..s.clone() };
        let file = File { schedules: vec![resumed.clone()], ..File::default() };
        assert_eq!(items(&file, &runs, &Board::default(), &Config::default(), due + 7_200_000, &z)[0].problem, None);
        assert_eq!(checked(&resumed, &Config::default(), None, &z), Ok(()));
        let spent_resumed = Schedule { resumed_at: Some(due + 3_600_000), ..s };
        let file = File { schedules: vec![spent_resumed], ..File::default() };
        assert_eq!(items(&file, &runs, &Board::default(), &Config::default(), due + 7_200_000, &z)[0].problem, None);
    }

    /// A run that took a while finished a schedule told meanwhile to run on a watch instead.
    #[test]
    fn a_run_finishes_only_the_trigger_it_ran_for() {
        let ran = Schedule { id: "s-1".into(), once: true, when: When::Time { rule: "daily 9:00".into() }, ..Schedule::default() };
        assert!(finishes(&ran, &Schedule { name: "Renamed".into(), ..ran.clone() }));
        assert!(!finishes(&ran, &Schedule { when: When::Watch { command: "./deploys".into(), every: "5m".into(), mode: WatchMode::Lines }, ..ran.clone() }));
        assert!(!finishes(&ran, &Schedule { once: false, ..ran.clone() }));
        assert!(!finishes(&ran, &Schedule { finished_at: Some(1), ..ran.clone() }));
    }

    #[test]
    fn a_finished_schedule_stays_finished_until_its_told_to_run_otherwise() {
        let was = Schedule { once: true, finished_at: Some(500), when: When::Watch { command: "./deploys".into(), every: "5m".into(), mode: WatchMode::Lines }, ..Schedule::default() };
        // A window that read it before it finished saves it, renamed.
        assert_eq!(kept_finished(&was, &Schedule { name: "Atlas".into(), finished_at: None, ..was.clone() }), Some(500));
        assert_eq!(kept_finished(&was, &Schedule { when: When::Fired, ..was.clone() }), None);
        assert_eq!(kept_finished(&was, &Schedule { once: false, ..was.clone() }), None);
        // A window can't finish one the scheduler hasn't.
        let running = Schedule { finished_at: None, ..was.clone() };
        assert_eq!(kept_finished(&running, &was), None);
    }

    #[test]
    fn a_watch_looks_first_as_soon_as_its_armed() {
        assert_eq!(next_check("1h", None), None);
        let armed = Track { armed_at: 1000, ..Track::default() };
        assert_eq!(next_check("1h", Some(&armed)), Some(1000));
        let looked = Track { check: Some(Check { at: 2000, ok: true, ..Check::default() }), ..armed };
        assert_eq!(next_check("1h", Some(&looked)), Some(2000 + 3_600_000));
    }

    #[test]
    fn reads_lengths_of_time() {
        assert_eq!(duration_ms("5m"), Some(300_000));
        assert_eq!(duration_ms("2 h"), Some(7_200_000));
        assert_eq!(duration_ms("1d"), Some(crate::util::DAY_MS));
        assert_eq!(duration_ms("90s"), Some(90_000));
        assert_eq!(duration_ms("soon"), None);
        assert_eq!(duration_ms("0m"), None);
    }

    #[test]
    fn says_what_a_schedule_needs() {
        let cfg = Config::default();
        let z = rule::tests::Fake::utc();
        let now = rule::tests::ms(&z, 2026, 10, 20, 12, 0);
        let mut s = Schedule { id: "s-1".into(), name: "Triage".into(), when: When::Time { rule: "weekdays 9:00".into() }, created_at: now, ..Default::default() };
        assert_eq!(check(&s, &cfg, now, &z), Err("Say what it's told.".into()));
        s.run.prompt = "Look at last night's CI.".into();
        assert_eq!(check(&s, &cfg, now, &z), Ok(()));
        s.run.account = "nobody".into();
        assert!(check(&s, &cfg, now, &z).unwrap_err().contains("isn't one of the accounts"));
        s.run.account = String::new();
        s.when = When::Time { rule: "once 2026-10-19 9:00".into() };
        assert_eq!(check(&s, &cfg, now, &z), Err("That time has passed.".into()));
        s.when = When::Watch { command: "gh run list".into(), every: "10s".into(), mode: WatchMode::Lines };
        assert!(check(&s, &cfg, now, &z).unwrap_err().contains("once a minute"));
        s.run.to = To::Session;
        assert_eq!(check(&s, &cfg, now, &z), Err("A watch looks at most once a minute.".into()));
        s.when = When::Fired;
        assert_eq!(check(&s, &cfg, now, &z), Err("Pick the session it sends to.".into()));
    }

    /// A schedule on spare usage starts a new session on one machine at a time, on an account
    /// with limits to read, with numbers it can be in time for.
    #[test]
    fn says_what_a_schedule_on_spare_usage_needs() {
        let account = |name: &str, harness: &str| crate::config::AccountCfg { name: name.into(), harness: harness.into(), home: format!("/Users/me/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config { accounts: vec![account("claude", "claude"), account("opencode", "opencode")], ..Config::default() };
        let z = rule::tests::Fake::utc();
        let now = rule::tests::ms(&z, 2026, 12, 21, 12, 0);
        let mut s = Schedule { id: "s-1".into(), name: "Backlog".into(), when: When::spare(), created_at: now, ..Default::default() };
        s.run.prompt = "Work the backlog.".into();
        assert_eq!(check(&s, &cfg, now, &z), Ok(()));
        let with = |left: u8, before: &str| check(&Schedule { when: When::Spare { left, before: before.into() }, ..s.clone() }, &cfg, now, &z);
        assert_eq!(with(4, "8h"), Err("Say how much of its limit is left, from 5% to 100%.".into()));
        assert_eq!(with(101, "8h"), Err("Say how much of its limit is left, from 5% to 100%.".into()));
        assert_eq!(with(100, "2h"), Ok(()));
        assert_eq!(with(30, "90m"), Err("Say how long before the reset from 2h to 3d.".into()));
        assert_eq!(with(30, "4d"), Err("Say how long before the reset from 2h to 3d.".into()));
        assert_eq!(with(30, "soon"), Err("Couldn't read “soon” as how long before the reset: write “8h” or “1d”.".into()));
        assert_eq!(check(&Schedule { run: Run { to: To::Thread, ..s.run.clone() }, ..s.clone() }, &cfg, now, &z), Err("A schedule on spare usage starts a new session each time.".into()));
        assert!(check(&Schedule { runs_on: RunsOn::Every, ..s.clone() }, &cfg, now, &z).unwrap_err().starts_with("A schedule on spare usage runs on one machine at a time"));
        assert_eq!(check(&Schedule { runs_on: RunsOn::One { prefer: String::new() }, ..s.clone() }, &cfg, now, &z), Ok(()));
        assert_eq!(check(&Schedule { run: Run { account: "opencode".into(), ..s.run.clone() }, ..s.clone() }, &cfg, now, &z), Err("opencode keeps no limits Codealong can read, so this would never run.".into()));
        // Auto watches the account with limits too.
        assert_eq!(check(&Schedule { run: Run { account: "auto".into(), ..s.run.clone() }, ..s.clone() }, &cfg, now, &z), Ok(()));
    }

    /// A schedule's own sessions: what its runs started, the one it keeps going, the one a start
    /// waiting for its session would take. Not those another machine's runs name, gone from the
    /// board, or a session it only sends to.
    #[test]
    fn a_schedules_own_sessions_are_those_it_started_or_keeps_going() {
        use crate::fixtures::{lane, session};
        let now = 1_800_000_000_000;
        let sched = |id: &str, to| Schedule { id: id.into(), name: id.into(), run: Run { to, prompt: "Look".into(), ..Run::default() }, ..Schedule::default() };
        let file = File { schedules: vec![sched("new", To::New), sched("thread", To::Thread), sched("send", To::Session), sched("idle", To::New), sched("changed", To::New)], ..File::default() };
        let run = |key: &str| RunRecord { session: Some(key.into()), ..RunRecord::default() };
        let pending = RunRecord { pending: Some(Pending { lane: "/r".into(), account: "claude".into(), at: now - 5000 }), ..RunRecord::default() };
        let runs = Runs {
            of: [
                ("new".to_string(), Track { runs: vec![run("one"), run("gone"), pending], started: Some("two".into()), ..Track::default() }),
                ("thread".to_string(), Track { runs: vec![run("kept")], thread: Some("kept".into()), ..Track::default() }),
                ("send".to_string(), Track { runs: vec![run("theirs")], thread: Some("theirs".into()), ..Track::default() }),
                // Told to start sessions, it had been sending to one.
                ("changed".to_string(), Track { runs: vec![RunRecord { outcome: Outcome::Sent, ..run("theirs") }], thread: Some("theirs".into()), follows: Some("theirs".into()), ..Track::default() }),
            ]
            .into(),
            ..Runs::default()
        };
        let sessions = ["one", "two", "kept", "theirs"].map(session).into_iter().chain([crate::model::Session { started_at: Some(now - 2000), account: "claude".into(), ..session("shown") }]).collect();
        let board = Board { lanes: vec![lane("/r", sessions)], ..Board::default() };
        let own = own_sessions(&file, &runs, &board);
        assert_eq!(own["new"], ["one", "shown", "two"]);
        assert_eq!(own["thread"], ["kept"]);
        assert!(!own.contains_key("send") && !own.contains_key("idle"));
        assert_eq!(own["changed"], Vec::<String>::new());
    }

    /// A schedule's emblem is asked for while something would show it, and on one machine of
    /// those that share it: the next to run it, or one with a session of it.
    #[test]
    fn asks_for_a_schedules_emblem_where_its_needed() {
        let now = 1_800_000_000_000;
        let account = crate::config::AccountCfg { name: "atlas".into(), harness: "claude".into(), home: "/Users/me/.atlas".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config { accounts: vec![account], ..Config::default() };
        let board = Board::default();
        let item = |s: Schedule| Item { schedule: Schedule { id: "s".into(), name: "S".into(), when: When::Fired, run: Run { prompt: "Look".into(), ..Run::default() }, ..s }, ..Item::default() };
        let z = rule::tests::Fake::utc();
        let asks = |i: &Item, own: &[String]| asks_emblem(i, own, &board, &cfg, now, &z);
        let session = ["k".to_string()];
        assert!(asks(&item(Schedule::default()), &[]));
        assert!(!asks(&Item { finished: Some(now), ..item(Schedule::default()) }, &session), "finished, its sessions keep what they have");
        assert!(!asks(&item(Schedule { paused: true, ..Schedule::default() }), &[]));
        assert!(asks(&item(Schedule { paused: true, ..Schedule::default() }), &session));
        // This machine alone can run it, so it's next in line: shared, it asks as well.
        let shared = item(Schedule { runs_on: RunsOn::Every, ..Schedule::default() });
        assert!(asks(&shared, &[]));
        // Another machine is next, so it waits to hear from that one, but for a session of its own.
        let other = crate::shared::Machine { key: "aa".into(), name: "Mini".into(), rank: Default::default(), load: None, online: true, last_seen: Some(now), fed_at: Some(now), prs: Vec::new(), schedules: codealong_peer::schedules::Shared { list: vec![codealong_peer::schedules::SharedSchedule { id: "s".into(), able: true, ..Default::default() }], gone: Vec::new() }, prs_loading: false };
        let board = Board { machines: crate::shared::Machines { me: Some(crate::shared::Me { key: "bb".into(), rank: Default::default(), load: None }), others: vec![other] }.into(), ..Board::default() };
        assert!(!asks_emblem(&shared, &[], &board, &cfg, now, &z));
        assert!(asks_emblem(&shared, &session, &board, &cfg, now, &z));
    }

    #[test]
    fn says_when_it_runs() {
        assert_eq!(when_words(&When::Time { rule: "weekdays 9:00".into() }), "Weekdays at 9:00");
        assert_eq!(when_words(&When::Event { event: Event::PrMerged, repo: "acme/web".into(), label: String::new(), mine: true }), "When a PR of yours merges in acme/web");
        assert_eq!(when_words(&When::Event { event: Event::TodoReady, repo: String::new(), label: "overnight".into(), mine: false }), "When a todo labeled overnight is ready");
        assert_eq!(when_words(&When::Watch { command: "gh api deployments".into(), every: "5m".into(), mode: WatchMode::Value }), "When `gh api deployments` prints a change, every 5m");
        assert_eq!(when_words(&When::spare()), "When its account has 30% left, up to 8h before it resets");
    }

    #[test]
    fn a_schedules_worktree_is_that_worktree_not_one_that_holds_it() {
        let home = crate::util::home().to_string_lossy().into_owned();
        let lane = |path: &str| crate::model::Lane { id: path.into(), path: path.into(), ..crate::fixtures::lane(path, Vec::new()) };
        let board = Board { lanes: vec![lane(&home), lane("/Users/me/projects/northwind")], ..Board::default() };
        assert!(worktree(&board, "/Users/me/projects/northwind").is_some());
        // Your home folder holds it, but it isn't a worktree here: a run would start in the wrong place.
        assert!(worktree(&board, "~/projects/atlas").is_none());
        let s = Schedule { run: Run { folder: "~/projects/atlas".into(), prompt: "Look".into(), ..Run::default() }, ..Schedule::default() };
        assert!(board_problem(&s, &board).is_some_and(|p| p.contains("isn't a worktree")));
    }

    #[test]
    fn worktree_matches_exact_paths_and_symlinks_without_matching_missing_folders() {
        let lane = |id: &str, path: &str| crate::model::Lane { id: id.into(), path: path.into(), ..crate::fixtures::lane(path, Vec::new()) };
        let board = Board { lanes: vec![lane("/virtual/id", "/virtual/real")], ..Board::default() };
        assert!(worktree(&board, "/virtual/real").is_some());
        assert!(worktree(&board, "/virtual/id").is_some());
        assert!(worktree(&board, "/virtual/missing").is_none());

        #[cfg(unix)]
        {
            let dir = crate::store::test_dir("schedules-worktree-symlink");
            let real = dir.join("real");
            let link = dir.join("link");
            std::fs::create_dir_all(&real).unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();
            let real_s = real.to_string_lossy().into_owned();
            let link_s = link.to_string_lossy().into_owned();
            // Symlinked schedule folder matches canonical lane, and vice versa.
            let real_board = Board { lanes: vec![lane(&real_s, &real_s)], ..Board::default() };
            assert_eq!(worktree(&real_board, &link_s).map(|l| l.path.as_str()), Some(real_s.as_str()));
            let link_board = Board { lanes: vec![lane(&link_s, &link_s)], ..Board::default() };
            assert_eq!(worktree(&link_board, &real_s).map(|l| l.path.as_str()), Some(link_s.as_str()));
            assert!(worktree(&real_board, &dir.join("gone").to_string_lossy()).is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The Schedules view groups a schedule under the worktree it runs in, which only the engine
    /// can tell for a folder written from your home, as one your machines share writes it.
    #[test]
    fn the_view_is_told_the_worktree_a_folder_from_your_home_is() {
        let path = crate::util::expand("~/projects/northwind-app").to_string_lossy().into_owned();
        let lane = crate::model::Lane { id: path.clone(), path: path.clone(), ..crate::fixtures::lane(&path, Vec::new()) };
        let board = Board { lanes: vec![lane], ..Board::default() };
        let s = |folder: &str| Schedule { id: "s-1".into(), run: Run { folder: folder.into(), prompt: "Look".into(), ..Run::default() }, ..Schedule::default() };
        let item = |s: Schedule| items(&File { schedules: vec![s], ..File::default() }, &Runs::default(), &board, &Config::default(), 1_790_000_000_000, &rule::tests::Fake::utc()).remove(0);
        let shared = item(s("~/projects/northwind-app"));
        // Where it runs is its own folder, so there's nothing to say of it but which worktree that is.
        assert_eq!((shared.worktree.as_deref(), shared.runs_in.as_deref()), (Some(path.as_str()), None));
        assert_eq!(item(s(&path)).worktree.as_deref(), Some(path.as_str()));
        assert_eq!(item(s("~/projects/atlas")).worktree, None);
    }

    #[test]
    fn another_machine_runs_it_in_its_own_checkout_of_the_repo() {
        let lane = |path: &str, slug: &str, origin: crate::model::Origin, branch: &str, active: i64| crate::model::Lane { id: path.into(), path: path.into(), repo_slug: Some(slug.into()), origin, branch: Some(branch.into()), last_activity: active, ..crate::fixtures::lane(path, Vec::new()) };
        use crate::model::Origin::{ClaudeApp, Main};
        let board = Board { lanes: vec![lane("/Users/me/code/infra", "acme/infra", Main, "main", 5), lane("/Users/me/old/infra", "acme/infra", Main, "main", 2), lane("/Users/me/code/infra/.claude/worktrees/fix", "acme/infra", ClaudeApp, "fix-alerts", 9)], ..Board::default() };
        let main = Some(Checkout { repo: "Acme/Infra".into(), branch: None });
        let s = |folder: &str, checkout: Option<Checkout>| Schedule { run: Run { folder: folder.into(), prompt: "Look".into(), ..Run::default() }, checkout, runs_on: RunsOn::Every, ..Schedule::default() };
        // Made where it's laid out the same: that folder.
        assert_eq!(place(&s("/Users/me/old/infra", main.clone()), &board).map(|l| l.path.as_str()), Some("/Users/me/old/infra"));
        // Laid out otherwise: the repo's main checkout here, the one used last.
        assert_eq!(place(&s("~/projects/infra", main.clone()), &board).map(|l| l.path.as_str()), Some("/Users/me/code/infra"));
        // A worktree on a branch: one on that branch, and never the main checkout instead.
        let fix = Some(Checkout { repo: "acme/infra".into(), branch: Some("fix-alerts".into()) });
        assert_eq!(place(&s("~/projects/infra-fix", fix), &board).map(|l| l.path.as_str()), Some("/Users/me/code/infra/.claude/worktrees/fix"));
        let other = s("~/projects/infra-x", Some(Checkout { repo: "acme/infra".into(), branch: Some("gone".into()) }));
        assert!(place(&other, &board).is_none());
        assert_eq!(board_problem(&other, &board).as_deref(), Some("There's no checkout of acme/infra on gone here."));
        // No repo said: the folder alone.
        assert!(place(&s("~/projects/infra", None), &board).is_none());
        // One that runs here alone goes by its folder alone, as it was made.
        let alone = Schedule { runs_on: RunsOn::This, ..s("~/projects/infra", main.clone()) };
        assert!(place(&alone, &board).is_none());
        // What a worktree is, said for another machine.
        assert_eq!(Checkout::of(&board.lanes[2]), Some(Checkout { repo: "acme/infra".into(), branch: Some("fix-alerts".into()) }));
        assert_eq!(Checkout::of(&crate::fixtures::lane("/tmp/x", Vec::new())), None, "no repo");
    }

    #[test]
    fn its_repo_is_said_where_its_folder_was_picked() {
        let path = "/Users/me/code/infra";
        let lane = |slug: Option<&str>| crate::model::Lane { id: path.into(), path: path.into(), repo_slug: slug.map(String::from), ..crate::fixtures::lane("/w", Vec::new()) };
        let board = |slug: Option<&str>| Board { lanes: vec![lane(slug)], ..Board::default() };
        let s = |folder: &str, checkout: Option<Checkout>, folder_only: bool| Schedule { run: Run { folder: folder.into(), ..Run::default() }, checkout, folder_only, ..Schedule::default() };
        let repo = |r: &str| Some(Checkout { repo: r.into(), branch: None });
        // Picked here: what its worktree is; one with no repo to tell goes by its folder alone.
        assert_eq!(checkout_for(&s(path, None, false), None, Some(&board(Some("acme/infra")))), (repo("acme/infra"), false));
        assert_eq!(checkout_for(&s(path, None, false), None, Some(&board(None))), (None, true));
        // Something else changed on a machine with a fork in that folder: the repo it has stays.
        let acme = s(path, repo("acme/infra"), false);
        assert_eq!(checkout_for(&acme, Some(&acme), Some(&board(Some("me/infra")))), (repo("acme/infra"), false));
        // ... and so on one whose worktree there has none.
        assert_eq!(checkout_for(&acme, Some(&acme), Some(&board(None))), (repo("acme/infra"), false));
        // Laid out otherwise there: the repo it came with.
        let came = s("~/projects/infra", repo("acme/infra"), false);
        assert_eq!(checkout_for(&came, Some(&came), Some(&board(Some("acme/infra")))), (repo("acme/infra"), false));
        // Folder alone, by choice: no save says a repo for it, wherever that is.
        let alone = s(path, None, true);
        assert_eq!(checkout_for(&alone, Some(&alone), Some(&board(Some("me/infra")))), (None, true));
        // Saved before schedules said their repo: said now, from its worktree here.
        let before = s(path, None, false);
        assert_eq!(checkout_for(&before, Some(&before), Some(&board(Some("acme/infra")))), (repo("acme/infra"), false));
        // Another folder picked: what that one is.
        assert_eq!(checkout_for(&s("~/projects/other", None, false), Some(&came), Some(&board(Some("acme/infra")))), (None, false));
        // Its repo renamed on GitHub: saved under its new name, which a machine whose remote has it
        // finds.
        let old = s(path, repo("acme/old"), false);
        let renamed = Board { lanes: vec![crate::model::Lane { repo_slug_now: Some("acme/new".into()), ..lane(Some("acme/old")) }], ..Board::default() };
        let (now, _) = checkout_for(&old, Some(&old), Some(&renamed));
        assert_eq!(now, repo("acme/new"));
        let there = Board { lanes: vec![crate::model::Lane { id: "/Users/me/src/new".into(), path: "/Users/me/src/new".into(), ..lane(Some("acme/new")) }], ..Board::default() };
        let shared = Schedule { checkout: now, runs_on: RunsOn::Every, ..s("~/projects/new", None, false) };
        assert_eq!(place(&shared, &there).map(|l| l.path.as_str()), Some("/Users/me/src/new"));
    }

    #[test]
    fn reads_a_file_written_by_hand() {
        let text = r#"{"schedules": [{"id": "s-1", "name": "Triage", "when": {"kind": "time", "rule": "weekdays 9:00"}, "run": {"prompt": "Look", "place": "background"}}]}"#;
        let file: File = serde_json::from_str(text).unwrap();
        let s = &file.schedules[0];
        assert_eq!(s.run.to, To::New);
        assert_eq!(s.run.place, Some(Place::Background));
        assert_eq!(s.overlap, Overlap::Skip);
        assert_eq!(file.find("triage").map(|s| s.id.as_str()), Some("s-1"));
        assert_eq!(file.find("codealong://schedule/s-1").map(|s| s.id.as_str()), Some("s-1"));
        assert_eq!(file.find("Codealong://Schedule/triage/?x=1").map(|s| s.id.as_str()), Some("s-1"));
        assert!(file.find("codealong://schedule/").is_none());
        assert!(file.find("other").is_none());
    }

    #[test]
    fn checks_and_describes_a_command_schedule() {
        let cfg = Config::default();
        let mut s = Schedule {
            id: "s-cmd".into(),
            name: "Prune".into(),
            when: When::Time { rule: "daily 9:00".into() },
            run: Run { to: To::Command, command: "python3 prune.py".into(), ..Run::default() },
            ..Schedule::default()
        };
        assert!(check(&s, &cfg, 0, &rule::Local).is_ok());
        assert_eq!(does_words(&s, &Board::default()), "Runs `python3 prune.py`");
        s.run.folder = "/Users/me/projects/web".into();
        assert_eq!(does_words(&s, &Board::default()), "Runs `python3 prune.py` in web");
        // Doesn't ask for a session emblem.
        let item = Item { schedule: s.clone(), ..Item::default() };
        assert!(!asks_emblem(&item, &[], &Board::default(), &cfg, 0, &rule::Local));
        // Empty command is rejected; prompt isn't required.
        s.run.command = "   ".into();
        assert_eq!(check(&s, &cfg, 0, &rule::Local).unwrap_err(), "Say what command it runs.");
    }

    #[test]
    fn command_save_keeps_persisted_state_consistent_with_runs_cleanup() {
        let support = crate::store::test_dir("schedule-cmd-save-runs");
        let cfg = Config::default();

        // 1. Adding a new To::Command schedule succeeds even if schedule-runs.json is corrupt,
        //    because a brand-new schedule has no queued prompt to clean up.
        std::fs::write(support.join("schedule-runs.json"), "{not valid json").unwrap();
        let added = save_in(
            &support,
            Schedule { name: "Fresh cmd".into(), when: When::Time { rule: "daily 9:00".into() }, run: Run { to: To::Command, command: "echo ok".into(), ..Run::default() }, ..Schedule::default() },
            None,
            None,
            &cfg,
            100,
            &rule::Local,
        )
        .unwrap();
        assert_eq!(load_in(&support).unwrap().schedules.len(), 1);
        assert_eq!(load_in(&support).unwrap().schedules[0].id, added.id);

        // 2. Editing an existing session schedule to To::Command while schedule-runs.json is
        //    temporarily corrupt still returns Ok reflecting the committed schedules.json save
        //    (the scheduler's Note::ClearQueue / deliver_queued recover once runs is readable).
        let sess = save_in(
            &support,
            Schedule { name: "Was session".into(), when: When::Time { rule: "daily 9:00".into() }, run: Run { to: To::Thread, prompt: "Look".into(), ..Run::default() }, ..Schedule::default() },
            None,
            None,
            &cfg,
            110,
            &rule::Local,
        )
        .unwrap();
        let edit_to_cmd = Schedule { run: Run { to: To::Command, command: "echo switched".into(), ..Run::default() }, ..sess.clone() };
        let committed = save_in(&support, edit_to_cmd.clone(), None, None, &cfg, 120, &rule::Local).unwrap();
        assert_eq!(committed.run.to, To::Command);
        assert_eq!(load_in(&support).unwrap().schedules.into_iter().find(|s| s.id == sess.id).unwrap().run.to, To::Command);

        // 3. A failed schedules.json save never erases an existing queued prompt in schedule-runs.json.
        std::fs::remove_file(support.join("schedule-runs.json")).unwrap();
        let back_to_sess = save_in(&support, sess.clone(), None, None, &cfg, 125, &rule::Local).unwrap();
        assert_eq!(back_to_sess.run.to, To::Thread);
        change_runs_in(&support, |r| {
            r.of.insert(sess.id.clone(), Track { queued: Some(Queued { at: 126, why: vec!["still waiting".into()], ..Queued::default() }), ..Track::default() });
        })
        .unwrap();
        // Make the schedules.json save fail (empty command fails validation; and corrupt schedules.json fails write).
        let bad_edit = Schedule { run: Run { to: To::Command, command: "   ".into(), ..Run::default() }, ..sess.clone() };
        assert!(save_in(&support, bad_edit, None, None, &cfg, 128, &rule::Local).is_err());
        assert_eq!(load_runs_in(&support).unwrap().of[&sess.id].queued.as_ref().map(|q| q.at), Some(126));
        // Even an I/O failure on schedules.json (corrupt file) leaves the queued prompt intact.
        let orig_sched = std::fs::read_to_string(support.join("schedules.json")).unwrap();
        std::fs::write(support.join("schedules.json"), "{corrupt").unwrap();
        assert!(save_in(&support, edit_to_cmd.clone(), None, None, &cfg, 129, &rule::Local).is_err());
        assert_eq!(load_runs_in(&support).unwrap().of[&sess.id].queued.as_ref().map(|q| q.at), Some(126));
        std::fs::write(support.join("schedules.json"), orig_sched).unwrap();

        // 4. When both files are healthy, editing to To::Command commits and immediately clears
        //    the stale queued prompt.
        let switched = save_in(&support, edit_to_cmd, None, None, &cfg, 130, &rule::Local).unwrap();
        assert_eq!(switched.run.to, To::Command);
        assert_eq!(load_in(&support).unwrap().schedules.into_iter().find(|s| s.id == sess.id).unwrap().run.to, To::Command);
        assert!(load_runs_in(&support).unwrap().of[&sess.id].queued.is_none());

        let _ = std::fs::remove_dir_all(&support);
    }

    /// What waited a day for a session and was dropped is told in a notice, while it's the latest
    /// of its schedule's runs and under two days old.
    #[test]
    fn a_run_dropped_after_a_day_is_told_until_it_runs_again() {
        let now = 10 * crate::util::DAY_MS;
        let thread = Schedule { id: "s-1".into(), name: "Triage".into(), ..Schedule::default() };
        let bot = crate::bots::schedule(&crate::bots::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), ..Default::default() });
        let file = File { schedules: vec![thread, bot], ..File::default() };
        let dropped = RunRecord { at: now - 1000, outcome: Outcome::Failed, said: "“Daily” was busy for a day, so what waited for it was dropped.".into(), dropped: true, ..RunRecord::default() };
        let track = |runs: Vec<RunRecord>| Track { runs, ..Track::default() };
        let runs = Runs { of: [("s-1".to_string(), track(vec![dropped.clone()])), ("b-1".to_string(), track(vec![dropped.clone()]))].into(), ..Runs::default() };
        let told = dropped_notices(&file, &runs, now);
        assert_eq!(told.iter().map(|n| n.key.as_str()).collect::<Vec<_>>(), ["dropped:s-1", "dropped:b-1"]);
        assert!(told[0].text.starts_with("The schedule “Triage”: “Daily” was busy for a day") && told[1].text.starts_with("The bot “Security”:"), "{told:?}");
        // Run again since, or long ago: nothing to tell.
        let ran = RunRecord { at: now - 10, outcome: Outcome::Sent, ..RunRecord::default() };
        let runs = Runs { of: [("s-1".to_string(), track(vec![dropped.clone(), ran])), ("b-1".to_string(), track(vec![RunRecord { at: now - 3 * crate::util::DAY_MS, ..dropped }]))].into(), ..Runs::default() };
        assert!(dropped_notices(&file, &runs, now).is_empty());
    }

    /// A watch whose looks fail says so on its row from the first, with when it really looks next,
    /// and in a notice once they've failed for an hour, until one works.
    #[test]
    fn a_watch_that_keeps_failing_is_told_after_an_hour() {
        let z = rule::tests::Fake::utc();
        let start = rule::tests::ms(&z, 2026, 10, 20, 11, 22);
        let min = 60_000;
        let mail = Schedule { id: "s-1".into(), name: "New mail".into(), when: When::Watch { command: "./mail".into(), every: "1m".into(), mode: WatchMode::Lines }, ..Schedule::default() };
        let failed = |mins: &[i64]| mins.iter().fold(None, |last: Option<Check>, m| Some(Check::failed(start + m * min, "Signed out.".into(), last.as_ref())));
        let item = |s: &Schedule, check: Option<Check>, now: i64| {
            let runs = Runs { of: [(s.id.clone(), Track { armed_at: 1, check, ..Track::default() })].into(), ..Runs::default() };
            items(&File { schedules: vec![s.clone()], ..File::default() }, &runs, &Board::default(), &Config::default(), now, &z).remove(0)
        };
        let told = |s: &Schedule, check: Option<Check>, now: i64| failing_notices(&[item(s, check, now)], now, &z);

        let soon = failed(&[0, 2, 6, 14, 30]);
        assert_eq!(soon.as_ref().map(|c| (c.failures, c.since)), Some((5, Some(start))));
        assert!(told(&mail, soon.clone(), start + 59 * min).is_empty());
        assert_eq!(item(&mail, soon, start + 31 * min).next_at, Some(start + 62 * min), "it looks less often as it fails");
        let hour = failed(&[0, 2, 6, 14, 30, 62]);
        let n = told(&mail, hour.clone(), start + 63 * min);
        assert_eq!(n.len(), 1);
        assert_eq!((n[0].key.as_str(), n[0].text.as_str()), ("failing:s-1", "“New mail” hasn't been able to look since 11:22 AM: Signed out."));
        // Paused, finished, or working again.
        assert!(told(&Schedule { paused: true, ..mail.clone() }, hour.clone(), start + 63 * min).is_empty());
        assert!(told(&Schedule { finished_at: Some(start), ..mail.clone() }, hour.clone(), start + 63 * min).is_empty());
        assert!(told(&mail, Some(Check { at: start + 122 * min, ok: true, ..Check::default() }), start + 123 * min).is_empty());
        // The bot it wakes is archived, which leaves the schedule's own switch as it was.
        let wakes = Schedule { run: Run { to: To::Bot, bot: "b-1".into(), ..Run::default() }, ..mail.clone() };
        let bot = |archived_at: Option<i64>| crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), archived_at, ..Default::default() }, ..Default::default() };
        let waking = |archived_at: Option<i64>| {
            let runs = Runs { of: [(wakes.id.clone(), Track { armed_at: 1, check: hour.clone(), ..Track::default() })].into(), ..Runs::default() };
            let board = Board { bots: vec![bot(archived_at)], ..Board::default() };
            failing_notices(&items(&File { schedules: vec![wakes.clone()], ..File::default() }, &runs, &board, &Config::default(), start + 63 * min, &z), start + 63 * min, &z).len()
        };
        assert_eq!((waking(None), waking(Some(start))), (1, 0));
        // Once a day: one look that failed is told of once the next has too.
        assert!(told(&mail, failed(&[0]), start + 600 * min).is_empty());
        // Failing since before looks said since when: from the last one noted.
        let old = Check { at: start, ok: false, failures: 22, ..Check::default() };
        assert_eq!(Check::failed(start + 60 * min, "Signed out.".into(), Some(&old)).since, Some(start));
        // It went right in between: the count and the time start over.
        let ok = Check { at: start, ok: true, ..Check::default() };
        assert_eq!(Check::failed(start + min, String::new(), Some(&ok)), Check { at: start + min, failures: 1, since: Some(start + min), ..Check::default() });
    }

    /// A session that holds only another session's message for your OK takes a run where it can go
    /// in past it (`passes`, send.rs `past_held_routes`); one at a real prompt (a call to allow, a
    /// question), or with a turn going on under the dialog, holds it back, as one at work does.
    #[test]
    fn a_run_goes_past_a_message_held_for_your_ok_and_waits_at_a_real_prompt() {
        let on = |s: crate::model::Session| Board { lanes: vec![crate::fixtures::lane("/r", vec![s])], ..Board::default() };
        let base = crate::model::Session { live: true, status: Status::Needs, turn_ended: Some(1), ..crate::model::Session::new(crate::model::Harness::Claude, "claude", "k") };
        let with = |excerpt: String| crate::model::Session { excerpt: Some(excerpt), ..base.clone() };
        let held = with(format!("{}“Review 12”", crate::model::HELD_MESSAGE));
        let key = held.key.clone();
        assert!(!holds_runs(&on(held.clone()), &key, |_| true));
        assert!(holds_runs(&on(held.clone()), &key, |_| false), "with no way past it, the run waits for your answer");
        for at_a_prompt in [with("Bash · rm -rf build".into()), with(format!("{} · Which one?", crate::model::ASKS_YOU)), crate::model::Session { turn_ended: None, ..held.clone() }, crate::model::Session { status: Status::Working, ..held }] {
            assert!(holds_runs(&on(at_a_prompt.clone()), &key, |_| true), "{:?}", at_a_prompt.excerpt);
        }
    }

    /// A session whose turn is over takes a run though a command or agents it left running have it
    /// shown at work, or stuck once they've sat still: a hung `git fetch` held everything sent to a
    /// bot, your own messages too (2026-12-31). One in its turn holds it back, as one does that
    /// Codealong runs while its adapter is in a turn, or that waits on you at a prompt meanwhile.
    #[test]
    fn what_a_turn_left_running_holds_no_run_back() {
        use crate::model::{Harness, Session};
        let holds = |s: Session| holds_runs(&Board { lanes: vec![crate::fixtures::lane("/r", vec![s.clone()])], ..Board::default() }, &s.key, |_| true);
        let working = Session { live: true, status: Status::Working, ..Session::new(Harness::Claude, "claude", "k") };
        let left = Session { background: Some("git fetch -q origin main".into()), ..working.clone() };
        assert!(holds(working.clone()) && !holds(left.clone()));
        let stuck = |s: &Session| Session { status: Status::Needs, stalled_since: Some(1), excerpt: Some("Stuck".into()), ..s.clone() };
        assert!(holds(stuck(&working)) && !holds(stuck(&left)));
        // One Codealong runs, whose records have its turn open while the command goes on.
        let account = "test-left-running";
        let hosted = Session { hosted: true, turn_open: true, background: left.background.clone(), live: true, status: Status::Working, ..Session::new(Harness::Claude, account, "k") };
        assert!(!holds(hosted.clone()));
        crate::acp::with_held_running_for_test(account, &hosted.key, || {
            assert!(holds(hosted.clone()), "its adapter is in a turn");
            true
        });
        assert!(holds(Session { status: Status::Needs, excerpt: Some("Bash · rm -rf build".into()), ..left }));
    }

    #[test]
    fn failed_run_notices_surface_recent_non_dropped_failures_and_clear_on_recovery() {
        let now = 10 * crate::util::DAY_MS;
        let sched = Schedule { id: "s-1".into(), name: "Morning follow-up".into(), ..Schedule::default() };
        let bot = Schedule { id: "b-1".into(), name: "Ops".into(), bot: Some("ops".into()), ..Schedule::default() };
        let archived_bot = Schedule { id: "b-2".into(), name: "Old".into(), bot: Some("old".into()), bot_archived: true, ..Schedule::default() };
        let file = File { schedules: vec![sched, bot, archived_bot], ..File::default() };
        let fail = |at: i64, dropped: bool, said: &str| RunRecord { at, outcome: Outcome::Failed, said: said.into(), dropped, ..RunRecord::default() };
        let track = |runs: Vec<RunRecord>| Track { runs, ..Track::default() };

        let runs = Runs {
            of: [
                ("s-1".into(), track(vec![fail(now - 1_000, false, "Its account is turned off.")])),
                ("b-1".into(), track(vec![fail(now - 1_000, false, "Couldn't resume.")])),
                ("b-2".into(), track(vec![fail(now - 1_000, false, "Ignored.")])),
            ]
            .into(),
            ..Runs::default()
        };
        let told = failed_run_notices(&file, &runs, now);
        assert_eq!(told.iter().map(|n| (n.key.as_str(), n.title.as_str())).collect::<Vec<_>>(), vec![("failed:s-1", "A schedule's run failed"), ("failed:b-1", "A bot's run failed")]);
        assert_eq!(told[0].text, "The schedule “Morning follow-up”: Its account is turned off.");

        // Dropped runs stay under `dropped_notices`, and older or recovered runs clear.
        let cleared = Runs {
            of: [
                ("s-1".into(), track(vec![fail(now - 1_000, true, "Busy for a day.")])),
                ("b-1".into(), track(vec![fail(now - 1_000, false, "Err"), RunRecord { at: now - 10, outcome: Outcome::Sent, ..RunRecord::default() }])),
            ]
            .into(),
            ..Runs::default()
        };
        assert!(failed_run_notices(&file, &cleared, now).is_empty());
        let old = Runs { of: [("s-1".into(), track(vec![fail(now - 3 * crate::util::DAY_MS, false, "Old")]))].into(), ..Runs::default() };
        assert!(failed_run_notices(&file, &old, now).is_empty());
    }

    #[test]
    fn does_words_with_follows_resolved_target_and_archived_lookup() {
        let s = Schedule { run: Run { to: To::Session, session: "claude:work:orig".into(), folder: "/r/web".into(), ..Run::default() }, ..Schedule::default() };
        let copy = crate::fixtures::session("codex:codex:copy");
        let board = Board { lanes: vec![crate::fixtures::lane("/r/web", vec![crate::model::Session { title: "Moved task".into(), ..copy }])], ..Board::default() };
        assert_eq!(does_words_with(&s, Some("codex:codex:copy"), &board, |_| None), "Sends to “Moved task”");
        assert_eq!(does_words_with(&s, None, &Board::default(), |k| (k == "claude:work:orig").then(|| ("Done task".into(), true))), "Sends to “Done task” (archived)");
        assert!(does_words_with(&s, None, &Board::default(), |_| None).contains("session that's gone"));
    }

    #[test]
    fn items_drops_stale_thread_when_session_schedule_is_retargeted() {
        let z = rule::tests::Fake::utc();
        let now = 1_800_000_000_000;
        let sched = |id: &str, session: &str| Schedule {
            id: id.into(),
            name: id.into(),
            when: When::Fired,
            run: Run { to: To::Session, session: session.into(), prompt: "Check".into(), ..Run::default() },
            ..Schedule::default()
        };
        let file = File {
            schedules: vec![
                // Edited from targeting A to targeting B after an earlier run went to A.
                sched("retargeted", "claude:work:b"),
                // Switched from To::Thread (follows = None, thread = T) to To::Session targeting B.
                sched("from-thread", "claude:work:b"),
                // Still targeting A after a replacement/copy R took A's place.
                sched("followed", "claude:work:a"),
            ],
            ..File::default()
        };
        let runs = Runs {
            of: [
                ("retargeted".into(), Track { armed_at: 1, thread: Some("claude:work:a".into()), follows: Some("claude:work:a".into()), ..Track::default() }),
                ("from-thread".into(), Track { armed_at: 1, thread: Some("claude:work:t".into()), follows: None, ..Track::default() }),
                ("followed".into(), Track { armed_at: 1, thread: Some("claude:work:r".into()), follows: Some("claude:work:a".into()), ..Track::default() }),
            ]
            .into(),
            ..Runs::default()
        };
        let board = Board {
            lanes: vec![crate::fixtures::lane(
                "/r",
                vec![
                    crate::fixtures::session("claude:work:a"),
                    crate::fixtures::session("claude:work:b"),
                    crate::fixtures::session("claude:work:t"),
                    crate::fixtures::session("claude:work:r"),
                ],
            )],
            ..Board::default()
        };
        let list = items(&file, &runs, &board, &Config::default(), now, &z);
        let by_id = |id: &str| list.iter().find(|i| i.schedule.id == id).unwrap();
        assert_eq!(by_id("retargeted").thread, None, "stale thread from old target A must not leak onto retargeted B");
        assert_eq!(by_id("from-thread").thread, None, "old To::Thread session must not leak after switching to To::Session");
        assert_eq!(by_id("followed").thread.as_deref(), Some("claude:work:r"), "active follow-on copy still resolves");
        let b_hits: Vec<&str> = target::targeting(&list, "claude:work:b").into_iter().map(|i| i.schedule.id.as_str()).collect();
        let a_hits: Vec<&str> = target::targeting(&list, "claude:work:a").into_iter().map(|i| i.schedule.id.as_str()).collect();
        let r_hits: Vec<&str> = target::targeting(&list, "claude:work:r").into_iter().map(|i| i.schedule.id.as_str()).collect();
        assert_eq!(b_hits, vec!["retargeted", "from-thread"]);
        assert!(a_hits.is_empty());
        assert_eq!(r_hits, vec!["followed"]);
    }
}
