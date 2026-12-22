//! Session-scoped raw transcript export for Antigravity (`harness::Export`).
//!
//! Exports only the session's own `transcript_full.jsonl` (or `transcript.jsonl`) and its
//! descendant subagents' transcripts. Never exports the shared `conversation_summaries.db`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use anyhow::Result;
use sha2::{Digest, Sha256};

use super::{folder_of, folders, records::read_split, transcript_file, Antigravity};
use crate::config::AccountCfg;
use crate::harness::{files_fingerprint, read_file_blob, Export, ExportedBlob};
use crate::model::Session;

/// Descendant subagent `(id, transcript_path)` pairs whose ancestor chain leads to `root_id`.
fn subagent_files(account: &AccountCfg, root_id: &str) -> Vec<(String, PathBuf)> {
    let (_, nested) = read_split(&folders(&account.home_path()), 0, &HashSet::new());
    let parent_of: HashMap<&str, &str> = nested.iter().map(|(_, id, p)| (id.as_str(), p.as_str())).collect();
    let mut out = Vec::new();
    for (dir, id, _) in &nested {
        let mut cur = id.as_str();
        let mut seen = HashSet::new();
        while let Some(&p) = parent_of.get(cur) {
            if p == root_id {
                if let Some(path) = transcript_file(dir, id) {
                    out.push((id.clone(), path));
                }
                break;
            }
            if !seen.insert(cur) {
                break;
            }
            cur = p;
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

impl Export for Antigravity {
    fn export_fingerprint(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        let main = transcript_file(&folder_of(account, s), &s.id)?;
        let base = files_fingerprint(&[main])?;
        // Include `last_activity` so subagent updates (tracked by Antigravity's reader) bump the
        // fingerprint without rescanning `conversation_summaries.db` on every tick.
        let mut h = Sha256::new();
        h.update(base.as_bytes());
        h.update(s.last_activity.to_le_bytes());
        Some(data_encoding::HEXLOWER.encode(&h.finalize()))
    }

    fn export_raw(&self, account: &AccountCfg, s: &Session) -> Result<Vec<ExportedBlob>> {
        let Some(main) = transcript_file(&folder_of(account, s), &s.id) else {
            return Ok(Vec::new());
        };
        let mut out = vec![read_file_blob(&main, "raw/main.jsonl".to_string(), "transcript", "application/x-ndjson")?];
        for (child_id, path) in subagent_files(account, &s.id) {
            out.push(read_file_blob(&path, format!("raw/subagents/{child_id}.jsonl"), "subagent", "application/x-ndjson")?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;

    #[test]
    fn exports_only_session_transcript_not_shared_db() {
        let home = crate::fixtures::scratch("agy-export-raw");
        let logs = home.join("antigravity-cli/brain/c1/.system_generated/logs");
        let other = home.join("antigravity-cli/brain/c2/.system_generated/logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(logs.join("transcript_full.jsonl"), "{\"type\":\"USER_INPUT\",\"content\":\"hello\"}\n").unwrap();
        std::fs::write(other.join("transcript_full.jsonl"), "{\"type\":\"USER_INPUT\",\"content\":\"other-project\"}\n").unwrap();

        let account = AccountCfg { name: "antigravity".into(), harness: "antigravity".into(), home: home.join("antigravity-cli").to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut s = session("antigravity:antigravity:c1");
        s.id = "c1".into();

        assert!(Antigravity.export_fingerprint(&account, &s).is_some());
        let blobs = Antigravity.export_raw(&account, &s).unwrap();
        assert_eq!(blobs.len(), 1);
        assert_eq!(blobs[0].logical_path, "raw/main.jsonl");
        let text = String::from_utf8_lossy(&blobs[0].bytes);
        assert!(text.contains("hello") && !text.contains("other-project"));
    }
}
