//! Local privacy settings for OpenCode (`~/.config/opencode/{opencode.jsonc,opencode.json,config.json}`):
//!
//! - Session sharing (`share` / legacy `autoshare`): `"auto"` or `autoshare: true` automatically
//!   uploads every new session to `opencode.ai` (flagged even at `PrivacyLevel::NoTraining`);
//!   `"manual"` / unset allows `/share` (`PrivacyLevel::Private`); `"disabled"` turns sharing off.
//! - Update checks (`update` / legacy `autoupdate` / `OPENCODE_DISABLE_AUTOUPDATE`): `"disable"`
//!   stops startup update pings (`PrivacyLevel::Strict`).
//! - Verified on OpenCode 2.0.16: OpenCode sends no built-in third-party telemetry (no PostHog,
//!   Sentry, or Statsig); `experimental.openTelemetry` is opt-in and off by default.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::config::{AccountCfg, PrivacyLevel};
use crate::jsonedit::{parse_jsonc, set_jsonc_top_level};
use crate::training::{PrivacyCheck, ShellEnv, State};
use crate::util::{tilde, write_whole};

const FILES: [&str; 3] = ["config.json", "opencode.json", "opencode.jsonc"];
pub const ENV_NO_UPDATE: &str = "OPENCODE_DISABLE_AUTOUPDATE";

fn config_dir() -> PathBuf {
    crate::util::home().join(".config/opencode")
}

pub fn paths(_account: &AccountCfg) -> Vec<PathBuf> {
    let dir = config_dir();
    FILES.iter().map(|f| dir.join(f)).collect()
}

pub fn read_local(_account: &AccountCfg, shell: &ShellEnv) -> Vec<PrivacyCheck> {
    read_local_in(&config_dir(), |name| shell.get(name).cloned())
}

pub fn fix_local(_account: &AccountCfg, level: PrivacyLevel) -> Result<()> {
    fix_local_in(&config_dir(), level)
}

fn active_file(dir: &Path) -> PathBuf {
    ["opencode.jsonc", "opencode.json", "config.json"]
        .into_iter()
        .map(|f| dir.join(f))
        .find(|p| p.is_file())
        .unwrap_or_else(|| dir.join("opencode.json"))
}

fn truthy(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "1" | "true")
}

pub(crate) fn read_local_in(dir: &Path, shell: impl Fn(&str) -> Option<String>) -> Vec<PrivacyCheck> {
    let target = active_file(dir);
    let label = tilde(&target);
    let mut share: Option<String> = None;
    let mut autoshare = false;
    let mut update_disabled = false;

    for file in FILES.iter().map(|f| dir.join(f)).filter(|p| p.is_file()) {
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) => {
                return vec![PrivacyCheck::new("opencode-settings", "Local settings", PrivacyLevel::Private, State::Unknown, format!("Couldn't read {}: {e}.", tilde(&file))).local()];
            }
        };
        if text.trim().is_empty() {
            continue;
        }
        let v = match parse_jsonc(&text) {
            Ok(v) => v,
            Err(e) => {
                return vec![PrivacyCheck::new("opencode-settings", "Local settings", PrivacyLevel::Private, State::Unknown, format!("{} doesn't parse as JSON: {e}.", tilde(&file))).local()];
            }
        };
        if let Some(s) = v.get("share").and_then(Value::as_str) {
            share = Some(s.trim().to_string());
        }
        if let Some(a) = v.get("autoshare").and_then(Value::as_bool) {
            autoshare = a;
        }
        if let Some(u) = v.get("update").and_then(Value::as_str) {
            update_disabled = u.trim() == "disable";
        } else if let Some(u) = v.get("autoupdate") {
            update_disabled = u == &Value::Bool(false);
        }
    }

    let share_check = match share.as_deref() {
        Some("auto") => PrivacyCheck::new(
            "sharing",
            "Session sharing",
            PrivacyLevel::NoTraining,
            State::On,
            format!("share is \"auto\" in {label}: every new session is uploaded to opencode.ai automatically."),
        )
        .local()
        .fixable(),
        Some("disabled") if !autoshare => PrivacyCheck::new(
            "sharing",
            "Session sharing",
            PrivacyLevel::Private,
            State::Off,
            format!("Session sharing is disabled in {label}."),
        )
        .local(),
        _ if autoshare => PrivacyCheck::new(
            "sharing",
            "Session sharing",
            PrivacyLevel::NoTraining,
            State::On,
            format!("autoshare is true in {label}: every new session is uploaded to opencode.ai automatically."),
        )
        .local()
        .fixable(),
        _ => PrivacyCheck::new(
            "sharing",
            "Session sharing",
            PrivacyLevel::Private,
            State::On,
            format!("/share can publish sessions to opencode.ai. Sets \"share\": \"disabled\" in {label}."),
        )
        .local()
        .fixable(),
    };

    let env_off = shell(ENV_NO_UPDATE).as_deref().is_some_and(truthy);
    let update_check = if update_disabled || env_off {
        let where_off = if update_disabled { format!("Off in {label}.") } else { format!("Off via {ENV_NO_UPDATE} in your login shell.") };
        PrivacyCheck::new("update-check", "Update checks", PrivacyLevel::Strict, State::Off, where_off).local()
    } else {
        PrivacyCheck::new(
            "update-check",
            "Update checks",
            PrivacyLevel::Strict,
            State::On,
            format!("OpenCode checks for updates on launch. Sets \"update\": \"disable\" in {label}."),
        )
        .local()
        .fixable()
    };

    vec![share_check, update_check]
}

pub(crate) fn fix_local_in(dir: &Path, level: PrivacyLevel) -> Result<()> {
    if level == PrivacyLevel::Off {
        return Ok(());
    }
    let existing: Vec<PathBuf> = FILES.iter().map(|f| dir.join(f)).filter(|p| p.is_file()).collect();
    if existing.is_empty() && level < PrivacyLevel::Private {
        return Ok(());
    }
    // Check effective sharing across merged config files so at `NoTraining` we only stop
    // automatic sharing (`"manual"` instead of `"disabled"`, and never weakening `"disabled"`).
    let mut effective_share: Option<String> = None;
    let mut has_autoshare = false;
    for p in &existing {
        if let Some(v) = std::fs::read_to_string(p).ok().and_then(|t| parse_jsonc(&t).ok()) {
            if let Some(s) = v.get("share").and_then(Value::as_str) {
                effective_share = Some(s.trim().to_string());
            }
            if v.get("autoshare").and_then(Value::as_bool) == Some(true) {
                has_autoshare = true;
            }
        }
    }
    let has_auto_share = effective_share.as_deref() == Some("auto") || has_autoshare;
    let fix_share = level >= PrivacyLevel::Private || has_auto_share;
    let fix_update = level >= PrivacyLevel::Strict;
    if !fix_share && !fix_update {
        return Ok(());
    }
    // Clear autoshare: true in any earlier merged file so it can't leak through.
    for p in &existing {
        let text = std::fs::read_to_string(p).with_context(|| format!("reading {}", tilde(p)))?;
        if text.trim().is_empty() {
            continue;
        }
        let v = parse_jsonc(&text).with_context(|| format!("parsing {}", tilde(p)))?;
        if fix_share && v.get("autoshare").and_then(Value::as_bool) == Some(true) {
            let next = set_jsonc_top_level(&text, "autoshare", "false").with_context(|| format!("updating {}", tilde(p)))?;
            write_whole(p, &next).with_context(|| format!("writing {}", tilde(p)))?;
        }
    }
    let target = active_file(dir);
    let text = match std::fs::read_to_string(&target) {
        Ok(t) if !t.trim().is_empty() => t,
        Ok(_) => "{\n}\n".to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{\n}\n".to_string(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", tilde(&target))),
    };
    let mut next = text.clone();
    if level >= PrivacyLevel::Private {
        next = set_jsonc_top_level(&next, "share", "\"disabled\"").with_context(|| format!("updating {}", tilde(&target)))?;
    } else if has_auto_share && effective_share.as_deref() != Some("disabled") {
        next = set_jsonc_top_level(&next, "share", "\"manual\"").with_context(|| format!("updating {}", tilde(&target)))?;
    }
    if fix_update {
        next = set_jsonc_top_level(&next, "update", "\"disable\"").with_context(|| format!("updating {}", tilde(&target)))?;
    }
    if next != text {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("making {}", tilde(parent)))?;
        }
        write_whole(&target, &next).with_context(|| format!("writing {}", tilde(&target)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_auto_sharing_at_no_training_and_manual_sharing_at_private() {
        let dir = crate::fixtures::scratch("opencode-privacy");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("opencode.jsonc");

        // Fresh dir: manual sharing (fails Private, not NoTraining) and update checks (fails Strict).
        let fresh = read_local_in(&dir, |_| None);
        assert_eq!(fresh[0].id, "sharing");
        assert_eq!(fresh[0].level, PrivacyLevel::Private);
        assert!(fresh[0].fails_at(PrivacyLevel::Private));
        assert!(!fresh[0].fails_at(PrivacyLevel::NoTraining));
        assert!(fresh[1].fails_at(PrivacyLevel::Strict));
        assert!(!fresh[1].fails_at(PrivacyLevel::Private));

        // autoshare: true escalates sharing to NoTraining!
        std::fs::write(&file, "{\n  // OpenCode config\n  \"autoshare\": true,\n}\n").unwrap();
        let auto = read_local_in(&dir, |_| None);
        assert_eq!(auto[0].level, PrivacyLevel::NoTraining);
        assert!(auto[0].fails_at(PrivacyLevel::NoTraining));

        // Fixing at Private clears autoshare, sets share: "disabled", preserves comments.
        fix_local_in(&dir, PrivacyLevel::Private).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("// OpenCode config"));
        let after = read_local_in(&dir, |_| None);
        assert_eq!(after[0].state, State::Off);
        assert_eq!(after[1].state, State::On);

        // Fixing at Strict also disables update checks.
        fix_local_in(&dir, PrivacyLevel::Strict).unwrap();
        let strict = read_local_in(&dir, |_| None);
        assert_eq!(strict[0].state, State::Off);
        assert_eq!(strict[1].state, State::Off);

        // Fixing at NoTraining turns off auto-sharing ("manual") without disabling manual /share.
        std::fs::write(&file, "{\n  \"share\": \"auto\"\n}\n").unwrap();
        fix_local_in(&dir, PrivacyLevel::NoTraining).unwrap();
        let v = parse_jsonc(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["share"], "manual");
        let after_nt = read_local_in(&dir, |_| None);
        assert!(!after_nt[0].fails_at(PrivacyLevel::NoTraining));
        assert!(after_nt[0].fails_at(PrivacyLevel::Private));

        // Fixing at NoTraining when share is already "disabled" (with legacy autoshare: true)
        // clears autoshare without weakening "disabled" to "manual".
        std::fs::write(&file, "{\n  \"share\": \"disabled\",\n  \"autoshare\": true\n}\n").unwrap();
        fix_local_in(&dir, PrivacyLevel::NoTraining).unwrap();
        let kept = parse_jsonc(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(kept["share"], "disabled");
        assert_eq!(kept["autoshare"], false);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
