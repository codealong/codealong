//! Deleting an account's old Codex threads (`harness::Retention`), which Codex keeps for good
//! otherwise: one Mac had 7,063, back eight months. They're found by their rollouts, archived or
//! not, compressed or not, as `thread/list` leaves out the ones with nothing you said in them (a
//! reviewer's, a subagent's): 459 of those. A rollout's last write is the thread's `updatedAt`.
//!
//! `thread/delete`, on copies in a scratch `CODEX_HOME` (0.180.0, 2026-12-30):
//! - refuses a thread a fork still reads its history from ("forked history still references it";
//!   the fork's rollout holds only a `history_base` that points there), and the fork reads on;
//! - takes with it a subagent forked from it (`forked_from_id` and `parent_thread_id`), and leaves
//!   one that was only started by it.
//!
//! So a fork needs no looking after here, but a thread stays while a subagent under it has worked
//! since (`needed`). `thread/list` names neither parent nor fork source; a rollout's first line
//! and `thread/read` do. That's a request each for the compressed ones, some 4 ms on a quiet Mac
//! and thousands of them where a year is kept, so what's learned is kept while the server runs
//! (`PARENTS`), and asked for apart from the deletes, which have their app-server's seconds to
//! themselves.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use super::appserver::{self, Server};
use super::Codex;
use crate::config::AccountCfg;
use crate::harness::{Asked, Past, Retention, Way};
use crate::rpc::Failure;
use crate::util::mtime_ms;

/// The most deleted through one app-server, which has seconds to answer everything.
const AT_ONCE: usize = 100;

/// Each thread's parent, or None for one that has none, by its id: which it is never changes.
type Parents = HashMap<String, Option<String>>;

/// The parents learned since the server started.
static PARENTS: Mutex<Option<Parents>> = Mutex::new(None);

impl Retention for Codex {
    fn past(&self, account: &AccountCfg, before: i64) -> Result<Vec<Past>> {
        let home = account.home_path();
        let pinned = pinned(&home)?;
        let sent_to = super::automations::threads_sent_to(&home);
        let old = rollouts(&home).into_iter().filter(|r| r.at < before);
        Ok(old
            .map(|r| {
                let held = if pinned.contains(&r.id) {
                    Some("it's pinned in the Codex app".to_string())
                } else {
                    sent_to.contains(&r.id).then(|| "a Codex automation writes to it".to_string())
                };
                Past { id: r.id, at: r.at, bytes: r.bytes, held }
            })
            .collect())
    }

    fn way(&self) -> Way<'_> {
        Way::Asked(self)
    }
}

impl Asked for Codex {
    fn delete_past(&self, account: &AccountCfg, ids: &[String], before: i64) -> Result<Vec<(String, Option<String>)>> {
        let home = account.home_path();
        let needed = {
            let mut kept = PARENTS.lock().unwrap_or_else(|e| e.into_inner());
            needed(&rollouts(&home), before, kept.get_or_insert_default(), |left, parents| appserver::with_server(&home, |s| ask_parents(s, left, parents)))?
        };
        appserver::with_server(&home, |s| delete_through(s, &ids[..ids.len().min(AT_ONCE)], &needed))
    }
}

/// Asks Codex to delete each of `ids` but the ones `needed`. One it refuses stays, saying why. No
/// answer (its time is up, or Codex stopped) says nothing of a thread, so the rest are left out,
/// and it's an error where that was the first asked.
fn delete_through(s: &Server, ids: &[String], needed: &HashSet<String>) -> Result<Vec<(String, Option<String>)>> {
    let mut came = Vec::new();
    for id in ids {
        let why = if needed.contains(id) {
            Some("a subagent of it has worked since".to_string())
        } else {
            match s.answer("thread/delete", json!({ "threadId": id })) {
                Ok(_) => None,
                Err(e) if cant_at_all(&e) => return Err(anyhow!("This version of Codex can't delete conversations. Update it, or set the account to Never.")),
                Err(e @ Failure::Refused(_)) => Some(format!("{:#}", appserver::said(e))),
                Err(e) if came.iter().all(|(id, _)| needed.contains(id)) => return Err(appserver::said(e)),
                Err(_) => break,
            }
        };
        came.push((id.clone(), why));
    }
    Ok(came)
}

/// Whether Codex doesn't know the request at all, which it refuses as it does one thread.
fn cant_at_all(e: &Failure) -> bool {
    matches!(e, Failure::Refused(e) if e["message"].as_str().is_some_and(|m| m.contains("unknown variant")))
}

/// A thread's rollout.
struct Rollout {
    id: String,
    path: PathBuf,
    at: i64,
    bytes: u64,
}

/// Every thread's rollout, archived or not.
fn rollouts(home: &Path) -> Vec<Rollout> {
    super::rollout::kept_rollouts(home)
        .into_iter()
        .filter_map(|(id, path)| {
            let at = mtime_ms(&path)?;
            let bytes = std::fs::metadata(&path).ok()?.len();
            Some(Rollout { id, path, at, bytes })
        })
        .collect()
}

/// The threads over the ones written to since `before`, however many up: the ones a subagent among
/// them was started under. `ask` has Codex say the parents of the ones it's left with, for those
/// whose rollouts can't be read here.
fn needed(all: &[Rollout], before: i64, parents: &mut Parents, ask: impl Fn(&mut Vec<String>, &mut Parents) -> Result<()>) -> Result<HashSet<String>> {
    let paths: HashMap<&str, &Path> = all.iter().map(|r| (r.id.as_str(), r.path.as_path())).collect();
    let mut needed = HashSet::new();
    let mut level: Vec<String> = all.iter().filter(|r| r.at >= before).map(|r| r.id.clone()).collect();
    while !level.is_empty() {
        let mut left = Vec::new();
        for id in level.iter().filter(|id| !parents.contains_key(*id)).cloned().collect::<Vec<_>>() {
            // One that's gone from Codex has nothing over it to keep.
            let Some(path) = paths.get(id.as_str()) else { continue };
            match first_line(path) {
                Some(meta) => _ = parents.insert(id, parent_in(&meta["payload"], "parent_thread_id")),
                None => left.push(id),
            }
        }
        // As many app-servers as it takes, while each gets somewhere.
        while !left.is_empty() {
            let had = left.len();
            let asked = ask(&mut left, parents);
            if left.len() == had {
                asked?;
                break;
            }
        }
        level = level.iter().filter_map(|id| parents.get(id).cloned().flatten()).filter(|up| needed.insert(up.clone())).collect();
    }
    Ok(needed)
}

/// Has Codex say the parents of `left`, taking each off it as it's answered. One it refuses is one
/// it can't read either, its conversation lost already: it holds nothing back, and is asked for
/// again at the next look.
fn ask_parents(s: &Server, left: &mut Vec<String>, parents: &mut Parents) -> Result<()> {
    while let Some(id) = left.last() {
        match s.answer("thread/read", json!({ "threadId": id, "includeTurns": false })) {
            Ok(read) => _ = parents.insert(id.clone(), parent_in(&read["thread"], "parentThreadId")),
            Err(Failure::Refused(_)) => {}
            Err(e) => return Err(appserver::said(e)),
        }
        left.pop();
    }
    Ok(())
}

fn parent_in(thread: &Value, key: &str) -> Option<String> {
    thread[key].as_str().filter(|id| !id.is_empty()).map(String::from)
}

/// A plain rollout's session meta; None for a compressed one, or one just made.
fn first_line(path: &Path) -> Option<Value> {
    if path.extension()? != "jsonl" {
        return None;
    }
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// The threads pinned in the Codex app, which keeps them in its own state. One that doesn't read
/// is an error, so nothing pinned goes for want of knowing.
fn pinned(home: &Path) -> Result<HashSet<String>> {
    let state: Value = crate::store::read(&home.join(".codex-global-state.json"), "the Codex app's state")?.unwrap_or_default();
    Ok(state["pinned-thread-ids"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(String::from)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::scratch;

    const OLD: &str = "01a00000-0000-7000-8000-000000000001";
    const CHILD: &str = "01a00000-0000-7000-8000-000000000002";
    const OVER: &str = "01a00000-0000-7000-8000-000000000003";

    fn write(home: &Path, folder: &str, id: &str, meta: Value) {
        let dir = home.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("rollout-2026-11-01T10-00-00-{id}.jsonl")), format!("{}\n", json!({ "type": "session_meta", "payload": meta }))).unwrap();
    }

    fn account(home: &Path) -> AccountCfg {
        toml::from_str(&format!("name = \"codex\"\nharness = \"codex\"\nhome = {:?}", home.to_string_lossy())).unwrap()
    }

    #[test]
    fn old_threads_are_found_archived_and_compressed_and_the_apps_own_are_held() {
        let home = scratch("codex-keep-past");
        write(&home, "sessions/2026/11/01", OLD, json!({ "id": OLD }));
        compressed(&home, CHILD);
        write(&home, "sessions/2026/11/02", OVER, json!({ "id": OVER }));
        std::fs::write(home.join(".codex-global-state.json"), json!({ "pinned-thread-ids": [OLD] }).to_string()).unwrap();
        std::fs::create_dir_all(home.join("automations/daily")).unwrap();
        std::fs::write(home.join("automations/daily/automation.toml"), format!("id = \"daily\"\nkind = \"heartbeat\"\nstatus = \"PAUSED\"\ntarget_thread_id = \"{OVER}\"\n")).unwrap();
        let mut past = Codex.past(&account(&home), i64::MAX).unwrap();
        past.sort_by(|a, b| a.id.cmp(&b.id));
        let said: Vec<_> = past.iter().map(|p| (p.id.as_str(), p.held.as_deref())).collect();
        assert_eq!(said, [(OLD, Some("it's pinned in the Codex app")), (CHILD, None), (OVER, Some("a Codex automation writes to it"))]);
        assert!(Codex.past(&account(&home), 0).unwrap().is_empty(), "active since");
    }

    const FOURTH: &str = "01a00000-0000-7000-8000-000000000004";

    fn compressed(home: &Path, id: &str) {
        std::fs::create_dir_all(home.join("archived_sessions")).unwrap();
        std::fs::write(home.join(format!("archived_sessions/rollout-2026-11-01T10-00-00-{id}.jsonl.zst")), "zst").unwrap();
    }

    #[test]
    fn a_thread_is_needed_while_a_subagent_anywhere_under_it_has_worked_since() {
        let home = scratch("codex-keep-needed");
        write(&home, "sessions/2026/11/01", CHILD, json!({ "id": CHILD, "parent_thread_id": OLD }));
        compressed(&home, OLD);
        compressed(&home, OVER);
        let asked = Mutex::new(Vec::new());
        let ask = |left: &mut Vec<String>, parents: &mut Parents| {
            for id in left.drain(..) {
                asked.lock().unwrap().push(id.clone());
                parents.insert(id.clone(), (id == OLD).then(|| OVER.to_string()));
            }
            Ok(())
        };
        let mut parents = Parents::new();
        let is = HashSet::from([OLD.to_string(), OVER.to_string()]);
        assert_eq!(needed(&rollouts(&home), 0, &mut parents, ask).unwrap(), is);
        let first = asked.lock().unwrap().len();
        assert_eq!(first, 2, "the compressed ones, once each");
        assert_eq!(needed(&rollouts(&home), 0, &mut parents, ask).unwrap(), is);
        assert_eq!(asked.lock().unwrap().len(), first, "what's known isn't asked again");
        // A parent Codex no longer has ends the climb, unasked for.
        std::fs::remove_dir_all(home.join("archived_sessions")).unwrap();
        assert_eq!(needed(&rollouts(&home), 0, &mut Parents::new(), |_, _| panic!("nothing to ask")).unwrap(), HashSet::from([OLD.to_string()]));
    }

    /// More compressed rollouts than one app-server has time for are asked for through as many as
    /// it takes, and one Codex can't read doesn't keep the rest from being known.
    #[test]
    fn parents_are_learned_over_several_app_servers_and_past_one_that_cant_be_read() {
        let home = scratch("codex-keep-parents");
        for id in [OLD, CHILD, OVER] {
            compressed(&home, id);
        }
        let heard = home.join("heard");
        // Two answers of the three, then Codex stops: the third is the next one's.
        let answer = format!(
            r#"n=$((${{n:-0}}+1)); if [ $n -gt 3 ]; then exit; fi; case "$line" in *{OVER}*) printf '{{"id":%s,"error":{{"code":-32603,"message":"Unknown frame descriptor"}}}}\n' "$id";; *{CHILD}*) printf '{{"id":%s,"result":{{"thread":{{"parentThreadId":"{OLD}"}}}}}}\n' "$id";; *) printf '{{"id":%s,"result":{{"thread":{{}}}}}}\n' "$id";; esac"#
        );
        let servers = std::cell::Cell::new(0);
        let ask = |left: &mut Vec<String>, parents: &mut Parents| {
            servers.set(servers.get() + 1);
            appserver::serve_for_test(appserver::stand_in(&heard, &answer), |s| ask_parents(s, left, parents))
        };
        let mut parents = Parents::new();
        assert_eq!(needed(&rollouts(&home), 0, &mut parents, ask).unwrap(), HashSet::from([OLD.to_string()]));
        assert_eq!(servers.get(), 2);
        assert_eq!((parents.get(CHILD), parents.get(OVER)), (Some(&Some(OLD.to_string())), None), "the unread one is asked for again next time");
        // One that gets nowhere is an error, so nothing goes for want of knowing.
        let none = |left: &mut Vec<String>, parents: &mut Parents| appserver::serve_for_test(appserver::stand_in(&heard, STOPS), |s| ask_parents(s, left, parents));
        assert!(needed(&rollouts(&home), 0, &mut Parents::new(), none).is_err());
    }

    /// An app-server that answers its handshake and stops at the first request.
    const STOPS: &str = r#"case "$line" in *initialize*) printf '{"id":%s,"result":{}}\n' "$id";; *) exit;; esac"#;

    #[test]
    fn a_thread_codex_wont_delete_stays_saying_why_and_the_others_go() {
        let home = scratch("codex-keep-delete");
        let heard = home.join("heard");
        let answer = format!(r#"case "$line" in *thread/delete*{OLD}*) printf '{{"id":%s,"error":{{"code":-32600,"message":"forked history still references it"}}}}\n' "$id";; *) printf '{{"id":%s,"result":{{"thread":{{}}}}}}\n' "$id";; esac"#);
        let ids = [OLD, OVER, FOURTH].map(String::from);
        let came = appserver::serve_for_test(appserver::stand_in(&heard, &answer), |s| delete_through(s, &ids, &HashSet::from([OVER.to_string()]))).unwrap();
        assert!(came[0].1.as_deref().is_some_and(|why| why.contains("forked history")), "{came:?}");
        assert_eq!(came[1].1.as_deref(), Some("a subagent of it has worked since"));
        assert_eq!(came[2].1, None);
        let wrote = std::fs::read_to_string(&heard).unwrap();
        assert!(!wrote.lines().any(|l| l.contains("thread/delete") && l.contains(OVER)), "never asked for one that's needed: {wrote}");
    }

    /// Codex stopping, or running out of time, isn't its refusing a thread: that would keep each of
    /// the rest a day, and say nothing.
    #[test]
    fn threads_codex_didnt_get_to_are_left_out_and_none_at_all_is_an_error() {
        let home = scratch("codex-keep-stopped");
        let heard = home.join("heard");
        let ids = [OLD, OVER, FOURTH].map(String::from);
        let through = |answer: &str| appserver::serve_for_test(appserver::stand_in(&heard, answer), |s| delete_through(s, &ids, &HashSet::new()));
        let partway = format!(r#"case "$line" in *{OVER}*) exit;; *) printf '{{"id":%s,"result":{{}}}}\n' "$id";; esac"#);
        assert_eq!(through(&partway).unwrap(), [(OLD.to_string(), None)]);
        assert!(through(STOPS).unwrap_err().to_string().contains("stopped"));
        // A Codex too old to know the request says so once, not of every thread.
        let old = r#"case "$line" in *initialize*) printf '{"id":%s,"result":{}}\n' "$id";; *) printf '{"id":%s,"error":{"code":-32600,"message":"Invalid request: unknown variant `thread/delete`, expected one of"}}\n' "$id";; esac"#;
        assert!(through(old).unwrap_err().to_string().contains("can't delete conversations"));
    }

    /// Against this machine's Codex, in the scratch `CODEX_HOME` that `CODEALONG_SCRATCH_CODEX`
    /// names, never an account's own: prints what came of each thread there not written to for 30
    /// days. By hand: `-- --ignored deletes_in_a_scratch_codex --nocapture`.
    #[test]
    #[ignore]
    fn deletes_in_a_scratch_codex() {
        let home = PathBuf::from(std::env::var("CODEALONG_SCRATCH_CODEX").expect("CODEALONG_SCRATCH_CODEX names a scratch CODEX_HOME"));
        assert!(home.starts_with(std::env::temp_dir()) || home.starts_with("/tmp"), "a scratch folder, not an account's");
        let before = crate::util::now_ms() - 30 * crate::util::DAY_MS;
        let ids: Vec<String> = Codex.past(&account(&home), before).unwrap().into_iter().filter(|p| p.held.is_none()).map(|p| p.id).collect();
        for (id, why) in Codex.delete_past(&account(&home), &ids, before).unwrap() {
            println!("{id}: {}", why.as_deref().unwrap_or("deleted"));
        }
        println!("left: {:?}", super::super::rollout::kept_threads(&home));
    }
}
