//! What Claude Code keeps of one session in its account's folder, by the session's id, and
//! deleting it for Delete (`Adapter::delete`), as Claude Code's own cleanup deletes it once
//! `cleanupPeriodDays` have passed: the transcript (`projects/<folder>/<id>.jsonl`, under the
//! folder of each place it ran), the subagents' logs and saved tool output beside it (`<id>/`),
//! and what's kept for `/rewind` and its shell (`file-history/<id>`, `session-env/<id>`), as this
//! Mac's 2.1 folders hold them (2026-12-16). Not `history.jsonl`, Claude Code's prompt history
//! across sessions, which it appends to as it runs and which isn't another program's to rewrite;
//! nor a background job's record (`jobs/<job>`), which the sweep drops with `claude rm` once its
//! session is no longer listed (job_sweep.rs).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use super::ClaudeCode;

/// The folders under an account's that hold what's kept by a session's id, besides its
/// transcript's.
const KEPT_BY_ID: [&str; 2] = ["file-history", "session-env"];

/// Deletes what `home` (an account's Claude Code folder) keeps of the session `id`: the paths
/// that went. An error for an id that isn't one, which could name another folder.
pub fn delete_files(home: &Path, id: &str) -> Result<Vec<PathBuf>> {
    if id.is_empty() || id.starts_with('.') || id.contains(['/', '\\']) {
        bail!("“{id}” isn't a Claude Code session's id.");
    }
    let projects: Vec<PathBuf> = std::fs::read_dir(home.join("projects")).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    let mut gone = Vec::new();
    for place in projects {
        for path in [place.join(format!("{id}.jsonl")), place.join(id)] {
            if remove(&path)? {
                gone.push(path);
            }
        }
    }
    for kept in KEPT_BY_ID {
        let path = home.join(kept).join(id);
        if remove(&path)? {
            gone.push(path);
        }
    }
    Ok(gone)
}

/// Removes a file or a folder with all it holds: whether there was one.
fn remove(path: &Path) -> Result<bool> {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return Ok(false) };
    let removed = if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    removed.with_context(|| format!("Couldn't delete {}", path.display()))?;
    Ok(true)
}

impl crate::harness::Archiving for ClaudeCode {
    fn retention(&self) -> Option<&dyn crate::harness::Retention> {
        Some(self)
    }

    fn deletes(&self) -> bool {
        true
    }

    /// Deletes what Claude Code keeps of it (delete.rs), as its own cleanup would. Not a session
    /// of the Claude app, which keeps its sessions itself.
    fn delete(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> anyhow::Result<String> {
        if s.surface == crate::model::Surface::App {
            anyhow::bail!("“{}” is the Claude app's, which keeps no way for another program to delete it.", s.title);
        }
        if delete_files(&ctx.account.home_path(), &s.id)?.is_empty() {
            anyhow::bail!("Claude Code has no record of “{}” to delete.", s.title);
        }
        Ok("Claude Code's record of it is deleted.".into())
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::scratch;

    #[test]
    fn a_session_goes_with_everything_kept_by_its_id_and_nothing_else() {
        let home = scratch("claude-delete");
        let write = |rel: &str| {
            let p = home.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "{}").unwrap();
        };
        let id = "cc19bce8-6e19-49cf-9c4f-7727480e01c5";
        for rel in [
            format!("projects/-Users-me-app/{id}.jsonl"),
            format!("projects/-Users-me-app/{id}/subagents/agent-a1.jsonl"),
            format!("projects/-Users-me-app-fix/{id}.jsonl"),
            format!("file-history/{id}/abc@v1"),
            format!("session-env/{id}/hook-1.sh"),
            // Another session's, and what isn't kept by id.
            "projects/-Users-me-app/other.jsonl".to_string(),
            "file-history/other/abc@v1".to_string(),
            "history.jsonl".to_string(),
        ] {
            write(&rel);
        }
        let gone = delete_files(&home, id).unwrap();
        assert_eq!(gone.len(), 5, "{gone:?}");
        assert!(!home.join(format!("projects/-Users-me-app/{id}.jsonl")).exists());
        assert!(!home.join(format!("projects/-Users-me-app/{id}")).exists());
        assert!(!home.join(format!("file-history/{id}")).exists());
        for kept in ["projects/-Users-me-app/other.jsonl", "file-history/other/abc@v1", "history.jsonl"] {
            assert!(home.join(kept).exists(), "{kept} stays");
        }
        // Nothing left of it, nothing goes.
        assert!(delete_files(&home, id).unwrap().is_empty());
    }

    #[test]
    fn an_id_that_could_name_another_folder_is_refused() {
        let home = scratch("claude-delete-ids");
        std::fs::create_dir_all(home.join("file-history/x")).unwrap();
        for bad in ["", "..", "../file-history", "a/b", ".hidden"] {
            assert!(delete_files(&home, bad).is_err(), "{bad}");
        }
        assert!(home.join("file-history/x").exists());
    }
}
