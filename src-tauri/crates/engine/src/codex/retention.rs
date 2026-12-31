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
//! and `thread/read` do.

use std::collections::HashSet;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{json, Value};

use super::appserver::{self, Server};
use super::Codex;
use crate::config::AccountCfg;
use crate::harness::{Asked, Past, Retention, Way};
use crate::util::mtime_ms;

/// The most deleted through one app-server, which has seconds to answer everything.
const AT_ONCE: usize = 100;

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
        appserver::with_server(&home, |s| delete_through(s, &home, &ids[..ids.len().min(AT_ONCE)], before))
    }
}

fn delete_through(s: &Server, home: &Path, ids: &[String], before: i64) -> Result<Vec<(String, Option<String>)>> {
    let needed = needed(rollouts(home).iter().filter(|r| r.at >= before), |id| {
        Ok(parent_in(&s.request("thread/read", json!({ "threadId": id, "includeTurns": false }))?["thread"], "parentThreadId"))
    })?;
    Ok(ids
        .iter()
        .map(|id| {
            let why = match needed.contains(id) {
                true => Some("a subagent of it has worked since".to_string()),
                false => s.request("thread/delete", json!({ "threadId": id })).err().map(|e| format!("{e:#}")),
            };
            (id.clone(), why)
        })
        .collect())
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

/// The threads over the ones in `active`, however many up: the ones a subagent among them was
/// started under. `parent_of` asks Codex, for one whose rollout can't be read here.
fn needed<'a>(active: impl Iterator<Item = &'a Rollout>, parent_of: impl Fn(&str) -> Result<Option<String>>) -> Result<HashSet<String>> {
    let mut needed = HashSet::new();
    for r in active {
        let mut up = match first_line(&r.path) {
            Some(meta) => parent_in(&meta["payload"], "parent_thread_id"),
            None => parent_of(&r.id)?,
        };
        while let Some(id) = up {
            if !needed.insert(id.clone()) {
                break;
            }
            // One that's gone from Codex has nothing over it to keep.
            up = parent_of(&id).unwrap_or_default();
        }
    }
    Ok(needed)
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
        std::fs::create_dir_all(home.join("archived_sessions")).unwrap();
        std::fs::write(home.join(format!("archived_sessions/rollout-2026-11-01T10-00-00-{CHILD}.jsonl.zst")), "zst").unwrap();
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

    #[test]
    fn a_thread_is_needed_while_a_subagent_anywhere_under_it_has_worked_since() {
        let home = scratch("codex-keep-needed");
        write(&home, "sessions/2026/11/01", CHILD, json!({ "id": CHILD, "parent_thread_id": OLD }));
        let active = rollouts(&home);
        let over = |id: &str| Ok((id == OLD).then(|| OVER.to_string()));
        assert_eq!(needed(active.iter(), over).unwrap(), HashSet::from([OLD.to_string(), OVER.to_string()]));
        // A parent Codex no longer has ends the climb, and keeps the rest from going wrong.
        let gone = |_: &str| anyhow::bail!("thread not found");
        assert_eq!(needed(active.iter(), gone).unwrap(), HashSet::from([OLD.to_string()]));
    }

    #[test]
    fn a_thread_codex_wont_delete_stays_saying_why_and_the_others_go() {
        let home = scratch("codex-keep-delete");
        write(&home, "sessions/2026/11/01", CHILD, json!({ "id": CHILD, "parent_thread_id": OVER }));
        let heard = home.join("heard");
        let answer = format!(r#"case "$line" in *thread/delete*{OLD}*) printf '{{"id":%s,"error":{{"code":-32600,"message":"forked history still references it"}}}}\n' "$id";; *) printf '{{"id":%s,"result":{{"thread":{{}}}}}}\n' "$id";; esac"#);
        let ids = [OLD, OVER, "01a00000-0000-7000-8000-000000000004"].map(String::from);
        let came = appserver::serve_for_test(appserver::stand_in(&heard, &answer), |s| delete_through(s, &home, &ids, 0)).unwrap();
        assert!(came[0].1.as_deref().is_some_and(|why| why.contains("forked history")), "{came:?}");
        assert_eq!(came[1].1.as_deref(), Some("a subagent of it has worked since"));
        assert_eq!(came[2].1, None);
        let wrote = std::fs::read_to_string(&heard).unwrap();
        assert!(!wrote.lines().any(|l| l.contains("thread/delete") && l.contains(OVER)), "never asked for one that's needed: {wrote}");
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
