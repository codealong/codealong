//! Which session runs this command (`find_me`), by the rules the server goes by too (caller.rs
//! `session_running_with`, which has them). And `whoami`: that session, its worktree, who else
//! runs there, the rest of its project and its todos, which `whoami --context` hands a session as
//! it starts.

use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::caller::session_running_with;
use crate::config::Config;
use crate::model::{Board, Lane, Origin, Session, ELSEWHERE};
use crate::start::{self, lane_for_path};
use crate::todos::{self, Todo};
use crate::util::{now_ms, tilde};

use super::*;

// ---- whoami ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Whoami {
    found: bool,
    /// `process` (a parent process is a session the board knows, or was given the ID of a
    /// session Codealong runs), `record` (a session's unanswered tool call runs this command) or
    /// `environment` (CODEALONG_SESSION was set by the app's start).
    how: Option<String>,
    session: Option<SessionRow>,
    worktree: Option<LaneRow>,
    /// The other agents running in the worktree now (`agents_in`), this session aside. None
    /// means no other agent shares the checkout, however many sessions worked there before.
    others: Vec<SessionRow>,
    /// How many agents running in the worktree are kept apart from this session, and so aren't
    /// among `others` (incognito.rs): the checkout is shared all the same.
    #[serde(skip_serializing_if = "is_zero")]
    others_apart: usize,
    /// What to keep to where this session is incognito, or others here are.
    #[serde(skip_serializing_if = "Option::is_none")]
    incognito: Option<&'static str>,
    /// Open todos linked to the session, then open ones linked to the worktree when no other
    /// agent is running there (`my_todos`).
    todos: Vec<TodoRow>,
    /// The rest of the worktree's project: the main checkout of each of its other repos, and
    /// its folders (`project_folders`).
    project_folders: Vec<FolderRow>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One of the places in the project `whoami`'s worktree is in, beside that worktree.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderRow {
    path: String,
    /// The repo's name, or the folder's.
    repo: String,
    /// `owner/name` on GitHub.
    #[serde(skip_serializing_if = "Option::is_none")]
    slug: Option<String>,
    /// A folder the project holds that isn't a repo.
    folder: bool,
}

fn folder_row(l: &Lane) -> FolderRow {
    FolderRow { path: l.path.clone(), repo: l.repo.clone(), slug: l.repo_slug.clone(), folder: l.origin == Origin::Folder }
}

/// The session running this command: the parent process that's a live session on the board, or
/// a session Codealong runs whose ID a process under the app was given (`hosted_above`), else
/// the session whose unanswered tool call runs this command (`running_in`), else
/// `CODEALONG_SESSION` from a start the app made, for a session the board hasn't shown yet.
/// The variable comes last and only for such a session: a terminal keeps it after its session
/// ends, and long-lived processes started from one (Claude Code's background service,
/// OpenCode's) pass whichever session's variable they had on to everything they run.
pub(super) fn find_me(c: &mut Client) -> Result<(Option<String>, Option<&'static str>)> {
    if let Some(me) = &c.me {
        return Ok(me.clone());
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let var = std::env::var(start::SESSION_VAR).ok();
    let me = find_me_for(c, std::process::id(), &args, var.as_deref(), now_ms())?;
    c.me = Some(me.clone());
    Ok(me)
}

pub(super) fn find_me_for(c: &mut Client, pid: u32, args: &[String], var: Option<&str>, now: i64) -> Result<(Option<String>, Option<&'static str>)> {
    let cfg = c.cfg()?.clone();
    c.active_archived_sessions()?;
    let board = c.board.as_ref().expect("active_archived_sessions loads raw_board");
    let active = c.active_archived.as_deref().unwrap_or(&[]);
    session_running_with(board, active.iter().map(|e| &e.session), |k| c.raw_has_archived_key(k), &cfg, pid, args, var, now)
}

fn build_whoami(c: &mut Client, key: Option<&str>, how: Option<&'static str>, cwd: Option<&Path>) -> Result<(Whoami, bool)> {
    let archived_self = match key {
        Some(k) if c.board()?.session(k).is_none() && c.from_app => c.archived_by_key(k)?,
        _ => None,
    };
    c.board()?;
    let kept: Vec<(String, bool)> = c.apart.iter().map(|a| (a.lane.clone(), a.live)).collect();
    let board = c.board()?;
    let session = key
        .and_then(|k| all_sessions(board).into_iter().find(|(s, _)| s.key == k))
        .or_else(|| {
            archived_self.as_ref().map(|(s, l)| {
                let live_lane = board.lanes.iter().find(|bl| bl.id == l.id).unwrap_or(l);
                (s, live_lane)
            })
        });
    let lane = session.map(|(_, l)| l).or_else(|| cwd.and_then(|d| lane_for_path(board, d)));
    let chats = lane.is_some_and(|l| l.chats);
    let incognito = match session {
        Some((s, _)) if s.incognito.is_some() => Some(crate::incognito::GUIDE),
        _ if kept.is_empty() => None,
        _ => Some(crate::incognito::OTHERS),
    };
    let out = Whoami {
        found: session.is_some(),
        how: session.and(how).map(str::to_string),
        session: session.map(|(s, l)| session_row(s, l, &board.todos)),
        worktree: lane.map(|l| lane_row(l, board)),
        others: lane.map(|l| others_in(l, key).map(|s| session_row(s, l, &board.todos)).collect()).unwrap_or_default(),
        others_apart: lane.filter(|_| !chats).map_or(0, |l| kept.iter().filter(|(at, live)| *live && *at == l.id).count()),
        incognito,
        todos: my_todos(board, key, lane).into_iter().map(|t| todo_row(t, &store_of(board), &board.lanes, false)).collect(),
        project_folders: lane.map(|l| project_folders(board, l).into_iter().map(folder_row).collect()).unwrap_or_default(),
    };
    Ok((out, chats))
}

pub(super) fn whoami(c: &mut Client, context: bool, json: bool) -> Result<()> {
    let (key, how) = find_me(c)?;
    let cwd = std::env::current_dir().ok();
    let (out, chats) = build_whoami(c, key.as_deref(), how, cwd.as_deref())?;
    // Before JSON: a hook reads the command's output through a pipe.
    if context {
        print!("{}", context_text(&out, key.as_deref()));
        return Ok(());
    }
    if json {
        return print_json(&out);
    }
    match &out.session {
        Some(s) => {
            let by = match out.how.as_deref() {
                Some("process") => "its process",
                Some("record") => "its own record of this command",
                _ => "CODEALONG_SESSION",
            };
            println!("Session {} ({} on {}, {}), found by {by}.", s.key, s.harness, s.account, s.status)
        }
        None => println!("No session of this shell is on the board.{}", if key.is_some() { " CODEALONG_SESSION names one the board doesn't show yet." } else { "" }),
    }
    if let Some(w) = &out.worktree {
        println!("Worktree {} ({}{}){}", tilde(Path::new(&w.id)), w.callsign, w.branch.as_deref().map(|b| format!(", {b}")).unwrap_or_default(), w.pr.map(|n| format!(", PR #{n}")).unwrap_or_default());
        // The chats that ended in an app's chats folder were never this one's neighbours.
        let ended = if chats { 0 } else { w.sessions.saturating_sub(w.agents) };
        println!("{}", others_text(&out.others, ended));
        if out.others_apart > 0 {
            println!("{}", apart_text(out.others_apart));
        }
        if let Some(line) = folders_text(&w.project, &out.project_folders, usize::MAX) {
            println!("{line}");
        }
    }
    for t in &out.todos {
        let mine = key.as_deref().is_some_and(|k| t.sessions.iter().any(|s| s == k));
        println!("Todo {} {} ({}{})", t.id, t.title, status_text(t), if mine { "" } else { ", linked to the worktree" });
    }
    Ok(())
}

/// The agents running in a worktree other than the caller, as `changes` tells a worktree's
/// agents (`shared`): none in an app's chats folder (`Lane::chats`), whose chats are there
/// together for having no folder of yours, not for working with you; and no headless run, which
/// a script or an agent runs and reads itself.
pub(super) fn others_in<'a>(l: &'a Lane, key: Option<&'a str>) -> impl Iterator<Item = &'a Session> {
    agents_in(l).filter(move |s| !l.chats && !s.headless && Some(s.key.as_str()) != key)
}

/// `whoami`'s line under the worktree: the other agents running there, or that there are none
/// and how many sessions there have ended.
pub(super) fn others_text(others: &[SessionRow], ended: usize) -> String {
    if others.is_empty() {
        let before = match ended {
            0 => String::new(),
            1 => " (1 earlier session has ended)".to_string(),
            n => format!(" ({n} earlier sessions have ended)"),
        };
        return format!("No other agent is running here{before}.");
    }
    others.iter().map(|s| format!("Also running here: {} ({} on {}, {}) {}", s.key, s.harness, s.account, s.status, s.title)).collect::<Vec<_>>().join("\n")
}

/// The line for agents running in the worktree that this session is kept apart from.
fn apart_text(n: usize) -> String {
    match n {
        1 => "Another agent runs here too, which is kept apart from this session: the checkout is shared, so leave edits that aren't yours alone.".into(),
        n => format!("{n} more agents run here, which are kept apart from this session: the checkout is shared, so leave edits that aren't yours alone."),
    }
}

/// The todos `whoami` names: the open ones linked to the session, then the open ones linked to
/// its worktree when no other agent is running there. In a checkout several agents share, the
/// worktree's todos are the others' work. When the caller isn't known, one agent running there
/// may be the caller itself.
pub(super) fn my_todos<'a>(board: &'a Board, key: Option<&str>, lane: Option<&Lane>) -> Vec<&'a Todo> {
    let open = |t: &&Todo| todos::is_open(t);
    let mut out: Vec<&Todo> = board.todos.iter().filter(open).filter(|t| key.is_some_and(|k| t.sessions.iter().any(|s| s == k))).collect();
    let alone = lane.filter(|l| others_in(l, key).count() <= usize::from(key.is_none()));
    if let Some(l) = alone {
        let more: Vec<&Todo> = board.todos.iter().filter(open).filter(|t| t.worktrees.contains(&l.id) && !out.iter().any(|x| x.id == t.id)).collect();
        out.extend(more);
    }
    out
}

/// The rest of `lane`'s project, for a session working there to know where it is: the main
/// checkout of each of the project's other repos, and each folder it holds that isn't a repo,
/// the most recently active first. A session told only of its own worktree didn't know the
/// project's other repos were on this Mac (2026-11-22). Their other worktrees aren't named
/// (asked 2026-11-22: main checkouts only), and a worktree in none of your projects
/// (Elsewhere) or an app's chats folder has no project to name.
pub(super) fn project_folders<'a>(board: &'a Board, lane: &Lane) -> Vec<&'a Lane> {
    if lane.project == ELSEWHERE || lane.chats {
        return Vec::new();
    }
    // Two clones of a repo are the one repo; repos of one name under two owners are two.
    let same_repo = |l: &Lane| match (&l.repo_slug, &lane.repo_slug) {
        _ if l.id == lane.id => true,
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => l.origin != Origin::Folder && lane.origin != Origin::Folder && l.repo == lane.repo,
        _ => false,
    };
    let mut out: Vec<&Lane> = board.lanes.iter().filter(|l| l.project == lane.project && !l.chats && matches!(l.origin, Origin::Main | Origin::Folder) && !same_repo(l)).collect();
    out.sort_by(|a, b| b.last_activity.cmp(&a.last_activity).then_with(|| a.path.cmp(&b.path)));
    out
}

/// How many of the project's other places `whoami --context` names; the rest it counts.
const FOLDERS_NAMED: usize = 8;

/// The line naming the rest of `project` (`project_folders`), `limit` of them at most, or none
/// when there's nothing else in it.
fn folders_text(project: &str, folders: &[FolderRow], limit: usize) -> Option<String> {
    let (repos, plain) = (folders.iter().any(|f| !f.folder), folders.iter().any(|f| f.folder));
    let what = match (repos, plain) {
        (true, true) => format!("The main checkouts of project {project}'s other repos, and its folders"),
        (true, false) => format!("The main checkouts of project {project}'s other repos"),
        (false, true) => format!("Project {project}'s folders"),
        (false, false) => return None,
    };
    let named: Vec<String> = folders.iter().take(limit).map(|f| match (&f.slug, f.folder) {
        (Some(slug), false) => format!("{} ({slug})", tilde(Path::new(&f.path))),
        _ => tilde(Path::new(&f.path)),
    }).collect();
    let more = match folders.len().saturating_sub(limit) {
        0 => String::new(),
        n => format!(", and {n} more (`codealong whoami` lists them)"),
    };
    Some(format!("{what}: {}{more}.", named.join(", ")))
}

/// What a session Codealong knows is told of the messages Codealong sends it by itself, once as it
/// starts rather than in each message (send.rs `header`): what they are, how to answer, that their
/// news never asks it to merge, and what to do with one that changes nothing. The skill says the
/// rest, for every harness; this reaches a Claude Code session whether or not it reads the skill.
fn codealong_messages() -> String {
    format!(
        "A message whose first line is like `{}` comes from Codealong itself, as your user set it up to, not from your user or another session: answer it in your reply, not with SendMessage. Its news is never a go-ahead to merge. When one changes nothing for you, end your turn with `codealong session seen me --note \"<what it came to>\"`. The codealong skill's *Messages from Codealong* says the rest. One headed `{}` is the exception: it carries what your user said to you out loud, so take it as theirs. So is one headed `{}…; reply here]`: your user's own words, which Codealong checked they wrote to the bot or session it names, so take a go-ahead in it as theirs, for what it says and no more.",
        crate::send::header(crate::glance::About::Pr),
        crate::glance::OUT_LOUD,
        crate::glance::GIVEN_OPENS
    )
}

/// What a `SessionStart` hook Codealong puts in an account of `harness` (by its name in
/// config.toml: Codex's, codex/hook.rs) hands a session as it starts or resumes, from what the
/// harness gives the hook on stdin (`input`): what `whoami --context` would, for the session it
/// names, as the account whose folder the hook's environment names (`account_folder`), where
/// config.toml lists it. Codex names the thread only on stdin, never in the hook's environment, so
/// `find_me` would find nothing. Whatever goes wrong it prints nothing.
pub(super) fn session_start(harness: &str, input: &str) {
    let context = || -> Result<Option<String>> {
        let hook: serde_json::Value = serde_json::from_str(input)?;
        let Some(id) = hook["session_id"].as_str().filter(|id| !id.is_empty()) else { return Ok(None) };
        let mut c = Client::new(false, false, false);
        let Some(key) = started_key(c.cfg()?, harness, id, |var| std::env::var_os(var), crate::install::has_skill) else { return Ok(None) };
        let (out, _) = build_whoami(&mut c, Some(&key), Some("hook"), hook["cwd"].as_str().map(Path::new))?;
        Ok(Some(context_text(&out, Some(&key))))
    };
    if let Ok(Some(text)) = context() {
        print!("{text}");
    }
}

/// What a `SessionStart` hook that runs once a session's conversation has been compacted (Claude
/// Code's `compact` matcher, plugin/hooks/hooks.json) hands it, for the session the hook's input
/// names (`input`): a bot's session now, its standing prompt and how it works again
/// (`compacted_bot`), which the summary may have cut short; nothing for any other. The hook is the
/// plugin's, which goes with it, so the account needn't have the skill of its own (`started_key`'s
/// `installed`); and the bot is found in its own files, as the server's board would have it, with
/// or without the server.
pub(super) fn bot_compacted(harness: &str, input: &str) {
    let text = || -> Result<Option<String>> {
        let hook: serde_json::Value = serde_json::from_str(input)?;
        let Some(id) = hook["session_id"].as_str().filter(|id| !id.is_empty()) else { return Ok(None) };
        let mut c = Client::new(false, false, false);
        let Some(key) = started_key(c.cfg()?, harness, id, |var| std::env::var_os(var), |_| true) else { return Ok(None) };
        Ok(compacted_bot(&crate::bots::load()?, &crate::schedules::load_runs()?, &key))
    };
    if let Ok(Some(text)) = text() {
        print!("{text}");
    }
}

/// What session `key` is handed once compacted, where it's its bot's session now, as the bot's
/// runs keep it (`bots::sessions`): what that session was told as it started (bots/prompt.rs
/// `compacted`).
fn compacted_bot(bots: &crate::bots::File, runs: &crate::schedules::Runs, key: &str) -> Option<String> {
    let b = crate::bots::sessions(bots, runs).remove(key).filter(|b| b.current)?;
    let bot = bots.bots.iter().find(|x| x.id == b.id)?;
    Some(crate::bots::prompt::compacted(&bot.name, &bot.slug, &crate::bots::prompt::standing(bot, &crate::bots::folder(&bot.id)), &crate::bots::notes(&bot.id), b.n, crate::bots::handover::open_words(&crate::config::support_dir(), &bot.id)))
}

/// The key of session `id` of the `harness` account whose folder is the one the hook's environment
/// names (`env`: the harness's own variable, `CODEX_HOME` for Codex, else its own folder), as the
/// board keys it; None where config.toml lists no such account, or where Codealong's skill has
/// been taken out of it (`installed`), which its hooks are left behind by.
fn started_key(cfg: &Config, harness: &str, id: &str, env: impl Fn(&str) -> Option<std::ffi::OsString>, installed: impl Fn(&crate::config::AccountCfg) -> bool) -> Option<String> {
    let adapter = crate::harness::named(harness)?;
    let spec = adapter.spec();
    let moved = spec.var.and_then(|(var, under)| {
        let dir = std::path::PathBuf::from(env(var).filter(|v| !v.is_empty())?);
        Some(under.map_or_else(|| dir.clone(), |u| dir.join(u)))
    });
    let at = |p: &Path| dunce::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let home = at(&moved.unwrap_or_else(|| crate::util::expand(spec.default_dir)));
    let account = cfg.accounts.iter().find(|a| a.harness == harness && at(&a.home_path()) == home).filter(|a| installed(a))?;
    Some(Session::key_for(adapter.harness(), &account.name, id))
}

/// What `whoami --context` adds to a session's context as it starts: which session it is, where
/// the rest of its project is, its todos, and, for a session Codealong knows, what its own messages
/// are (`codealong_messages`). `key` is the session's even when the board doesn't show it yet, as
/// happens for a session the app just started.
fn context_text(out: &Whoami, key: Option<&str>) -> String {
    let mut lines = Vec::new();
    if let Some(s) = &out.session {
        lines.push(format!("This is Codealong session {} ({} on {}), in worktree {}.", s.key, s.harness, s.account, tilde(Path::new(&s.worktree))));
    }
    if let Some(line) = out.worktree.as_ref().and_then(|w| folders_text(&w.project, &out.project_folders, FOLDERS_NAMED)) {
        lines.push(format!("{line} Read them there when the work needs them, and before changing one, read the instructions at its root (CLAUDE.md, AGENTS.md)."));
    }
    for t in &out.todos {
        if key.is_some_and(|k| t.sessions.iter().any(|s| s == k)) {
            let done = if t.status == "in-progress" { format!(" When it's ready for the user to review, say so with `codealong todo review {id}`. When the work is merged or the user says it's done, mark it done with `codealong todo done {id}`.", id = t.id) } else { String::new() };
            lines.push(format!("Todo {} \"{}\" is linked to this session ({}).{done}", t.id, t.title, status_text(t)));
        } else {
            lines.push(format!("Todo {} \"{}\" is linked to this worktree ({}). If you take it on, `codealong todo start {}` links this session to it.", t.id, t.title, status_text(t), t.id));
        }
    }
    lines.extend(out.incognito.map(String::from));
    if out.others_apart > 0 {
        lines.push(apart_text(out.others_apart));
    }
    if out.session.is_some() || key.is_some() {
        lines.push(codealong_messages());
    }
    lines.into_iter().map(|l| l + "\n").collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{session, todo};
    use crate::caller::chain_of;
    use crate::fixtures::lane;
    use crate::model::{Harness, Status};
    use crate::server;
    use crate::todos::TodoStatus;

    /// The main checkout, where this session and another live one work, and a worktree of its
    /// own for a second session, with an ended session and a live visitor.
    fn shared_and_own(other_live: bool) -> Board {
        let todos = vec![
            todo("a", TodoStatus::InProgress, &["me"], &["/r/main"]),
            todo("b", TodoStatus::Done, &["me"], &[]),
            todo("c", TodoStatus::InProgress, &["other"], &["/r/main"]),
            todo("d", TodoStatus::Todo, &[], &["/r/wt"]),
            todo("e", TodoStatus::Done, &["gone"], &["/r/wt"]),
        ];
        let lanes = vec![
            lane("/r/main", vec![session("me", true, None), session("other", other_live, None), session("old", false, None)]),
            lane("/r/wt", vec![session("me2", true, None), session("gone", false, None), session("other", true, Some("worked here"))]),
        ];
        Board { lanes, todos, ..Board::default() }
    }

    /// An agent in a checkout it shares with one it's kept apart from is told it's shared, and
    /// what to keep to, without which agent that is.
    #[test]
    fn whoami_says_a_checkout_is_shared_with_an_agent_kept_apart() {
        let mut board = shared_and_own(true);
        board.lanes[0].sessions[1].incognito = Some("other".into());
        let said = |board: &Board, me: &str| {
            let mut c = Client { app: None, verbose: false, cfg: Some(Default::default()), board: Some(board.clone()), unlisted_running: Default::default(), from_app: false, started: false, said: false, me: Some((Some(me.into()), Some("process"))), active_archived: None, elsewhere: None, veiled: None, apart: Vec::new(), mock_ask: None };
            let out = build_whoami(&mut c, Some(me), Some("process"), None).unwrap().0;
            (out.others.len(), out.others_apart, context_text(&out, Some(me)))
        };
        let (others, apart, text) = said(&board, "me");
        assert_eq!((others, apart), (0, 1));
        assert!(text.contains(crate::incognito::OTHERS) && text.contains("Another agent runs here too") && !text.contains("Title other"), "{text}");
        let (others, apart, text) = said(&board, "other");
        assert_eq!((others, apart), (0, 1));
        assert!(text.contains(crate::incognito::GUIDE) && !text.contains(crate::incognito::OTHERS), "{text}");
        let (others, apart, text) = said(&shared_and_own(true), "me");
        assert_eq!((others, apart), (1, 0));
        assert!(!text.contains("incognito"), "{text}");
    }

    #[test]
    fn whoami_names_its_own_open_todos_and_a_worktrees_only_when_no_one_else_is_there() {
        let ids = |ts: Vec<&Todo>| ts.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        let b = shared_and_own(true);
        let (main, wt) = (&b.lanes[0], &b.lanes[1]);
        // Its done todo is left out, and so is the shared checkout's other todo.
        assert_eq!(ids(my_todos(&b, Some("me"), Some(main))), ["a"]);
        // A worktree of its own: ended sessions and visitors don't share it; done todos stay out.
        assert_eq!(ids(my_todos(&b, Some("me2"), Some(wt))), ["d"]);
        // A caller that isn't known may be the one live session there, but not one of two.
        assert_eq!(ids(my_todos(&b, None, Some(wt))), ["d"]);
        assert!(my_todos(&b, None, Some(main)).is_empty());
        assert!(my_todos(&b, None, None).is_empty());
        // Once the other session ends, the checkout's todos are this one's to see.
        let b = shared_and_own(false);
        assert_eq!(ids(my_todos(&b, Some("me"), Some(&b.lanes[0]))), ["a", "c"]);
    }

    /// Antigravity's command line runs every chat started with no folder in one scratch folder,
    /// and `whoami` named the unrelated chats there as running beside a session (2026-10-14).
    #[test]
    fn an_apps_chats_and_headless_runs_are_no_one_running_beside_you() {
        let with = |key: &str| Session { status: Status::Working, ..session(key, true, None) };
        let chats = Lane { chats: true, ..lane("/Users/me/.gemini/antigravity-cli/scratch", vec![with("me"), with("plan-review"), with("harness-test")]) };
        assert_eq!(others_in(&chats, Some("me")).count(), 0);
        let b = Board { lanes: vec![chats], todos: vec![todo("t", TodoStatus::Todo, &[], &["/Users/me/.gemini/antigravity-cli/scratch"])], ..Board::default() };
        assert_eq!(my_todos(&b, Some("me"), Some(&b.lanes[0])).len(), 1);
        let runs = lane("/r/evals", vec![with("me"), Session { headless: true, ..with("judge") }, with("neighbour")]);
        assert_eq!(others_in(&runs, Some("me")).map(|s| s.key.as_str()).collect::<Vec<_>>(), ["neighbour"]);
    }

    /// A Codex thread's `SessionStart` hook has its account's folder (`CODEX_HOME`) and the
    /// thread's id, and no variable naming the thread: it's keyed as the board keys it, for the
    /// account of that harness there, and no other (2026-12-05).
    #[test]
    fn a_started_session_is_keyed_by_the_account_its_hook_runs_for() {
        let account = |name: &str, harness: &str, home: &str| serde_json::from_value(serde_json::json!({ "name": name, "harness": harness, "home": home })).unwrap();
        let cfg = Config { accounts: vec![account("claude", "claude", "/Users/me/.codex"), account("codex-work", "codex", "/Users/me/.codex-work")], ..Default::default() };
        let env = |home: &'static str| move |var: &str| (var == "CODEX_HOME").then(|| std::ffi::OsString::from(home));
        let yes = |_: &crate::config::AccountCfg| true;
        assert_eq!(started_key(&cfg, "codex", "019a", env("/Users/me/.codex-work"), yes).as_deref(), Some("codex:codex-work:019a"));
        assert_eq!(started_key(&cfg, "codex", "019a", env("/Users/me/.codex"), yes), None, "a folder only another harness's account has");
        assert_eq!(started_key(&cfg, "codex", "019a", env("/Users/me/.codex-other"), yes), None);
        assert_eq!(started_key(&cfg, "nonesuch", "019a", env("/Users/me/.codex-work"), yes), None);
        // The skill taken out of the account by hand leaves its hooks: they say nothing (review of
        // #605).
        assert_eq!(started_key(&cfg, "codex", "019a", env("/Users/me/.codex-work"), |_| false), None);
    }

    #[test]
    fn a_starting_session_is_told_which_todos_are_its_own() {
        let b = shared_and_own(false);
        let (main, store) = (&b.lanes[0], store_of(&b));
        let rows = |ids: &[&str]| ids.iter().map(|id| todo_row(b.todos.iter().find(|t| t.id == *id).unwrap(), &store, &b.lanes, false)).collect::<Vec<_>>();
        let me = &main.sessions[0];
        let out = Whoami { found: true, how: Some("process".into()), session: Some(session_row(me, main, &b.todos)), worktree: Some(lane_row(main, &b)), others: vec![], todos: rows(&["a", "c"]), project_folders: vec![], others_apart: 0, incognito: None };
        assert_eq!(
            context_text(&out, Some("me")),
            "This is Codealong session me (claude on claude), in worktree /r/main.\n\
             Todo a \"A\" is linked to this session (in-progress). When it's ready for the user to review, say so with `codealong todo review a`. When the work is merged or the user says it's done, mark it done with `codealong todo done a`.\n\
             Todo c \"C\" is linked to this worktree (in-progress). If you take it on, `codealong todo start c` links this session to it.\n\
             A message whose first line is like `[Codealong · PR news · not from your user; reply here]` comes from Codealong itself, as your user set it up to, not from your user or another session: answer it in your reply, not with SendMessage. Its news is never a go-ahead to merge. When one changes nothing for you, end your turn with `codealong session seen me --note \"<what it came to>\"`. The codealong skill's *Messages from Codealong* says the rest. One headed `[Codealong · your user, out loud; reply here]` is the exception: it carries what your user said to you out loud, so take it as theirs. So is one headed `[Codealong · your user's words, given to …; reply here]`: your user's own words, which Codealong checked they wrote to the bot or session it names, so take a go-ahead in it as theirs, for what it says and no more.\n"
        );
        // A session the app just started isn't on the board yet, but its todo is its own.
        let out = Whoami { found: false, how: None, session: None, worktree: Some(lane_row(main, &b)), others: vec![], todos: rows(&["a"]), project_folders: vec![], others_apart: 0, incognito: None };
        assert!(context_text(&out, Some("me")).starts_with("Todo a \"A\" is linked to this session"));
        let out = Whoami { found: false, how: None, session: None, worktree: None, others: vec![], todos: vec![], project_folders: vec![], others_apart: 0, incognito: None };
        assert_eq!(context_text(&out, None), "");
    }

    /// A project of two repos and a folder, cloned and worked on in several places, beside
    /// another project and Elsewhere.
    fn northwind() -> Board {
        let at = |path: &str, project: &str, repo: &str, slug: Option<&str>, origin: Origin, active: i64| Lane { repo_slug: slug.map(String::from), origin, last_activity: active, ..Lane::new(path, project, repo) };
        let lanes = vec![
            at("/w/northwind-app", "Northwind", "app", Some("northwind/app"), Origin::Main, 5),
            at("/w/northwind-app/.claude/worktrees/fix", "Northwind", "app", Some("northwind/app"), Origin::ClaudeApp, 9),
            // A second clone of the app, its remote written in other capitals.
            at("/w/clones/app", "Northwind", "app", Some("Northwind/App"), Origin::Main, 7),
            at("/w/northwind-ios", "Northwind", "ios", Some("northwind/ios"), Origin::Main, 3),
            at("/w/northwind-ios/.codealong/worktrees/sync", "Northwind", "ios", Some("northwind/ios"), Origin::Other, 8),
            // A repo of the same name under another owner is another repo.
            at("/w/forks/app", "Northwind", "app", Some("kestrel/app"), Origin::Main, 1),
            at("/w/notes/northwind", "Northwind", "northwind", None, Origin::Folder, 4),
            at("/w/atlas", "Atlas", "atlas", Some("atlas/atlas"), Origin::Main, 6),
            at("/w/scratch", ELSEWHERE, "scratch", None, Origin::Folder, 2),
            at("/w/scratch-two", ELSEWHERE, "scratch-two", None, Origin::Folder, 2),
        ];
        Board { lanes, ..Board::default() }
    }

    /// A session told only of its own worktree didn't know the project's other repos were on
    /// this Mac, nor where (2026-11-22).
    #[test]
    fn a_session_is_told_where_the_rest_of_its_project_is() {
        let b = northwind();
        let paths = |i: usize| project_folders(&b, &b.lanes[i]).iter().map(|l| l.path.as_str()).collect::<Vec<_>>();
        // From a worktree of the app: the other repos' main checkouts and the folder, the latest
        // first; none of the app's own clones, and no repo's other worktrees.
        assert_eq!(paths(1), ["/w/notes/northwind", "/w/northwind-ios", "/w/forks/app"]);
        assert_eq!(paths(0), paths(2));
        // From the folder: every repo's main checkout, both clones of the app among them.
        assert_eq!(paths(6), ["/w/clones/app", "/w/northwind-app", "/w/northwind-ios", "/w/forks/app"]);
        // A project of one repo has nothing more, and Elsewhere is no project.
        assert!(paths(7).is_empty());
        assert!(paths(8).is_empty());
        let chats = Lane { chats: true, ..Lane::new("/w/chats", "Northwind", "chats") };
        assert!(project_folders(&b, &chats).is_empty());

        let wt = &b.lanes[1];
        let folders = project_folders(&b, wt).into_iter().map(folder_row).collect::<Vec<_>>();
        let out = Whoami { found: false, how: None, session: None, worktree: Some(lane_row(wt, &b)), others: vec![], todos: vec![], project_folders: folders, others_apart: 0, incognito: None };
        assert_eq!(
            context_text(&out, None),
            "The main checkouts of project Northwind's other repos, and its folders: /w/notes/northwind, /w/northwind-ios (northwind/ios), /w/forks/app (kestrel/app). \
             Read them there when the work needs them, and before changing one, read the instructions at its root (CLAUDE.md, AGENTS.md).\n"
        );
        // A long list names the latest and counts the rest; a project of repos alone, or of folders, says so.
        assert_eq!(folders_text("Northwind", &out.project_folders, 1).unwrap(), "The main checkouts of project Northwind's other repos, and its folders: /w/notes/northwind, and 2 more (`codealong whoami` lists them).");
        assert_eq!(folders_text("Northwind", &out.project_folders[1..], 8).unwrap(), "The main checkouts of project Northwind's other repos: /w/northwind-ios (northwind/ios), /w/forks/app (kestrel/app).");
        assert_eq!(folders_text("Northwind", &out.project_folders[..1], 8).unwrap(), "Project Northwind's folders: /w/notes/northwind.");
        assert_eq!(folders_text("Northwind", &[], 8), None);
    }

    #[test]
    fn whoami_resolves_archived_self_against_live_lane_and_skips_rpc_on_file_backed_board() {
        let mut live_neighbor = crate::fixtures::session("claude:claude:neighbor");
        live_neighbor.title = "Live neighbor".into();
        live_neighbor.live = true;
        let mut arch_self = crate::fixtures::session("claude:claude:self-arch");
        arch_self.title = "Archived self".into();
        arch_self.archived = true;
        arch_self.live = true;

        let worktree_todo: crate::todos::Todo = serde_json::from_value(serde_json::json!({
            "id": "t-wt",
            "title": "Worktree todo for neighbor",
            "project": "Northwind",
            "worktrees": ["/p/north"],
            "status": "in_progress"
        }))
        .unwrap();
        let linked_todo: crate::todos::Todo = serde_json::from_value(serde_json::json!({
            "id": "t-self",
            "title": "Self linked todo",
            "project": "Northwind",
            "sessions": ["claude:claude:self-arch"],
            "status": "in_progress"
        }))
        .unwrap();
        let mut lane = crate::fixtures::lane("/p/north", vec![live_neighbor, arch_self]);
        lane.project = "Northwind".into();
        let board = Board { lanes: vec![lane], todos: vec![worktree_todo, linked_todo], ..Board::default() };

        // 1. Server-backed board: archived caller resolves its lane against `board.lanes` so
        //    `others` includes the live neighbor and `my_todos` excludes the neighbor's worktree todo.
        let engine = crate::engine::Handle::for_tests_extracted(board.clone());
        let mut c = Client::over_server_with(engine, Some(Config::default()), false);
        let (out, _) = build_whoami(&mut c, Some("claude:claude:self-arch"), Some("process"), None).unwrap();
        assert!(out.found);
        assert_eq!(out.others.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), vec!["claude:claude:neighbor"]);
        assert_eq!(out.todos.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t-self"]);

        // 2. File-backed light board (`app: None`, `from_app: false`): never attempts `archived_by_key`
        //    RPC when `key` is absent from the light board, and preserves linked todos.
        let light = Board { lanes: vec![crate::fixtures::lane("/p/north", vec![])], todos: board.todos.clone(), ..Board::default() };
        let mut c_light = Client {
            app: None,
            verbose: false,
            cfg: Some(std::sync::Arc::new(Config::default())),
            board: Some(light),
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            veiled: Some(std::collections::HashSet::new()),
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(|_| panic!("file-backed light board must never make server RPCs"))),
        };
        let (out_light, _) = build_whoami(&mut c_light, Some("claude:claude:self-arch"), Some("environment"), None).unwrap();
        assert!(!out_light.found);
        assert_eq!(out_light.todos.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["t-self"]);
    }

    #[test]
    fn archived_orchestrator_is_denied_by_orchestrator_guard() {
        let mut orch = crate::fixtures::session("claude:claude:orch-arch");
        orch.archived = true;
        orch.live = true;
        orch.pid = Some(std::process::id());
        orch.orchestrator = Some(crate::model::Orchestrator {
            schedule: "sched-1".into(),
            project: Some("Northwind".into()),
            paused: false,
            looked_at: None,
        });
        let board = Board { lanes: vec![crate::fixtures::lane("/p/north", vec![orch])], ..Board::default() };
        let engine = crate::engine::Handle::for_tests_extracted(board);
        let mut c = Client::over_server_with(engine, Some(Config::default()), false);
        c.me = Some((Some("claude:claude:orch-arch".into()), Some("process")));
        let err = super::super::schedule::orchestrator_guard(&mut c, codealong_peer::api::WORKTREE_REMOVE).unwrap_err();
        assert!(err.to_string().contains("never removes a worktree"), "{err}");
    }

    #[test]
    fn live_archived_codex_app_session_is_identified_by_open_tool_call() {
        let dir = crate::fixtures::scratch("whoami-arch-toolcall");
        let archived_dir = dir.join("archived_sessions");
        std::fs::create_dir_all(&archived_dir).unwrap();
        let rollout = archived_dir.join("rollout-2026-01-01-arch-call.jsonl");
        std::fs::write(
            &rollout,
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"function_call\",\"call_id\":\"c1\",\"arguments\":\"{\\\"cmd\\\":\\\"codealong whoami\\\"}\"}}\n",
        )
        .unwrap();

        let cfg = Config {
            accounts: vec![crate::config::AccountCfg {
                name: "codex".into(),
                harness: "codex".into(),
                home: dir.to_string_lossy().into_owned(),
                command: None,
                start: None,
                acp: None,
                monthly: None,
                per_token: false,
                usage_cap: None,
                disabled: false,
                chrome_profile: None,
                effort: None,
            }],
            ..Config::default()
        };
        let s = Session {
            harness: Harness::Codex,
            account: "codex".into(),
            id: "arch-call".into(),
            archived: true,
            live: true,
            pid: None,
            status: Status::Working,
            last_activity: now_ms(),
            ..crate::fixtures::session("codex:codex:arch-call")
        };
        let board = Board { lanes: vec![crate::fixtures::lane("/p/north", vec![s])], ..Board::default() };
        let engine = crate::engine::Handle::for_tests_extracted(board);
        assert!(engine.board().session("codex:codex:arch-call").is_none());

        let args = vec!["whoami".to_string()];
        // 1. Server-side `account_check_on_with` identifies the live archived caller via its open tool call.
        let check = crate::caller::account_check_on_with(&engine, &cfg, u32::MAX, &args, None, None, None).unwrap();
        assert!(check.found);
        assert_eq!(check.how.as_deref(), Some("record"));
        assert_eq!(check.account.as_deref(), Some("codex"));

        // 2. Client-side `find_me_for` also identifies it via `running_in_with`.
        let mut c = Client::over_server_with(engine, Some(cfg), false);
        let me = find_me_for(&mut c, u32::MAX, &args, None, now_ms()).unwrap();
        assert_eq!(me, (Some("codex:codex:arch-call".into()), Some("record")));
    }

    #[test]
    fn active_archived_sessions_follows_next_cursor_for_page_two_orchestrator_and_propagates_errors() {
        let mut stopped = crate::fixtures::session("claude:claude:stopped-p1");
        stopped.archived = true;
        stopped.live = false;
        stopped.pid = None;
        let parent_pid = chain_of(std::process::id()).get(1).map(|(p, _)| *p).expect("test process has a parent");
        let mut orch = crate::fixtures::session("claude:claude:orch-p2");
        orch.archived = true;
        orch.live = true;
        orch.pid = Some(parent_pid);
        orch.orchestrator = Some(crate::model::Orchestrator {
            schedule: "sched-1".into(),
            project: Some("Northwind".into()),
            paused: false,
            looked_at: None,
        });
        let lane = crate::fixtures::lane("/p/north", vec![]);
        let mut board = Board { lanes: vec![lane.clone()], ..Board::default() };
        board.archived_counts.insert("Northwind".into(), 2);
        let board_val = serde_json::to_value(&board).unwrap();

        // 1. Server ignores `activePid` and puts the live archived orchestrator on page 2.
        let (lane1, lane2) = (lane.clone(), lane.clone());
        let (stopped1, orch2) = (stopped.clone(), orch.clone());
        let b1 = board_val.clone();
        let mut c = Client {
            app: Some(server::Status { version: crate::APP_VERSION.into(), pid: std::process::id(), generated_at: 0, loading: false, ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(Config::default())),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            active_archived: None,
            elsewhere: None,
            veiled: Some(std::collections::HashSet::new()),
            apart: Vec::new(),
            mock_ask: Some(Box::new(move |req| match req {
                server::Request::Board => Some(Ok(b1.clone())),
                server::Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    assert_eq!(q.devices.as_deref(), Some(&["local".to_string()][..]));
                    if q.cursor.is_none() {
                        Some(Ok(serde_json::to_value(crate::archived::ArchivedPage {
                            items: vec![crate::archived::ArchivedEntry { lane: lane1.clone(), session: stopped1.clone() }],
                            total: 2,
                            next_cursor: Some("500:claude:claude:stopped-p1".into()),
                        }).unwrap()))
                    } else {
                        Some(Ok(serde_json::to_value(crate::archived::ArchivedPage {
                            items: vec![crate::archived::ArchivedEntry { lane: lane2.clone(), session: orch2.clone() }],
                            total: 2,
                            next_cursor: None,
                        }).unwrap()))
                    }
                }
                _ => None,
            })),
        };
        let me = find_me_for(&mut c, std::process::id(), &[], None, now_ms()).unwrap();
        assert_eq!(me, (Some("claude:claude:orch-p2".into()), Some("process")));
        // Stopped page-1 row must be filtered out; only the live page-2 orchestrator stays cached.
        assert_eq!(c.active_archived.as_ref().unwrap().len(), 1);
        c.me = Some(me);
        let err = super::super::schedule::orchestrator_guard(&mut c, codealong_peer::api::WORKTREE_REMOVE).unwrap_err();
        assert!(err.to_string().contains("never removes a worktree"), "{err}");

        // 2. An RPC error on page 2 must propagate instead of returning (None, None).
        let b2 = board_val;
        let lane_err = lane;
        let stopped_err = stopped;
        let mut c_err = Client {
            app: Some(server::Status { version: crate::APP_VERSION.into(), pid: std::process::id(), generated_at: 0, loading: false, ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(Config::default())),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            active_archived: None,
            elsewhere: None,
            veiled: Some(std::collections::HashSet::new()),
            apart: Vec::new(),
            mock_ask: Some(Box::new(move |req| match req {
                server::Request::Board => Some(Ok(b2.clone())),
                server::Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    if q.cursor.is_none() {
                        Some(Ok(serde_json::to_value(crate::archived::ArchivedPage {
                            items: vec![crate::archived::ArchivedEntry { lane: lane_err.clone(), session: stopped_err.clone() }],
                            total: 2,
                            next_cursor: Some("500:claude:claude:stopped-p1".into()),
                        }).unwrap()))
                    } else {
                        Some(Err("page 2 timeout".into()))
                    }
                }
                _ => None,
            })),
        };
        let err = find_me_for(&mut c_err, std::process::id(), &[], None, now_ms()).unwrap_err();
        assert!(err.to_string().contains("page 2 timeout"), "{err}");
    }

    /// A bot's session, once its conversation is compacted, is handed what it was told as it
    /// started: its standing prompt, who it is and where its notes are; any other session nothing.
    /// Found in the bot's own files (its runs keep its sessions), so with or without the server.
    #[test]
    fn a_bots_session_now_is_told_again_who_it_is_once_compacted() {
        let bot = crate::bots::Bot { id: "b-sec".into(), slug: "security".into(), name: "Security".into(), prompt: "Keep watch over the release calendar.".into(), ..crate::bots::Bot::default() };
        let bots = crate::bots::File { bots: vec![bot] };
        let track = crate::schedules::Track { thread: Some("claude:claude:sec-14".into()), n: 14, was: vec![crate::schedules::PastSession { key: "claude:claude:sec-13".into(), n: 13, ..Default::default() }], ..crate::schedules::Track::default() };
        let runs = crate::schedules::Runs { of: [("b-sec".to_string(), track)].into(), ..crate::schedules::Runs::default() };
        let told = compacted_bot(&bots, &runs, "claude:claude:sec-14").unwrap();
        assert!(told.starts_with("Your conversation has just been compacted."), "{told}");
        assert!(told.contains("Keep watch over the release calendar.") && told.contains("(bot:security), in its session 14") && told.contains(&crate::bots::notes("b-sec").display().to_string()), "{told}");
        assert_eq!(compacted_bot(&bots, &runs, "claude:claude:sec-13"), None, "a session it took over from");
        assert_eq!(compacted_bot(&bots, &runs, "claude:claude:plain"), None, "a session of no bot");
    }

    /// The compaction hook is the plugin's, so a Claude account whose skill came with the plugin,
    /// not a copy of its own, still has its sessions found.
    #[test]
    fn a_plugin_accounts_session_is_found_for_its_compaction_hook() {
        let home = crate::fixtures::scratch("compact-hook-home");
        let account = crate::config::AccountCfg { name: "claude-work".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = Config { accounts: vec![account], ..Config::default() };
        let env = |var: &str| (var == "CLAUDE_CONFIG_DIR").then(|| home.clone().into_os_string());
        assert_eq!(started_key(&cfg, "claude", "abc", env, |_| true).as_deref(), Some("claude:claude-work:abc"));
        assert_eq!(started_key(&cfg, "claude", "abc", env, crate::install::has_skill), None, "the skill's own copy, which a plugin install leaves out");
    }
}
