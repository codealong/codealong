//! Local SQLite ledger (`archive.sqlite`) for transcript archiving.
//!
//! Namespaces uploaded blobs and session archive state by the resolved destination identity
//! (`destination_key`: target name + provider + endpoint + canonical bucket/path + prefix) so
//! repointing a target name to a new bucket or folder never skips uploading blobs. Separates
//! transcript+policy fingerprints from mutable PR/archived outcomes so post-merge manifest
//! revisions reuse previously uploaded blobs, git metadata, and redaction counts cleanly.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};

use crate::config::{self, ArchiveProvider, ArchiveTargetCfg};
use crate::util::{expand, now_ms};

const FILE_NAME: &str = "archive.sqlite";

/// Columns added to `archive.sqlite` after initial dev builds: SQLite adds each missing column in
/// place without discarding existing `uploaded_blobs` deduplication rows.
const ADDED: [(&str, &str, &str); 3] = [
    ("session_archives", "redaction_json", "TEXT"),
    ("session_archives", "pr_json", "TEXT"),
    ("session_starts", "policy_hash", "TEXT NOT NULL DEFAULT ''"),
];

fn add_columns(conn: &Connection) -> Result<()> {
    for (table, column, kind) in ADDED {
        let has: bool = conn
            .query_row("SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2", [table, column], |r| r.get::<_, i64>(0))
            .map(|n| n > 0)?;
        if !has {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

fn canonical_even_if_missing(p: &Path) -> PathBuf {
    if let Ok(c) = dunce::canonicalize(p) {
        return c;
    }
    let mut tail = Vec::new();
    let mut cur = p.to_path_buf();
    while let Some(name) = cur.file_name().map(|n| n.to_os_string()) {
        cur.pop();
        tail.push(name);
        if let Ok(mut base) = dunce::canonicalize(&cur) {
            for part in tail.into_iter().rev() {
                base.push(part);
            }
            return base;
        }
    }
    p.to_path_buf()
}

/// Resolved destination namespace key for `archive.sqlite` so repointing a target name to a new
/// bucket, endpoint, prefix, or folder invalidates old ledger entries immediately.
pub fn destination_key(target: &ArchiveTargetCfg) -> String {
    let bucket = if target.provider == ArchiveProvider::Local {
        canonical_even_if_missing(&expand(target.bucket.trim())).to_string_lossy().into_owned()
    } else {
        target.bucket.trim().to_string()
    };
    let endpoint = target.endpoint.as_deref().unwrap_or("").trim().trim_end_matches('/');
    let prefix = target.prefix.trim().trim_matches('/');
    format!("{}|{}|{}|{}|{}", target.name.trim(), target.provider.as_str(), endpoint, bucket, prefix)
}

/// Stored per-(session, destination) archive record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub session_key: String,
    pub target: String,
    pub project: String,
    pub revision: u32,
    pub source_fp: String,
    pub outcome_fp: String,
    pub status: String,
    pub last_uploaded_at: Option<i64>,
    pub last_error: Option<String>,
    pub attempts: u32,
    pub retry_after: i64,
    pub manifest_key: Option<String>,
    /// JSON-serialized `Vec<ManifestBlob>` from the last full upload, reused on manifest-only
    /// outcome updates so unchanged transcript blobs aren't re-read or re-uploaded.
    pub blobs_json: Option<String>,
    /// JSON-serialized `ManifestGit` from the last full upload, reused on manifest-only outcome
    /// updates so later branch switches in a reusable worktree don't overwrite the session's git
    /// state.
    pub git_json: Option<String>,
    /// JSON-serialized `ManifestRedaction` from the last full upload so manifest-only outcome
    /// updates preserve the original redaction counts instead of resetting them to zero.
    pub redaction_json: Option<String>,
    /// JSON-serialized `ManifestPr` from the last upload so a session marked `earlier` after
    /// worktree reuse retains its original PR association instead of adopting the new branch's PR.
    pub pr_json: Option<String>,
}

/// Cached starting git workspace state captured when Codealong first saw a new session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredStartGit {
    pub captured_at: i64,
    pub remote_anchor_sha: Option<String>,
    pub head_sha: Option<String>,
    pub branch: Option<String>,
    pub dirty_files: u32,
    pub diff_stat: Option<String>,
    /// Already-scrubbed, gzipped `start_patch.diff.gz` bytes (if non-empty and within cap).
    pub patch_gz: Option<Vec<u8>>,
    pub patch_raw_bytes: u64,
    pub patch_capped: bool,
    pub redactions_json: Option<String>,
    /// Policy hash active when `patch_gz` was captured; if the policy later changes, `bundle::build`
    /// decompresses and re-scrubs the cached patch under the new policy before upload.
    pub policy_hash: String,
}

/// Aggregate counts for one project + destination pair.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectCounts {
    pub archived: u64,
    pub quarantined: u64,
    pub failed: u64,
    pub last_uploaded_at: Option<i64>,
    pub last_error: Option<String>,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn default_path() -> PathBuf {
        config::support_dir().join(FILE_NAME)
    }

    pub fn open_default() -> Result<Self> {
        Self::open(&Self::default_path())
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS uploaded_blobs (
                target TEXT NOT NULL,
                object_key TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                compressed_bytes INTEGER NOT NULL,
                uploaded_at INTEGER NOT NULL,
                PRIMARY KEY (target, object_key)
            );
            CREATE TABLE IF NOT EXISTS session_archives (
                session_key TEXT NOT NULL,
                target TEXT NOT NULL,
                project TEXT NOT NULL,
                revision INTEGER NOT NULL DEFAULT 0,
                source_fp TEXT NOT NULL DEFAULT '',
                outcome_fp TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'pending',
                last_uploaded_at INTEGER,
                last_error TEXT,
                attempts INTEGER NOT NULL DEFAULT 0,
                retry_after INTEGER NOT NULL DEFAULT 0,
                manifest_key TEXT,
                blobs_json TEXT,
                git_json TEXT,
                redaction_json TEXT,
                pr_json TEXT,
                PRIMARY KEY (session_key, target)
            );
            CREATE TABLE IF NOT EXISTS session_starts (
                session_key TEXT PRIMARY KEY,
                captured_at INTEGER NOT NULL,
                remote_anchor_sha TEXT,
                head_sha TEXT,
                branch TEXT,
                dirty_files INTEGER NOT NULL DEFAULT 0,
                diff_stat TEXT,
                patch_gz BLOB,
                patch_raw_bytes INTEGER NOT NULL DEFAULT 0,
                patch_capped INTEGER NOT NULL DEFAULT 0,
                redactions_json TEXT,
                policy_hash TEXT NOT NULL DEFAULT ''
            );",
        )?;
        add_columns(&conn)?;
        Ok(Self { conn })
    }

    pub fn has_blob(&self, dest_key: &str, object_key: &str) -> Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM uploaded_blobs WHERE target = ?1 AND object_key = ?2", params![dest_key, object_key], |r| r.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    pub fn mark_blob_uploaded(&self, dest_key: &str, object_key: &str, sha256: &str, compressed_bytes: u64) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO uploaded_blobs (target, object_key, sha256, compressed_bytes, uploaded_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![dest_key, object_key, sha256, compressed_bytes as i64, now_ms()],
        )?;
        Ok(())
    }

    pub fn get_session(&self, session_key: &str, dest_key: &str) -> Result<Option<SessionRecord>> {
        self.conn
            .query_row(
                "SELECT session_key, target, project, revision, source_fp, outcome_fp, status, last_uploaded_at, last_error, attempts, retry_after, manifest_key, blobs_json, git_json, redaction_json, pr_json
                 FROM session_archives WHERE session_key = ?1 AND target = ?2",
                params![session_key, dest_key],
                |r| {
                    Ok(SessionRecord {
                        session_key: r.get(0)?,
                        target: r.get(1)?,
                        project: r.get(2)?,
                        revision: r.get::<_, i64>(3)? as u32,
                        source_fp: r.get(4)?,
                        outcome_fp: r.get(5)?,
                        status: r.get(6)?,
                        last_uploaded_at: r.get(7)?,
                        last_error: r.get(8)?,
                        attempts: r.get::<_, i64>(9)? as u32,
                        retry_after: r.get(10)?,
                        manifest_key: r.get(11)?,
                        blobs_json: r.get(12)?,
                        git_json: r.get(13)?,
                        redaction_json: r.get(14)?,
                        pr_json: r.get(15)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_success(
        &self,
        session_key: &str,
        dest_key: &str,
        project: &str,
        revision: u32,
        source_fp: &str,
        outcome_fp: &str,
        manifest_key: &str,
        blobs_json: &str,
        git_json: Option<&str>,
        redaction_json: Option<&str>,
        pr_json: Option<&str>,
        at_ms: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO session_archives (session_key, target, project, revision, source_fp, outcome_fp, status, last_uploaded_at, last_error, attempts, retry_after, manifest_key, blobs_json, git_json, redaction_json, pr_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'archived', ?7, NULL, 0, 0, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(session_key, target) DO UPDATE SET
               project = excluded.project,
               revision = excluded.revision,
               source_fp = excluded.source_fp,
               outcome_fp = excluded.outcome_fp,
               status = 'archived',
               last_uploaded_at = excluded.last_uploaded_at,
               last_error = NULL,
               attempts = 0,
               retry_after = 0,
               manifest_key = excluded.manifest_key,
               blobs_json = excluded.blobs_json,
               git_json = excluded.git_json,
               redaction_json = excluded.redaction_json,
               pr_json = excluded.pr_json",
            params![session_key, dest_key, project, revision as i64, source_fp, outcome_fp, at_ms, manifest_key, blobs_json, git_json, redaction_json, pr_json],
        )?;
        Ok(())
    }

    pub fn record_quarantined(&self, session_key: &str, dest_key: &str, project: &str, source_fp: &str, reason: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO session_archives (session_key, target, project, revision, source_fp, outcome_fp, status, last_error, attempts, retry_after, blobs_json, git_json, redaction_json)
             VALUES (?1, ?2, ?3, 0, ?4, '', 'quarantined', ?5, 0, 0, NULL, NULL, NULL)
             ON CONFLICT(session_key, target) DO UPDATE SET
               project = excluded.project,
               source_fp = excluded.source_fp,
               status = 'quarantined',
               last_error = excluded.last_error,
               blobs_json = NULL,
               git_json = NULL,
               redaction_json = NULL",
            params![session_key, dest_key, project, source_fp, reason],
        )?;
        Ok(())
    }

    pub fn record_failure(&self, session_key: &str, dest_key: &str, project: &str, error: &str, now: i64) -> Result<()> {
        let prev = self.get_session(session_key, dest_key)?;
        let attempts = prev.as_ref().map_or(1, |r| r.attempts.saturating_add(1));
        // Exponential backoff: 1m, 2m, 4m, 8m, capped at 30m.
        let delay_ms = (60_000i64 << (attempts.saturating_sub(1).min(5))).min(30 * 60_000);
        let retry_after = now.saturating_add(delay_ms);
        self.conn.execute(
            "INSERT INTO session_archives (session_key, target, project, revision, source_fp, outcome_fp, status, last_error, attempts, retry_after)
             VALUES (?1, ?2, ?3, 0, '', '', 'failed', ?4, ?5, ?6)
             ON CONFLICT(session_key, target) DO UPDATE SET
               project = excluded.project,
               status = 'failed',
               last_error = excluded.last_error,
               attempts = excluded.attempts,
               retry_after = excluded.retry_after",
            params![session_key, dest_key, project, error, attempts as i64, retry_after],
        )?;
        Ok(())
    }

    pub fn has_start(&self, session_key: &str) -> Result<bool> {
        let found: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM session_starts WHERE session_key = ?1", [session_key], |r| r.get(0))
            .optional()?;
        Ok(found.is_some())
    }

    pub fn save_start_if_absent(&self, session_key: &str, start: &StoredStartGit) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO session_starts
             (session_key, captured_at, remote_anchor_sha, head_sha, branch, dirty_files, diff_stat, patch_gz, patch_raw_bytes, patch_capped, redactions_json, policy_hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                session_key,
                start.captured_at,
                start.remote_anchor_sha,
                start.head_sha,
                start.branch,
                start.dirty_files as i64,
                start.diff_stat,
                start.patch_gz,
                start.patch_raw_bytes as i64,
                if start.patch_capped { 1i64 } else { 0i64 },
                start.redactions_json,
                start.policy_hash,
            ],
        )?;
        Ok(())
    }

    pub fn get_start(&self, session_key: &str) -> Result<Option<StoredStartGit>> {
        self.conn
            .query_row(
                "SELECT captured_at, remote_anchor_sha, head_sha, branch, dirty_files, diff_stat, patch_gz, patch_raw_bytes, patch_capped, redactions_json, policy_hash
                 FROM session_starts WHERE session_key = ?1",
                [session_key],
                |r| {
                    Ok(StoredStartGit {
                        captured_at: r.get(0)?,
                        remote_anchor_sha: r.get(1)?,
                        head_sha: r.get(2)?,
                        branch: r.get(3)?,
                        dirty_files: r.get::<_, i64>(4)? as u32,
                        diff_stat: r.get(5)?,
                        patch_gz: r.get(6)?,
                        patch_raw_bytes: r.get::<_, i64>(7)? as u64,
                        patch_capped: r.get::<_, i64>(8)? != 0,
                        redactions_json: r.get(9)?,
                        policy_hash: r.get(10)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn record_excluded(&self, session_key: &str, dest_key: &str, project: &str, source_fp: &str, scope_fp: &str, reason: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO session_archives (session_key, target, project, revision, source_fp, outcome_fp, status, last_error, attempts, retry_after, blobs_json, git_json, redaction_json)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, 'excluded', ?6, 0, 0, NULL, NULL, NULL)
             ON CONFLICT(session_key, target) DO UPDATE SET
               project = excluded.project,
               source_fp = excluded.source_fp,
               outcome_fp = excluded.outcome_fp,
               status = 'excluded',
               last_error = excluded.last_error,
               blobs_json = NULL,
               git_json = NULL,
               redaction_json = NULL",
            params![session_key, dest_key, project, source_fp, scope_fp, reason],
        )?;
        Ok(())
    }

    /// Returns `(failed_count, quarantined_count, latest_error)` for a destination key directly
    /// from the ledger, so notices persist across backoff windows and quarantined passes until
    /// every issue for the target actually clears.
    pub fn destination_issues(&self, dest_key: &str) -> Result<(u64, u64, Option<String>)> {
        let mut failed = 0u64;
        let mut quarantined = 0u64;
        let mut stmt = self.conn.prepare(
            "SELECT status, COUNT(*) FROM session_archives WHERE target = ?1 AND status IN ('failed', 'quarantined') GROUP BY status",
        )?;
        let rows = stmt.query_map([dest_key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64)))?;
        for row in rows.flatten() {
            match row.0.as_str() {
                "failed" => failed = row.1,
                "quarantined" => quarantined = row.1,
                _ => {}
            }
        }
        let latest = if failed > 0 || quarantined > 0 {
            self.conn
                .query_row(
                    "SELECT last_error FROM session_archives WHERE target = ?1 AND status IN ('failed', 'quarantined') AND last_error IS NOT NULL ORDER BY retry_after DESC LIMIT 1",
                    [dest_key],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
        } else {
            None
        };
        Ok((failed, quarantined, latest))
    }

    pub fn project_counts(&self, project: &str, dest_key: &str) -> Result<ProjectCounts> {
        let mut out = ProjectCounts::default();
        let mut stmt = self.conn.prepare(
            "SELECT status, COUNT(*), MAX(last_uploaded_at) FROM session_archives WHERE project = ?1 AND target = ?2 GROUP BY status",
        )?;
        let rows = stmt.query_map(params![project, dest_key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64, r.get::<_, Option<i64>>(2)?)))?;
        for row in rows.flatten() {
            match row.0.as_str() {
                "archived" => {
                    out.archived = row.1;
                    out.last_uploaded_at = row.2;
                }
                "quarantined" => out.quarantined = row.1,
                "failed" => out.failed = row.1,
                _ => {}
            }
        }
        out.last_error = self
            .conn
            .query_row(
                "SELECT last_error FROM session_archives WHERE project = ?1 AND target = ?2 AND last_error IS NOT NULL ORDER BY retry_after DESC LIMIT 1",
                params![project, dest_key],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_blobs_revisions_failures_and_start_git() {
        let dir = crate::fixtures::scratch("archive-store");
        let store = Store::open(&dir.join("archive.sqlite")).unwrap();
        assert!(!store.has_blob("r2|s3||b1|v1", "v1/project=a/blobs/abc.jsonl.gz").unwrap());
        store.mark_blob_uploaded("r2|s3||b1|v1", "v1/project=a/blobs/abc.jsonl.gz", "abc", 512).unwrap();
        assert!(store.has_blob("r2|s3||b1|v1", "v1/project=a/blobs/abc.jsonl.gz").unwrap());
        // Same object_key under a different destination bucket or project prefix must not collide.
        assert!(!store.has_blob("r2|s3||b2|v1", "v1/project=a/blobs/abc.jsonl.gz").unwrap());
        assert!(!store.has_blob("r2|s3||b1|v1", "v1/project=b/blobs/abc.jsonl.gz").unwrap());

        store.record_failure("claude:c:1", "r2|s3||b1|v1", "Codealong", "network down", 1_000).unwrap();
        let f = store.get_session("claude:c:1", "r2|s3||b1|v1").unwrap().unwrap();
        assert_eq!(f.attempts, 1);
        assert!(f.retry_after > 1_000);

        store.record_success("claude:c:1", "r2|s3||b1|v1", "Codealong", 1, "fp1", "out1", "snap/rev-0001.manifest.json", "[]", None, None, None, 5_000).unwrap();
        let ok = store.get_session("claude:c:1", "r2|s3||b1|v1").unwrap().unwrap();
        assert_eq!(ok.revision, 1);
        assert_eq!(ok.status, "archived");
        assert_eq!(ok.attempts, 0);

        let start = StoredStartGit {
            captured_at: 900,
            remote_anchor_sha: Some("deadbeef".into()),
            head_sha: Some("cafebabe".into()),
            branch: Some("feat".into()),
            dirty_files: 1,
            diff_stat: Some("1 file changed".into()),
            patch_gz: Some(vec![1, 2, 3]),
            patch_raw_bytes: 10,
            patch_capped: false,
            redactions_json: None,
            policy_hash: "p1".into(),
        };
        store.save_start_if_absent("claude:c:1", &start).unwrap();
        assert_eq!(store.get_start("claude:c:1").unwrap(), Some(start));
        let counts = store.project_counts("Codealong", "r2|s3||b1|v1").unwrap();
        assert_eq!(counts.archived, 1);
        assert_eq!(counts.failed, 0);
    }

    #[test]
    fn upgrades_older_schema_without_losing_uploaded_blobs() {
        let dir = crate::fixtures::scratch("archive-store-upgrade");
        let path = dir.join("archive.sqlite");
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(
            "CREATE TABLE uploaded_blobs (
                target TEXT NOT NULL,
                object_key TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                compressed_bytes INTEGER NOT NULL,
                uploaded_at INTEGER NOT NULL,
                PRIMARY KEY (target, object_key)
            );
            CREATE TABLE session_archives (
                session_key TEXT NOT NULL,
                target TEXT NOT NULL,
                project TEXT NOT NULL,
                revision INTEGER NOT NULL DEFAULT 0,
                source_fp TEXT NOT NULL DEFAULT '',
                outcome_fp TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL DEFAULT 'pending',
                last_uploaded_at INTEGER,
                last_error TEXT,
                attempts INTEGER NOT NULL DEFAULT 0,
                retry_after INTEGER NOT NULL DEFAULT 0,
                manifest_key TEXT,
                blobs_json TEXT,
                git_json TEXT,
                PRIMARY KEY (session_key, target)
            );
            CREATE TABLE session_starts (
                session_key TEXT PRIMARY KEY,
                captured_at INTEGER NOT NULL,
                remote_anchor_sha TEXT,
                head_sha TEXT,
                branch TEXT,
                dirty_files INTEGER NOT NULL DEFAULT 0,
                diff_stat TEXT,
                patch_gz BLOB,
                patch_raw_bytes INTEGER NOT NULL DEFAULT 0,
                patch_capped INTEGER NOT NULL DEFAULT 0,
                redactions_json TEXT
            );",
        )
        .unwrap();
        raw.execute(
            "INSERT INTO uploaded_blobs (target, object_key, sha256, compressed_bytes, uploaded_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params!["r2|s3||b1|v1", "v1/project=a/blobs/old.jsonl.gz", "oldsha", 123i64, 1_000i64],
        )
        .unwrap();
        drop(raw);

        let store = Store::open(&path).unwrap();
        assert!(store.has_blob("r2|s3||b1|v1", "v1/project=a/blobs/old.jsonl.gz").unwrap());
        store
            .record_success(
                "claude:c:1",
                "r2|s3||b1|v1",
                "Codealong",
                1,
                "fp1",
                "out1",
                "snap/rev-0001.manifest.json",
                "[]",
                None,
                Some("{\"totalRedactions\":2}"),
                Some("{\"number\":42}"),
                5_000,
            )
            .unwrap();
        let rec = store.get_session("claude:c:1", "r2|s3||b1|v1").unwrap().unwrap();
        assert_eq!(rec.redaction_json.as_deref(), Some("{\"totalRedactions\":2}"));
        assert_eq!(rec.pr_json.as_deref(), Some("{\"number\":42}"));

        let start = StoredStartGit {
            captured_at: 900,
            remote_anchor_sha: None,
            head_sha: Some("abc".into()),
            branch: Some("main".into()),
            dirty_files: 0,
            diff_stat: None,
            patch_gz: None,
            patch_raw_bytes: 0,
            patch_capped: false,
            redactions_json: None,
            policy_hash: "p2".into(),
        };
        store.save_start_if_absent("claude:c:1", &start).unwrap();
        assert_eq!(store.get_start("claude:c:1").unwrap(), Some(start));
    }
}
