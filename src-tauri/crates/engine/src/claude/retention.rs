//! How long Claude Code keeps an account's conversations (`harness::Retention`): its own
//! `cleanupPeriodDays`, in the account's `settings.json`. A running Claude Code deletes what's
//! older by itself: transcripts with their subagents' logs and saved tool output, `/rewind`'s file
//! snapshots, plans, pastes and logs, never `history.jsonl` or its memory (the docs' "Cleaned up
//! automatically", and 2.1.358's code, 2026-12-30). 30 days when nothing says; 0 is refused
//! ("cleanupPeriodDays must be at least 1"). What it counts from isn't written down: on one Mac's
//! four accounts no terminal session's transcript was written to longer ago than that, so it's
//! taken for the file's last write. Sessions of the Claude app are exempt: the app keeps them for
//! good, or for its own `desktopSessionCleanupPeriodDays`.

use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::{Context, Result};

use super::ClaudeCode;
use crate::config::AccountCfg;
use crate::harness::{Itself, Past, Retention, Way};
use crate::jsonedit;
use crate::util::{tilde, write_whole};

const KEY: &str = "cleanupPeriodDays";
const DEFAULT_DAYS: u32 = 30;

/// How many of a transcript's first lines are looked through for where it was started.
const STARTED_WITHIN: usize = 40;

impl Retention for ClaudeCode {
    fn past(&self, account: &AccountCfg, before: i64) -> Result<Vec<Past>> {
        let all = super::transcript::transcript_files_sized(&account.home_path(), 0, &Default::default());
        let old = all.into_iter().filter(|(path, at, _)| *at < before && !in_the_app(path));
        Ok(old.filter_map(|(path, at, bytes)| Some(Past { id: path.file_stem()?.to_str()?.to_string(), at, bytes, held: None })).collect())
    }

    fn way(&self) -> Way<'_> {
        Way::Itself(self)
    }
}

/// Whether the transcript at `path` is of a session the Claude app started, which Claude Code's
/// cleanup leaves alone.
fn in_the_app(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return false };
    BufReader::new(file).lines().take(STARTED_WITHIN).map_while(std::result::Result::ok).find_map(|l| {
        serde_json::from_str::<serde_json::Value>(&l).ok()?.get("entrypoint")?.as_str().map(|e| e == "claude-desktop")
    }).unwrap_or(false)
}

impl Itself for ClaudeCode {
    fn days_set(&self, account: &AccountCfg) -> Result<Option<u32>> {
        days_in(&account.home_path().join("settings.json"))
    }

    fn default_days(&self) -> u32 {
        DEFAULT_DAYS
    }

    fn set_days(&self, account: &AccountCfg, days: Option<u32>) -> Result<()> {
        set_days_in(&account.home_path().join("settings.json"), days)
    }
}

fn days_in(path: &Path) -> Result<Option<u32>> {
    let Some(text) = crate::store::text(path)?.filter(|t| !t.trim().is_empty()) else { return Ok(None) };
    let settings = jsonedit::parse_jsonc(&text).with_context(|| format!("reading {}", tilde(path)))?;
    Ok(settings.get(KEY).and_then(serde_json::Value::as_u64).and_then(|d| u32::try_from(d).ok()))
}

/// Writes the setting, everything else in the file as it was. Its default is written out rather
/// than the line taken out, which says the same.
fn set_days_in(path: &Path, days: Option<u32>) -> Result<()> {
    // An account whose folder isn't there keeps nothing.
    if days_in(path)? == days || !path.parent().is_some_and(Path::is_dir) {
        return Ok(());
    }
    // Claude Code's own lock on the file, as privacy.rs `fix_local_in` takes it.
    let _lock = super::trust::StateLock::take(path).with_context(|| format!("locking {}", tilde(path)))?;
    let text = crate::store::text(path)?.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "{}\n".into());
    let next = jsonedit::set_jsonc_top_level(&text, KEY, &days.unwrap_or(DEFAULT_DAYS).to_string()).with_context(|| format!("updating {}", tilde(path)))?;
    write_whole(path, &next).with_context(|| format!("writing {}", tilde(path)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::scratch;

    #[test]
    fn its_days_are_written_with_the_rest_of_the_file_as_it_was() {
        let scratch = scratch("claude-keep-days");
        let home = scratch.join("account");
        let file = home.join("settings.json");
        assert_eq!(days_in(&file).unwrap(), None, "no file yet");
        set_days_in(&file, Some(90)).unwrap();
        assert!(!home.exists(), "an account folder that isn't there isn't made for it");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(&file, "{\n  // mine\n  \"model\": \"opus\"\n}\n").unwrap();
        set_days_in(&file, Some(90)).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("// mine") && text.contains("\"model\": \"opus\""), "{text}");
        assert_eq!(days_in(&file).unwrap(), Some(90));
        set_days_in(&file, None).unwrap();
        assert_eq!(days_in(&file).unwrap(), Some(DEFAULT_DAYS));
        // One that doesn't read is left alone.
        std::fs::write(&file, "{ not json").unwrap();
        assert!(set_days_in(&file, Some(30)).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not json");
    }

    #[test]
    fn a_session_of_the_claude_app_isnt_past_however_old() {
        let home = scratch("claude-keep-past");
        let dir = home.join("projects/-Users-me-app");
        std::fs::create_dir_all(&dir).unwrap();
        let line = |from: &str| format!("{{\"type\":\"mode\"}}\n{{\"type\":\"user\",\"entrypoint\":\"{from}\"}}\n");
        std::fs::write(dir.join("term.jsonl"), line("cli")).unwrap();
        std::fs::write(dir.join("desk.jsonl"), line("claude-desktop")).unwrap();
        let account: AccountCfg = toml::from_str(&format!("name = \"claude\"\nharness = \"claude\"\nhome = {:?}", home.to_string_lossy())).unwrap();
        let ids = |before: i64| ClaudeCode.past(&account, before).unwrap().into_iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(i64::MAX), ["term"]);
        assert!(ids(0).is_empty(), "active since");
    }
}
