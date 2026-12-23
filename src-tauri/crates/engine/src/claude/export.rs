//! Session-scoped raw transcript export for Claude Code (`harness::Export`).
//!
//! Exports only transcripts owned by `account` itself (never falling back across accounts for a
//! moved synthetic copy whose original account may be excluded or in a boundary group), plus
//! companion subagent logs under `<project>/<session>/subagents/agent-*.jsonl`, `.meta.json`
//! sidecars, and `custom-title.json` when present.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;

use super::ClaudeCode;
use crate::config::AccountCfg;
use crate::harness::{files_fingerprint, read_file_blob, Export, ExportedBlob};
use crate::model::Session;

const EXPORT_CACHE_TTL: Duration = Duration::from_secs(15);

struct AccountExportCache {
    scanned_at: Instant,
    projects_mtime: Option<SystemTime>,
    project_dirs: Vec<PathBuf>,
    main_by_id: HashMap<String, Vec<PathBuf>>,
    subagents_by_owner: HashMap<String, Vec<PathBuf>>,
    missed_ids: HashSet<String>,
}

fn dir_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn scan_one_project_dir(
    project_dir: &Path,
    main_by_id: &mut HashMap<String, BTreeSet<PathBuf>>,
    subagents_by_owner: &mut HashMap<String, BTreeSet<PathBuf>>,
) {
    let Ok(entries) = std::fs::read_dir(project_dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            let Ok(logs) = std::fs::read_dir(p.join("subagents")) else { continue };
            let owner = e.file_name().to_string_lossy().into_owned();
            for l in logs.flatten() {
                let lp = l.path();
                if lp.extension().and_then(|x| x.to_str()) == Some("jsonl") && lp.is_file() {
                    subagents_by_owner.entry(owner.clone()).or_default().insert(lp);
                }
            }
        } else if p.extension().and_then(|x| x.to_str()) == Some("jsonl") && p.is_file() {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                main_by_id.entry(stem.to_string()).or_default().insert(p);
            }
        }
    }
}

fn scan_projects_dir(projects: &Path) -> AccountExportCache {
    let projects_mtime = dir_mtime(projects);
    let mut project_dirs = Vec::new();
    let mut main_by_id: HashMap<String, BTreeSet<PathBuf>> = HashMap::new();
    let mut subagents_by_owner: HashMap<String, BTreeSet<PathBuf>> = HashMap::new();
    if let Ok(dirs) = std::fs::read_dir(projects) {
        for project in dirs.flatten() {
            let path = project.path();
            project_dirs.push(path.clone());
            scan_one_project_dir(&path, &mut main_by_id, &mut subagents_by_owner);
        }
    }
    AccountExportCache {
        scanned_at: Instant::now(),
        projects_mtime,
        project_dirs,
        main_by_id: main_by_id.into_iter().map(|(k, v)| (k, v.into_iter().collect())).collect(),
        subagents_by_owner: subagents_by_owner.into_iter().map(|(k, v)| (k, v.into_iter().collect())).collect(),
        missed_ids: HashSet::new(),
    }
}

fn collect_subagents_in(dir: &Path, sid: &str, out: &mut BTreeSet<PathBuf>) {
    let Ok(logs) = std::fs::read_dir(dir.join(sid).join("subagents")) else { return };
    for l in logs.flatten() {
        let lp = l.path();
        if lp.extension().and_then(|x| x.to_str()) == Some("jsonl") && lp.is_file() {
            out.insert(lp);
        }
    }
}

fn probe_missing_sid(cache: &mut AccountExportCache, projects: &Path, sid: &str) -> Vec<PathBuf> {
    if dir_mtime(projects) != cache.projects_mtime {
        *cache = scan_projects_dir(projects);
        let out: Vec<PathBuf> = cache
            .main_by_id
            .get(sid)
            .map(|ps| ps.iter().filter(|p| p.is_file()).cloned().collect())
            .unwrap_or_default();
        if out.is_empty() {
            cache.missed_ids.insert(sid.to_string());
        }
        return out;
    }
    let file_name = format!("{sid}.jsonl");
    let mut found: BTreeSet<PathBuf> = BTreeSet::new();
    let mut found_subs: BTreeSet<PathBuf> = BTreeSet::new();
    for dir in &cache.project_dirs {
        let p = dir.join(&file_name);
        if p.is_file() {
            found.insert(p);
        }
        collect_subagents_in(dir, sid, &mut found_subs);
    }
    let out: Vec<PathBuf> = found.into_iter().collect();
    if out.is_empty() {
        cache.missed_ids.insert(sid.to_string());
    } else {
        cache.main_by_id.insert(sid.to_string(), out.clone());
        if !found_subs.is_empty() {
            cache.subagents_by_owner.insert(sid.to_string(), found_subs.into_iter().collect());
        }
    }
    out
}

fn cached_session_paths(projects: &Path, sid: &str) -> (Vec<PathBuf>, Vec<PathBuf>) {
    if !crate::util::is_file_name(sid) {
        return (Vec::new(), Vec::new());
    }
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, AccountExportCache>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut map) = cache.lock() else { return (Vec::new(), Vec::new()) };
    let key = projects.to_path_buf();
    let just_refreshed = map.get(&key).is_none_or(|c| c.scanned_at.elapsed() >= EXPORT_CACHE_TTL);
    if just_refreshed {
        map.insert(key.clone(), scan_projects_dir(projects));
    }
    let Some(entry) = map.get_mut(&key) else { return (Vec::new(), Vec::new()) };
    let mut main: Vec<PathBuf> = entry
        .main_by_id
        .get(sid)
        .map(|ps| ps.iter().filter(|p| p.is_file()).cloned().collect())
        .unwrap_or_default();
    if main.is_empty() {
        if just_refreshed {
            entry.missed_ids.insert(sid.to_string());
        } else if !entry.missed_ids.contains(sid) {
            main = probe_missing_sid(entry, projects, sid);
        }
    }
    if main.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let subagents = entry
        .subagents_by_owner
        .get(sid)
        .map(|ps| ps.iter().filter(|p| p.is_file()).cloned().collect())
        .unwrap_or_default();
    (main, subagents)
}

fn session_files(account: &AccountCfg, s: &Session) -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) {
    let sid = s.continues.as_deref().unwrap_or(&s.id);
    // Strictly look only inside `account`'s own home folder so a moved synthetic copy without its
    // own transcript never silently borrows an excluded or boundary-group source account's records.
    let projects = account.home_path().join("projects");
    let (main, subagents) = cached_session_paths(&projects, sid);
    if main.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    }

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

        // A new transcript written after the projects cache was already warmed is discovered
        // immediately on lookup instead of waiting for the 15s TTL.
        std::fs::write(p1.join("s3.jsonl"), "{\"type\":\"user\",\"text\":\"fresh\"}\n").unwrap();
        let mut s3 = session("claude:claude:s3");
        s3.id = "s3".into();
        assert!(ClaudeCode.export_fingerprint(&account, &s3).is_some());
    }
}
