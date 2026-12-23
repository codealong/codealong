//! Session-scoped raw transcript export for Cursor (`harness::Export`).
//!
//! CLI chats export their per-session JSONL transcript file directly. Cursor App chats keep
//! every workspace's chats and auth tokens inside one shared SQLite database (`state.vscdb`), so
//! this exporter queries strictly `composerData:<id>` and its ordered `bubbleId:<id>:*` entries
//! into a per-session JSONL blob, hashing every bubble value for fingerprinting and failing
//! instead of silently archiving a partial chat if SQLite reads fail or referenced bubbles are
//! missing.

use std::collections::HashMap;

use anyhow::{bail, Result};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{app, Cursor};
use crate::config::AccountCfg;
use crate::harness::{files_fingerprint, read_file_blob, Export, ExportedBlob};
use crate::model::{Session, Surface};

fn read_bubbles_strict(db: &Connection, chat_id: &str, ids: &[(String, bool)]) -> Result<HashMap<String, Value>> {
    let prefix = format!("bubbleId:{chat_id}:");
    let mut found = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(500) {
        let keys: Vec<String> = chunk.iter().map(|(id, _)| format!("{prefix}{id}")).collect();
        let marks = vec!["?"; keys.len()].join(",");
        let sql = format!("SELECT key, CAST(value AS TEXT) FROM cursorDiskKV WHERE key IN ({marks})");
        let mut stmt = db.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(keys.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?;
        for row in rows {
            let (k, raw) = row?;
            let Some(bubble_id) = k.strip_prefix(&prefix) else { continue };
            let Some(raw) = raw else { continue };
            let val: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
            found.insert(bubble_id.to_string(), val);
        }
    }
    Ok(found)
}

fn export_app_chat(account: &AccountCfg, chat_id: &str) -> Result<Option<Vec<u8>>> {
    let Ok(db) = Cursor.app_database(account) else {
        return Ok(None);
    };
    let composer_key = format!("composerData:{chat_id}");
    let composer: Option<String> = db
        .query_row("SELECT CAST(value AS TEXT) FROM cursorDiskKV WHERE key = ?1", [&composer_key], |r| r.get(0))
        .optional()?;
    let ids = app::message_ids(&db, chat_id);
    if composer.is_none() && ids.is_empty() {
        return Ok(None);
    }
    let mut found = read_bubbles_strict(&db, chat_id, &ids)?;
    let mut lines = Vec::new();
    if let Some(raw) = composer {
        let val: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
        lines.push(serde_json::to_string(&json!({ "record": "composerData", "id": chat_id, "data": val }))?);
    }
    let mut missing = 0usize;
    for (bubble_id, _) in &ids {
        if let Some(msg) = found.remove(bubble_id) {
            lines.push(serde_json::to_string(&json!({ "record": "bubble", "id": bubble_id, "data": msg }))?);
        } else {
            missing += 1;
        }
    }
    if missing > 0 {
        bail!("Cursor chat {chat_id} is missing {missing} of {} referenced bubble(s) in state.vscdb", ids.len());
    }
    let mut bytes = lines.join("\n").into_bytes();
    bytes.push(b'\n');
    Ok(Some(bytes))
}

impl Export for Cursor {
    fn export_fingerprint(&self, account: &AccountCfg, s: &Session) -> Option<String> {
        match s.surface {
            Surface::Cli => files_fingerprint(&[self.transcript(account, s).ok()?]),
            Surface::App => {
                let db = self.app_database(account).ok()?;
                let composer_key = format!("composerData:{}", s.id);
                let bubble_start = format!("bubbleId:{}:", s.id);
                // `;` is ASCII `:` + 1, so `[bubble_start, bubble_end)` matches the exact prefix
                // using SQLite's `key` index (unlike `LIKE`, which forces a full table scan).
                let bubble_end = format!("bubbleId:{};", s.id);
                let mut stmt = db
                    .prepare("SELECT key, CAST(value AS TEXT) FROM cursorDiskKV WHERE key = ?1 OR (key >= ?2 AND key < ?3) ORDER BY key")
                    .ok()?;
                let rows = stmt
                    .query_map(rusqlite::params![&composer_key, &bubble_start, &bubble_end], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                    })
                    .ok()?;
                let mut h = Sha256::new();
                let mut count = 0usize;
                for row in rows {
                    let (k, v) = row.ok()?;
                    h.update(k.as_bytes());
                    h.update(b"\0");
                    if let Some(val) = v {
                        h.update(val.as_bytes());
                    }
                    h.update(b"\n");
                    count += 1;
                }
                (count > 0).then(|| format!("app:{}:{}", s.id, data_encoding::HEXLOWER.encode(&h.finalize()[..16])))
            }
        }
    }

    fn export_raw(&self, account: &AccountCfg, s: &Session) -> Result<Vec<ExportedBlob>> {
        match s.surface {
            Surface::Cli => {
                let Ok(path) = self.transcript(account, s) else {
                    return Ok(Vec::new());
                };
                Ok(vec![read_file_blob(&path, "raw/main.jsonl".to_string(), "transcript", "application/x-ndjson")?])
            }
            Surface::App => {
                let Some(bytes) = export_app_chat(account, &s.id)? else {
                    return Ok(Vec::new());
                };
                Ok(vec![ExportedBlob { logical_path: "raw/cursor.jsonl".to_string(), kind: "transcript", content_type: "application/x-ndjson", bytes }])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;

    #[test]
    fn isolates_target_app_chat_tracks_bubble_edits_and_fails_on_missing_bubble() {
        let root = crate::fixtures::scratch("cursor-export-raw");
        let cursor_home = root.join(".cursor");
        std::fs::create_dir_all(&cursor_home).unwrap();
        let db_path = super::super::app_db(&cursor_home).expect("app_db resolves for .cursor home");
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute_batch("CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);").unwrap();
        db.execute(
            "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
            rusqlite::params!["composerData:c1", r#"{"status":"completed","fullConversationHeadersOnly":[{"bubbleId":"b1","type":1}]}"#],
        ).unwrap();
        db.execute(
            "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
            rusqlite::params!["bubbleId:c1:b1", r#"{"type":1,"text":"hello cursor"}"#],
        ).unwrap();
        db.execute(
            "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
            rusqlite::params!["composerData:c2", r#"{"status":"completed","fullConversationHeadersOnly":[{"bubbleId":"b2","type":1}]}"#],
        ).unwrap();
        db.execute(
            "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
            rusqlite::params!["bubbleId:c2:b2", r#"{"type":1,"text":"secret-other-workspace"}"#],
        ).unwrap();
        db.execute(
            "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
            rusqlite::params!["cursorAuth/accessToken", r#""super-secret-token""#],
        ).unwrap();
        drop(db);

        let account = AccountCfg { name: "cursor".into(), harness: "cursor".into(), home: cursor_home.to_string_lossy().into_owned(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut s = session("cursor:cursor:c1");
        s.id = "c1".into();
        s.surface = Surface::App;

        let fp1 = Cursor.export_fingerprint(&account, &s).unwrap();
        let blobs = Cursor.export_raw(&account, &s).unwrap();
        assert_eq!(blobs.len(), 1);
        let text = String::from_utf8_lossy(&blobs[0].bytes);
        assert!(text.contains("hello cursor"));
        assert!(!text.contains("secret-other-workspace"));
        assert!(!text.contains("super-secret-token"));

        // Editing an existing bubble changes the fingerprint even when composerData length & count are unchanged.
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute(
            "INSERT INTO cursorDiskKV (key, value) VALUES (?1, ?2)",
            rusqlite::params!["bubbleId:c1:b1", r#"{"type":1,"text":"edited reply"}"#],
        ).unwrap();
        drop(db);
        let fp2 = Cursor.export_fingerprint(&account, &s).unwrap();
        assert_ne!(fp1, fp2);

        // Missing referenced bubble returns an error rather than archiving a truncated chat.
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute("DELETE FROM cursorDiskKV WHERE key = 'bubbleId:c1:b1'", []).unwrap();
        drop(db);
        assert!(Cursor.export_raw(&account, &s).unwrap_err().to_string().contains("missing 1"));
    }
}
