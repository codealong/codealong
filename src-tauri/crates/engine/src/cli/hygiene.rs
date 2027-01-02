//! `codealong hygiene`: the processes old sessions left behind, with this machine's load, memory
//! and swap (hygiene.rs). Nothing is judged on a board read from the files, where every session
//! looks old: it takes the server's, once its first scan is done.

use std::collections::HashSet;
use std::path::Path;

use anyhow::{anyhow, Result};
use serde::Serialize;

use crate::model::{Board, Harness, Session};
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
    match ask(&Request::HygieneBoard) {
        Some(Ok(v)) => {
            let board: Board = serde_json::from_value(v).ok()?;
            return (!board.loading).then_some(board);
        }
        Some(Err(e)) if e.starts_with(server::UNKNOWN_REQUEST) => {}
        _ => return None,
    }
    // Older server without `HygieneBoard`: fetch `Board` (or use the already-read one) and page
    // through every local `archived_sessions` row without `activePid` so even a server that honors
    // `activePid` still yields stopped archived rows whose `last_activity` protects a linked
    // worktree; fold each page into `board` as it arrives so stopped entries aren't retained.
    // Re-read `Board` after paging to confirm `(rev, archived_rev)` didn't shift mid-paging
    // (retrying boundedly if it did) so a session moving across the keyset cursor can't be missed.
    for attempt in 0..3 {
        let mut board = match if attempt == 0 { fallback_board } else { None } {
            Some(b) if !b.loading => b.clone(),
            Some(_) => return None,
            None => match ask(&Request::Board) {
                Some(Ok(v)) => serde_json::from_value::<Board>(v).ok().filter(|b| !b.loading)?,
                _ => return None,
            },
        };
        let (before_rev, before_archived_rev) = (board.rev, board.archived_rev);
        if board.archived_counts.values().copied().sum::<usize>() == 0 {
            return Some(board);
        }
        let mut cursor: Option<String> = None;
        let mut seen_cursors: HashSet<String> = HashSet::new();
        loop {
            let query = crate::archived::ArchivedQuery {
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
            board = crate::hygiene::with_active_archived(board, page.items);
            match page.next_cursor {
                Some(next) if seen_cursors.insert(next.clone()) => cursor = Some(next),
                Some(_) => return None,
                None => break,
            }
        }
        let after = match ask(&Request::Board) {
            Some(Ok(v)) => serde_json::from_value::<Board>(v).ok()?,
            _ => return None,
        };
        if after.loading {
            return None;
        }
        if after.rev == before_rev && after.archived_rev == before_archived_rev {
            return Some(board);
        }
    }
    None
}

fn fetch_hygiene_board(fallback_board: Option<&Board>) -> Option<Board> {
    fetch_hygiene_board_with(|req| server::ask(req), fallback_board)
}

/// The archived sessions a harness has of an id, in any of its accounts (one carried on in another
/// can have it in both), and the archived ones they go on as since they moved
/// (`Session::moved_to`, which is where the last of several moves went). None where the server
/// doesn't say.
fn archived_of(ask: impl Fn(&Request) -> Option<Result<Value, String>>, cfg: &crate::config::Config, harness: Harness, id: &str) -> Vec<Session> {
    let by_key = |keys: Vec<String>| -> Vec<Session> {
        // Asked for no keys, it answers with any sessions.
        if keys.is_empty() {
            return Vec::new();
        }
        let query = crate::archived::ArchivedQuery { keys: Some(keys), devices: Some(vec!["local".into()]), ..Default::default() };
        let Some(Ok(page)) = ask(&Request::call("archived_sessions", serde_json::json!({ "query": query }))) else { return Vec::new() };
        serde_json::from_value::<crate::archived::ArchivedPage>(page).map(|p| p.items.into_iter().map(|e| e.session).collect()).unwrap_or_default()
    };
    let mut found = by_key(crate::harness::accounts_of(cfg, harness).iter().map(|a| Session::key_for(harness, &a.name, id)).collect());
    let moved = found.iter().filter_map(|s| s.moved_to.clone()).filter(|to| !found.iter().any(|s| s.key == *to)).collect();
    found.extend(by_key(moved));
    found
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
            crate::harness::adapter(s.harness).wakes_at(&crate::harness::Ctx::of(account), s, since, now)
        };
        let under = |pid: u32| procs::environment(pid).map(|env| crate::harness::started_under(&env)).unwrap_or_default();
        let archived = |harness: Harness, id: &str| archived_of(server::ask, &cfg, harness, id);
        let Some(board) = fetch_hygiene_board(Some(&c.whole_board()?)) else {
            out.notes.push("Codealong didn't answer with archived sessions' processes, so nothing was judged or ended.".into());
            if json {
                return print_json(&out);
            }
            print_hygiene(&out);
            return Ok(());
        };
        let judged = hygiene::judge(&hygiene::Scene { board: &board, procs: &procs, now: now_ms(), after_ms, protected: &protected, cwd: &cwd, listening: &listening, linked: &linked, wakes: &wakes, under: &under, archived: &archived });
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
                    let again = hygiene::judge(&hygiene::Scene { board: &board, procs: &table, now: now_ms(), after_ms, protected: &protected, cwd: &cwd, listening: &listening, linked: &linked, wakes: &wakes, under: &under, archived: &archived });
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

        // 1. Atomic `HygieneBoard` path: gets live archived PID + stopped archived `last_activity`
        //    in one single RPC without calling `Request::Board` or `archived_sessions`.
        let mut calls = Vec::new();
        let got = fetch_hygiene_board_with(
            |req| match req {
                Request::HygieneBoard => {
                    calls.push("hygiene_board");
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

        // 2. Older server returning UNKNOWN_REQUEST for `HygieneBoard` and honoring `activePid` via
        //    the real `ArchivedIndex::query`: fallback pages all local archived rows without
        //    `activePid` so stopped rows' `last_activity` is folded into the lane while only live
        //    or PID-bearing archived sessions are retained on the hygiene board.
        let mut page_calls = 0;
        let fallback = fetch_hygiene_board_with(
            |req| match req {
                Request::HygieneBoard => Some(Err(format!("{}: unknown variant `hygiene_board`", server::UNKNOWN_REQUEST))),
                Request::Board => Some(Ok(serde_json::to_value(&*snap_b).unwrap())),
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    page_calls += 1;
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    let page = snap_a.query(&crate::archived::ArchivedQuery { limit: Some(1), ..q });
                    Some(Ok(serde_json::to_value(page).unwrap()))
                }
                _ => None,
            },
            None,
        )
        .unwrap();
        assert_eq!(page_calls, 2);
        assert_eq!(fallback.lanes[0].last_activity, 9_000);
        assert!(fallback.session("claude:claude:arch-live").is_some());
        assert!(fallback.session("claude:claude:arch-stopped").is_none());
    }

    /// A stopped archived session isn't on hygiene's board, so it's asked for by its id.
    #[test]
    fn an_archived_session_is_found_by_its_id_in_any_account_and_none_else() {
        let account = |name: &str| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: format!("/Users/me/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let cfg = crate::config::Config { accounts: vec![account("claude"), account("work")], ..Default::default() };
        let of = |account: &str, id: &str| Session { live: false, archived: true, ..Session::new(Harness::Claude, account, id) };
        let moved = Session { moved_to: Some("claude:work:s5".into()), ..of("claude", "s4") };
        let sessions = vec![of("claude", "s1"), of("work", "s1"), of("work", "s2"), moved, of("work", "s5")];
        let engine = crate::engine::Handle::for_tests_extracted(Board { lanes: vec![crate::fixtures::lane("/r", sessions)], ..Board::default() });
        let (_, archived) = engine.snapshot();
        let answer = |req: &Request| {
            let Request::Call { name, args, .. } = req else { panic!("{req:?}") };
            assert_eq!(name, "archived_sessions");
            let query: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
            assert_eq!(query.devices.as_deref(), Some(&["local".to_string()][..]), "no other device is asked");
            Some(Ok(serde_json::to_value(archived.query(&query)).unwrap()))
        };
        let keys = |cfg: &crate::config::Config, id: &str| archived_of(answer, cfg, Harness::Claude, id).into_iter().map(|s| s.key).collect::<Vec<_>>();
        assert_eq!(keys(&cfg, "s1"), ["claude:claude:s1", "claude:work:s1"]);
        assert_eq!(keys(&cfg, "s3"), [""; 0]);
        assert_eq!(keys(&cfg, "s4"), ["claude:claude:s4", "claude:work:s5"], "with the one it moved to");
        // With no account of the harness left there are no keys to ask for, and the answer is any
        // sessions: none of those is taken for it.
        assert_eq!(keys(&crate::config::Config { accounts: vec![], ..Default::default() }, "s3"), [""; 0]);
        // Nor where the server doesn't answer, or refuses.
        assert!(archived_of(|_| None, &cfg, Harness::Claude, "s1").is_empty());
        assert!(archived_of(|_| Some(Err("no".into())), &cfg, Harness::Claude, "s1").is_empty());
    }

    #[test]
    fn fetch_hygiene_board_fallback_retries_when_revisions_shift_mid_paging() {
        let mut live_arch = crate::fixtures::session("claude:claude:arch-live");
        live_arch.archived = true;
        live_arch.live = true;
        live_arch.pid = Some(9001);
        live_arch.last_activity = 5_000;
        let mut moved = crate::fixtures::session("claude:claude:arch-moved");
        moved.archived = true;
        moved.live = true;
        moved.pid = Some(9002);
        moved.last_activity = 4_000;
        let lane = crate::fixtures::lane("/work/wt", vec![live_arch.clone(), moved.clone()]);
        let mut b1 = Board { rev: 1, archived_rev: 1, lanes: vec![lane.clone()], ..Board::default() };
        let a1 = crate::archived::ArchivedIndex::extract(&mut b1);

        // On rev 2, `moved` unarchived onto the live board.
        let mut moved_live = moved.clone();
        moved_live.archived = false;
        let mut b2 = Board { rev: 2, archived_rev: 2, lanes: vec![crate::fixtures::lane("/work/wt", vec![live_arch, moved_live])], ..Board::default() };
        let a2 = crate::archived::ArchivedIndex::extract(&mut b2);

        // Simulate `moved` unarchiving between page 1 and page 2 of attempt 0 (missing from b1
        // and from a2's remaining page); post-paging verification sees rev 2 != rev 1 and retries.
        let mut shifted = false;
        let mut board_reads = 0;
        let got = fetch_hygiene_board_with(
            |req| match req {
                Request::HygieneBoard => Some(Err(format!("{}: unknown variant `hygiene_board`", server::UNKNOWN_REQUEST))),
                Request::Board => {
                    board_reads += 1;
                    let b = if shifted { &b2 } else { &b1 };
                    Some(Ok(serde_json::to_value(b).unwrap()))
                }
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    let page = if !shifted {
                        shifted = true;
                        a1.query(&crate::archived::ArchivedQuery { limit: Some(1), ..q })
                    } else {
                        a2.query(&crate::archived::ArchivedQuery { limit: Some(1), ..q })
                    };
                    Some(Ok(serde_json::to_value(page).unwrap()))
                }
                _ => None,
            },
            None,
        )
        .expect("retry succeeds once revisions stabilize");
        assert!(board_reads >= 3, "expected retry after revision drift, saw {board_reads} board reads");
        assert!(got.session("claude:claude:arch-live").is_some());
        assert!(got.session("claude:claude:arch-moved").is_some(), "unarchived session must not be dropped");

        // If revisions keep changing on every board read, fail closed with None instead of judging.
        let mut rev = 1u64;
        let unstable = fetch_hygiene_board_with(
            |req| match req {
                Request::HygieneBoard => Some(Err(format!("{}: unknown variant `hygiene_board`", server::UNKNOWN_REQUEST))),
                Request::Board => {
                    rev += 1;
                    let mut b = b1.clone();
                    b.rev = rev;
                    b.archived_rev = rev;
                    Some(Ok(serde_json::to_value(b).unwrap()))
                }
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    Some(Ok(serde_json::to_value(a1.query(&q)).unwrap()))
                }
                _ => None,
            },
            None,
        );
        assert!(unstable.is_none());
    }
}
