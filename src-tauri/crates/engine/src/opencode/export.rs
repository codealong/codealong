//! Session-scoped raw transcript export for OpenCode (`harness::Export`).
//!
//! OpenCode stores every project's sessions in one shared SQLite database (`opencode.db`).
//! This exporter queries strictly the target session (and its direct child subagent sessions)
//! and serializes their rows to per-session JSONL so other projects' rows are never touched.

use anyhow::Result;
use rusqlite::{params, Connection};
use serde_json::{json, Value};

use super::{open, OpenCode};
use crate::config::AccountCfg;
use crate::harness::{Export, ExportedBlob};
use crate::model::Session;

fn session_and_children(db: &Connection, id: &str) -> Vec<String> {
    let mut ids = vec![id.to_string()];
    let mut seen = std::collections::HashSet::from([id.to_string()]);
    let mut idx = 0usize;
    while idx < ids.len() {
        let cur = ids[idx].clone();
        idx += 1;
        if let Ok(mut stmt) = db.prepare("SELECT id FROM session_v2 WHERE parent_id = ?1 ORDER BY time_created") {
            if let Ok(rows) = stmt.query_map([&cur], |r| r.get::<_, String>(0)) {
                for child in rows.flatten() {
                    if seen.insert(child.clone()) {
                        ids.push(child);
                    }
                }
            }
        }
    }
    ids
}

fn export_one_session(db: &Connection, sid: &str) -> Result<Option<Vec<u8>>> {
    let mut lines: Vec<String> = Vec::new();
    let header = db.query_row(
        "SELECT id, parent_id, directory, title, time_created, time_updated, time_idle, idle_outcome, time_archived FROM session_v2 WHERE id = ?1",
        [sid],
        |r| {
            Ok(json!({
                "record": "session",
                "id": r.get::<_, String>(0)?,
                "parent_id": r.get::<_, Option<String>>(1)?,
                "directory": r.get::<_, String>(2)?,
                "title": r.get::<_, Option<String>>(3)?,
                "time_created": r.get::<_, i64>(4)?,
                "time_updated": r.get::<_, i64>(5)?,
                "time_idle": r.get::<_, Option<i64>>(6)?,
                "idle_outcome": r.get::<_, Option<String>>(7)?,
                "time_archived": r.get::<_, Option<i64>>(8)?,
            }))
        },
    );
    if let Ok(h) = header {
        lines.push(serde_json::to_string(&h)?);
    }
    let mut stmt = db.prepare(
        "SELECT seq, id, session_id, type, time_created, time_updated, data FROM session_message WHERE session_id = ?1 ORDER BY seq",
    )?;
    let rows = stmt.query_map(params![sid], |r| {
        let data_raw: String = r.get(6)?;
        let data: Value = serde_json::from_str(&data_raw).unwrap_or(Value::String(data_raw));
        Ok(json!({
            "record": "message",
            "seq": r.get::<_, i64>(0)?,
            "id": r.get::<_, String>(1)?,
            "session_id": r.get::<_, String>(2)?,
            "type": r.get::<_, String>(3)?,
            "time_created": r.get::<_, i64>(4)?,
            "time_updated": r.get::<_, i64>(5)?,
            "data": data,
        }))
    })?;
    for row in rows.flatten() {
        lines.push(serde_json::to_string(&row)?);
    }
    if lines.is_empty() {
        return Ok(None);
    }
    let mut bytes = lines.join("\n").into_bytes();
    bytes.push(b'\n');
    Ok(Some(bytes))
}

impl Export for OpenCode {
    fn export_fingerprint(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        let db = open(&account.home_path().join("opencode.db"))?;
        let ids = session_and_children(&db, &s.id);
        let mut parts = Vec::new();
        for sid in ids {
            if let Ok((count, max_seq, max_upd)) = db.query_row(
                "SELECT COUNT(*), COALESCE(MAX(seq), 0), COALESCE(MAX(time_updated), 0) FROM session_message WHERE session_id = ?1",
                [&sid],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
            ) {
                if count > 0 {
                    parts.push(format!("{sid}:{count}:{max_seq}:{max_upd}"));
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join("|"))
    }

    fn export_raw(&self, account: &AccountCfg, s: &Session) -> Result<Vec<ExportedBlob>> {
        let Some(db) = open(&account.home_path().join("opencode.db")) else {
            return Ok(Vec::new());
        };
        let ids = session_and_children(&db, &s.id);
        let mut out = Vec::new();
        for (i, sid) in ids.iter().enumerate() {
            let Some(bytes) = export_one_session(&db, sid)? else { continue };
            let (logical, kind) = if i == 0 {
                ("raw/opencode.jsonl".to_string(), "transcript")
            } else {
                (format!("raw/subagents/{sid}.jsonl"), "subagent")
            };
            out.push(ExportedBlob { logical_path: logical, kind, content_type: "application/x-ndjson", bytes });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;

    #[test]
    fn isolates_target_session_and_subagent_from_shared_opencode_db() {
        let home = crate::fixtures::scratch("opencode-export-raw");
        let db_path = home.join("opencode.db");
        let db = Connection::open(&db_path).unwrap();
        db.execute_batch(
            "CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER, time_idle INTEGER, idle_outcome TEXT, time_archived INTEGER);
             CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, seq INTEGER, type TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);",
        ).unwrap();
        db.execute("INSERT INTO session_v2 VALUES ('s1', NULL, '/proj/a', 'Alpha', 100, 200, NULL, NULL, NULL)", []).unwrap();
        db.execute("INSERT INTO session_v2 VALUES ('sub1', 's1', '/proj/a', 'Sub', 150, 180, NULL, NULL, NULL)", []).unwrap();
        db.execute("INSERT INTO session_v2 VALUES ('s2', NULL, '/proj/secret', 'Other', 100, 200, NULL, NULL, NULL)", []).unwrap();
        db.execute("INSERT INTO session_message VALUES ('m1', 's1', 1, 'user', 110, 110, '{\"text\":\"alpha prompt\"}')", []).unwrap();
        db.execute("INSERT INTO session_message VALUES ('m2', 'sub1', 1, 'assistant', 160, 160, '{\"text\":\"sub reply\"}')", []).unwrap();
        db.execute("INSERT INTO session_message VALUES ('m3', 's2', 1, 'user', 120, 120, '{\"text\":\"confidential-other-project\"}')", []).unwrap();
        drop(db);

        let account = AccountCfg { name: "opencode".into(), harness: "opencode".into(), home: home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut s = session("opencode:opencode:s1");
        s.id = "s1".into();

        assert!(OpenCode.export_fingerprint(&account, &s).is_some());
        let blobs = OpenCode.export_raw(&account, &s).unwrap();
        assert_eq!(blobs.len(), 2);
        assert_eq!(blobs[0].logical_path, "raw/opencode.jsonl");
        assert_eq!(blobs[1].logical_path, "raw/subagents/sub1.jsonl");
        let combined: String = blobs.iter().map(|b| String::from_utf8_lossy(&b.bytes).into_owned()).collect();
        assert!(combined.contains("alpha prompt"));
        assert!(combined.contains("sub reply"));
        assert!(!combined.contains("confidential-other-project"));
    }
}
