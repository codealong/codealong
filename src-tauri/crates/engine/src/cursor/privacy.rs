//! Local privacy settings for Cursor desktop: `User/settings.json`'s `telemetry.telemetryLevel`
//! (`"off"` stops VS Code/Cursor editor telemetry and crash reports with zero side effects).
//! Scoped to the default `~/.cursor` account when Cursor desktop's `User/` folder exists on disk;
//! CLI-only accounts (`CURSOR_CONFIG_DIR`) and machines without Cursor desktop skip this check.
//! `cursor-agent` itself has no local telemetry opt-out beyond cloud Privacy Mode.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::config::{AccountCfg, PrivacyLevel};
use crate::jsonedit::{parse_jsonc, set_jsonc_top_level};
use crate::training::{PrivacyCheck, State};
use crate::util::{tilde, write_whole};

const KEY: &str = "telemetry.telemetryLevel";

pub fn paths(account: &AccountCfg) -> Vec<PathBuf> {
    super::app_settings(&account.home_path()).into_iter().collect()
}

pub fn read_local(account: &AccountCfg) -> Vec<PrivacyCheck> {
    let Some(path) = super::app_settings(&account.home_path()) else {
        return Vec::new();
    };
    read_local_at(&path)
}

pub fn fix_local(account: &AccountCfg, level: PrivacyLevel) -> Result<()> {
    if level < PrivacyLevel::Private {
        return Ok(());
    }
    let Some(path) = super::app_settings(&account.home_path()) else {
        return Ok(());
    };
    if !desktop_present(&path) {
        return Ok(());
    }
    fix_local_at(&path)
}

fn desktop_present(settings_path: &Path) -> bool {
    settings_path.is_file() || settings_path.parent().is_some_and(Path::is_dir)
}

pub(crate) fn read_local_at(path: &Path) -> Vec<PrivacyCheck> {
    if !desktop_present(path) {
        return Vec::new();
    }
    let label = tilde(path);
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return vec![PrivacyCheck::new("desktop-telemetry", "Desktop telemetry & crash reports", PrivacyLevel::Private, State::Unknown, format!("Couldn't read {label}: {e}.")).local()];
        }
    };
    if text.trim().is_empty() {
        return vec![on_check(&label, "default (all)")];
    }
    let v = match parse_jsonc(&text) {
        Ok(v) => v,
        Err(e) => {
            return vec![PrivacyCheck::new("desktop-telemetry", "Desktop telemetry & crash reports", PrivacyLevel::Private, State::Unknown, format!("{label} doesn't parse as JSON: {e}.")).local()];
        }
    };
    match v.get(KEY).and_then(Value::as_str).map(str::trim) {
        Some("off") => vec![PrivacyCheck::new(
            "desktop-telemetry",
            "Desktop telemetry & crash reports",
            PrivacyLevel::Private,
            State::Off,
            format!("Cursor desktop's {KEY} is off in {label}. Note: cursor-agent CLI has no separate opt-out beyond Privacy Mode."),
        )
        .local()],
        Some(other) => vec![on_check(&label, other)],
        None => vec![on_check(&label, "default (all)")],
    }
}

fn on_check(label: &str, current: &str) -> PrivacyCheck {
    PrivacyCheck::new(
        "desktop-telemetry",
        "Desktop telemetry & crash reports",
        PrivacyLevel::Private,
        State::On,
        format!("Cursor desktop's {KEY} is {current} in {label}: sends editor usage telemetry and crash reports."),
    )
    .local()
    .fixable()
}

pub(crate) fn fix_local_at(path: &Path) -> Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) if !t.trim().is_empty() => t,
        Ok(_) => "{\n}\n".to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{\n}\n".to_string(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", tilde(path))),
    };
    let next = set_jsonc_top_level(&text, KEY, "\"off\"").with_context(|| format!("updating {}", tilde(path)))?;
    if next != text {
        write_whole(path, &next).with_context(|| format!("writing {}", tilde(path)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_when_cursor_desktop_is_absent_and_edits_jsonc_preserving_comments() {
        let dir = crate::fixtures::scratch("cursor-privacy");
        let missing = dir.join("User/settings.json");
        assert!(read_local_at(&missing).is_empty());

        std::fs::create_dir_all(missing.parent().unwrap()).unwrap();
        let unset = read_local_at(&missing);
        assert_eq!(unset.len(), 1);
        assert_eq!(unset[0].state, State::On);
        assert!(unset[0].can_fix);

        let jsonc = "{\n  // Cursor editor preferences\n  \"editor.tabSize\": 2,\n  \"telemetry.telemetryLevel\": \"all\", // default\n}\n";
        std::fs::write(&missing, jsonc).unwrap();
        assert_eq!(read_local_at(&missing)[0].state, State::On);

        fix_local_at(&missing).unwrap();
        let after_text = std::fs::read_to_string(&missing).unwrap();
        assert!(after_text.contains("// Cursor editor preferences"));
        assert!(after_text.contains("// default"));
        assert_eq!(read_local_at(&missing)[0].state, State::Off);

        // Invalid JSONC is never overwritten.
        std::fs::write(&missing, "{ bad json").unwrap();
        assert_eq!(read_local_at(&missing)[0].state, State::Unknown);
        assert!(fix_local_at(&missing).is_err());
        assert_eq!(std::fs::read_to_string(&missing).unwrap(), "{ bad json");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
