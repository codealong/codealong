//! Session-scoped raw transcript extraction for archiving (`transcript_archive/`).
//!
//! Each harness stores sessions differently: Claude Code and Codex use per-session JSONL files
//! (with sidecar subagent trees), Antigravity uses per-session JSONL alongside a shared summary
//! database, and OpenCode and Cursor App keep every project's sessions inside one shared SQLite
//! database. Implementing `Export` per harness guarantees that archiving one project never leaks
//! records from another project or copies shared databases wholesale.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use super::Base;
use crate::config::AccountCfg;
use crate::model::Session;
use crate::util::mtime_ms;

/// One session-scoped raw file extracted from a harness for archiving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedBlob {
    /// Logical path inside the session's archive bundle (e.g. `"raw/main.jsonl"`,
    /// `"raw/subagents/agent-1.jsonl"`, `"raw/opencode.jsonl"`).
    pub logical_path: String,
    /// Kind tag recorded in `manifest.json` (`"transcript"`, `"subagent"`, `"subagent_meta"`, `"metadata"`).
    pub kind: &'static str,
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

/// Session-scoped raw transcript export.
pub trait Export: Base {
    /// Fast metadata fingerprint for change detection (file sizes/mtimes or DB sequence numbers)
    /// so unchanged sessions are skipped without reading full transcript payloads. `None` when
    /// the harness has no local record for `session`.
    fn export_fingerprint(&self, _account: &AccountCfg, _session: &Session) -> Option<String> {
        None
    }

    /// Reads all raw record blobs belonging strictly to `session` (and its own subagents), never
    /// including other sessions or shared databases.
    fn export_raw(&self, _account: &AccountCfg, _session: &Session) -> Result<Vec<ExportedBlob>> {
        Ok(Vec::new())
    }
}

/// Computes a deterministic SHA-256 fingerprint from the sorted paths' names, byte sizes, and
/// modification timestamps. Returns `None` if none of `paths` exist as regular files.
pub fn files_fingerprint(paths: &[PathBuf]) -> Option<String> {
    let mut entries: Vec<(String, u64, i64)> = paths
        .iter()
        .filter_map(|p| {
            let meta = std::fs::metadata(p).ok()?;
            if !meta.is_file() {
                return None;
            }
            let name = p.file_name()?.to_string_lossy().into_owned();
            Some((name, meta.len(), mtime_ms(p).unwrap_or(0)))
        })
        .collect();
    if entries.is_empty() {
        return None;
    }
    entries.sort();
    let mut h = Sha256::new();
    for (name, len, mtime) in entries {
        h.update(name.as_bytes());
        h.update(b"\0");
        h.update(len.to_le_bytes());
        h.update(mtime.to_le_bytes());
    }
    Some(data_encoding::HEXLOWER.encode(&h.finalize()))
}

/// Reads `path` from disk into an `ExportedBlob`.
pub fn read_file_blob(path: &Path, logical_path: String, kind: &'static str, content_type: &'static str) -> Result<ExportedBlob> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(ExportedBlob { logical_path, kind, content_type, bytes })
}
