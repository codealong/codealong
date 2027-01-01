//! Closing the sessions that sat idle a long while and want nothing from you. It's a one-off
//! action: `plan` says what would close and why, and `close` closes the ones you kept ticked,
//! checking each again first. A session in a Ghostty, iTerm2, Terminal or Rex tab closes with its tab,
//! and one in tmux with its pane, which ends the agent's process; a background job is stopped by
//! its harness. Either way its
//! conversation stays on disk and resumes like any other.
//!
//! A session closes only when it's idle or unread, has been quiet for the whole wait, left
//! nothing running in the background, and its last reply asks you nothing: by Jev's read when
//! `[decisions] sessions` has one, else by the reply not ending in a question. A terminal closes only
//! when every session in it can.
//!
//! Asked to archive them too, it does to each what Mark as done does (`actions::done`): marks it
//! seen and archives it, so it leaves every list but Done & Archived, and it's Done while the
//! worktree made for it is kept. What Codealong can't end (an app's
//! session, one it runs itself, one in a terminal it can't close) is then listed to be archived
//! only, and stays open where it is.
//!
//! A session's menu closes that one session (`close_one`) without those checks: you picked it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::{Board, Harness, Lane, Runs, Session, Status};
use crate::util::DAY_MS;

/// How a session the plan lists ends.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "IdleEnds"))]
#[serde(rename_all = "camelCase")]
pub enum Ends {
    /// Its terminal tab closes, and its agent's process with it.
    Terminal,
    /// Its background job stops (`Adapter::stop`).
    Job,
    /// Its hosted session closes in Codealong's ACP adapter (`acp::close`), ending its
    /// per-session worker process while keeping its conversation to resume on the next prompt.
    Hosted,
    /// Nothing Codealong can do ends it, so it's only archived: listed only when that's asked.
    Archive,
}

/// A session that can close, or a terminal, named by the session it shows.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Idle {
    pub key: String,
    pub title: String,
    pub account: String,
    pub harness: Harness,
    pub ends: Ends,
    /// The process whose terminal closes.
    pub pid: Option<u32>,
    pub cwd: String,
    /// The worktree it's listed under (a lane id), and its short name.
    pub worktree: String,
    pub callsign: String,
    pub last_activity: i64,
    /// Why it can close, in words, and where it stays open when it's only archived.
    pub why: String,
    /// The other sessions its terminal shows (one OpenCode terminal can show several), which
    /// close with it, and are archived with it when that's asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<String>,
}

/// A live session that stays open, and why.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "IdleKept"))]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    pub key: String,
    pub title: String,
    pub account: String,
    pub why: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "IdlePlan"))]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub after_ms: i64,
    /// Whether what closes is archived too, and what can't close is archived only.
    #[serde(default)]
    pub archive: bool,
    pub close: Vec<Idle>,
    pub kept: Vec<Kept>,
}

/// What closing one session did.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "CloseOutcome"))]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub key: String,
    pub title: String,
    /// What was to end it, when the plan still listed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<Ends>,
    /// Its terminal closed or its job stopped.
    pub closed: bool,
    pub archived: bool,
    /// Everything asked of it was done.
    pub ok: bool,
    pub message: String,
}

/// Whether a live session may close: `Ok` with why, `Err` with why not.
pub fn verdict(s: &Session, now: i64, after_ms: i64) -> Result<String, String> {
    match s.status {
        Status::Needs => return Err("needs you".into()),
        Status::Error => return Err("last turn failed".into()),
        Status::Working => return Err("working".into()),
        Status::Idle | Status::Unread | Status::Stopped => {}
    }
    if s.background.is_some() {
        return Err("running a command in the background".into());
    }
    if s.stalled_since.is_some() {
        return Err("stuck mid-turn".into());
    }
    let quiet = now - s.last_activity;
    if quiet < after_ms {
        return Err(if quiet < 120_000 { "active just now".into() } else { format!("active {} ago", span(quiet)) });
    }
    let mut why = vec![format!("idle {}", span(quiet))];
    if s.status == Status::Unread {
        why.push("last reply unread".into());
    }
    let read = s.insight.as_ref().and_then(|i| i.asks_you.map(|_| i.landing.as_deref()));
    if crate::board::reply_asks(s) {
        return Err(if read.is_some() { "last reply may ask you something" } else { "last reply asks a question" }.into());
    }
    match read {
        Some(Some("blocked")) => return Err("says it's blocked".into()),
        Some(landing) => why.push(match landing.filter(|l| *l != "none") {
            Some(l) => format!("reads as asking nothing, work {l}"),
            None => "reads as asking nothing".into(),
        }),
        None => why.push("last reply asks nothing".into()),
    }
    Ok(why.join(" · "))
}

/// What would close: every live session on the board. A terminal's sessions are grouped by its
/// process (one terminal can show several OpenCode sessions), and it closes only where all of
/// them agree; a background job stops on its own, and a hosted session whose ACP adapter can
/// close and resume it (`hosted_closable`) closes its worker. With `archive`, a session that could
/// close but that Codealong can't end is listed to be archived only. `closable` says whether a
/// process runs in a tab Codealong can close: Ghostty's, iTerm2's, Terminal's or Rex's.
#[cfg(test)]
pub fn plan(board: &Board, now: i64, after_ms: i64, archive: bool, closable: impl Fn(u32) -> bool, hosted_closable: impl Fn(&str, Harness) -> bool) -> Plan {
    plan_in(board, &crate::archived::ArchivedIndex::default(), now, after_ms, archive, closable, hosted_closable)
}

/// `plan` across both the live board and extracted `archived` sessions, so a running archived
/// session sharing a terminal PID holds the terminal open and isn't closed out from under it.
pub fn plan_in(
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    now: i64,
    after_ms: i64,
    archive: bool,
    closable: impl Fn(u32) -> bool,
    hosted_closable: impl Fn(&str, Harness) -> bool,
) -> Plan {
    let mut seen = HashSet::new();
    let mut by_pid: BTreeMap<u32, Vec<(&Session, &Lane)>> = BTreeMap::new();
    let mut out = Plan { after_ms, archive, ..Plan::default() };
    let all = board
        .lanes
        .iter()
        .flat_map(|lane| lane.sessions.iter().map(move |s| (s, lane)))
        .chain(archived.iter().map(|(lane, s)| (s, lane)));
    for (s, lane) in all {
        if s.visitor.is_some() || !s.live || !seen.insert(s.key.as_str()) {
            continue;
        }
        match s.runs() {
            Runs::Job => match verdict(s, now, after_ms) {
                Ok(why) => out.close.push(idle(s, lane, Ends::Job, why)),
                Err(why) => out.kept.push(kept(s, why)),
            },
            Runs::Tab(pid) => by_pid.entry(pid).or_default().push((s, lane)),
            Runs::App => out.stays(s, lane, now, format!("in {}", crate::harness::adapter(s.harness).app())),
            Runs::Hosted if hosted_closable(&s.key, s.harness) => match verdict(s, now, after_ms) {
                Ok(why) => out.close.push(idle(s, lane, Ends::Hosted, why)),
                Err(why) => out.kept.push(kept(s, why)),
            },
            Runs::Hosted => out.stays(s, lane, now, "in Codealong".into()),
            Runs::NoTab | Runs::Nowhere => out.stays(s, lane, now, NO_TAB.into()),
        }
    }
    for (pid, sessions) in by_pid {
        if !closable(pid) {
            for (s, lane) in sessions {
                out.stays(s, lane, now, NO_TAB.into());
            }
            continue;
        }
        let verdicts: Vec<_> = sessions.iter().map(|(s, _)| verdict(s, now, after_ms)).collect();
        if let Some(i) = verdicts.iter().position(|v| v.is_err()) {
            // One that can't close holds its terminal open for the others too.
            let (holds, held) = (sessions[i].0, verdicts[i].clone().unwrap_err());
            for ((s, lane), v) in sessions.iter().zip(verdicts) {
                match v {
                    Ok(why) if archive => out.close.push(idle(s, lane, Ends::Archive, format!("{why} · its terminal stays open for “{}”", holds.title))),
                    _ => out.kept.push(kept(s, held.clone())),
                }
            }
            continue;
        }
        // The newest session names the terminal: it's the one the tab shows.
        let i = (0..sessions.len()).max_by_key(|&i| sessions[i].0.last_activity).expect("a group has a session");
        let (s, lane) = sessions[i];
        let mut terminal = idle(s, lane, Ends::Terminal, verdicts[i].clone().unwrap_or_default());
        terminal.pid = Some(pid);
        terminal.with = sessions.iter().filter(|(o, _)| o.key != s.key).map(|(o, _)| o.key.clone()).collect();
        out.close.push(terminal);
    }
    out.close.sort_by_key(|c| c.last_activity);
    out
}

/// Where a session in a terminal Codealong can't close stays open: tmux, an editor's terminal.
const NO_TAB: &str = "in a terminal Codealong can't close";

impl Plan {
    /// A session that may close but stays open `place` whatever Codealong does: archived only
    /// when that's asked, else kept, saying where.
    fn stays(&mut self, s: &Session, lane: &Lane, now: i64, place: String) {
        match verdict(s, now, self.after_ms) {
            Ok(why) if self.archive => self.close.push(idle(s, lane, Ends::Archive, format!("{why} · stays open {place}"))),
            Ok(_) => self.kept.push(kept(s, place)),
            Err(why) => self.kept.push(kept(s, why)),
        }
    }
}

fn idle(s: &Session, lane: &Lane, ends: Ends, why: String) -> Idle {
    Idle {
        key: s.key.clone(),
        title: s.title.clone(),
        account: s.account.clone(),
        harness: s.harness,
        ends,
        pid: None,
        cwd: s.cwd.clone(),
        worktree: lane.id.clone(),
        callsign: lane.callsign.clone(),
        last_activity: s.last_activity,
        why,
        with: Vec::new(),
    }
}

fn kept(s: &Session, why: String) -> Kept {
    Kept { key: s.key.clone(), title: s.title.clone(), account: s.account.clone(), why }
}

/// The plan for the board as it is now, with where each process runs asked of the kernel.
pub fn plan_now(board: &Board, after_ms: i64, archive: bool) -> Plan {
    plan_now_in(board, &crate::archived::ArchivedIndex::default(), after_ms, archive)
}

/// `plan_now` across both the live board and extracted `archived` sessions.
pub fn plan_now_in(board: &Board, archived: &crate::archived::ArchivedIndex, after_ms: i64, archive: bool) -> Plan {
    plan_in(board, archived, crate::util::now_ms(), after_ms, archive, |pid| crate::launch::terminal_kind(pid).is_some_and(|t| t.closes_tabs()), crate::acp::can_hibernate)
}

/// Archives sessions, each marked seen first, as Mark as done does: each key's result, in order.
pub type Archiver<'a> = &'a dyn Fn(&[String]) -> Vec<anyhow::Result<()>>;

/// Closes the sessions of `keys` that the board, looked at again now, still says can close, and
/// with `archive` archives them, and the ones listed to be archived only. One outcome a key, and
/// one for each other session a closed terminal showed.
pub fn close(board: &Board, cfg: &crate::config::Config, keys: &[String], after_ms: i64, archive: Option<Archiver>) -> Vec<Outcome> {
    close_in(board, &crate::archived::ArchivedIndex::default(), cfg, keys, after_ms, archive)
}

/// `close` across both the live board and extracted `archived` sessions.
pub fn close_in(board: &Board, archived_idx: &crate::archived::ArchivedIndex, cfg: &crate::config::Config, keys: &[String], after_ms: i64, archive: Option<Archiver>) -> Vec<Outcome> {
    use crate::util::words;
    let fresh = plan_now_in(board, archived_idx, after_ms, archive.is_some());
    let chosen: Vec<&Idle> = keys.iter().filter_map(|k| fresh.close.iter().find(|c| &c.key == k)).collect();
    // How each ended: the terminals together, each told by a script, then the jobs one by one.
    let mut ended: HashMap<&str, Result<(), String>> = HashMap::new();
    let tabs: Vec<(&Idle, u32)> = chosen.iter().filter(|c| c.ends == Ends::Terminal).filter_map(|c| Some((*c, c.pid?))).collect();
    let targets: Vec<(u32, &Path)> = tabs.iter().map(|(c, pid)| (*pid, Path::new(c.cwd.as_str()))).collect();
    for ((c, _), result) in tabs.iter().zip(crate::launch::close_session_terminals(&targets)) {
        ended.insert(&c.key, result.map_err(words));
    }
    for c in chosen.iter().filter(|c| c.ends == Ends::Job) {
        let stopped = crate::archived::find_with(board, archived_idx, cfg, &c.key)
            .and_then(|(s, account)| crate::harness::adapter(s.harness).stop(&crate::harness::Ctx::of(&account), s));
        ended.insert(&c.key, stopped.map(|_| ()).map_err(words));
    }
    for c in chosen.iter().filter(|c| c.ends == Ends::Hosted) {
        let closed = crate::acp::close(&c.key, c.harness).map(|_| ()).map_err(words);
        ended.insert(&c.key, closed);
    }
    // Then what's archived: what ended, with the other sessions its terminal showed, and what
    // only archiving was asked of. What didn't end stays as it was.
    let mut archived: HashMap<String, Result<(), String>> = HashMap::new();
    if let Some(archive) = archive {
        let keys: Vec<String> = chosen
            .iter()
            .filter(|c| c.ends == Ends::Archive || ended.get(c.key.as_str()).is_some_and(|r| r.is_ok()))
            .flat_map(|c| std::iter::once(c.key.clone()).chain(c.with.iter().cloned()))
            .collect();
        if !keys.is_empty() {
            let results = archive(&keys);
            archived = keys.into_iter().zip(results.into_iter().map(|r| r.map_err(words))).collect();
        }
    }
    let title = |key: &str| board.session(key).or_else(|| archived_idx.get(key)).map(|(_, s)| s.title.clone()).unwrap_or_default();
    let mut out = Vec::new();
    for key in keys {
        let Some(c) = chosen.iter().find(|c| &c.key == key) else {
            let why = fresh.kept.iter().find(|k| &k.key == key).map(|k| format!("Kept open: {}.", k.why)).unwrap_or_else(|| "It isn't running any more.".into());
            out.push(Outcome { key: key.clone(), title: title(key), ends: None, closed: false, archived: false, ok: false, message: why });
            continue;
        };
        for one in std::iter::once(&c.key).chain(&c.with) {
            out.push(outcome(one, title(one), c.ends, ended.get(c.key.as_str()), archive.is_some(), archived.get(one)));
        }
    }
    out
}

/// What closing one session did, with a sentence that says it: `ended` is how its terminal or
/// job went and `archived` how archiving it went, where either was tried; `asked` whether
/// archiving was.
fn outcome(key: &str, title: String, ends: Ends, ended: Option<&Result<(), String>>, asked: bool, archived: Option<&Result<(), String>>) -> Outcome {
    let closed = ended.is_some_and(|r| r.is_ok());
    let is_archived = archived.is_some_and(|r| r.is_ok());
    let did = if ends == Ends::Job { "Stopped" } else { "Closed" };
    let message = match (ends, ended, archived) {
        (Ends::Archive, _, Some(Ok(()))) => "Archived; it stays open where it is.".to_string(),
        (_, Some(Ok(())), Some(Ok(()))) => format!("{did} and archived."),
        (_, Some(Ok(())), Some(Err(e))) => format!("{did}, but it couldn't be archived: {e}"),
        (_, Some(Ok(())), None) => format!("{did}."),
        (_, Some(Err(e)), _) => e.clone(),
        (_, _, Some(Err(e))) => format!("It couldn't be archived: {e}"),
        _ => "Nothing was done.".to_string(),
    };
    let ok = (closed || ends == Ends::Archive) && (is_archived || !asked);
    Outcome { key: key.to_string(), title, ends: Some(ends), closed, archived: is_archived, ok, message }
}

/// `close` for the app, whose engine archives: each session is marked seen, then archived, as
/// Mark as done does, and noted done: the worktree made for one that closed is left to go in a
/// few days, and it's Done until then (actions/done.rs `done_after_close`).
pub fn close_on(engine: &crate::engine::Handle, keys: &[String], after_ms: i64, archive: bool) -> Result<Vec<Outcome>, String> {
    let cfg = crate::config::current().map_err(crate::util::words)?;
    let (board, archived_idx) = engine.snapshot();
    // How each stands as it's closed (dismissed.rs), noted for the ones that are archived.
    let leaving = |key: &String| board.session(key).or_else(|| archived_idx.get(key)).and_then(|(_, s)| crate::dismissed::leaving(&board, s, crate::dismissed::What::CloseIdle, &crate::actions::From::Here));
    let archiver = |keys: &[String]| {
        let leaving: Vec<_> = keys.iter().map(leaving).collect();
        engine.mark_seen(keys.to_vec());
        let archived = engine.archive_all(keys);
        for (leaving, archived) in leaving.iter().zip(&archived) {
            if let (Some(leaving), Ok(())) = (leaving, archived) {
                leaving.note();
            }
        }
        archived
    };
    let out = close_in(&board, &archived_idx, &cfg, keys, after_ms, archive.then_some(&archiver as Archiver));
    let archived: Vec<Session> = out.iter().filter(|o| o.archived).filter_map(|o| board.session(&o.key).or_else(|| archived_idx.get(&o.key)).map(|(_, s)| s.clone())).collect();
    if !archived.is_empty() {
        let closed: Vec<String> = out.iter().filter(|o| o.archived && o.closed).map(|o| o.key.clone()).collect();
        crate::actions::done_after_close(engine, &cfg, &archived, &closed);
    }
    Ok(out)
}

/// Closes one session because you picked Close from its menu, whatever it's doing: its terminal
/// tab closes with it, or, for a background job, its harness stops it. Its conversation stays
/// and resumes like any other. Returns what happened, in a sentence.
pub fn close_one(board: &Board, cfg: &crate::config::Config, key: &str) -> anyhow::Result<String> {
    close_one_in(board, &crate::archived::ArchivedIndex::default(), cfg, key)
}

/// `close_one` across both the live board and extracted `archived` sessions.
pub fn close_one_in(board: &Board, archived: &crate::archived::ArchivedIndex, cfg: &crate::config::Config, key: &str) -> anyhow::Result<String> {
    use anyhow::{anyhow, bail};
    let (s, account) = crate::archived::find_with(board, archived, cfg, key)?;
    let pid = match s.runs() {
        Runs::Nowhere => bail!("It isn't running."),
        Runs::Job => return crate::harness::adapter(s.harness).stop(&crate::harness::Ctx::of(&account), s),
        Runs::Tab(pid) => pid,
        Runs::Hosted => {
            if !crate::acp::can_close(key, s.harness) {
                bail!("Codealong runs it itself, in no terminal.");
            }
            crate::acp::close(key, s.harness)?;
            return Ok(format!("Closed “{}”. Its conversation is kept and resumes on the next prompt.", s.title));
        }
        Runs::App => bail!("It runs in {}; close it there.", crate::harness::adapter(s.harness).app()),
        Runs::NoTab => bail!("It has no terminal Codealong can close."),
    };
    let result = crate::launch::close_session_terminals(&[(pid, std::path::Path::new(&s.cwd))]).pop().unwrap_or_else(|| Err(anyhow!("Nothing was closed.")));
    result.map(|()| format!("Closed the terminal of “{}”. Its conversation is kept and resumes like any other.", s.title))
}

/// What being done with a session ends of it (`actions::done`).
#[derive(Debug, Clone, PartialEq)]
pub enum Ending {
    /// Its terminal tab closes, and its agent's process with it.
    Terminal(u32),
    /// Its harness's exit command is typed into its terminal (`exit`), so the harness cleans up
    /// the worktree it made for it, and the tab closes once the process has ended. One it keeps,
    /// asked, Mark as done then removes as it does a job's.
    Exit(u32),
    /// Its background job stops. Mark as done then removes the worktree its harness made for it
    /// too, when nothing in it would be lost (cleanup.rs `after_end`), which `stop` alone keeps.
    Job,
    /// Its hosted session closes in Codealong's ACP adapter (`acp::close`), ending its
    /// per-session worker process while keeping its conversation on disk.
    Hosted,
    /// Its turn stops: a session Codealong runs, whose process runs other sessions too (or whose
    /// worker closes once its cancelled turn settles).
    Turn,
    /// Nothing; why, when that's worth saying.
    Nothing(Option<String>),
}

/// What being done with `s` ends, as Close does from its menu, less what would end more than it
/// or end work you may not have meant to. Work under way (a turn, or a command its turn left
/// running in the background) ends only with `stop`: until then it's `Err` with what's under
/// way, and nothing is done. A terminal that shows other running sessions too stays open (one
/// OpenCode terminal can show several), and an app's session stays open in the app, which has
/// no way for another program to close it. One that holds a worktree its harness made for it
/// exits its own way when it can (`exits_its_own_way`), so that worktree doesn't outlive it,
/// unless it's one you reuse (`holds_a_reusable`).
#[cfg(test)]
pub fn ending(board: &Board, s: &Session, stop: bool) -> Result<Ending, String> {
    ending_in(board, &crate::archived::ArchivedIndex::default(), s, stop)
}

/// `ending` across both the live board and extracted `archived` sessions, so an archived live
/// session sharing a terminal tab or worktree keeps it from being closed or removed.
pub fn ending_in(board: &Board, archived: &crate::archived::ArchivedIndex, s: &Session, stop: bool) -> Result<Ending, String> {
    ending_with_archived(board, archived, s, stop, crate::acp::can_close)
}

/// `ending`, with `hosted_closable` saying whether a hosted session's ACP adapter can close its
/// per-session worker (`acp::can_close`), across both the live board and extracted `archived`
/// sessions.
pub fn ending_with_archived(
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    s: &Session,
    stop: bool,
    hosted_closable: impl Fn(&str, Harness) -> bool,
) -> Result<Ending, String> {
    ending_for_in(board, archived, s, stop, hosted_closable, |k| crate::acp::pending(k).is_some(), crate::acp::is_running)
}

#[cfg(test)]
fn ending_for(
    board: &Board,
    s: &Session,
    stop: bool,
    hosted_closable: impl Fn(&str, Harness) -> bool,
    hosted_waits: impl Fn(&str) -> bool,
    hosted_running: impl Fn(&str) -> bool,
) -> Result<Ending, String> {
    ending_for_in(board, &crate::archived::ArchivedIndex::default(), s, stop, hosted_closable, hosted_waits, hosted_running)
}

/// `ending_with`, with `hosted_waits` saying whether the hosted session holds a pending ACP
/// permission or form (`acp::pending`), and `hosted_running` whether it has an in-flight ACP turn
/// (`acp::is_running`, which can stay true behind an async Codex `asks_aside` `Status::Needs`).
fn ending_for_in(
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    s: &Session,
    stop: bool,
    hosted_closable: impl Fn(&str, Harness) -> bool,
    hosted_waits: impl Fn(&str) -> bool,
    hosted_running: impl Fn(&str) -> bool,
) -> Result<Ending, String> {
    // A session claimed by `acp::send` or `acp::adopt` before `session/load` / `session/resume`
    // finishes may still have `!s.live` (and `!s.hosted` during `adopt`) on the board, but its
    // pending prompt must still be stopped before archiving.
    let pickup_running = hosted_running(&s.key);
    if !s.live && !pickup_running {
        return Ok(Ending::Nothing(None));
    }
    let hosted = matches!(s.runs(), Runs::Hosted) || pickup_running;
    let waits = hosted && hosted_waits(&s.key);
    let active_hosted_turn = hosted && (hosted_running(&s.key) || (s.live && s.turn_open && !s.left_running()));
    if !stop {
        // What its turn left running is said first: working or not (one whose reply asks you
        // something Needs you while its agents run), it ends with the session.
        if !s.agents.is_empty() {
            let what = if s.agents.len() == 1 { "an agent".to_string() } else { format!("{} agents", s.agents.len()) };
            return Err(format!("“{}” left {what} running in the background.", s.title));
        }
        if let Some(command) = &s.background {
            let what = if command.trim().is_empty() { "a command".to_string() } else { format!("`{}`", crate::util::truncate(command.trim(), 60)) };
            return Err(format!("“{}” left {what} running in the background.", s.title));
        }
        if s.status == Status::Working || (active_hosted_turn && !waits) {
            return Err(format!("“{}” is still working.", s.title));
        }
    }
    Ok(match s.runs() {
        _ if pickup_running && !matches!(s.runs(), Runs::Hosted) => Ending::Turn,
        Runs::Nowhere => Ending::Nothing(None),
        Runs::Hosted if s.status == Status::Working || waits || active_hosted_turn => Ending::Turn,
        Runs::Hosted if hosted_closable(&s.key, s.harness) => Ending::Hosted,
        Runs::Hosted => Ending::Nothing(None),
        Runs::Job => Ending::Job,
        Runs::App => Ending::Nothing(Some(format!("It's still open in {}.", crate::harness::adapter(s.harness).app()))),
        Runs::Tab(pid) => match board
            .lanes
            .iter()
            .flat_map(|l| &l.sessions)
            .chain(archived.iter().map(|(_, o)| o))
            .find(|o| o.key != s.key && o.live && o.pid == Some(pid))
        {
            Some(o) => Ending::Nothing(Some(format!("Its terminal stays open: it shows “{}” too.", o.title))),
            // Not while another session works in that worktree (a helper of its, kept as yours
            // as it's marked done): its harness's exit removes a clean one from under it. Nor
            // from a reusable one, which stays.
            None if exits_its_own_way(s) && !shares_its_worktree(board, archived, s) && !holds_a_reusable(board, s) => Ending::Exit(pid),
            None => Ending::Terminal(pid),
        },
        Runs::NoTab => Ending::Nothing(Some("It has no terminal Codealong can close.".into())),
    })
}

/// Whether another session works in the worktree its harness made for `s` (`own_worktree`, found
/// by its path, as cleanup.rs `after_end` finds it, links and all: `s` or the peer may be listed
/// where it worked last), not one that only visits it: one that runs, archived or not, or one
/// whose work isn't over though it doesn't run (an app's thread between turns, waiting on you).
fn shares_its_worktree(board: &Board, archived: &crate::archived::ArchivedIndex, s: &Session) -> bool {
    let Some(own) = s.own_worktree.as_deref().map(Path::new) else { return false };
    let real = dunce::canonicalize(own).ok();
    let in_own = |p: &str| {
        !p.is_empty() && {
            let path = Path::new(p);
            path == own || path.starts_with(own) || real.as_deref().is_some_and(|r| dunce::canonicalize(path).is_ok_and(|c| c == r || c.starts_with(r)))
        }
    };
    let holds_lane = |l: &Lane| l.device.is_none() && (Path::new(&l.path) == own || real.as_deref().is_some_and(|r| dunce::canonicalize(&l.path).is_ok_and(|p| p == r)));
    let holds = |l: &Lane, o: &Session| {
        l.device.is_none()
            && o.key != s.key
            && o.visitor.is_none()
            && (o.live || (!o.archived && o.unfinished()))
            && (holds_lane(l) || in_own(&o.cwd) || o.own_worktree.as_deref().is_some_and(&in_own))
    };
    board.lanes.iter().any(|l| l.sessions.iter().any(|o| holds(l, o))) || archived.iter().any(|(l, o)| holds(l, o))
}

/// Whether the worktree its harness made for `s` is one you reuse for new work (`Lane::reuse`),
/// which is never removed: Codealong's own check keeps it (cleanup.rs), but its harness's exit
/// doesn't know of the mark and would take a clean one. Hung up on instead, it stays, as it does
/// where Mark as done keeps one a while (`actions::done`).
pub(crate) fn holds_a_reusable(board: &Board, s: &Session) -> bool {
    crate::cleanup::own_lane(&board.lanes, s).is_some_and(|l| l.reuse.is_some())
}

/// Whether being done with `s` types its harness's exit command rather than hanging it up: it
/// holds a worktree its harness made for it (`Session::own_worktree`), which the harness cleans
/// up only as it exits its own way, and nothing under way would take the command for something
/// else. A running turn, stuck or not, would take it as a prompt once it ends, a command or agents
/// left running in the background have Claude Code ask about them first, and a prompt waiting on
/// you would take it as the answer; those hang up as before, and the worktree stays.
fn exits_its_own_way(s: &Session) -> bool {
    s.own_worktree.is_some()
        && !s.own_worktree.as_deref().is_some_and(crate::worktree::is_tracked)
        && crate::harness::adapter(s.harness).exit_command().is_some()
        && s.status != Status::Working
        && s.stalled_since.is_none()
        && !s.left_running()
        && !crate::send::waits_on_you(s)
}

/// Waits until the engine's board shows `key`'s turn is no longer running (`harness::turn_running`
/// or an open harness turn behind `Status::Needs`, e.g. an autonomous Claude turn waiting on an
/// ACP form or a steered Codex turn with an async question) so Mark as done does not archive
/// before the harness writes its interrupt line.
pub fn wait_turn_stopped(engine: &crate::engine::Handle, key: &str, timeout: std::time::Duration) -> anyhow::Result<()> {
    let running = || engine.read(|b| b.session(key).is_some_and(|(_, s)| crate::harness::turn_running(s) || (s.live && s.turn_open && !s.left_running())));
    let until = std::time::Instant::now() + timeout;
    while running() {
        if std::time::Instant::now() >= until {
            anyhow::bail!("The agent didn't finish stopping its turn in time.");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(())
}

/// How long a session typed its exit command is given to end before Codealong takes it that
/// its harness is asking you something first. From `/exit` to the end of the process, Claude
/// Code 2.1.292 took 1.7 s to check, remove and shut down in a small repo (2026-10-07).
const EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long it's given once its harness has started removing the worktree, which takes as long
/// as deleting its files does: a worktree with its dependencies installed has many. Under the
/// minute a window shows it archived ahead of the answer (`src/ahead.ts` `LONGEST_MS`), so it
/// doesn't come back meanwhile.
const REMOVAL_WAIT: std::time::Duration = std::time::Duration::from_secs(45);

/// What came of typing a session's exit command (`exit`).
#[derive(Debug, Clone, PartialEq)]
pub enum Exited {
    /// Its process ended. Whether its worktree is gone, and how closing its tab went.
    Ended { removed: bool, closed: Result<(), String> },
    /// Its process ended once Codealong answered its question Keep (`keep_worktree`): the
    /// worktree is left for Mark as done to remove by its own check, where one kept any other way
    /// (`Ended`, `removed: false`) was someone's choice. How closing its tab went.
    Kept { closed: Result<(), String> },
    /// It's still running: its harness asks in its terminal whether to keep the worktree, its
    /// tab left open for the answer.
    Asks,
    /// It's still removing the worktree, its tab left open.
    Removing,
    /// Codealong answered its question Keep (`keep_worktree`), and it's still running, its tab
    /// left open and the worktree with it.
    Keeping,
}

/// An exit Codealong typed whose process hasn't ended yet, its harness maybe asking first whether
/// to keep the worktree (`Exited::Asks`): its process, the one above it in its tab (`tab_host`),
/// when the command was typed, its worktree's lock as it was then (`worktree_lock`), when the
/// dialog it brought up came up and when that
/// dialog went (`exit_dialog_seen`). Noted as it's typed, so a dialog that comes and goes while
/// `exit` waits is seen; a harness whose terminal can't be read knows its question by it
/// (claude/exiting.rs), and what typed the exit is finished once its process ends, wherever the
/// question was answered (`finish_when_ended`). Kept in the server, which typed it.
#[derive(Debug, Clone, PartialEq)]
pub struct ExitAsked {
    pub pid: u32,
    pub host: Option<u32>,
    pub at: i64,
    pub lock: Option<std::path::PathBuf>,
    pub dialog: Option<i64>,
    pub gone: Option<i64>,
}

static EXITS_ASKED: std::sync::Mutex<Option<HashMap<String, ExitAsked>>> = std::sync::Mutex::new(None);

fn exits_asked<T>(f: impl FnOnce(&mut HashMap<String, ExitAsked>) -> T) -> T {
    f(EXITS_ASKED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// Whether an exit Codealong typed into the session `key` is still under way: its process lives,
/// asking or not (`ExitAsked`). Ending it any other way meanwhile would hang up what the exit
/// waits on.
pub fn exit_noted(key: &str) -> bool {
    exits_asked(|all| all.get(key).is_some_and(|a| crate::procs::pid_alive(a.pid)))
}

/// The exit Codealong typed into the session `key`, while its process lives and nothing says its
/// question has gone (`ExitAsked`).
pub fn exit_asked(key: &str) -> Option<ExitAsked> {
    exits_asked(|all| all.get(key).filter(|a| a.gone.is_none() && crate::procs::pid_alive(a.pid)).cloned())
}

fn note_exit_asked(key: &str, asked: ExitAsked) {
    exits_asked(|all| all.insert(key.to_string(), asked));
}

/// What the session `key`, typed an exit (`ExitAsked`), waits on now, by its harness's record:
/// `asking`, the time the dialog it waits on came up, or None while it waits on none. The first
/// dialog to come up once the exit was typed is its question (a turn under way when it was typed
/// puts it off until the turn ends). Once that has gone, it was answered or called off where it
/// runs, which its process ending or not says (`exit_watched`); a dialog after it (`/model`
/// there) is no question of the exit's, which was called off. Either way the record stays until
/// its watch has seen which: Mark as done, still waiting on the exit, goes by it (`exit_noted`).
pub fn exit_dialog_seen(key: &str, asking: Option<i64>, now: i64) {
    exits_asked(|all| {
        let Some(asked) = all.get_mut(key) else { return };
        match (asked.dialog, asking) {
            (None, Some(t)) if t >= asked.at => asked.dialog = Some(t),
            (Some(up), Some(t)) if t == up => {}
            (Some(_), _) => {
                asked.gone.get_or_insert(now);
            }
            (None, _) => {}
        }
    });
}

/// The exit typed into `key` is over without asking: it ended while `exit` waited, or wasn't
/// typed at all. Its record goes.
fn exit_over(key: &str) {
    exits_asked(|all| all.remove(key));
}

/// The git lock Claude Code holds on the worktree `s` made for itself while it runs ("claude
/// session <name> (pid …)"), if there's one: it comes off just before the worktree is deleted,
/// and stays while its harness asks about it.
fn worktree_lock(s: &Session) -> Option<std::path::PathBuf> {
    s.own_worktree.as_deref().and_then(|w| crate::repos::linked_gitdir(Path::new(w))).map(|d| d.join("locked")).filter(|l| l.exists())
}

/// Types the harness's exit command into `s`'s terminal (`Ending::Exit`), clearing its input box
/// first so a draft there doesn't go with it, and waits for the process to end, then closes the
/// tab (`await_end`). `Err` when nothing could be typed: then nothing was done to it. One that
/// asks whether to keep its worktree is answered Keep (`keep_worktree`); one that asks anything
/// else, or that couldn't be answered, stays noted (`ExitAsked`), for `finish_when_ended`.
pub fn exit(s: &Session, account: &crate::config::AccountCfg, pid: u32) -> Result<Exited, String> {
    let adapter = crate::harness::adapter(s.harness);
    let Some(command) = adapter.exit_command() else { return Err(format!("{} has no command to exit a session.", adapter.harness().word())) };
    let lock = worktree_lock(s);
    let host = tab_host(pid);
    note_exit_asked(&s.key, ExitAsked { pid, host, at: crate::util::now_ms(), lock: lock.clone(), dialog: None, gone: None });
    let typed = adapter
        .routes(account, s)
        .into_iter()
        .find_map(|route| match route {
            crate::send::Route::Type { pid } => Some(crate::launch::terminal_type_session(pid, Path::new(&s.cwd), command, true, crate::launch::Submit::Return, false)),
            _ => None,
        })
        .unwrap_or_else(|| Ok(crate::launch::Typed::Nowhere("it isn't in a terminal Codealong can type into".into())));
    let typed = match typed {
        Ok(crate::launch::Typed::Into(_)) => Ok(match await_end(s, pid, host, lock.as_deref(), false) {
            Exited::Asks => keep_worktree(s, account, pid, host),
            ended => ended,
        }),
        Ok(crate::launch::Typed::Nowhere(why)) => Err(format!("Codealong couldn't type `{command}` into its terminal ({why}).")),
        Err(e) => Err(format!("Codealong couldn't type `{command}` into its terminal: {}", crate::util::words(e))),
    };
    if typed != Ok(Exited::Asks) {
        exit_over(&s.key);
    }
    typed
}

/// The question the exit typed into `s` asks (`Exited::Asks`), answered with Keep where it asks
/// whether to keep `s`'s worktree (`Adapter::exit_keep`), whatever reason it gives: keeping loses
/// nothing, and what the harness asks about (commits since the worktree began, pushed and landed
/// ones too) doesn't say whether anything would be lost, so Mark as done removes the worktree
/// itself once the session has ended, where Codealong's own check finds nothing in it would be
/// (cleanup.rs `after_end`). The exit is then waited for as long as a removal is, a busy Mac being
/// slow to end it: one still running then is `Keeping`, its question answered. Any other
/// question still asks, yours to answer, as does one whose key couldn't be pressed: it's up as
/// it would be had Codealong not looked.
fn keep_worktree(s: &Session, account: &crate::config::AccountCfg, pid: u32, host: Option<u32>) -> Exited {
    match crate::harness::adapter(s.harness).exit_keep(&crate::harness::Ctx::of(account), s) {
        Ok(()) => match await_end(s, pid, host, None, true) {
            Exited::Ended { removed: false, closed } => Exited::Kept { closed },
            Exited::Removing => Exited::Keeping,
            ended => ended,
        },
        Err(_) => Exited::Asks,
    }
}

/// Waits for `s`'s process `pid`, told to exit, to end, then closes its tab by `host`, the process
/// above it there (`close_tab`). `lock` is its worktree's lock as it was told (`worktree_lock`):
/// one that goes while the process still runs says the worktree is being removed, which is
/// waited for longer than a question is, as is one whose question Codealong answered (`answered`).
fn await_end(s: &Session, pid: u32, host: Option<u32>, lock: Option<&Path>, answered: bool) -> Exited {
    let started = std::time::Instant::now();
    while crate::procs::pid_alive(pid) {
        let removing = answered || lock.is_some_and(|l| !l.exists());
        if started.elapsed() > if removing { REMOVAL_WAIT } else { EXIT_WAIT } {
            return if removing { Exited::Removing } else { Exited::Asks };
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let removed = s.own_worktree.as_deref().is_some_and(|w| !Path::new(w).exists());
    Exited::Ended { removed, closed: close_tab(host, Path::new(&s.cwd)) }
}

/// The shell of the tab a session's process `pid` runs in, read while it runs
/// (`launch::tab_shell`): the terminal a process is in is found from the processes above it,
/// which a process that has ended no longer has.
fn tab_host(pid: u32) -> Option<u32> {
    crate::launch::tab_shell(pid)
}

/// Closes the tab a session ran in, once its process has ended, by `host`, the shell it ran
/// under there (`tab_host`). A session with no shell of its own in its tab took the tab with
/// it, and so did one whose shell ended too: nothing's left to close.
fn close_tab(host: Option<u32>, cwd: &Path) -> Result<(), String> {
    match host.filter(|h| crate::procs::pid_alive(*h)) {
        Some(host) => crate::launch::close_shells_tab(host, cwd).map_err(crate::util::words),
        None => Ok(()),
    }
}

/// How often the watch on an exit that asks (`finish_when_ended`) looks again.
const EXIT_WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// Watches the exit typed into `s` that asks first (`Exited::Asks`) until its process ends,
/// however its question is answered, from Codealong or in its terminal: then its tab is closed,
/// as an exit that didn't ask closes it, and `ended` is told how that went, for what typed the
/// exit to finish as it would have. Called off (its dialog gone while the process runs on, by
/// Cancel in Codealong or Escape where it runs), the watch stops and `ended` is told nothing.
pub fn finish_when_ended(s: &Session, ended: impl FnOnce(Result<(), String>) + Send + 'static) {
    let (key, cwd) = (s.key.clone(), s.cwd.clone());
    crate::throttle::background(
        "codealong-exit-watch",
        move || loop {
            std::thread::sleep(EXIT_WATCH_EVERY);
            match exit_watched(&key, crate::util::now_ms()) {
                Watched::Waiting => {}
                Watched::Over => return None,
                Watched::Ended(host) => return Some(close_tab(host, Path::new(&cwd))),
            }
        },
        move |closed| {
            if let Some(Some(closed)) = closed {
                ended(closed);
            }
        },
    );
}

/// Where an exit that asks stands for its watch (`exit_watched`).
#[derive(Debug, PartialEq)]
enum Watched {
    /// Its question is still up, or an answer is taking effect.
    Waiting,
    /// Its process ended: the exit went ahead. The process that was above it in its tab.
    Ended(Option<u32>),
    /// Called off: the record is gone, or its dialog went while the process ran on.
    Over,
}

/// Where the exit typed into `key` stands at `now`. Its process gone, the record is taken, so
/// only one watch finishes it. Its dialog gone with the process running on longer than an answer
/// takes to end it, it was called off where it runs: Remove takes the worktree's lock off as it
/// starts deleting, and is waited for as long as that takes; a worktree without a lock (a hook
/// made it) is given as long as a removal is.
fn exit_watched(key: &str, now: i64) -> Watched {
    exits_asked(|all| {
        let Some(asked) = all.get(key) else { return Watched::Over };
        if !crate::procs::pid_alive(asked.pid) {
            let host = asked.host;
            all.remove(key);
            return Watched::Ended(host);
        }
        let removing = asked.lock.as_ref().is_some_and(|l| !l.exists());
        let wait = if asked.lock.is_some() { EXIT_WAIT } else { REMOVAL_WAIT };
        match asked.gone {
            Some(gone) if !removing && now - gone > wait.as_millis() as i64 => {
                all.remove(key);
                Watched::Over
            }
            _ => Watched::Waiting,
        }
    })
}

/// A stretch of time in words: 26 hours, 3 days.
pub fn span(ms: i64) -> String {
    let mins = ms.max(0) / 60_000;
    match mins {
        0..=1 => "just now".into(),
        2..=59 => format!("{mins} minutes"),
        60..=119 => "an hour".into(),
        120..=2879 => format!("{} hours", mins / 60),
        _ => format!("{} days", mins / 1440),
    }
}

/// `24h`, `3d`, `90m` or `1w` as milliseconds.
pub fn parse_after(s: &str) -> Option<i64> {
    let (num, unit) = s.split_at(s.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len());
    let n: i64 = num.trim().parse().ok().filter(|n| *n > 0)?;
    Some(match unit {
        "m" => n * 60_000,
        "h" => n * 3_600_000,
        "d" => n * DAY_MS,
        "w" => n * 7 * DAY_MS,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{SessionInsight, Surface};

    const NOW: i64 = 100 * DAY_MS;

    fn session(key: &str, pid: u32, status: Status, quiet_ms: i64) -> Session {
        Session { status, pid: Some(pid), title: format!("Session {key}"), cwd: "/work".into(), reply_tail: Some("Pushed it.".into()), last_activity: NOW - quiet_ms, ..crate::fixtures::session(key) }
    }

    fn board(sessions: Vec<Session>) -> Board {

        let mut b = Board::default();
        b.lanes = vec![crate::fixtures::lane("/work", sessions)];
        b
    }

    #[test]
    fn closes_only_what_sat_quiet_and_asks_nothing() {
        let day = DAY_MS;
        assert!(verdict(&session("a", 1, Status::Idle, 2 * day), NOW, day).unwrap().starts_with("idle 2 days"));
        assert_eq!(verdict(&session("a", 1, Status::Idle, 3 * 3_600_000), NOW, day), Err("active 3 hours ago".into()));
        for status in [Status::Needs, Status::Working, Status::Error] {
            assert!(verdict(&session("a", 1, status, 2 * day), NOW, day).is_err(), "{status:?}");
        }
        let mut bg = session("a", 1, Status::Idle, 2 * day);
        bg.background = Some("gh pr checks --watch".into());
        assert!(verdict(&bg, NOW, day).is_err());

        let mut asks = session("a", 1, Status::Unread, 2 * day);
        asks.reply_tail = Some("Want me to push it?".into());
        assert_eq!(verdict(&asks, NOW, day), Err("last reply asks a question".into()));
        // Jev's read wins over the question mark, both ways.
        asks.insight = Some(SessionInsight { asks_you: Some(0.1), landing: Some("landed".into()), ..Default::default() });
        assert_eq!(verdict(&asks, NOW, day).unwrap(), "idle 2 days · last reply unread · reads as asking nothing, work landed");
        let mut maybe = session("a", 1, Status::Idle, 2 * day);
        maybe.insight = Some(SessionInsight { asks_you: Some(0.4), ..Default::default() });
        assert!(verdict(&maybe, NOW, day).is_err());
        maybe.insight = Some(SessionInsight { asks_you: Some(0.0), landing: Some("blocked".into()), ..Default::default() });
        assert!(verdict(&maybe, NOW, day).is_err());
    }

    #[test]
    fn a_terminal_closes_only_when_all_its_sessions_can() {
        let day = DAY_MS;
        let mut app = session("app", 4, Status::Idle, 3 * day);
        app.surface = Surface::App;
        let mut job = session("job", 5, Status::Idle, 3 * day);
        job.attach_command = Some("claude attach 5".into());
        let mut busy_job = session("busy-job", 7, Status::Working, 3 * day);
        busy_job.attach_command = Some("claude attach 7".into());
        let mut gone = session("gone", 6, Status::Idle, 3 * day);
        gone.live = false;
        let mut hosted = session("hosted", 0, Status::Idle, 3 * day);
        (hosted.hosted, hosted.pid) = (true, None);
        let mut pair_new = session("pair-new", 8, Status::Idle, 2 * day);
        pair_new.title = "Newer".into();
        let mut hosted_close = session("hosted-close", 0, Status::Idle, 3 * day);
        (hosted_close.hosted, hosted_close.pid) = (true, None);
        let b = board(vec![
            session("old", 1, Status::Idle, 4 * day),
            session("shared-old", 2, Status::Idle, 3 * day),
            session("shared-busy", 2, Status::Working, 3 * day),
            session("tmux", 3, Status::Idle, 3 * day),
            app,
            job,
            busy_job,
            gone,
            hosted,
            hosted_close,
            session("pair-old", 8, Status::Idle, 5 * day),
            pair_new,
        ]);
        let p = plan(&b, NOW, day, false, |pid| pid != 3, |k, _| k == "hosted-close");
        let close: Vec<(&str, Ends, &[String])> = p.close.iter().map(|c| (c.key.as_str(), c.ends, c.with.as_slice())).collect();
        // Longest idle first; a terminal of two closes as one, named by the newer.
        assert_eq!(close, [("old", Ends::Terminal, &[][..]), ("job", Ends::Job, &[][..]), ("hosted-close", Ends::Hosted, &[][..]), ("pair-new", Ends::Terminal, &["pair-old".to_string()][..])]);
        assert_eq!(p.close[0].pid, Some(1));
        assert_eq!(p.close[1].pid, None);
        assert_eq!(p.close[2].pid, None);
        let kept: Vec<(&str, &str)> = p.kept.iter().map(|k| (k.key.as_str(), k.why.as_str())).collect();
        assert_eq!(
            kept,
            [
                ("app", "in the Claude app"),
                ("busy-job", "working"),
                ("hosted", "in Codealong"),
                ("shared-old", "working"),
                ("shared-busy", "working"),
                ("tmux", "in a terminal Codealong can't close"),
            ]
        );
    }

    #[test]
    fn archiving_takes_what_cannot_close_too() {
        let day = DAY_MS;
        let mut app = session("app", 4, Status::Unread, 3 * day);
        app.surface = Surface::App;
        let mut asks = session("app-asks", 5, Status::Idle, 3 * day);
        asks.surface = Surface::App;
        asks.reply_tail = Some("Shall I merge it?".into());
        let mut hosted = session("hosted", 0, Status::Idle, 3 * day);
        (hosted.hosted, hosted.pid) = (true, None);
        let mut held_by = session("shared-busy", 2, Status::Working, 3 * day);
        held_by.title = "Fix login".into();
        let b = board(vec![session("old", 1, Status::Idle, 3 * day), session("shared-old", 2, Status::Idle, 3 * day), held_by, session("tmux", 3, Status::Idle, 3 * day), app, asks, hosted]);
        let p = plan(&b, NOW, day, true, |pid| pid != 3, |_, _| false);
        assert!(p.archive);
        let mut close: Vec<(&str, Ends, &str)> = p.close.iter().map(|c| (c.key.as_str(), c.ends, c.why.as_str())).collect();
        close.sort_by_key(|c| c.0);
        assert_eq!(
            close,
            [
                ("app", Ends::Archive, "idle 3 days · last reply unread · last reply asks nothing · stays open in the Claude app"),
                ("hosted", Ends::Archive, "idle 3 days · last reply asks nothing · stays open in Codealong"),
                ("old", Ends::Terminal, "idle 3 days · last reply asks nothing"),
                ("shared-old", Ends::Archive, "idle 3 days · last reply asks nothing · its terminal stays open for “Fix login”"),
                ("tmux", Ends::Archive, "idle 3 days · last reply asks nothing · stays open in a terminal Codealong can't close"),
            ]
        );
        // What may not close isn't archived either.
        let kept: Vec<(&str, &str)> = p.kept.iter().map(|k| (k.key.as_str(), k.why.as_str())).collect();
        assert_eq!(kept, [("app-asks", "last reply asks a question"), ("shared-busy", "working")]);
    }

    #[test]
    fn outcomes_say_what_was_done() {
        let ok = Ok(());
        let failed = Err("the tab is gone".to_string());
        let said = |ends, ended, asked, archived| {
            let o = outcome("k", "T".into(), ends, ended, asked, archived);
            (o.closed, o.archived, o.ok, o.message)
        };
        assert_eq!(said(Ends::Terminal, Some(&ok), false, None), (true, false, true, "Closed.".into()));
        assert_eq!(said(Ends::Hosted, Some(&ok), true, Some(&ok)), (true, true, true, "Closed and archived.".into()));
        assert_eq!(said(Ends::Job, Some(&ok), true, Some(&ok)), (true, true, true, "Stopped and archived.".into()));
        assert_eq!(said(Ends::Terminal, Some(&ok), true, Some(&failed)), (true, false, false, "Closed, but it couldn't be archived: the tab is gone".into()));
        assert_eq!(said(Ends::Terminal, Some(&failed), true, None), (false, false, false, "the tab is gone".into()));
        assert_eq!(said(Ends::Archive, None, true, Some(&ok)), (false, true, true, "Archived; it stays open where it is.".into()));
        assert_eq!(said(Ends::Archive, None, true, Some(&failed)), (false, false, false, "It couldn't be archived: the tab is gone".into()));
    }

    #[test]
    fn done_ends_only_what_is_its_own_and_not_work_under_way() {
        let lone = session("lone", 1, Status::Unread, 0);
        let shared = session("shared", 2, Status::Idle, 0);
        let mut busy = session("busy", 3, Status::Working, 0);
        busy.title = "Fix login".into();
        let mut left = session("left", 4, Status::Idle, 0);
        left.background = Some("npm run dev".into());
        let mut job = session("job", 5, Status::Idle, 0);
        job.attach_command = Some("claude attach 5".into());
        let mut app = session("app", 6, Status::Idle, 0);
        app.surface = Surface::App;
        let mut gone = session("gone", 7, Status::Idle, 0);
        gone.live = false;
        gone.background = Some("npm run dev".into());
        let mut hosted = session("hosted", 8, Status::Working, 0);
        hosted.hosted = true;
        let mut no_pid = session("no-pid", 9, Status::Idle, 0);
        no_pid.pid = None;
        let b = board(vec![lone.clone(), shared.clone(), session("shared-too", 2, Status::Idle, 0), busy.clone(), left.clone(), job.clone(), app.clone(), gone.clone(), hosted.clone(), no_pid.clone()]);

        assert_eq!(ending(&b, &lone, false), Ok(Ending::Terminal(1)));
        assert_eq!(ending(&b, &shared, false), Ok(Ending::Nothing(Some("Its terminal stays open: it shows “Session shared-too” too.".into()))));
        assert_eq!(ending(&b, &job, false), Ok(Ending::Job));
        assert_eq!(ending(&b, &app, false), Ok(Ending::Nothing(Some("It's still open in the Claude app.".into()))));
        assert_eq!(ending(&b, &gone, false), Ok(Ending::Nothing(None)));
        assert_eq!(ending(&b, &no_pid, false), Ok(Ending::Nothing(Some("It has no terminal Codealong can close.".into()))));
        // Work under way ends only when asked to.
        assert_eq!(ending(&b, &busy, false), Err("“Fix login” is still working.".into()));
        assert_eq!(ending(&b, &busy, true), Ok(Ending::Terminal(3)));
        assert_eq!(ending(&b, &left, false), Err("“Session left” left `npm run dev` running in the background.".into()));
        assert_eq!(ending(&b, &left, true), Ok(Ending::Terminal(4)));
        // So do the agents a turn left running, whether it waits on them or its reply asks you
        // something meanwhile.
        let mut agents = session("agents", 10, Status::Needs, 0);
        agents.agents = vec!["Draft the release notes".into(), String::new()];
        let b = board(vec![agents.clone()]);
        assert_eq!(ending(&b, &agents, false), Err("“Session agents” left 2 agents running in the background.".into()));
        agents.status = Status::Working;
        agents.agents.pop();
        assert_eq!(ending(&b, &agents, false), Err("“Session agents” left an agent running in the background.".into()));
        assert_eq!(ending(&b, &agents, true), Ok(Ending::Terminal(10)));
        // A session Codealong runs stops its turn while working or waiting on a pending ACP
        // permission/form (including blocking Codex forms); async `asks_aside` questions hold a
        // turn only while `hosted_running` is still true.
        assert!(ending(&b, &hosted, false).is_err());
        assert_eq!(ending(&b, &hosted, true), Ok(Ending::Turn));
        hosted.status = Status::Needs;
        hosted.excerpt = Some("Bash · `rm -rf tmp`".into());
        assert_eq!(ending_for(&b, &hosted, false, |_, _| true, |_| true, |_| true), Ok(Ending::Turn));
        hosted.excerpt = Some(crate::board::asks_you("Consolidate"));
        assert_eq!(ending_for(&b, &hosted, false, |_, _| true, |_| true, |_| true), Ok(Ending::Turn));
        let mut codex_asks = hosted.clone();
        codex_asks.harness = Harness::Codex;
        assert_eq!(ending_for(&b, &codex_asks, false, |_, _| false, |_| true, |_| true), Ok(Ending::Turn), "blocking Codex form holds the turn open");
        assert!(ending_for(&b, &codex_asks, false, |_, _| false, |_| false, |_| true).is_err(), "async Codex question with turn still running warns before stopping");
        assert_eq!(ending_for(&b, &codex_asks, true, |_, _| false, |_| false, |_| true), Ok(Ending::Turn), "async Codex question with turn still running stops it on stop: true");
        assert_eq!(ending_for(&b, &codex_asks, false, |_, _| false, |_| false, |_| false), Ok(Ending::Nothing(None)), "async Codex question whose turn finished has no turn to stop");
        hosted.asks = true;
        assert_eq!(ending_for(&b, &hosted, false, |_, _| false, |_| false, |_| false), Ok(Ending::Nothing(None)), "a reply ending in a question has no active turn");
        assert_eq!(ending_for(&b, &hosted, false, |_, _| true, |_| false, |_| false), Ok(Ending::Hosted));
        hosted.asks = false;
        hosted.excerpt = None;
        hosted.status = Status::Idle;
        assert_eq!(ending_for(&b, &hosted, false, |_, _| false, |_| false, |_| false), Ok(Ending::Nothing(None)));
        assert_eq!(ending_for(&b, &hosted, false, |_, _| true, |_| false, |_| false), Ok(Ending::Hosted));
    }

    /// `wait_turn_stopped` keeps Mark as done pending (and errors on timeout) while the harness
    /// still reports an autonomous turn busy — including when `status` is `Needs` with no
    /// `stalled_since` because an ACP form was pending (`turn_open == true`) — and succeeds once
    /// the interrupt lands on the board.
    #[test]
    fn wait_turn_stopped_errors_while_busy_and_succeeds_once_idle() {
        let busy = session("auto", 1, Status::Working, 0);
        let key = busy.key.clone();
        let handle = crate::engine::Handle::over(board(vec![busy.clone()]));
        let err = wait_turn_stopped(&handle, &key, std::time::Duration::from_millis(80)).unwrap_err();
        assert!(err.to_string().contains("didn't finish stopping"), "{err}");

        let idle = Session { status: Status::Idle, ..busy };
        let handle_idle = crate::engine::Handle::over(board(vec![idle]));
        wait_turn_stopped(&handle_idle, &key, std::time::Duration::from_millis(80)).unwrap();

        // Autonomous Claude turn waiting on an ACP form (`h.running == false`): `status` is `Needs`
        // with `stalled_since == None`, while `claude_session` recorded `turn_open == true`.
        let account = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let make = move |reg_status: &str, with_form: bool| {
            let reg = crate::claude::RegistryEntry { pid: 1, session_id: "auto-form".into(), cwd: "/work".into(), started_at: Some(1_000), status: reg_status.into(), status_updated_at: Some(2_000), ..Default::default() };
            let tr = crate::claude::TranscriptInfo { session_id: "auto-form".into(), cwd: "/work".into(), first_prompt: Some("Consolidate".into()), last_ts: 1_500, ..Default::default() };
            let mut s = crate::claude::session::claude_session(&account, Some(&reg), Some(&tr), 0, 3_000, &crate::claude::session::Quiet::default()).unwrap();
            s.hosted = true;
            if with_form {
                s.status = Status::Needs;
                s.stalled_since = None;
                s.excerpt = Some(crate::board::asks_you("Consolidate"));
            }
            s
        };
        let pre_cancel = make("busy", true);
        assert_eq!((pre_cancel.status, pre_cancel.stalled_since, pre_cancel.turn_open), (Status::Needs, None, true));
        let fkey = pre_cancel.key.clone();
        let interrupted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = interrupted.clone();
        let (refreshing, _) = crate::engine::Handle::for_tests_refreshing(board(vec![pre_cancel]), move || {
            let s = if flag.load(std::sync::atomic::Ordering::SeqCst) { make("idle", false) } else { make("busy", false) };
            board(vec![s])
        });
        let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done_flag = finished.clone();
        let wait_handle = refreshing.clone();
        let wait_key = fkey.clone();
        let waiter = std::thread::spawn(move || {
            wait_turn_stopped(&wait_handle, &wait_key, std::time::Duration::from_secs(5)).unwrap();
            done_flag.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        // Still waiting while pre-cancel board has `Needs` + `turn_open == true`, and after a
        // refresh where the adapter has not yet recorded the interrupt.
        std::thread::sleep(std::time::Duration::from_millis(120));
        assert!(!finished.load(std::sync::atomic::Ordering::SeqCst), "archiving must wait before interrupt lands");
        refreshing.hosted_changed();
        std::thread::sleep(std::time::Duration::from_millis(120));
        assert!(!finished.load(std::sync::atomic::Ordering::SeqCst), "archiving must wait while harness is still busy");
        // Adapter finishes recording the interrupt -> board updates to idle -> waiter returns.
        interrupted.store(true, std::sync::atomic::Ordering::SeqCst);
        refreshing.hosted_changed();
        waiter.join().unwrap();
        assert!(finished.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// A hosted Codex session whose steered turn (`startedNewTurn`, `h.running == false`) asked an
    /// async `asks_aside` question still has `turn_open == true` in its rollout, so Mark as done
    /// warns on `stop: false` and stops the turn on `stop: true`; once the rollout turn completes
    /// with the same unanswered question, Mark as done archives on the first press.
    #[test]
    fn done_checks_codex_rollout_open_turn_behind_async_question() {
        let account = crate::config::AccountCfg { name: "codex".into(), harness: "codex".into(), home: "/h".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let aside = crate::codex::Aside { id: "call_1".into(), at: 2_000, questions: vec![crate::harness::Question { header: None, question: "Which color?".into(), options: vec![], multi_select: false, form: None }] };
        let build = |turn_open: bool| {
            let th = crate::codex::ThreadInfo { id: "c-steer".into(), cwd: "/work".into(), last_ts: 2_500, turn_open, turn_started_at: Some(1_500), asked_aside: Some(aside.clone()), ..Default::default() };
            let mut s = crate::codex::session::codex_session(&account, &th, None, None, Some(true), false, 0, 3_000, None).unwrap();
            s.hosted = true;
            s.live = true;
            s
        };
        let open = build(true);
        assert_eq!((open.status, open.turn_open), (Status::Needs, true));
        let b_open = board(vec![open.clone()]);
        assert!(ending_for(&b_open, &open, false, |_, _| false, |_| false, |_| false).is_err(), "open steered rollout warns before stopping");
        assert_eq!(ending_for(&b_open, &open, true, |_, _| false, |_| false, |_| false), Ok(Ending::Turn), "open steered rollout stops turn on stop: true");

        let done_turn = build(false);
        assert_eq!((done_turn.status, done_turn.turn_open), (Status::Needs, false));
        let b_done = board(vec![done_turn.clone()]);
        assert_eq!(ending_for(&b_done, &done_turn, false, |_, _| false, |_| false, |_| false), Ok(Ending::Nothing(None)), "completed rollout with same question archives on first press");
        assert_eq!(ending_for(&b_done, &done_turn, false, |_, _| true, |_| false, |_| false), Ok(Ending::Hosted));
    }

    /// A hosted session claimed by `acp::send` before `session/resume` finishes isn't `live` yet,
    /// so `ending_for` must still check the hosted running claim instead of returning `Nothing`.
    #[test]
    fn done_stops_hosted_session_claimed_during_pickup() {
        let mut s = session("pickup", 1, Status::Working, 0);
        s.hosted = true;
        s.live = false;
        let b = board(vec![s.clone()]);
        assert!(ending_for(&b, &s, false, |_, _| false, |_| false, |_| true).is_err());
        assert_eq!(ending_for(&b, &s, true, |_, _| false, |_| false, |_| true), Ok(Ending::Turn));
        assert_eq!(ending_for(&b, &s, false, |_, _| false, |_| false, |_| false), Ok(Ending::Nothing(None)));
    }

    /// An exit typed into a process of this test's own, now, with a lock that's there.
    fn asked_here(lock: Option<std::path::PathBuf>) -> ExitAsked {
        ExitAsked { pid: std::process::id(), host: None, at: 100, lock, dialog: None, gone: None }
    }

    #[test]
    fn an_exit_is_kept_while_its_process_lives() {
        let key = "claude:claude:asks";
        note_exit_asked(key, asked_here(None));
        assert_eq!(exit_asked(key), Some(asked_here(None)));
        exit_over(key);
        assert_eq!(exit_asked(key), None);
        assert_eq!(exit_watched(key, 0), Watched::Over);
        // A process that has ended asks nothing any more, and its watch takes the record once.
        let mut child = std::process::Command::new(crate::procs::posix_tool("true")).spawn().unwrap();
        let gone = child.id();
        child.wait().unwrap();
        note_exit_asked(key, ExitAsked { pid: gone, host: Some(7), ..asked_here(None) });
        assert_eq!(exit_asked(key), None);
        assert!(!exit_noted(key));
        assert_eq!(exit_watched(key, 0), Watched::Ended(Some(7)), "its tab is found by what was above it");
        assert_eq!(exit_watched(key, 0), Watched::Over);
    }

    #[test]
    fn an_exit_asks_with_the_first_dialog_after_it_and_no_other() {
        let key = "claude:claude:dialogs";
        let dialog = |up| exit_asked(key).map(|a| a.dialog).expect(up);
        note_exit_asked(key, asked_here(None));
        // A turn under way puts the dialog off, and one up before the exit was typed isn't its.
        exit_dialog_seen(key, None, 110);
        exit_dialog_seen(key, Some(50), 110);
        assert_eq!(dialog("still asked"), None);
        exit_dialog_seen(key, Some(120), 130);
        exit_dialog_seen(key, Some(120), 140);
        assert_eq!(dialog("bound"), Some(120));
        // Another command's dialog after it: the exit asks nothing now, and was called off, but
        // Mark as done, still waiting on it, holds back till its watch has seen that.
        exit_dialog_seen(key, Some(300), 300);
        assert_eq!(exit_asked(key), None);
        assert!(exit_noted(key));
        assert_eq!(exit_watched(key, 300 + 2 * REMOVAL_WAIT.as_millis() as i64), Watched::Over);
        assert!(!exit_noted(key));
    }

    #[test]
    fn an_exit_called_off_where_it_runs_is_over_and_an_answer_is_waited_for() {
        let key = "claude:claude:called-off";
        let lock = std::env::temp_dir().join(format!("codealong-exit-lock-{}", std::process::id()));
        std::fs::write(&lock, "claude session kestrel").unwrap();
        let wait = EXIT_WAIT.as_millis() as i64;
        // Its dialog went, and the process runs on with the worktree still locked: called off,
        // once an answer would have ended it, and not before.
        note_exit_asked(key, asked_here(Some(lock.clone())));
        exit_dialog_seen(key, Some(120), 130);
        exit_dialog_seen(key, None, 200);
        assert_eq!(exit_asked(key), None, "its question has gone");
        // Mark as done, still waiting on it to end, leaves it be: it's no question now, but
        // archiving would hang it up.
        assert!(exit_noted(key));
        assert_eq!(exit_watched(key, 200 + wait), Watched::Waiting);
        assert_eq!(exit_watched(key, 201 + wait), Watched::Over);
        // Remove took the lock off: the removal is waited for however long it takes.
        note_exit_asked(key, ExitAsked { gone: Some(200), ..asked_here(Some(lock.clone())) });
        std::fs::remove_file(&lock).unwrap();
        assert_eq!(exit_watched(key, 200 + 10 * wait), Watched::Waiting);
        // A worktree no lock was on (a hook made it) is given as long as a removal is.
        note_exit_asked(key, ExitAsked { gone: Some(200), ..asked_here(None) });
        assert_eq!(exit_watched(key, 201 + wait), Watched::Waiting);
        assert_eq!(exit_watched(key, 201 + REMOVAL_WAIT.as_millis() as i64), Watched::Over);
    }

    #[test]
    fn a_question_not_about_its_worktree_stays_yours() {
        let home = crate::fixtures::scratch("exit-keeps");
        let account = crate::config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let s = Session { id: "s1".into(), own_worktree: Some("/r/app/.claude/worktrees/kestrel".into()), ..session("claude:claude:s1", 1, Status::Idle, 0) };
        // No dialog is up that its registry says is open (claude/exiting.rs `keep`), and a
        // harness that never asks: either way nothing is pressed, and the question, if any, is
        // yours.
        assert_eq!(keep_worktree(&s, &account, 1, None), Exited::Asks);
        assert_eq!(keep_worktree(&Session { harness: Harness::Codex, ..s.clone() }, &account, 1, None), Exited::Asks);
    }

    #[test]
    fn done_exits_a_session_that_holds_its_own_worktree_its_harness_way() {
        let mut own = session("own", 1, Status::Unread, 0);
        own.own_worktree = Some("/work/.claude/worktrees/brave-otter".into());
        let b = board(vec![own.clone()]);
        assert_eq!(crate::fixtures::session("x").harness, Harness::Claude, "Claude Code has an exit command");
        assert_eq!(ending(&b, &own, false), Ok(Ending::Exit(1)));
        // One that only asks you something in its reply takes the command like a prompt.
        let asks = Session { status: Status::Needs, asks: true, ..own.clone() };
        assert_eq!(ending(&b, &asks, false), Ok(Ending::Exit(1)));
        // Where the command would be taken for something else, it hangs up as before.
        let prompt = Session { status: Status::Needs, ..own.clone() };
        assert_eq!(ending(&b, &prompt, false), Ok(Ending::Terminal(1)));
        let busy = Session { status: Status::Working, ..own.clone() };
        assert_eq!(ending(&b, &busy, true), Ok(Ending::Terminal(1)));
        let stuck = Session { status: Status::Needs, stalled_since: Some(1), ..own.clone() };
        assert_eq!(ending(&b, &stuck, true), Ok(Ending::Terminal(1)));
        let left = Session { background: Some("npm run dev".into()), ..own.clone() };
        assert_eq!(ending(&b, &left, true), Ok(Ending::Terminal(1)));
        // A harness with no exit command of its own hangs up.
        let codex = Session { harness: Harness::Codex, ..own.clone() };
        assert_eq!(ending(&board(vec![codex.clone()]), &codex, false), Ok(Ending::Terminal(1)));
        // A Claude Code session in a Codealong-made worktree hangs up too (Codealong cleans it up,
        // not Claude Code's `/exit`).
        let ca_wt = Session { own_worktree: Some("/work/.codealong/worktrees/calm-otter".into()), ..own.clone() };
        assert_eq!(ending(&board(vec![ca_wt.clone()]), &ca_wt, false), Ok(Ending::Terminal(1)));
        // So does one another session still works beside, in its worktree (a helper of its kept
        // as yours): the exit would remove a clean worktree from under it. One that's stopped or
        // archived there doesn't count.
        let helper = Session { live: true, ..session("helper", 2, Status::Working, 0) };
        let worktree = |sessions: Vec<Session>| Board { lanes: vec![crate::fixtures::lane("/work", vec![own.clone()]), crate::fixtures::lane("/work/.claude/worktrees/brave-otter", sessions)], ..Board::default() };
        assert_eq!(ending(&worktree(vec![helper.clone()]), &own, false), Ok(Ending::Terminal(1)));
        let archived = Session { archived: true, ..helper.clone() };
        assert_eq!(ending(&worktree(vec![archived]), &own, false), Ok(Ending::Terminal(1)), "archived, it still runs there");
        let gone = Session { live: false, status: Status::Idle, ..helper.clone() };
        assert_eq!(ending(&worktree(vec![gone.clone()]), &own, false), Ok(Ending::Exit(1)));
        // One that doesn't run but whose work isn't over (an app's thread waiting on you) counts.
        let waits = Session { status: Status::Needs, ..gone };
        assert_eq!(ending(&worktree(vec![waits]), &own, false), Ok(Ending::Terminal(1)));
        // Where it's listed doesn't matter: only who runs in the worktree it holds.
        assert_eq!(ending(&board(vec![own.clone(), helper]), &own, false), Ok(Ending::Exit(1)));
    }

    /// A reusable worktree is never removed (cleanup.rs), and the harness's own exit, which takes
    /// a clean one with it, knows nothing of the mark: so a session holding one hangs up.
    #[test]
    fn done_hangs_up_a_session_whose_own_worktree_is_reusable() {
        let own = Session { own_worktree: Some("/work/.claude/worktrees/brave-otter".into()), ..session("own", 1, Status::Idle, 0) };
        let free = Some(crate::model::Reuse::Free);
        let holding = |reusable: bool, listed: Vec<Session>, there: Vec<Session>| Board {
            lanes: vec![
                // The main checkout is reusable by itself, which says nothing of the worktree.
                Lane { reuse: free, ..crate::fixtures::lane("/work", listed) },
                Lane { reuse: free.filter(|_| reusable), ..crate::fixtures::lane("/work/.claude/worktrees/brave-otter", there) },
            ],
            ..Board::default()
        };
        assert_eq!(ending(&holding(true, vec![], vec![own.clone()]), &own, false), Ok(Ending::Terminal(1)));
        // Listed where it worked last, it holds the worktree all the same.
        assert_eq!(ending(&holding(true, vec![own.clone()], vec![]), &own, false), Ok(Ending::Terminal(1)));
        // One that isn't reusable goes with its session as before.
        assert_eq!(ending(&holding(false, vec![], vec![own.clone()]), &own, false), Ok(Ending::Exit(1)));
        assert_eq!(ending(&holding(false, vec![own.clone()], vec![]), &own, false), Ok(Ending::Exit(1)));
    }

    #[test]
    fn ending_and_plan_keep_shared_terminal_and_worktree_when_archived_live_session_is_extracted() {
        // Shared terminal PID: live unarchived session + live archived session on the same PID.
        // Once published via `ArchivedIndex::extract`, the archived session leaves `board.lanes`,
        // but `ending_in` must still refuse to close the shared terminal and `plan_in` must keep
        // the terminal open while the archived live session is working.
        let mine = session("mine", 42, Status::Idle, 2 * DAY_MS);
        let peer_archived = Session { archived: true, live: true, title: "Archived live peer".into(), ..session("arch-peer", 42, Status::Working, 0) };
        let mut published = board(vec![mine.clone(), peer_archived.clone()]);
        let archived = crate::archived::ArchivedIndex::extract(&mut published);
        assert!(published.session("arch-peer").is_none(), "archived session is stripped off published Board.lanes");
        assert_eq!(
            ending_in(&published, &archived, &mine, false),
            Ok(Ending::Nothing(Some("Its terminal stays open: it shows “Archived live peer” too.".into())))
        );
        let p = plan_in(&published, &archived, NOW, DAY_MS, false, |_| true, |_, _| false);
        assert!(p.close.is_empty(), "working archived session on same PID keeps terminal tab open: {:?}", p.close);
        assert!(p.kept.iter().any(|k| k.key == "mine" && k.why == "working"));

        // Shared own_worktree: a live archived session extracted off `board.lanes` must still
        // keep `ending_in` from returning `Ending::Exit` (which would delete the worktree).
        let mut own = session("own", 1, Status::Unread, 0);
        own.own_worktree = Some("/work/.claude/worktrees/brave-otter".into());
        let archived_in_wt = Session { archived: true, live: true, ..session("wt-arch", 2, Status::Working, 0) };
        let mut wt_board = Board {
            lanes: vec![
                crate::fixtures::lane("/work", vec![own.clone()]),
                crate::fixtures::lane("/work/.claude/worktrees/brave-otter", vec![archived_in_wt]),
            ],
            ..Board::default()
        };
        let wt_archived = crate::archived::ArchivedIndex::extract(&mut wt_board);
        assert!(wt_board.session("wt-arch").is_none());
        assert_eq!(ending_in(&wt_board, &wt_archived, &own, false), Ok(Ending::Terminal(1)));

        // Cross-lane peer: a live session listed in another repo's lane whose `cwd` is still
        // inside `own.own_worktree` also shares the worktree and must prevent `Ending::Exit`.
        let cross_lane_peer = Session {
            live: true,
            cwd: "/work/.claude/worktrees/brave-otter/sub".into(),
            ..session("cross-peer", 3, Status::Working, 0)
        };
        let cross_board = Board {
            lanes: vec![
                crate::fixtures::lane("/work", vec![own.clone()]),
                crate::fixtures::lane("/work/.claude/worktrees/brave-otter", vec![]),
                crate::fixtures::lane("/other/atlas", vec![cross_lane_peer]),
            ],
            ..Board::default()
        };
        assert_eq!(ending_in(&cross_board, &crate::archived::ArchivedIndex::default(), &own, false), Ok(Ending::Terminal(1)));
    }

    /// What would close or be archived on this Mac now, doing nothing:
    /// `cargo test this_macs_idle_sessions -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn this_macs_idle_sessions() {
        let p = plan_now(&crate::engine::light_snapshot(), DAY_MS, true);
        for c in &p.close {
            println!("{:<9} {:<10} {:<40} {}", format!("{:?}", c.ends).to_lowercase(), c.account, c.title.chars().take(40).collect::<String>(), c.why);
        }
        for k in &p.kept {
            println!("keep      {:<10} {:<40} {}", k.account, k.title.chars().take(40).collect::<String>(), k.why);
        }
    }

    #[test]
    fn reads_waits() {
        assert_eq!(parse_after("24h"), Some(DAY_MS));
        assert_eq!(parse_after("2d"), Some(2 * DAY_MS));
        assert_eq!(parse_after("0h"), None);
        assert_eq!(parse_after("soon"), None);
    }
}
