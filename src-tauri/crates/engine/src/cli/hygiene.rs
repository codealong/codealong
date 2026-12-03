//! `codealong hygiene`: the processes old sessions left behind, with this machine's load, memory
//! and swap (hygiene.rs). Nothing is judged on a board read from the files, where every session
//! looks old: it takes the server's, once its first scan is done.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{anyhow, Result};
use serde::Serialize;

use crate::model::{Board, Session};
use crate::procs;
use crate::server::{self, Request};
use crate::util::{self, expand, now_ms, tilde, truncate};

use super::*;

#[derive(Args, Debug)]
pub(super) struct HygieneArgs {
    /// How long a session, or a worktree's sessions, must have been quiet for what's left of them to go: 90m, 24h (the default), 3d.
    #[arg(long, visible_alias = "kill-after", default_value = "24h")]
    pub(super) after: String,
    /// End what it lists, and log each.
    #[arg(long)]
    pub(super) kill: bool,
    /// Where --kill logs what it ended, a line each; kills.log in Codealong's logs (~/Library/Logs/Codealong, or ~/.local/state/codealong on Linux) unless given.
    #[arg(long, value_name = "FILE")]
    pub(super) log: Option<String>,
}


// ---- hygiene ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HygieneOut {
    system: crate::os::system::System,
    /// The app's board answered, so processes were judged.
    judged: bool,
    notes: Vec<String>,
    /// What's left over from old sessions, the most memory first: what --kill ends.
    found: Vec<crate::hygiene::Found>,
    /// Quiet sessions' processes left running, each waiting on a check it scheduled itself.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    kept: Vec<crate::hygiene::Kept>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ended: Option<Vec<crate::hygiene::Ended>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    log: Option<String>,
}

fn fetch_hygiene_board_with(
    mut ask: impl FnMut(&Request) -> Option<Result<Value, String>>,
    fallback_board: Option<&Board>,
) -> Option<Board> {
    match ask(&Request::call("hygiene_board", serde_json::json!({}))) {
        Some(Ok(v)) => {
            let board: Board = serde_json::from_value(v).ok()?;
            return (!board.loading).then_some(board);
        }
        Some(Err(e)) if e.starts_with(server::UNKNOWN_REQUEST) => {}
        _ => return None,
    }
    // Older server without `hygiene_board`: fetch `Board` (or use the already-read one) and follow
    // every `archived_sessions` page until `next_cursor` is None so a server ignoring `activePid`
    // can never truncate the active archived PID list.
    let board = match fallback_board {
        Some(b) if !b.loading => b.clone(),
        Some(_) => return None,
        None => match ask(&Request::Board) {
            Some(Ok(v)) => serde_json::from_value::<Board>(v).ok().filter(|b| !b.loading)?,
            _ => return None,
        },
    };
    if board.archived_counts.values().copied().sum::<usize>() == 0 {
        return Some(board);
    }
    let mut entries = Vec::new();
    let mut cursor: Option<String> = None;
    let mut seen_cursors: HashSet<String> = HashSet::new();
    loop {
        let query = crate::archived::ArchivedQuery {
            active_pid: Some(true),
            devices: Some(vec!["local".into()]),
            cursor: cursor.clone(),
            limit: Some(crate::archived::MAX_LIMIT),
            ..Default::default()
        };
        let args = serde_json::to_value(serde_json::json!({ "query": query })).ok()?;
        let Some(Ok(v)) = ask(&Request::call("archived_sessions", args)) else {
            return None;
        };
        let page: crate::archived::ArchivedPage = serde_json::from_value(v).ok()?;
        entries.extend(page.items);
        match page.next_cursor {
            Some(next) if seen_cursors.insert(next.clone()) => cursor = Some(next),
            Some(_) => return None,
            None => break,
        }
    }
    Some(crate::hygiene::with_active_archived(board, entries))
}

fn fetch_hygiene_board(fallback_board: Option<&Board>) -> Option<Board> {
    fetch_hygiene_board_with(|req| server::ask(req), fallback_board)
}

pub(super) fn hygiene(c: &mut Client, a: &HygieneArgs, json: bool) -> Result<()> {
    use crate::hygiene;
    let after_ms = crate::idle::parse_after(&a.after).ok_or_else(|| anyhow!("--after is like 90m, 24h, 3d or 1w, not {}.", a.after))?;
    let mut out = HygieneOut { system: crate::os::system::system(), judged: false, notes: Vec::new(), found: Vec::new(), kept: Vec::new(), ended: None, log: None };
    // Without the app's board every session would look old, so nothing is judged on a light one.
    let app_pid = c.app.as_ref().map(|s| s.pid);
    let ready = match app_pid {
        Some(_) => {
            c.board()?;
            c.from_app && !c.board()?.loading
        }
        None => false,
    };
    let procs = match (ready, app_pid) {
        (true, _) => hygiene::processes().map_err(|e| out.notes.push(format!("`ps` didn't answer ({}), so nothing was judged.", util::words(e)))).ok(),
        (false, None) => {
            out.notes.push("Codealong isn't running, so nothing was judged or ended: without its board every session looks old.".into());
            None
        }
        (false, Some(_)) => {
            out.notes.push("Codealong didn't answer, or is still reading after a start, so nothing was judged or ended.".into());
            None
        }
    };
    if let Some(procs) = procs {
        let mut protected: HashSet<u32> = procs::ancestors(std::process::id()).into_iter().collect();
        protected.extend(app_pid);
        let listening: HashSet<u32> = procs::listeners().into_iter().map(|l| l.pid).collect();
        let cfg = c.cfg()?.clone();
        let cwd = |pid: u32| procs::cwd_of(pid).map(|p| p.to_string_lossy().into_owned());
        let linked = |dir: &str| Path::new(dir).join(".git").is_file();
        let wakes = |s: &Session, since: i64, now: i64| {
            let account = cfg.accounts.iter().find(|a| a.name == s.account)?;
            crate::harness::adapter(s.harness).wakes_at(&crate::harness::Ctx { account }, s, since, now)
        };
        let Some(board) = fetch_hygiene_board(Some(c.board()?)) else {
            out.notes.push("Codealong didn't answer with archived sessions' processes, so nothing was judged or ended.".into());
            if json {
                return print_json(&out);
            }
            print_hygiene(&out);
            return Ok(());
        };
        let judged = hygiene::judge(&hygiene::Scene { board: &board, procs: &procs, now: now_ms(), after_ms, protected: &protected, cwd: &cwd, listening: &listening, linked: &linked, wakes: &wakes });
        let mut found = judged.found;
        out.kept = judged.kept;
        for f in &mut found {
            f.memory = std::iter::once(f.pid).chain(f.children.iter().copied()).filter_map(crate::os::system::footprint).sum();
        }
        found.sort_by_key(|f| std::cmp::Reverse(f.memory));
        out.judged = true;
        if a.kill && !found.is_empty() {
            // Judged again on the processes and the board as they are now, read in that order,
            // just before anything is ended: `ps` takes a while on a busy Mac, and a session that
            // took a turn meanwhile stays.
            let table = hygiene::processes();
            let board_again = fetch_hygiene_board(None);
            match (table, board_again) {
                (Ok(table), Some(board)) => {
                    let again = hygiene::judge(&hygiene::Scene { board: &board, procs: &table, now: now_ms(), after_ms, protected: &protected, cwd: &cwd, listening: &listening, linked: &linked, wakes: &wakes });
                    let due: Vec<hygiene::Found> = again.found.into_iter().filter(|g| found.iter().any(|f| g.pid == f.pid && g.kind == f.kind)).map(|g| hygiene::Found { memory: found.iter().find(|f| f.pid == g.pid).map_or(0, |f| f.memory), ..g }).collect();
                    let fresh = || fetch_hygiene_board(None);
                    let ended = hygiene::end(&due, &table, &protected, &board, &cfg, &fresh);
                    let path = a.log.as_deref().map(expand).unwrap_or_else(|| crate::config::logs_dir().join("kills.log"));
                    if let Err(e) = hygiene::log(&path, &ended, &due) {
                        out.notes.push(format!("Couldn't log to {}: {e}", path.display()));
                    }
                    out.log = Some(path.to_string_lossy().into_owned());
                    out.ended = Some(ended);
                }
                (Err(e), _) => out.notes.push(format!("`ps` didn't answer when asked again before ending them ({}), so nothing was ended.", util::words(e))),
                (_, None) => out.notes.push("Codealong didn't answer when asked again before ending them, so nothing was ended.".into()),
            }
        }
        out.found = found;
    }
    if json {
        return print_json(&out);
    }
    print_hygiene(&out);
    Ok(())
}

fn print_hygiene(out: &HygieneOut) {
    let s = &out.system;
    let gb = |b: u64| b as f64 / 1_073_741_824.0;
    let mb = |b: u64| format!("{} MB", b / 1_048_576);
    let free = s.free_percent.map(|p| format!(", {p}% free")).unwrap_or_default();
    let compressed = s.compressed.map(|c| format!(", {:.1} GB compressed", gb(c))).unwrap_or_default();
    let swap = if s.swap_total > 0 { format!("swap {:.1} of {:.1} GB used", gb(s.swap_used), gb(s.swap_total)) } else { "no swap".into() };
    println!("Load {:.0} {:.0} {:.0} on {} CPUs · memory {:.0} GB{free}{compressed} · {swap}", s.load[0], s.load[1], s.load[2], s.cpus, gb(s.memory));
    for n in &out.notes {
        println!("Note: {n}");
    }
    if !out.judged {
        return;
    }
    match &out.ended {
        Some(ended) => {
            let gone: Vec<&crate::hygiene::Ended> = ended.iter().filter(|e| e.result == "ended").collect();
            println!("\nEnded {} of {} ({:.1} GB):", gone.len(), ended.len(), gb(gone.iter().map(|e| e.memory).sum()));
            let rows = ended.iter().map(|e| vec![mb(e.memory), e.pid.to_string(), e.result.clone(), word(&e.kind), truncate(&e.why, 90)]).collect();
            print!("{}", table_text(&["MEMORY", "PID", "RESULT", "KIND", "WHY"], rows));
            if let Some(log) = &out.log {
                println!("Logged in {}", tilde(Path::new(log)));
            }
        }
        None if out.found.is_empty() => println!("\nNothing left over from old sessions."),
        None => {
            println!("\nLeft over from old sessions, {:.1} GB (--kill ends them):", gb(out.found.iter().map(|f| f.memory).sum()));
            let rows = out.found.iter().map(|f| vec![mb(f.memory), f.pid.to_string(), word(&f.kind), truncate(&f.why, 90)]).collect();
            print!("{}", table_text(&["MEMORY", "PID", "KIND", "WHY"], rows));
        }
    }
    if !out.kept.is_empty() {
        println!("\nKept, each waiting on a check it scheduled itself:");
        let rows = out.kept.iter().map(|k| vec![k.pid.to_string(), crate::schedules::clock_text(k.wakes_at, &crate::schedules::rule::Local), truncate(&k.why, 90)]).collect();
        print!("{}", table_text(&["PID", "WAKES", "WHY"], rows));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_hygiene_board_reads_atomic_snapshot_and_paginates_older_servers() {
        let mut live_arch = crate::fixtures::session("claude:claude:arch-live");
        live_arch.archived = true;
        live_arch.live = true;
        live_arch.pid = Some(9001);
        live_arch.last_activity = 5_000;
        let mut stopped_arch = crate::fixtures::session("claude:claude:arch-stopped");
        stopped_arch.archived = true;
        stopped_arch.live = false;
        stopped_arch.pid = None;
        stopped_arch.last_activity = 9_000;
        let mut lane = crate::fixtures::lane("/work/wt", vec![live_arch.clone(), stopped_arch.clone()]);
        lane.last_activity = 1_000;
        let engine = crate::engine::Handle::for_tests_extracted(Board { lanes: vec![lane.clone()], ..Board::default() });
        let (snap_b, snap_a) = engine.snapshot();
        let atomic_board = crate::hygiene::with_archived_snapshot(&snap_b, &snap_a);

        // 1. Atomic `hygiene_board` path: gets live archived PID + stopped archived `last_activity`
        //    in one single RPC without calling `Request::Board` or `archived_sessions`.
        let mut calls = Vec::new();
        let got = fetch_hygiene_board_with(
            |req| match req {
                Request::Call { name, .. } if name == "hygiene_board" => {
                    calls.push(name.clone());
                    Some(Ok(serde_json::to_value(&atomic_board).unwrap()))
                }
                other => panic!("unexpected fallback request: {other:?}"),
            },
            None,
        )
        .unwrap();
        assert_eq!(calls, vec!["hygiene_board"]);
        assert_eq!(got.lanes[0].last_activity, 9_000);
        assert!(got.session("claude:claude:arch-live").is_some());

        // 2. Older server returning UNKNOWN_REQUEST for `hygiene_board` and paginating
        //    `archived_sessions` (ignoring `activePid`): follows `next_cursor` to page 2 so
        //    the protected live archived session on page 2 is not dropped.
        let mut page_calls = 0;
        let fallback = fetch_hygiene_board_with(
            |req| match req {
                Request::Call { name, .. } if name == "hygiene_board" => Some(Err(format!("{} hygiene_board", server::UNKNOWN_REQUEST))),
                Request::Board => Some(Ok(serde_json::to_value(&*snap_b).unwrap())),
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    page_calls += 1;
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    if q.cursor.is_none() {
                        Some(Ok(serde_json::to_value(crate::archived::ArchivedPage {
                            items: vec![crate::archived::ArchivedEntry { lane: crate::model::clone_lane_header(&lane), session: stopped_arch.clone() }],
                            total: 2,
                            next_cursor: Some("9000:claude:claude:arch-stopped".into()),
                        })
                        .unwrap()))
                    } else {
                        Some(Ok(serde_json::to_value(crate::archived::ArchivedPage {
                            items: vec![crate::archived::ArchivedEntry { lane: crate::model::clone_lane_header(&lane), session: live_arch.clone() }],
                            total: 2,
                            next_cursor: None,
                        })
                        .unwrap()))
                    }
                }
                _ => None,
            },
            None,
        )
        .unwrap();
        assert_eq!(page_calls, 2);
        assert_eq!(fallback.lanes[0].last_activity, 9_000);
        assert!(fallback.session("claude:claude:arch-live").is_some());
    }
}
