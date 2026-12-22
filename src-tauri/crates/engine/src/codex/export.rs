//! Session-scoped raw transcript export for Codex (`harness::Export`).
//!
//! Discovers both plain `.jsonl` and compressed `.jsonl.zst` rollouts in `sessions/` and
//! `archived_sessions/`, plus child subagent/guardian rollouts whose `session_meta` links back
//! to the parent thread (`source.subagent.thread_spawn.parent_thread_id` or `parent_thread_id`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde_json::Value;

use super::{walk_files, Codex};
use crate::config::AccountCfg;
use crate::harness::{files_fingerprint, read_file_blob, Export, ExportedBlob};
use crate::model::Session;
use crate::procs;

fn main_rollouts(account: &AccountCfg, id: &str) -> Vec<PathBuf> {
    let plain = format!("-{id}.jsonl");
    let zst = format!("-{id}.jsonl.zst");
    let mut out = BTreeSet::new();
    for root in ["sessions", "archived_sessions"] {
        walk_files(&account.home_path().join(root), 4, &mut |p| {
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("rollout-") && (n.ends_with(&plain) || n.ends_with(&zst)))
            {
                out.insert(p.to_path_buf());
            }
        });
    }
    out.into_iter().collect()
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

/// Discovers descendant Codex subagent rollouts whose `session_meta` ancestor chain leads to `root_id`.
fn subagent_rollouts(account: &AccountCfg, root_id: &str) -> Vec<(String, PathBuf)> {
    let mut nodes: Vec<(String, String, PathBuf)> = Vec::new();
    for root in ["sessions", "archived_sessions"] {
        walk_files(&account.home_path().join(root), 4, &mut |p| {
            if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl")) {
                if let Some((child, parent)) = rollout_lineage(p) {
                    nodes.push((child, parent, p.to_path_buf()));
                }
            }
        });
    }
    let parent_of: HashMap<&str, &str> = nodes.iter().map(|(c, p, _)| (c.as_str(), p.as_str())).collect();
    let mut out = Vec::new();
    for (child, _, path) in &nodes {
        let mut cur = child.as_str();
        let mut seen = HashSet::new();
        while let Some(&p) = parent_of.get(cur) {
            if p == root_id {
                out.push((child.clone(), path.clone()));
                break;
            }
            if !seen.insert(cur) {
                break;
            }
            cur = p;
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
        // Compressed rollout discovery (not silently skipped).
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

        // `.jsonl.zst` rollout is discovered by fingerprint (never silently omitted) and fails
        // cleanly if decompression fails rather than uploading unscrubbed binary bytes.
        let mut s3 = session("codex:codex:t3");
        s3.id = "t3".into();
        assert!(Codex.export_fingerprint(&account, &s3).is_some());
        assert!(Codex.export_raw(&account, &s3).is_err());
    }
}
