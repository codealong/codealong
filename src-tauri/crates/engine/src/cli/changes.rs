//! `codealong changes`: what changed on the board since an earlier look (changes.rs), for an
//! agent that keeps watch over the sessions on a loop. A look ends with a cursor, which the next
//! one starts from (`--since`, or kept in `--cursor-file`).

use std::path::Path;

use anyhow::{anyhow, Context, Result};

use crate::actions::params;
use crate::api;
use crate::util::{self, expand, now_ms, tilde, truncate};

use super::*;

#[derive(Args, Debug)]
pub(super) struct ChangesArgs {
    /// The `cursor` the last run printed. Or how far back to look, by times alone: 90m, 24h (the default), 3d.
    #[arg(long)]
    pub(super) since: Option<String>,
    /// Read --since from this file, where an earlier run saved its cursor, and save this run's cursor there once it's done: for a loop, one command a tick. With no file yet it goes back 24h.
    #[arg(long, value_name = "FILE", conflicts_with = "since")]
    pub(super) cursor_file: Option<String>,
    /// Only this project's sessions, PRs, todos and worktrees. Run by an orchestrator's session, what it keeps watch over unless this says otherwise: its project, or for All projects' every project without an orchestrator of its own.
    #[arg(long)]
    pub(super) project: Option<String>,
    /// How many changed sessions to read the latest prompt and reply of, waiting ones first; each is a read of its conversation. 0 reads none.
    #[arg(long, default_value_t = 12)]
    pub(super) texts: usize,
}


// ---- changes ----

/// How long `changes` spends reading changed sessions' conversations, all told and on each: a
/// busy app answers slowly, and the board alone says where each stands.
const TEXTS_BUDGET: std::time::Duration = std::time::Duration::from_secs(30);
const TEXT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

pub(super) fn changes(c: &mut Client, a: &ChangesArgs, json: bool) -> Result<()> {
    use crate::changes::{self as ch, Since};
    let now = now_ms();
    let cursor_file = a.cursor_file.as_deref().map(expand);
    let saved = cursor_file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let asked = a.since.clone().or(saved).unwrap_or_else(|| "24h".into());
    let since = ch::parse_since(&asked, now).ok_or_else(|| anyhow!("--since is a cursor an earlier run printed, or like 90m, 24h or 3d, not {asked}."))?;
    let mut notes = Vec::new();
    let (earlier, since_ms) = match since {
        Since::Time(t) => (None, t),
        Since::Cursor(cursor) => match ch::earlier(&cursor)? {
            Some(look) => {
                let at = look.at;
                (Some(look), at)
            }
            None => {
                notes.push(format!("No look is kept for cursor {cursor} (each is kept a week, on the machine that took it), so this goes by times since then."));
                (None, cursor.parse().unwrap_or(now - util::DAY_MS))
            }
        },
    };
    let me = find_me(c)?.0;
    c.board()?;
    // What teammates share is the server's to say: with none running, they're told once it is.
    let team = c.app.is_some().then(|| c.call_server_typed::<Vec<crate::sharing::team::TeamSessionSummary>>("team_session_index", serde_json::json!({})));
    if let Some(Err(_)) = &team {
        notes.push("Teammates: their shared sessions didn't read, so they're told next time.".into());
    }
    let team = team.and_then(Result::ok);
    let (from_app, app_up) = (c.from_app, c.app.is_some());
    let board = c.board()?;
    let github = board.notices.iter().find(|n| n.key == "github").map(|n| n.title.clone());
    match (from_app, board.github_polled, github) {
        (false, _, _) if app_up => notes.push("PRs: the app didn't answer, so they're told next time.".into()),
        (false, _, _) => notes.push("PRs: Codealong's server isn't running, so they're told once it is.".into()),
        (true, false, _) => notes.push("PRs: GitHub hasn't answered since the app started, so they're told once it has.".into()),
        (true, true, Some(title)) => notes.push(format!("PRs may be behind: {title}.")),
        _ => {}
    }
    match (board.loading, board.todos_unreadable) {
        (true, _) => notes.push("Todos: the app is still reading them after a start; nothing about them is told until it's done.".into()),
        (false, true) => notes.push("Todos: todos.json doesn't read, so they're told once it does.".into()),
        _ => {}
    }
    let todos = !board.loading && !board.todos_unreadable;
    // Asked by an orchestrator, what it keeps watch over: its project, or every project but those
    // other orchestrators keep watch over.
    let (project, skip) = match (a.project.clone(), me.as_deref().and_then(|k| board.session(k)).and_then(|(_, s)| s.orchestrator.clone())) {
        (Some(p), _) => (Some(p), Vec::new()),
        (None, Some(o)) => {
            // With the bots: one whose bot's schedules are paused keeps watch over nothing.
            let file = crate::schedules::load_all().unwrap_or_default();
            let skip = file.schedules.iter().find(|s| s.id == o.schedule).map(|s| crate::schedules::orchestrate::told_elsewhere(&file, s)).unwrap_or_default();
            (o.project, skip)
        }
        (None, None) => (None, Vec::new()),
    };
    let sight = ch::Sight { board, team: team.as_deref(), sessions: !board.loading, prs: from_app && board.github_polled, todos, me: me.as_deref(), project: project.as_deref(), skip: &skip };
    let (mut out, look) = ch::compare(&sight, earlier.as_ref(), since_ms, now);
    ch::untagged_and_unsuggested(&mut out, &crate::tags::current().gone, &crate::suggestions::current().gone);
    out.sessions.iter_mut().for_each(|r| r.excerpt = r.excerpt.take().map(|e| crate::board::excerpt_at(&e, now)));
    out.idle.iter_mut().for_each(|r| r.excerpt = r.excerpt.take().map(|e| crate::board::excerpt_at(&e, now)));
    out.cursor = ch::keep(look)?;
    notes.append(&mut out.notes);
    out.notes = notes;

    // The conversations, while there's time: the board's excerpt stands for one that doesn't read.
    let started = std::time::Instant::now();
    let mut slow = 0;
    let mut read_texts = 0usize;
    for row in out.sessions.iter_mut().take(a.texts) {
        // What a boundary group's session said isn't for a session outside it (boundary.rs).
        if c.veils(&row.key)? {
            continue;
        }
        read_texts += 1;
        let left = TEXTS_BUDGET.saturating_sub(started.elapsed());
        let page = match left.is_zero() {
            true => None,
            false => c.act_within(api::SESSION_PAGE, &row.key, params::Page { before: None, ..Default::default() }, None, left.min(TEXT_WAIT)).ok().and_then(|v| serde_json::from_value::<api::Page>(v).ok()),
        };
        match page {
            Some(page) => (row.prompt, row.prompt_from, row.reply) = ch::texts(&page.items),
            None => slow += 1,
        }
    }
    // Reuse texts already fetched for changed sessions, and spend any remaining `--texts` budget
    // on stale idle sessions so a watching bot can judge them in one command.
    let from_sessions: std::collections::HashMap<String, (Option<String>, Option<ch::PromptFrom>, Option<String>)> = out
        .sessions
        .iter()
        .filter(|r| r.prompt.is_some() || r.reply.is_some())
        .map(|r| (r.key.clone(), (r.prompt.clone(), r.prompt_from, r.reply.clone())))
        .collect();
    for row in &mut out.idle {
        if let Some((p, pf, r)) = from_sessions.get(&row.key) {
            (row.prompt, row.prompt_from, row.reply) = (p.clone(), *pf, r.clone());
            continue;
        }
        if read_texts >= a.texts || c.veils(&row.key)? {
            continue;
        }
        read_texts += 1;
        let left = TEXTS_BUDGET.saturating_sub(started.elapsed());
        let page = match left.is_zero() {
            true => None,
            false => c.act_within(api::SESSION_PAGE, &row.key, params::Page { before: None, ..Default::default() }, None, left.min(TEXT_WAIT)).ok().and_then(|v| serde_json::from_value::<api::Page>(v).ok()),
        };
        match page {
            Some(page) => (row.prompt, row.prompt_from, row.reply) = ch::texts(&page.items),
            None => slow += 1,
        }
    }
    if slow > 0 {
        out.notes.push(format!("{slow} of the sessions' conversations didn't read in time; their excerpt says where they stand."));
    }
    // Saved last, so a run cut short is told again from the same look.
    if let Some(path) = &cursor_file {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("making {}", dir.display()))?;
        }
        std::fs::write(path, format!("{}\n", out.cursor)).with_context(|| format!("saving the cursor in {}", path.display()))?;
    }
    if json {
        return print_json(&out);
    }
    print_changes(&out, now);
    Ok(())
}

fn print_changes(out: &crate::changes::Changes, now: i64) {
    let how = if out.compared { "by what was seen then" } else { "by times alone" };
    let when = match ago(now - out.since).as_str() {
        "now" => "a moment".to_string(),
        a => a.to_string(),
    };
    println!("Since {when} ago, {how}. Next time: codealong changes --since {}", out.cursor);
    for n in &out.notes {
        println!("Note: {n}");
    }
    if out.quiet() {
        println!("\nNo changes.");
    }
    if !out.sessions.is_empty() {
        println!("\nSessions");
        let rows = out.sessions.iter().map(|r| vec![word(&r.change), r.account.clone(), r.callsign.clone(), truncate(&r.title, 40), truncate(r.excerpt.as_deref().unwrap_or(""), 60), r.key.clone()]).collect();
        print!("{}", table_text(&["CHANGE", "ACCOUNT", "WORKTREE", "TITLE", "NOW", "KEY"], rows));
    }
    if !out.headless.is_empty() {
        println!("\nHeadless runs");
        let rows = out.headless.iter().map(|h| vec![h.runs.to_string(), h.working.to_string(), h.callsign.clone()]).collect();
        print!("{}", table_text(&["RUNS", "WORKING", "WORKTREE"], rows));
    }
    let bare: Vec<&crate::changes::WaitingRow> = out.waiting.iter().filter(|w| !w.suggested && !w.tagged).collect();
    if !out.waiting.is_empty() {
        println!("\nWaiting on you: {}, {} with no suggested replies or tag", out.waiting.len(), bare.len());
        let rows = bare.iter().map(|w| vec![word(&w.status), ago(now - w.since), w.callsign.clone(), truncate(&w.title, 50), w.key.clone()]).collect();
        print!("{}", table_text(&["STATUS", "FOR", "WORKTREE", "TITLE", "KEY"], rows));
    }
    if !out.idle.is_empty() {
        println!("\nIdle (12h+): {}", out.idle.len());
        let rows = out
            .idle
            .iter()
            .map(|r| {
                let state = match (&r.finished, r.unsaved) {
                    (Some(f), _) if f.sure => "finished",
                    (Some(_), _) => "looks finished",
                    (None, true) => "unsaved",
                    (None, false) => "idle",
                };
                vec![state.to_string(), ago(now - r.since), r.callsign.clone(), truncate(&r.title, 45), r.key.clone()]
            })
            .collect();
        print!("{}", table_text(&["STATE", "IDLE", "WORKTREE", "TITLE", "KEY"], rows));
    }
    if let Some(prs) = out.prs.as_ref().filter(|p| !p.is_empty()) {
        println!("\nPRs");
        let rows = prs.iter().map(|p| vec![word(&p.change), p.key.clone(), p.author.clone().unwrap_or_default(), truncate(&p.title, 60)]).collect();
        print!("{}", table_text(&["CHANGE", "PR", "AUTHOR", "TITLE"], rows));
    }
    if !out.todos.is_empty() {
        println!("\nTodos");
        let rows = out.todos.iter().map(|t| vec![word(&t.change), t.id.clone(), truncate(&t.title, 70)]).collect();
        print!("{}", table_text(&["CHANGE", "ID", "TITLE"], rows));
    }
    for s in &out.shared {
        let who: Vec<String> = s.sessions.iter().map(|x| format!("{} ({})", truncate(&x.title, 30), word(&x.status))).collect();
        println!("\nShared: {}{} has {} agents at work: {}", tilde(Path::new(&s.worktree)), if s.main { " (main checkout)" } else { "" }, s.sessions.len(), who.join(", "));
    }
    if let Some(team) = out.teammates.as_ref().filter(|t| !t.is_empty()) {
        println!("\nTeammates");
        let rows = team.iter().map(|r| {
            let t = &r.session;
            vec![word(&r.change), super::team::cell(&t.person), super::team::cell(&t.repo), super::team::cell(t.branch.as_deref().unwrap_or("")), truncate(&super::team::cell(t.title.as_deref().unwrap_or("(title private)")), 50), r.overlaps.as_ref().map(|o| format!("{}: {}", o.why, truncate(&o.title, 30))).unwrap_or_default()]
        }).collect();
        print!("{}", table_text(&["CHANGE", "PERSON", "REPO", "BRANCH", "TITLE", "SAME WORK AS"], rows));
    }
    for c in &out.chatter {
        println!("\nChatter: {} ↔ {} exchanged {} messages ({} flips)", truncate(&c.a.title, 30), truncate(&c.b.title, 30), c.count, c.flips);
    }
}
