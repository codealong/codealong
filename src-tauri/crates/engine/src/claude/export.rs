//! Session-scoped raw transcript export for Claude Code (`harness::Export`).
//!
//! Exports only transcripts owned by `account` itself (never falling back across accounts for a
//! moved synthetic copy whose original account may be excluded or in a boundary group), plus
//! companion subagent logs under `<project>/<session>/subagents/agent-*.jsonl`, `.meta.json`
//! sidecars, and `custom-title.json` when present.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::{reader::{subagent_logs_under, transcripts_named}, ClaudeCode};
use crate::config::AccountCfg;
use crate::harness::{files_fingerprint, read_file_blob, Export, ExportedBlob};
use crate::model::Session;

const SUBAGENT_CACHE_TTL: Duration = Duration::from_secs(15);

struct SubagentCache {
    scanned_at: Instant,
    by_owner: HashMap<String, Vec<PathBuf>>,
}

fn subagents_for_owner(projects: &std::path::Path, sid: &str) -> Vec<PathBuf> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, SubagentCache>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut map) = cache.lock() else { return Vec::new() };
    let key = projects.to_path_buf();
    let stale = map.get(&key).is_none_or(|c| c.scanned_at.elapsed() >= SUBAGENT_CACHE_TTL);
    if stale {
        let mut by_owner: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for (owner, path) in subagent_logs_under(projects) {
            by_owner.entry(owner).or_default().push(path);
        }
        map.insert(key.clone(), SubagentCache { scanned_at: Instant::now(), by_owner });
    }
    map.get(&key)
        .and_then(|c| c.by_owner.get(sid))
        .map(|paths| paths.iter().filter(|p| p.is_file()).cloned().collect())
        .unwrap_or_default()
}

fn session_files(account: &AccountCfg, s: &Session) -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
    let sid = s.continues.as_deref().unwrap_or(&s.id);
    // Strictly look only inside `account`'s own home folder so a moved synthetic copy without its
    // own transcript never silently borrows an excluded or boundary-group source account's records.
    let mut main: Vec<PathBuf> = transcripts_named(&account.home_path(), sid)
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    main.sort();
    if main.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    }

    let mut subagents: BTreeSet<PathBuf> = BTreeSet::new();
    if crate::util::is_file_name(sid) {
        let projects = account.home_path().join("projects");
        for path in subagents_for_owner(&projects, sid) {
            subagents.insert(path);
        }
    }
    let subagents: Vec<PathBuf> = subagents.into_iter().collect();

    let mut sub_meta = Vec::new();
    for p in &subagents {
        let meta = p.with_extension("meta.json");
        if meta.is_file() {
            sub_meta.push(meta);
        }
    }

    let mut sidecars = Vec::new();
    for m in &main {
        if let Some(parent) = m.parent() {
            let ct = parent.join(sid).join("custom-title.json");
            if ct.is_file() && !sidecars.contains(&ct) {
                sidecars.push(ct);
            }
        }
    }

    (main, subagents, sub_meta, sidecars)
}

impl Export for ClaudeCode {
    fn export_fingerprint(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        let (main, subs, metas, sidecars) = session_files(account, s);
        let all: Vec<PathBuf> = main.into_iter().chain(subs).chain(metas).chain(sidecars).collect();
        files_fingerprint(&all)
    }

    fn export_raw(&self, account: &AccountCfg, s: &Session) -> Result<Vec<ExportedBlob>> {
        let (main, subs, metas, sidecars) = session_files(account, s);
        let mut out = Vec::new();
        for (i, path) in main.iter().enumerate() {
            let logical = if i == 0 { "raw/main.jsonl".to_string() } else { format!("raw/main-{}.jsonl", i + 1) };
            out.push(read_file_blob(path, logical, "transcript", "application/x-ndjson")?);
        }
        for path in &subs {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("subagent.jsonl");
            out.push(read_file_blob(path, format!("raw/subagents/{name}"), "subagent", "application/x-ndjson")?);
        }
        for path in &metas {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("subagent.meta.json");
            out.push(read_file_blob(path, format!("raw/subagents/{name}"), "subagent_meta", "application/json")?);
        }
        for (i, path) in sidecars.iter().enumerate() {
            let logical = if i == 0 { "raw/custom-title.json".to_string() } else { format!("raw/custom-title-{}.json", i + 1) };
            out.push(read_file_blob(path, logical, "metadata", "application/json")?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;
    use crate::model::{OriginHow, SessionOrigin};

    #[test]
    fn exports_main_and_subagent_logs_without_other_sessions_or_borrowed_accounts() {
        let root = crate::fixtures::scratch("claude-export-raw");
        let home = root.join("claude-personal");
        let other_acc_home = root.join("claude-boundary");
        let p1 = home.join("projects/-Users-me-app");
        let p2 = home.join("projects/-Users-me-other");
        std::fs::create_dir_all(p1.join("s1/subagents")).unwrap();
        std::fs::create_dir_all(p2.join("s1/subagents")).unwrap();
        std::fs::create_dir_all(other_acc_home.join("projects/-Users-me-app")).unwrap();
        std::fs::write(p1.join("s1.jsonl"), "{\"type\":\"user\",\"text\":\"hi\"}\n").unwrap();
        std::fs::write(p1.join("s2.jsonl"), "{\"type\":\"user\",\"text\":\"secret-other\"}\n").unwrap();
        std::fs::write(p1.join("s1/subagents/agent-a1.jsonl"), "{\"isSidechain\":true}\n").unwrap();
        std::fs::write(p1.join("s1/subagents/agent-a1.meta.json"), "{\"description\":\"helper\"}").unwrap();
        std::fs::write(p2.join("s1/subagents/agent-a2.jsonl"), "{\"isSidechain\":true,\"cwd\":\"other\"}\n").unwrap();
        std::fs::write(p1.join("s1/custom-title.json"), "{\"title\":\"Renamed\"}").unwrap();
        // A transcript belonging only to the boundary source account.
        std::fs::write(other_acc_home.join("projects/-Users-me-app/moved-id.jsonl"), "{\"type\":\"user\",\"text\":\"boundary-secret\"}\n").unwrap();

        let account = AccountCfg { name: "claude".into(), harness: "claude".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut s = session("claude:claude:s1");
        s.id = "s1".into();

        assert!(ClaudeCode.export_fingerprint(&account, &s).is_some());
        let blobs = ClaudeCode.export_raw(&account, &s).unwrap();
        let names: Vec<&str> = blobs.iter().map(|b| b.logical_path.as_str()).collect();
        assert!(names.contains(&"raw/main.jsonl"), "{names:?}");
        assert!(names.contains(&"raw/subagents/agent-a1.jsonl"), "{names:?}");
        assert!(names.contains(&"raw/subagents/agent-a1.meta.json"), "{names:?}");
        assert!(names.contains(&"raw/subagents/agent-a2.jsonl"), "{names:?}");
        assert!(names.contains(&"raw/custom-title.json"), "{names:?}");
        assert!(!blobs.iter().any(|b| String::from_utf8_lossy(&b.bytes).contains("secret-other")));

        // Moved synthetic copy with no transcript in `claude` must NOT borrow `claude-boundary`'s transcript.
        let mut moved = session("claude:claude:new-copy");
        moved.id = "new-copy".into();
        moved.continues = Some("moved-id".into());
        moved.origin = Some(SessionOrigin { key: "claude:claude-boundary:moved-id".into(), how: OriginHow::Fork });
        assert!(ClaudeCode.export_fingerprint(&account, &moved).is_none());
        assert!(ClaudeCode.export_raw(&account, &moved).unwrap().is_empty());
    }
}
