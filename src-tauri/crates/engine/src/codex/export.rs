//! Session-scoped raw transcript export for Codex (`harness::Export`).
//!
//! Discovers both plain `.jsonl` and compressed `.jsonl.zst` main rollouts in `sessions/` and
//! `archived_sessions/`, plus plain `.jsonl` child subagent/guardian rollouts whose `session_meta`
//! links back to the parent thread (`source.subagent.thread_spawn.parent_thread_id` or
//! `parent_thread_id`). Lineage headers are cached by `(path, mtime, size)` and directory scans
//! are shared across sessions within a short TTL window so background passes stay lightweight.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{bail, Context, Result};
use serde_json::Value;

use super::{walk_files, Codex};
use crate::config::AccountCfg;
use crate::harness::{files_fingerprint, read_file_blob, Export, ExportedBlob};
use crate::model::Session;
use crate::procs;
use crate::util::mtime_ms;

const INDEX_TTL: Duration = Duration::from_secs(15);

struct AccountRolloutIndex {
    scanned_at: Instant,
    /// All `rollout-*.jsonl` and `rollout-*.jsonl.zst` files `(file_name, path)` under
    /// `sessions/` and `archived_sessions/`, shared across `main_rollouts` and `subagent_rollouts`
    /// so `archive status` doesn't walk thousands of rollout files once per session.
    rollouts: Vec<(String, PathBuf)>,
    /// Plain `.jsonl` rollout `(path -> (mtime_ms, size, Option<(child_id, parent_id)>))`.
    lineage_by_path: HashMap<PathBuf, (i64, u64, Option<(String, String)>)>,
    /// Direct parent_thread_id -> Vec<(child_id, path)>.
    children_by_parent: HashMap<String, Vec<(String, PathBuf)>>,
    /// `(dir, mtime)` snapshots collected during the last walk so cache misses only re-walk when
    /// a rollout directory actually changed on disk.
    dir_mtimes: Vec<(PathBuf, Option<SystemTime>)>,
}

fn index_cache() -> &'static Mutex<HashMap<PathBuf, AccountRolloutIndex>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, AccountRolloutIndex>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn dir_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn collect_dir_mtimes(dir: &Path, depth: usize, out: &mut Vec<(PathBuf, Option<SystemTime>)>) {
    out.push((dir.to_path_buf(), dir_mtime(dir)));
    if depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            collect_dir_mtimes(&e.path(), depth - 1, out);
        }
    }
}

fn any_dir_changed(dir_mtimes: &[(PathBuf, Option<SystemTime>)]) -> bool {
    dir_mtimes.iter().any(|(d, old)| dir_mtime(d) != *old)
}

fn match_main_rollouts(rollouts: &[(String, PathBuf)], id: &str) -> Vec<PathBuf> {
    let plain = format!("-{id}.jsonl");
    let zst = format!("-{id}.jsonl.zst");
    let mut out = BTreeSet::new();
    for (name, path) in rollouts {
        if (name.ends_with(&plain) || name.ends_with(&zst)) && path.is_file() {
            out.insert(path.clone());
        }
    }
    out.into_iter().collect()
}

fn ensure_index<'a>(cache: &'a mut HashMap<PathBuf, AccountRolloutIndex>, home: &Path) -> (&'a mut AccountRolloutIndex, bool) {
    let entry = cache.entry(home.to_path_buf()).or_insert_with(|| AccountRolloutIndex {
        scanned_at: Instant::now() - INDEX_TTL - Duration::from_secs(1),
        rollouts: Vec::new(),
        lineage_by_path: HashMap::new(),
        children_by_parent: HashMap::new(),
        dir_mtimes: Vec::new(),
    });
    if entry.scanned_at.elapsed() >= INDEX_TTL {
        refresh_account_index(home, entry);
        return (entry, true);
    }
    (entry, false)
}

fn main_rollouts(account: &AccountCfg, id: &str) -> Vec<PathBuf> {
    let home = account.home_path();
    let Ok(mut cache) = index_cache().lock() else { return Vec::new() };
    let (entry, just_refreshed) = ensure_index(&mut cache, &home);
    let mut out = match_main_rollouts(&entry.rollouts, id);
    if out.is_empty() && !just_refreshed && any_dir_changed(&entry.dir_mtimes) {
        refresh_account_index(&home, entry);
        out = match_main_rollouts(&entry.rollouts, id);
    }
    out
}

/// Extracts `(thread_id, parent_thread_id)` from line 1 (`session_meta`) of a plain JSONL rollout.
fn rollout_lineage(path: &Path) -> Option<(String, String)> {
    let file = File::open(path).ok()?;
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line).ok()?;
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    if v.get("type").and_then(Value::as_str) != Some("session_meta") {
        return None;
    }
    let payload = v.get("payload")?;
    let sub = payload.pointer("/source/subagent").filter(|s| !s.is_null())?;
    let parent = sub
        .pointer("/thread_spawn/parent_thread_id")
        .or_else(|| payload.get("parent_thread_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;
    let child = payload.get("id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
    Some((child.to_string(), parent.to_string()))
}

fn refresh_account_index(home: &Path, entry: &mut AccountRolloutIndex) {
    let mut live_paths = HashSet::new();
    let mut rollouts: BTreeSet<(String, PathBuf)> = BTreeSet::new();
    let mut children_by_parent: HashMap<String, Vec<(String, PathBuf)>> = HashMap::new();
    let mut dir_mtimes = Vec::new();
    for root in ["sessions", "archived_sessions"] {
        let root_path = home.join(root);
        collect_dir_mtimes(&root_path, 4, &mut dir_mtimes);
        walk_files(&root_path, 4, &mut |p| {
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else { return };
            let is_jsonl = name.ends_with(".jsonl");
            let is_zst = name.ends_with(".jsonl.zst");
            if !name.starts_with("rollout-") || (!is_jsonl && !is_zst) {
                return;
            }
            let pb = p.to_path_buf();
            rollouts.insert((name.to_string(), pb.clone()));
            if !is_jsonl {
                return;
            }
            let Ok(meta) = std::fs::metadata(&pb) else { return };
            let mtime = mtime_ms(&pb).unwrap_or(0);
            let len = meta.len();
            live_paths.insert(pb.clone());
            let lineage = match entry.lineage_by_path.get(&pb) {
                Some((m, l, cached)) if *m == mtime && *l == len => cached.clone(),
                _ => {
                    let parsed = rollout_lineage(&pb);
                    entry.lineage_by_path.insert(pb.clone(), (mtime, len, parsed.clone()));
                    parsed
                }
            };
            if let Some((child, parent)) = lineage {
                children_by_parent.entry(parent).or_default().push((child, pb));
            }
        });
    }
    entry.rollouts = rollouts.into_iter().collect();
    entry.lineage_by_path.retain(|p, _| live_paths.contains(p));
    entry.children_by_parent = children_by_parent;
    entry.dir_mtimes = dir_mtimes;
    entry.scanned_at = Instant::now();
}

/// Discovers descendant plain `.jsonl` Codex subagent rollouts for `root_id` using the cached
/// per-account lineage index.
fn subagent_rollouts(account: &AccountCfg, root_id: &str) -> Vec<(String, PathBuf)> {
    let home = account.home_path();
    let Ok(mut cache) = index_cache().lock() else { return Vec::new() };
    let (entry, _) = ensure_index(&mut cache, &home);
    let mut out = Vec::new();
    let mut queue = vec![root_id.to_string()];
    let mut seen = HashSet::from([root_id.to_string()]);
    let mut idx = 0usize;
    while idx < queue.len() {
        let cur = queue[idx].clone();
        idx += 1;
        if let Some(children) = entry.children_by_parent.get(&cur) {
            for (child, path) in children {
                if path.is_file() {
                    out.push((child.clone(), path.clone()));
                }
                if seen.insert(child.clone()) {
                    queue.push(child.clone());
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    out
}

fn read_rollout_blob(path: &Path, logical_path: String, kind: &'static str) -> Result<ExportedBlob> {
    if path.extension().and_then(|e| e.to_str()) == Some("zst") {
        let path_s = path.to_string_lossy();
        let plain = procs::run_background("zstd", &["-dc", path_s.as_ref()], None, Duration::from_secs(30))
            .with_context(|| format!("decompressing Codex rollout {} (install `zstd` to archive compressed rollouts safely)", path.display()))?;
        if plain.is_empty() {
            bail!("decompressed Codex rollout {} was empty", path.display());
        }
        return Ok(ExportedBlob { logical_path, kind, content_type: "application/x-ndjson", bytes: plain.into_bytes() });
    }
    read_file_blob(path, logical_path, kind, "application/x-ndjson")
}

impl Export for Codex {
    fn export_fingerprint(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        let mut files = main_rollouts(account, &s.id);
        if files.is_empty() {
            return None;
        }
        for (_, sub_path) in subagent_rollouts(account, &s.id) {
            files.push(sub_path);
        }
        files_fingerprint(&files)
    }

    fn export_raw(&self, account: &AccountCfg, s: &Session) -> Result<Vec<ExportedBlob>> {
        let files = main_rollouts(account, &s.id);
        let mut out = Vec::new();
        for (i, path) in files.iter().enumerate() {
            let logical = if i == 0 { "raw/main.jsonl".to_string() } else { format!("raw/main-{}.jsonl", i + 1) };
            out.push(read_rollout_blob(path, logical, "transcript")?);
        }
        for (child_id, path) in subagent_rollouts(account, &s.id) {
            out.push(read_rollout_blob(&path, format!("raw/subagents/{child_id}.jsonl"), "subagent")?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;

    #[test]
    fn exports_rollout_and_subagents_and_discovers_zst_archives() {
        let home = crate::fixtures::scratch("codex-export-raw");
        let dir = home.join("archived_sessions/2026/12/22");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("rollout-2026-12-22T01-00-00-t1.jsonl"), "{\"type\":\"session_meta\",\"payload\":{\"id\":\"t1\"}}\n").unwrap();
        std::fs::write(
            dir.join("rollout-2026-12-22T01-01-00-sub1.jsonl"),
            "{\"type\":\"session_meta\",\"payload\":{\"id\":\"sub1\",\"source\":{\"subagent\":{\"thread_spawn\":{\"parent_thread_id\":\"t1\"}}}}}\n{\"type\":\"message\",\"text\":\"subagent work\"}\n",
        ).unwrap();
        std::fs::write(dir.join("rollout-2026-12-22T01-00-00-t2.jsonl"), "{\"type\":\"other\"}\n").unwrap();
        std::fs::write(dir.join("rollout-2026-09-30T10-00-00-t3.jsonl.zst"), b"not-valid-zst").unwrap();

        let account = AccountCfg { name: "codex".into(), harness: "codex".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut s = session("codex:codex:t1");
        s.id = "t1".into();

        assert!(Codex.export_fingerprint(&account, &s).is_some());
        let blobs = Codex.export_raw(&account, &s).unwrap();
        assert_eq!(blobs.len(), 2);
        assert_eq!(blobs[0].logical_path, "raw/main.jsonl");
        assert_eq!(blobs[1].logical_path, "raw/subagents/sub1.jsonl");
        assert!(String::from_utf8_lossy(&blobs[1].bytes).contains("subagent work"));

        let mut s3 = session("codex:codex:t3");
        s3.id = "t3".into();
        assert!(Codex.export_fingerprint(&account, &s3).is_some());
        assert!(Codex.export_raw(&account, &s3).is_err());

        // A rollout created after the account index was already warmed (even after a prior miss)
        // is still discovered immediately via the directory mtime check.
        let mut missing = session("codex:codex:never-existed");
        missing.id = "never-existed".into();
        assert!(Codex.export_fingerprint(&account, &missing).is_none());

        std::fs::write(dir.join("rollout-2026-12-22T02-00-00-t4.jsonl"), "{\"type\":\"session_meta\",\"payload\":{\"id\":\"t4\"}}\n").unwrap();
        let mut s4 = session("codex:codex:t4");
        s4.id = "t4".into();
        assert!(Codex.export_fingerprint(&account, &s4).is_some());
    }
}
