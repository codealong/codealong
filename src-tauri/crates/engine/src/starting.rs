//! Starts an agent asked for whose session isn't on the board yet (origins.rs `Pending`): the
//! line each gets under the session that asked for it (`Board.starting`), and what the terminal
//! of one started in a terminal shows while it waits (`Screens`).
//!
//! A harness that names its own sessions (Codex, OpenCode, Antigravity, Cursor) makes one only
//! once its terminal UI takes the prompt, and that UI can stop first on a screen of its own:
//! Codex's review of the hooks a repo's `.codex/config.toml` adds ("Hooks need review", 2026-11-15),
//! its update offer, its question about its background server. In a terminal behind your windows
//! nobody sees it, and the session that asked had nothing under it to say a helper was on its way.
//! So its line says it's starting, and a stuck one's line, its notice (origins.rs
//! `stuck_notices`) and its session's report (helpers.rs) say what its tab shows, read as
//! `launch::screen_of` reads a session's (Rex, tmux, Codealong's own terminals; not Ghostty).
//!
//! The tab is found by its harness's process: one on a terminal in its worktree that began as the
//! start was asked for, those whose command line has the prompt's first words first (Codex takes
//! the prompt as an argument), and only when they're all on one terminal (`process_of`).
//!
//! A stuck one waits on you, so it's yours to answer from Codealong: the session that asked needs
//! you for it (`overlay`), and its line offers what the screen offers (`choices`), picked as you'd
//! pick it there (`answer`), shows its tab (engine/open.rs `open_with`), or stops it, closing its tab
//! and forgetting the start (`stop`). A start no session asked for (yours), or whose session is
//! taking a turn, has its notice (origins.rs `stuck_notices`). One whose process, found by its
//! prompt, has ended since without making its session is forgotten as a stop forgets it
//! (`ended`): its tab was closed, or its harness quit or was stopped, and nothing will make its
//! session now. Codealong can't see Ghostty's tabs, and the line of a Codex helper that the agent
//! that started it had stopped said it waited in Ghostty for 49 minutes (2026-12-16). Codex
//! asks about a repo's untrusted hooks at every start there, and its prompt goes on once that's
//! answered (0.162.1, 2026-11-15), so an answer from Codealong is all a stuck helper needs.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use crate::launch::{Key, Press};
use crate::model::{Board, Session, START_WAITS};
#[cfg(test)]
use crate::model::Status;
use crate::origins::{Pending, LAUNCH_MS, PENDING_SLACK_MS};
use crate::procs::PsLine;

/// How long after it's started a start in a terminal has its screen read: well before it's
/// said to be stuck (origins.rs `STUCK_MS`), so what it shows is known by then.
const READ_AFTER_MS: i64 = 60_000;
/// How often a waiting start's screen is read again.
const READ_EVERY_MS: i64 = 15_000;
/// How many lines with something on them a screen's foot keeps (`foot`): a terminal UI's
/// question, its reasons and its choices.
const FOOT_LINES: usize = 12;
/// How much of a prompt's opening its harness's command line is looked for by (`first_words`).
const MATCH_CHARS: usize = 48;
/// An opening with fewer characters than this to go by could be anyone's.
const MATCH_MIN: usize = 12;

/// A start whose session isn't on the board yet, as the windows list it under the session that
/// asked for it (`Board.starting`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Starting {
    /// When it was started (`Pending::at`): which start it is, in the same worktree too.
    pub at: i64,
    pub account: String,
    /// Its harness's word (Codex), for its line.
    pub harness: String,
    /// The worktree it was started in (a lane id), and that worktree's name.
    pub lane: String,
    pub place: String,
    /// Started as a helper of the session (`codealong start --helper`).
    #[serde(default)]
    pub helper: bool,
    /// How its prompt opens (`origins::opening`): its line's title until its session has one.
    #[serde(default)]
    pub opens: Option<String>,
    /// The terminal it was started in (`apps.terminal`), where it's found, when it was.
    #[serde(default)]
    pub terminal: Option<String>,
    /// It's gone a few minutes without its session (`Pending::stuck`).
    #[serde(default)]
    pub stuck: bool,
    /// What its terminal shows at its foot (`foot`), when that was read.
    #[serde(default)]
    pub screen: Option<String>,
    /// Its harness's process, found in its terminal as its screen was last read by its prompt in
    /// its command line (`process_of`, `runs_it`): what shows its tab, presses keys there and
    /// closes it. None until then, and where it was found only as the one terminal that began in
    /// its worktree then, which could be another's once the helper's own has gone: that one's
    /// screen is read, but nothing is done to it.
    #[serde(default)]
    pub pid: Option<u32>,
    /// What its screen offers to pick from (`choices`), once it's stuck, to answer it with.
    #[serde(default)]
    pub choices: Vec<Choice>,
}

/// One of the choices a terminal UI's screen lists, as it numbers it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Choice {
    pub number: u8,
    pub words: String,
}

/// A list of choices on a screen (`menu`): each choice, and the one its marker is on, which the
/// arrow keys move from.
#[derive(Debug, PartialEq)]
struct Menu {
    choices: Vec<Choice>,
    on: u8,
}

/// The choices a screen's foot lists: a run of lines that each start with a number and a full
/// stop, numbered from 1 one after another, one of them marked as picked (`›`, `❯` or `>`) as a
/// terminal UI's list marks where the arrow keys are. A numbered run with no mark (a list in the
/// question's own words) isn't one. None for a screen with no such list: one answered blind could
/// be answered wrong.
fn menu(screen: &str) -> Option<Menu> {
    let mut choices: Vec<Choice> = Vec::new();
    let mut on = None;
    for line in screen.lines().map(str::trim) {
        let (marked, rest) = match line.strip_prefix(['›', '❯', '>']) {
            Some(rest) => (true, rest.trim_start()),
            None => (false, line),
        };
        let choice = rest.split_once(". ").and_then(|(n, w)| Some((n.parse::<u8>().ok()?, w.trim()))).filter(|(_, w)| !w.is_empty());
        match choice {
            Some((number, words)) if usize::from(number) == choices.len() + 1 => {
                if marked {
                    on = Some(number);
                }
                choices.push(Choice { number, words: words.to_string() });
            }
            // A run that starts again, or a line between choices, ends the run: the list is the
            // first marked one.
            _ if line.is_empty() => {}
            other => {
                if on.is_some() {
                    break;
                }
                choices.clear();
                if let Some((1, words)) = other {
                    on = marked.then_some(1);
                    choices.push(Choice { number: 1, words: words.to_string() });
                }
            }
        }
    }
    Some(Menu { on: on?, choices })
}

/// The choices a stuck start's screen offers you, in its own order; none where it lists none
/// that can be picked from outside (`menu`).
pub fn choices(screen: &str) -> Vec<Choice> {
    menu(screen).map(|m| m.choices).unwrap_or_default()
}

/// What a screen asks: its first line with something on it, Codex's “Hooks need review”.
pub fn asks(screen: &str) -> &str {
    screen.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default()
}

/// The keys that pick choice `number` on `screen` as you'd pick it there: the arrow keys from the
/// choice the marker is on to it, then Return. A digit would be shorter, but Codex takes one as
/// the choice itself on its hooks review and only moves to it on its folder trust screen
/// (0.162.1, in tmux, 2026-11-15). An error when the screen no longer asks what you answered
/// (`asked`), or has no such choice: it moved on, or someone answered it in its tab.
fn keys_for(screen: &str, asked: &str, number: u8, words: &str) -> Result<Vec<Press>> {
    let gone = || anyhow!("Its terminal shows something else now. Look again, or answer it in its tab.");
    let menu = menu(screen).ok_or_else(gone)?;
    if asks(screen) != asked || !menu.choices.iter().any(|c| c.number == number && c.words == words) {
        return Err(gone());
    }
    let (key, steps) = if number >= menu.on { (Key::Down, number - menu.on) } else { (Key::Up, menu.on - number) };
    Ok(std::iter::repeat_n(Press::Key(key), usize::from(steps)).chain([Press::Key(Key::Return)]).collect())
}

/// Answers what a start's terminal waits on with choice `number`, as its line showed it (what the
/// screen `asked`, the choice's `words`): read again first, so a screen that moved on since isn't
/// answered blind.
pub fn answer(pid: u32, lane: &Path, asked: &str, number: u8, words: &str) -> Result<()> {
    let Some(screen) = crate::launch::screen_of(pid, lane)?.as_deref().and_then(foot) else {
        bail!("Codealong can't read its terminal now. Answer it in its tab.");
    };
    crate::launch::press_all(pid, lane, &keys_for(&screen, asked, number, words)?)
}

/// Stops a start that never made its session: its tab closed, its harness's process with it, and
/// the start forgotten, so nothing waits on it any more. The process (`pid`) is asked again first
/// whether it still runs the start's prompt (`runs_it`): one that has ended since leaves a tab
/// with nothing of the start's to close, and its number may be another program's by now.
pub fn stop(at: i64, pid: Option<u32>, lane: &Path, opens: Option<&str>) -> Result<()> {
    if let Some(pid) = pid.filter(|&pid| crate::procs::command_line(pid).is_some_and(|c| runs_it(&c, opens))) {
        crate::launch::close_session_terminals(&[(pid, lane)]).pop().unwrap_or(Ok(()))?;
    }
    crate::origins::forget_start(at)
}

/// A start that waits on you, as the session that asked for it is told of it (`overlay`).
#[derive(Clone, Debug, PartialEq)]
pub struct Waits {
    /// When it was said to be stuck.
    pub since: i64,
    /// Its harness's word (Codex).
    pub harness: String,
    /// The terminal it waits in.
    pub terminal: String,
    /// What its screen asks (`asks`), where that was read.
    pub asks: Option<String>,
}

/// What each session that asked for a stuck start waits on (`overlay`): the start stuck longest,
/// by the asking session's key. A start from no session is yours, and has its notice.
pub fn waiting(pending: &[Pending], screens: &Screens, word_of: impl Fn(&str) -> String, terminal: &str, now: i64) -> HashMap<String, Waits> {
    let mut out: HashMap<String, Waits> = HashMap::new();
    for p in pending.iter().filter(|p| !p.from.is_empty() && p.stuck(now)) {
        let since = p.at + crate::origins::STUCK_MS;
        if out.get(&p.from).is_some_and(|w| w.since <= since) {
            continue;
        }
        let asks = screens.screen(p.at).map(asks).filter(|a| !a.is_empty()).map(String::from);
        out.insert(p.from.clone(), Waits { since, harness: word_of(&p.account), terminal: terminal.to_string(), asks });
    }
    out
}

/// Lays a start that waits on you over the session that asked for it: its helper can't start
/// until you answer what its terminal shows, and its agent waits on what it was started for, so
/// the session needs you, for that, since it was stuck. What the session needs you for itself
/// comes first (an approval, a question, a reply that asks you something), one that failed says
/// so, and one taking a turn goes on working until it's over: as needing you, its turn would read
/// as over to everything that stops it or sends to it (`harness::turn_running`). The start's line
/// under it is there either way.
pub fn overlay(s: &mut Session, waits: Option<&Waits>) {
    let Some(w) = waits else { return };
    let excerpt = match &w.asks {
        Some(asks) => format!("{START_WAITS}{}: {asks}", w.harness),
        None => format!("{START_WAITS}{} hasn't started in {}", w.harness, w.terminal),
    };
    crate::board::apply_start_waits(s, w.since, excerpt);
}

/// The starts still waiting for their session (`origins::waiting_for`) that a session asked for,
/// by that session's key, the latest first, each with what its terminal showed when last read,
/// and its process where that read was sure of it (`read`). The choices go only with a process to
/// press them in.
pub fn by_session(waiting: &[Pending], board: &Board, screens: &Screens, word_of: impl Fn(&str) -> String, now: i64) -> BTreeMap<String, Vec<Starting>> {
    let mut out: BTreeMap<String, Vec<Starting>> = BTreeMap::new();
    for p in waiting.iter().filter(|p| !p.from.is_empty()) {
        let pid = screens.pid(p.at);
        out.entry(p.from.clone()).or_default().push(Starting {
            at: p.at,
            account: p.account.clone(),
            harness: word_of(&p.account),
            lane: p.lane.clone(),
            place: crate::origins::place_of(board, &p.lane),
            helper: p.helper,
            opens: p.opens.clone(),
            terminal: p.terminal.then(|| board.apps.terminal.clone()),
            stuck: p.stuck(now),
            screen: screens.screen(p.at).map(String::from),
            pid,
            choices: screens.screen(p.at).filter(|_| p.stuck(now) && pid.is_some()).map(choices).unwrap_or_default(),
        });
    }
    for starts in out.values_mut() {
        starts.sort_by(|a, b| b.at.cmp(&a.at));
    }
    out
}

/// The start made `at` that a session's line lists (`Board.starting`).
pub fn find(board: &Board, at: i64) -> Option<&Starting> {
    board.starting.values().flatten().find(|s| s.at == at)
}

/// What the terminals of starts waiting in one showed when last read, read off the engine's
/// thread (`read`): one read at a time, each start's at most every `READ_EVERY_MS`.
#[derive(Default)]
pub struct Screens {
    /// By the start's `at`.
    read: HashMap<i64, Read>,
    inflight: bool,
}

struct Read {
    /// When it was last asked for.
    asked: Option<i64>,
    screen: Option<String>,
    /// Its harness's process, as that read found it.
    pid: Option<u32>,
    /// The last process a read was sure was its own, kept through reads that weren't sure of one
    /// until a read says it ended (`ended`). A read can go by the tick's listing from before the
    /// process ended and find nothing (the live look at its start and folder finds no process),
    /// and the next would then have nothing to ask after.
    own: Option<u32>,
}

/// A start whose terminal is to be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub at: i64,
    pub lane: String,
    pub opens: Option<String>,
    /// The last process a read was sure was its harness's (`Read::own`): one no longer listed
    /// running its prompt has ended (`ended`).
    pub pid: Option<u32>,
}

impl Ask {
    /// A start waiting for its session, as its terminal is looked for (`process_of`).
    pub fn of(p: &Pending) -> Ask {
        Ask { at: p.at, lane: p.lane.clone(), opens: p.opens.clone(), pid: None }
    }
}

impl Screens {
    /// The starts whose terminals are due to be read at `now`: waiting in one `READ_AFTER_MS` or
    /// more (`Pending::in_terminal`) and not asked for in `READ_EVERY_MS`; none while a read is on
    /// its way. What it asks for is marked asked, so a read that falls over isn't asked again at
    /// once, and the starts no longer waiting are forgotten.
    pub fn due(&mut self, waiting: &[Pending], now: i64) -> Vec<Ask> {
        self.read.retain(|at, _| waiting.iter().any(|p| p.at == *at));
        if self.inflight {
            return Vec::new();
        }
        let mut asks = Vec::new();
        for p in waiting.iter().filter(|p| p.in_terminal(now) && now - p.at >= READ_AFTER_MS) {
            let read = self.read.entry(p.at).or_insert(Read { asked: None, screen: None, pid: None, own: None });
            if read.asked.is_none_or(|asked| now - asked >= READ_EVERY_MS) {
                read.asked = Some(now);
                asks.push(Ask { pid: read.own, ..Ask::of(p) });
            }
        }
        self.inflight = !asks.is_empty();
        asks
    }

    /// A read is over: each start's process and screen, none where they couldn't be found or read;
    /// or nothing when the read fell over or never ran, which leaves what was read before.
    /// Whether what a start's terminal shows, or the process found there, changed.
    pub fn on_read(&mut self, found: Option<Vec<Found>>) -> bool {
        self.inflight = false;
        let mut changed = false;
        for f in found.unwrap_or_default() {
            // A start gone since it was asked for is forgotten, not brought back.
            let Some(read) = self.read.get_mut(&f.at) else { continue };
            changed |= read.screen != f.screen || read.pid != f.pid;
            read.screen = f.screen;
            read.pid = f.pid;
            read.own = if f.ended { None } else { f.pid.or(read.own) };
        }
        changed
    }

    /// Has the start made `at` read again at the next look, not `READ_EVERY_MS` after the last:
    /// it was just answered, and what its terminal shows next (another screen, or its session
    /// starting) is wanted now.
    pub fn again(&mut self, at: i64) {
        if let Some(read) = self.read.get_mut(&at) {
            read.asked = None;
        }
    }

    /// What the start made `at` showed when its terminal was last read.
    pub fn screen(&self, at: i64) -> Option<&str> {
        self.read.get(&at).and_then(|r| r.screen.as_deref())
    }

    /// The process of the start made `at`, as its terminal's last read found it.
    pub fn pid(&self, at: i64) -> Option<u32> {
        self.read.get(&at).and_then(|r| r.pid)
    }
}

/// What a read found of one start's terminal (`read`).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub at: i64,
    pub pid: Option<u32>,
    pub screen: Option<String>,
    /// The process its last read was sure of has ended without making its session (`ended`).
    pub ended: bool,
}

/// Reads each start's terminal, its harness's process found among those `listed`: the foot of
/// what its tab shows (`foot`), none where its terminal can't be read (Ghostty) or its process
/// isn't found; and the process, where it's sure to be the start's own (`process_of`), so that
/// what's done to it is done to that start: among `waiting`, every start still waiting in a
/// terminal, none other could claim it. A read that fails says nothing more than one that can't
/// be made: the notice goes on guessing, as it did before reads. One whose process has ended
/// since the last read says so (`ended`), and nothing else.
pub fn read(asks: &[Ask], waiting: &[Ask], listed: &[PsLine]) -> Vec<Found> {
    asks.iter()
        .map(|a| {
            if ended(a, listed) {
                return Found { at: a.at, pid: None, screen: None, ended: true };
            }
            let found = process_of(a, waiting, listed, crate::procs::proc_start_ms, crate::procs::cwd_of);
            let screen = found.and_then(|(pid, _)| crate::launch::screen_of(pid, Path::new(&a.lane)).ok().flatten()).and_then(|text| foot(&text));
            Found { at: a.at, pid: found.filter(|(_, named)| *named).map(|(pid, _)| pid), screen, ended: false }
        })
        .collect()
}

/// Whether the process a start's last read was sure of (`Ask::pid`) has ended without making
/// its session: `listed` has nothing by its number that still runs the start's prompt
/// (`runs_it`). Its session would have taken the start off the list of those waiting, and so
/// off the reads, had it made one. A start whose process was never sure to be its own says
/// nothing, nor does a listing that fell over (none).
fn ended(ask: &Ask, listed: &[PsLine]) -> bool {
    !listed.is_empty() && ask.pid.is_some_and(|pid| !listed.iter().any(|l| l.pid == pid && runs_it(&l.command, ask.opens.as_deref())))
}

/// The process of the harness a start runs in its terminal, among the processes on a terminal
/// that began (`began`) in its worktree (`cwd`) as the start was asked for: those whose command
/// line has the prompt's first words where there are any, else all of them; the latest of those
/// to begin, when they're all on one terminal; and whether it's sure to be the start's own: found
/// by the prompt (`runs_it`), and no other start of `waiting` in the worktree, asked for as it
/// began, opens so too. None when nothing says which: two starts there then with the same
/// opening (one agent's two reviewers) are on two terminals, and a terminal that might be the
/// other's is never read as this one's. With one of those gone, the one left is found by both
/// in the same listing, and it's sure to be neither's: a stop meant for the one that's gone
/// would close the other's tab.
fn process_of(ask: &Ask, waiting: &[Ask], listed: &[PsLine], began: impl Fn(u32) -> Option<i64>, cwd: impl Fn(u32) -> Option<PathBuf>) -> Option<(u32, bool)> {
    let lane = Path::new(&ask.lane);
    let real = dunce::canonicalize(lane).ok();
    let here: Vec<(&PsLine, i64)> = listed
        .iter()
        .filter(|l| on_terminal(&l.tty))
        .filter_map(|l| began(l.pid).map(|t| (l, t)))
        .filter(|(_, t)| *t >= ask.at - PENDING_SLACK_MS && *t <= ask.at + LAUNCH_MS)
        .filter(|(l, _)| cwd(l.pid).is_some_and(|d| d == lane || real.as_ref() == Some(&d)))
        .collect();
    let named: Vec<&(&PsLine, i64)> = here.iter().filter(|(l, _)| runs_it(&l.command, ask.opens.as_deref())).collect();
    let by_prompt = !named.is_empty();
    let these = if by_prompt { named } else { here.iter().collect() };
    let tty = &these.first()?.0.tty;
    if these.iter().any(|(l, _)| &l.tty != tty) {
        return None;
    }
    let (line, t) = these.into_iter().max_by_key(|(_, t)| *t)?;
    let rival = |o: &Ask| o.at != ask.at && o.lane == ask.lane && *t >= o.at - PENDING_SLACK_MS && *t <= o.at + LAUNCH_MS && runs_it(&line.command, o.opens.as_deref());
    Some((line.pid, by_prompt && !waiting.iter().any(rival)))
}

/// Whether a process's command line has the prompt a start opened with (`first_words`), which
/// says it's that start's harness: Codex takes the prompt as an argument. Never for a prompt too
/// short to tell from another's.
fn runs_it(command: &str, opens: Option<&str>) -> bool {
    opens.and_then(first_words).is_some_and(|w| collapsed(command).contains(w.as_str()))
}

/// `ps` names a terminal (`ttys004`); `??` is none.
pub(crate) fn on_terminal(tty: &str) -> bool {
    !tty.is_empty() && tty != "??" && tty != "-"
}

/// The first words of a prompt's opening as its harness's command line has them: up to
/// `MATCH_CHARS`, before anything `util::one_line` may have changed (a link, emphasis, where it
/// was cut). None when that's too little to tell one prompt from another.
fn first_words(opens: &str) -> Option<String> {
    let mut out = String::new();
    for w in opens.split_whitespace() {
        if w.contains(['[', ']', '*', '…']) || (!out.is_empty() && out.chars().count() + 1 + w.chars().count() > MATCH_CHARS) {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    (out.chars().count() >= MATCH_MIN).then_some(out)
}

/// A command line with each run of whitespace one space, as an opening has it.
fn collapsed(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a terminal UI asks at the foot of its screen: the last `FOOT_LINES` lines with something
/// on them, a run of blank lines between them kept as one, without the lines that only draw a
/// box, moved left as far as they all go. None for a screen with nothing on it.
pub fn foot(screen: &str) -> Option<String> {
    let mut kept: Vec<&str> = Vec::new();
    let mut lines = 0;
    for l in screen.lines().rev().map(str::trim_end).filter(|l| !draws_a_box(l)) {
        if l.is_empty() {
            if kept.last().is_some_and(|k| !k.is_empty()) {
                kept.push("");
            }
            continue;
        }
        if lines == FOOT_LINES {
            break;
        }
        kept.push(l);
        lines += 1;
    }
    while kept.last() == Some(&"") {
        kept.pop();
    }
    kept.reverse();
    let indent = kept.iter().filter(|l| !l.is_empty()).map(|l| l.len() - l.trim_start_matches(' ').len()).min()?;
    Some(kept.iter().map(|l| l.get(indent..).unwrap_or_default()).collect::<Vec<_>>().join("\n"))
}

/// A line of nothing but box drawing (`╭───╮`, `│ │`), which says nothing in a few lines of text.
fn draws_a_box(line: &str) -> bool {
    line.chars().any(|c| !c.is_whitespace()) && line.chars().all(|c| c.is_whitespace() || ('\u{2500}'..='\u{257F}').contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OriginHow;

    const AT: i64 = 1_000_000_000;

    /// What a read found of a start sitting on Codex's hooks review, its process 42.
    fn hooks(at: i64) -> Found {
        Found { at, pid: Some(42), screen: foot(HOOKS), ended: false }
    }

    fn pending(from: &str, at: i64) -> Pending {
        Pending { from: from.into(), how: OriginHow::Started, lane: "/r/app".into(), account: "codex".into(), at, helper: true, report: true, opens: Some("Draft the release notes for northwind from the merged PRs".into()), terminal: true }
    }

    fn ps(pid: u32, tty: &str, command: &str) -> PsLine {
        PsLine { pid, ppid: 1, tty: tty.into(), cpu: None, command: command.into() }
    }

    /// What Rex gave of a Codex helper's tab that sat on its hooks review (2026-11-15).
    const HOOKS: &str = "\n  Hooks need review\n  3 hooks are new or changed.\n  Hooks can run outside the sandbox after you trust them.\n\n\n› 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting (hooks won't run)\n\n  enter confirm · esc skip\n";

    #[test]
    fn a_screens_foot_keeps_what_it_asks_with_its_gaps_and_without_its_boxes() {
        assert_eq!(
            foot(HOOKS).as_deref(),
            Some("  Hooks need review\n  3 hooks are new or changed.\n  Hooks can run outside the sandbox after you trust them.\n\n› 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting (hooks won't run)\n\n  enter confirm · esc skip")
        );
        // Moved left as far as every line goes; a box's edges and the lines above the last twelve
        // go.
        let boxed = format!("╭──────╮\n│ >_ OpenAI Codex │\n╰──────╯\n{}", (1..=14).map(|i| format!("    line {i}")).collect::<Vec<_>>().join("\n"));
        let kept = foot(&boxed).unwrap();
        assert_eq!(kept.lines().next(), Some("line 3"));
        assert_eq!(kept.lines().count(), 12);
        assert_eq!(foot("\n   \n"), None);
    }

    #[test]
    fn a_starts_harness_is_found_by_its_prompt_else_alone_in_its_worktree() {
        let ask = Ask { at: AT, lane: "/r/app".into(), opens: Some("Draft the release notes for northwind from the merged PRs, with a deadline of the 24th and …".into()), pid: None };
        let began = |pid: u32| Some(match pid {
            1 => AT - 3_600_000,
            _ => AT + 1_500 + pid as i64,
        });
        let at_app = |_: u32| Some(PathBuf::from("/r/app"));
        let listed = [
            ps(1, "ttys001", "codex -- Draft the release notes for northwind from the merged PRs"),
            ps(2, "ttys010", "/bin/zsh -l"),
            ps(3, "ttys010", "codex -c check_for_update_on_startup=false -- Draft the release notes  for northwind from the merged PRs, with"),
            ps(4, "??", "codex app-server -- Draft the release notes for northwind from the merged PRs"),
        ];
        // The one started then, on a terminal, whose command has the prompt: not an older run of
        // the same prompt, nor one with no terminal.
        assert_eq!(process_of(&ask, &[], &listed, began, at_app), Some((3, true)));
        // An opening its command line doesn't have: the latest in the worktree, its terminal the
        // only one that began there then, read but not sure to be the start's.
        let other = Ask { opens: Some("Something else entirely, typed in".into()), ..ask.clone() };
        assert_eq!(process_of(&other, &[], &listed, began, at_app), Some((3, false)));
        // Two terminals began there then: nothing says which.
        let two = [ps(2, "ttys010", "/bin/zsh -l"), ps(5, "ttys011", "/bin/zsh -l")];
        assert_eq!(process_of(&other, &[], &two, began, at_app), None);
        // None in its worktree.
        assert_eq!(process_of(&other, &[], &listed[1..2], began, |_| Some(PathBuf::from("/r/elsewhere"))), None);
        // The same prompt started in another worktree then is that one's, however late; and two
        // of it in this one are on two terminals, so neither is read as this start's.
        let twins = [ps(3, "ttys010", "codex -- Draft the release notes for northwind from the merged PRs"), ps(7, "ttys012", "codex -- Draft the release notes for northwind from the merged PRs")];
        let other_place = |pid: u32| Some(PathBuf::from(if pid == 7 { "/r/other" } else { "/r/app" }));
        assert_eq!(process_of(&ask, &[], &twins, began, other_place), Some((3, true)));
        assert_eq!(process_of(&ask, &[], &twins, began, at_app), None);
        // Two waiting with the same opening, one gone: the one left is found by both, and is
        // neither's to act on, whichever read comes first; a start in another worktree, asked for
        // long before, or opening otherwise, takes nothing from it.
        let twin = Ask { at: AT + 120_000, ..ask.clone() };
        let left = [ps(7, "ttys012", "codex -- Draft the release notes for northwind from the merged PRs")];
        let late = |pid: u32| Some(if pid == 7 { AT + 121_000 } else { AT });
        assert_eq!(process_of(&ask, &[ask.clone(), twin.clone()], &left, late, at_app), Some((7, false)));
        assert_eq!(process_of(&twin, &[ask.clone(), twin.clone()], &left, late, at_app), Some((7, false)));
        for apart in [Ask { lane: "/r/other".into(), ..twin.clone() }, Ask { at: AT + 120_000 - LAUNCH_MS - PENDING_SLACK_MS - 1, ..twin.clone() }, Ask { opens: Some("Something else entirely, typed in".into()), ..twin.clone() }] {
            assert_eq!(process_of(&twin, &[apart.clone(), twin.clone()], &left, late, at_app), Some((7, true)), "{apart:?}");
        }
        // Its command line, as a stop asks again: the prompt's, not another program's, nor any
        // for a prompt too short to go by.
        assert!(runs_it("codex -c check_for_update_on_startup=false -- Draft the release  notes for northwind from the merged PRs", ask.opens.as_deref()));
        assert!(!runs_it("/bin/zsh -l", ask.opens.as_deref()));
        assert!(!runs_it("codex -- Hi", Some("Hi")));
        // Too little of an opening to go by.
        assert_eq!(first_words("Hi"), None);
        assert_eq!(first_words("Look at [the PR](https://example.com) and …"), None);
        assert_eq!(first_words("Review the **branch** now").as_deref(), None);
        assert_eq!(first_words("Review the changes on this branch, then **say**").as_deref(), Some("Review the changes on this branch, then"));
    }

    #[test]
    fn a_starts_screen_is_read_a_while_on_and_again_now_and_then() {
        let start = pending("claude:claude:boss", AT);
        let mut screens = Screens::default();
        // Not in its first minute.
        assert!(screens.due(&[start.clone()], AT + 30_000).is_empty());
        let asks = screens.due(&[start.clone()], AT + READ_AFTER_MS);
        assert_eq!(asks, [Ask { at: AT, lane: "/r/app".into(), opens: start.opens.clone(), pid: None }]);
        // Not again while that read is on its way, nor soon after it.
        assert!(screens.due(&[start.clone()], AT + READ_AFTER_MS + 1_000).is_empty());
        assert!(screens.on_read(Some(vec![hooks(AT)])));
        assert_eq!(screens.screen(AT).map(|s| s.lines().next()), Some(Some("  Hooks need review")));
        assert_eq!(screens.pid(AT), Some(42));
        assert!(screens.due(&[start.clone()], AT + READ_AFTER_MS + 5_000).is_empty());
        // Read again later; the same screen changes nothing, and a read that fell over keeps it.
        assert_eq!(screens.due(&[start.clone()], AT + READ_AFTER_MS + READ_EVERY_MS).len(), 1);
        assert!(!screens.on_read(Some(vec![hooks(AT)])));
        assert_eq!(screens.due(&[start.clone()], AT + READ_AFTER_MS + 2 * READ_EVERY_MS).len(), 1);
        assert!(!screens.on_read(None));
        assert!(screens.screen(AT).is_some());
        // Just answered, it's read again at the next look; its process found elsewhere is a change.
        screens.again(AT);
        assert_eq!(screens.due(&[start.clone()], AT + READ_AFTER_MS + 2 * READ_EVERY_MS + 1_000).len(), 1);
        assert!(screens.on_read(Some(vec![Found { pid: Some(43), ..hooks(AT) }])));
        // Not one started outside a terminal, nor without a prompt, nor once it's no longer
        // waiting, which forgets what it showed.
        let mut fresh = Screens::default();
        assert!(fresh.due(&[Pending { terminal: false, ..start.clone() }, Pending { opens: None, ..start.clone() }], AT + READ_AFTER_MS).is_empty());
        assert!(screens.due(&[], AT + READ_AFTER_MS + 3 * READ_EVERY_MS).is_empty());
        assert_eq!(screens.screen(AT), None);
    }

    #[test]
    fn a_start_whose_process_ended_without_its_session_says_so() {
        let start = pending("claude:claude:boss", AT);
        let mut screens = Screens::default();
        // Its first read has no process to ask after; the next asks after the one it found.
        assert_eq!(screens.due(&[start.clone()], AT + READ_AFTER_MS)[0].pid, None);
        screens.on_read(Some(vec![hooks(AT)]));
        let ask = screens.due(&[start.clone()], AT + READ_AFTER_MS + READ_EVERY_MS).remove(0);
        assert_eq!(ask.pid, Some(42));
        let codex = ps(42, "ttys040", "codex -c check_for_update_on_startup=false -- Draft the release notes for northwind from the merged PRs");
        let shell = ps(41, "ttys040", "-/bin/zsh");
        assert!(!ended(&ask, &[shell.clone(), codex]));
        // Gone with its tab's shell left (the agent that started it stopped it, 2026-12-16), or
        // its number another program's by now.
        assert!(ended(&ask, &[shell.clone()]));
        assert!(ended(&ask, &[shell.clone(), ps(42, "??", "/usr/libexec/trustd")]));
        // A listing that fell over says nothing, nor does a start whose process was never sure to
        // be its own.
        assert!(!ended(&ask, &[]));
        assert!(!ended(&Ask { pid: None, ..ask.clone() }, &[shell.clone()]));
        // A read by a listing from before it ended finds nothing sure (its start and folder are
        // asked of it live), and the next still asks after it.
        assert!(screens.on_read(Some(vec![Found { at: AT, pid: None, screen: None, ended: false }])));
        assert_eq!(screens.pid(AT), None);
        let ask = screens.due(&[start.clone()], AT + READ_AFTER_MS + 2 * READ_EVERY_MS).remove(0);
        assert_eq!(ask.pid, Some(42));
        // Its read says only that it ended, and the next asks after no process.
        let found = read(&[ask.clone()], &[ask], &[shell]);
        assert_eq!(found, [Found { at: AT, pid: None, screen: None, ended: true }]);
        // Nothing it shows changed (the engine forgets the start: engine/polls.rs `on_screens`).
        assert!(!screens.on_read(Some(found)));
        assert_eq!(screens.due(&[start], AT + READ_AFTER_MS + 3 * READ_EVERY_MS)[0].pid, None);
    }

    #[test]
    fn a_sessions_starts_are_listed_under_it_the_latest_first() {
        let boss = "claude:claude:boss";
        let mut board = Board { lanes: vec![crate::fixtures::lane("/r/app", vec![])], ..Board::default() };
        board.apps.terminal = "Rex".into();
        let mut screens = Screens::default();
        let (older, newer) = (pending(boss, AT), Pending { terminal: false, helper: false, ..pending(boss, AT + 60_000) });
        let waiting = [older.clone(), newer.clone(), Pending { from: String::new(), ..pending("", AT) }];
        screens.due(&waiting, AT + 4 * 60_000);
        screens.on_read(Some(vec![hooks(AT)]));
        let listed = by_session(&waiting, &board, &screens, |_| "Codex".into(), AT + 4 * 60_000);
        // Yours, started from no session, is under none.
        assert_eq!(listed.keys().collect::<Vec<_>>(), [boss]);
        let starts = &listed[boss];
        assert_eq!(starts.iter().map(|s| s.at).collect::<Vec<_>>(), [AT + 60_000, AT]);
        let stuck = &starts[1];
        assert_eq!((stuck.harness.as_str(), stuck.place.as_str(), stuck.terminal.as_deref(), stuck.stuck, stuck.helper), ("Codex", "r/app", Some("Rex"), true, true));
        assert!(stuck.screen.as_deref().is_some_and(|s| s.contains("Hooks need review")));
        // Stuck, it offers its screen's choices to answer it with, and its process to act on.
        assert_eq!((stuck.pid, stuck.choices.iter().map(|c| c.words.as_str()).collect::<Vec<_>>()), (Some(42), vec!["Review hooks", "Trust all and continue", "Continue without trusting (hooks won't run)"]));
        // One started in an app waits for nobody to answer a terminal.
        assert_eq!((starts[0].terminal.as_deref(), starts[0].stuck, starts[0].screen.as_deref()), (None, false, None));
        // Read before it's stuck, a screen offers nothing yet: it may still be on its way.
        let early = by_session(&waiting, &board, &screens, |_| "Codex".into(), AT + 2 * 60_000);
        assert!(early[boss][1].choices.is_empty() && !early[boss][1].stuck);
        // Its process found only as the one terminal there (no pid): its screen, nothing to press.
        let mut unsure = Screens::default();
        unsure.due(&waiting, AT + 4 * 60_000);
        unsure.on_read(Some(vec![Found { pid: None, ..hooks(AT) }]));
        let listed = by_session(&waiting, &board, &unsure, |_| "Codex".into(), AT + 4 * 60_000);
        assert!(listed[boss][1].screen.is_some() && listed[boss][1].pid.is_none() && listed[boss][1].choices.is_empty());
    }

    #[test]
    fn a_screens_choices_are_its_marked_list() {
        let foot = foot(HOOKS).unwrap();
        assert_eq!(asks(&foot), "Hooks need review");
        assert_eq!(menu(&foot).map(|m| (m.on, m.choices.len())), Some((1, 3)));
        assert_eq!(choices(&foot)[1], Choice { number: 2, words: "Trust all and continue".into() });
        // Codex's folder trust screen, and Claude Code's marker.
        let trust = "Trust this folder?\n\n› 1. Trust and continue\n  2. Quit\n\n  enter continue · esc quit";
        assert_eq!(menu(trust).map(|m| (m.on, m.choices.len())), Some((1, 2)));
        assert_eq!(menu("Do you want to proceed?\n  1. Yes\n❯ 2. No").map(|m| m.on), Some(2));
        // A numbered list in the question's own words, then the list to pick from.
        let worded = "Two things changed:\n1. The hooks file\n2. The sandbox\nGo on?\n› 1. Yes\n  2. No";
        assert_eq!(menu(worded).map(|m| m.choices.iter().map(|c| c.words.clone()).collect::<Vec<_>>()), Some(vec!["Yes".to_string(), "No".to_string()]));
        // No mark to go by, numbers out of step, or no list at all: nothing to pick from outside.
        assert_eq!(menu("1. Yes\n2. No"), None);
        assert!(choices("› 2. Yes\n  3. No").is_empty());
        assert!(choices("› Ask Codex to do anything").is_empty());
    }

    #[test]
    fn a_choice_is_picked_with_the_arrows_from_the_marked_one_then_return() {
        let foot = foot(HOOKS).unwrap();
        let down = |n: usize| std::iter::repeat_n(Press::Key(Key::Down), n).chain([Press::Key(Key::Return)]).collect::<Vec<_>>();
        assert_eq!(keys_for(&foot, "Hooks need review", 3, "Continue without trusting (hooks won't run)").unwrap(), down(2));
        assert_eq!(keys_for(&foot, "Hooks need review", 1, "Review hooks").unwrap(), down(0));
        let lower = foot.replace("› 1. Review", "  1. Review").replace("  3. Continue", "› 3. Continue");
        assert_eq!(keys_for(&lower, "Hooks need review", 2, "Trust all and continue").unwrap(), vec![Press::Key(Key::Up), Press::Key(Key::Return)]);
        // The screen moved on, or the choice isn't the one you saw: nothing is pressed.
        assert!(keys_for(&foot, "Folder access", 2, "Trust all and continue").is_err());
        assert!(keys_for(&foot, "Hooks need review", 2, "Quit").is_err());
        assert!(keys_for("› Ask Codex to do anything", "Hooks need review", 2, "Trust all and continue").is_err());
    }

    #[test]
    fn a_session_whose_start_is_stuck_needs_you_for_it() {
        let boss = "claude:claude:boss";
        let mut screens = Screens::default();
        let (older, newer) = (pending(boss, AT), pending(boss, AT + 60_000));
        let starts = [newer.clone(), older.clone(), Pending { from: String::new(), ..pending("", AT) }];
        screens.due(&starts, AT + 2 * 60_000);
        screens.on_read(Some(vec![hooks(AT)]));
        // Not before it's stuck; then the start stuck longest, with what its screen asks.
        assert!(waiting(&starts, &screens, |_| "Codex".into(), "Rex", AT + 2 * 60_000).is_empty());
        let now = AT + 10 * 60_000;
        let waits = waiting(&starts, &screens, |_| "Codex".into(), "Rex", now);
        assert_eq!(waits.keys().collect::<Vec<_>>(), [boss]);
        assert_eq!(waits[boss], Waits { since: AT + crate::origins::STUCK_MS, harness: "Codex".into(), terminal: "Rex".into(), asks: Some("Hooks need review".into()) });
        let session = |status: Status| Session { status, excerpt: Some("Running `cargo test`".into()), ..crate::fixtures::session(boss) };
        for status in [Status::Idle, Status::Unread, Status::Stopped] {
            let mut s = session(status);
            overlay(&mut s, waits.get(boss));
            assert_eq!((s.status, s.status_since, s.excerpt.as_deref(), s.need()), (Status::Needs, Some(AT + crate::origins::STUCK_MS), Some("Its helper waits · Codex: Hooks need review"), Some(crate::model::Need::Start)), "{status:?}");
            assert!(!s.waits_at_a_prompt());
        }
        // A screen that couldn't be read says where it waits.
        let mut idle = session(Status::Idle);
        overlay(&mut idle, Some(&Waits { asks: None, ..waits[boss].clone() }));
        assert_eq!(idle.excerpt.as_deref(), Some("Its helper waits · Codex hasn't started in Rex"));
        // What it needs you for itself comes first; a failed or put-away one stays as it is; and
        // one taking a turn works on, its turn still running for Stop and Send now to go by.
        for mut s in [Session { asks: true, ..session(Status::Needs) }, session(Status::Error), Session { archived: true, ..session(Status::Idle) }, session(Status::Working)] {
            let before = (s.status, s.excerpt.clone(), s.asks);
            overlay(&mut s, waits.get(boss));
            assert_eq!((s.status, s.excerpt.clone(), s.asks), before);
        }
    }
}
