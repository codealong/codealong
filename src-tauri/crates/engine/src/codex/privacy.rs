//! Local privacy settings for a Codex account (`<CODEX_HOME>/config.toml`):
//!
//! - `[analytics] enabled = false` (`PrivacyLevel::Private`): stops CLI `/codex/analytics-events/events`
//!   and Statsig metric logging AND gates Codex.app's desktop Datadog/CES telemetry and worker
//!   Sentry analytics (Codex.app otherwise launches `codex app-server --analytics-default-enabled`).
//!   Unlike Claude Code, turning analytics off in Codex does not disable feature flags.
//! - `[feedback] enabled = false` (`PrivacyLevel::Private`): disables `/feedback`, which otherwise
//!   uploads conversation threads and diagnostic logs to OpenAI's Sentry DSN.
//! - `check_for_update_on_startup = false` (`PrivacyLevel::Strict`): stops startup version checks.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Item, Table, Value};

use crate::config::{AccountCfg, PrivacyLevel};
use crate::training::{PrivacyCheck, State};
use crate::util::tilde;

pub fn paths(account: &AccountCfg) -> Vec<PathBuf> {
    vec![account.home_path().join("config.toml")]
}

pub fn read_local(account: &AccountCfg) -> Vec<PrivacyCheck> {
    read_local_at(&account.home_path().join("config.toml"))
}

pub fn fix_local(account: &AccountCfg, level: PrivacyLevel) -> Result<()> {
    fix_local_at(&account.home_path().join("config.toml"), level)
}

pub(crate) fn read_local_at(config: &Path) -> Vec<PrivacyCheck> {
    let label = tilde(config);
    let doc = match std::fs::read_to_string(config) {
        Ok(t) if t.trim().is_empty() => DocumentMut::new(),
        Ok(t) => match t.parse::<DocumentMut>() {
            Ok(d) => d,
            Err(e) => {
                return vec![PrivacyCheck::new("codex-settings", "Local settings", PrivacyLevel::Private, State::Unknown, format!("{label} doesn't parse as TOML: {e}.")).local()];
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DocumentMut::new(),
        Err(e) => {
            return vec![PrivacyCheck::new("codex-settings", "Local settings", PrivacyLevel::Private, State::Unknown, format!("Couldn't read {label}: {e}.")).local()];
        }
    };

    let table_false = |section: &str, key: &str| doc.get(section).and_then(Item::as_table_like).and_then(|t| t.get(key)).and_then(Item::as_bool) == Some(false);
    let analytics_off = table_false("analytics", "enabled");
    let feedback_off = table_false("feedback", "enabled");
    let update_off = doc.get("check_for_update_on_startup").and_then(Item::as_bool) == Some(false);

    let analytics = if analytics_off {
        PrivacyCheck::new(
            "analytics",
            "Usage analytics",
            PrivacyLevel::Private,
            State::Off,
            format!("[analytics] enabled = false in {label} (covers Codex CLI and Codex.app; Statsig feature flags still evaluate without sending metrics)."),
        )
        .local()
    } else {
        PrivacyCheck::new(
            "analytics",
            "Usage analytics",
            PrivacyLevel::Private,
            State::On,
            format!("Analytics is on by default in Codex CLI and Codex.app. Sets [analytics] enabled = false in {label}."),
        )
        .local()
        .fixable()
    };

    let feedback = if feedback_off {
        PrivacyCheck::new("feedback", "Feedback uploads", PrivacyLevel::Private, State::Off, format!("[feedback] enabled = false in {label}.")).local()
    } else {
        PrivacyCheck::new(
            "feedback",
            "Feedback uploads",
            PrivacyLevel::Private,
            State::On,
            format!("/feedback can upload conversation logs to OpenAI's Sentry. Sets [feedback] enabled = false in {label}."),
        )
        .local()
        .fixable()
    };

    let updates = if update_off {
        PrivacyCheck::new("update-check", "Startup update checks", PrivacyLevel::Strict, State::Off, format!("check_for_update_on_startup = false in {label}.")).local()
    } else {
        PrivacyCheck::new(
            "update-check",
            "Startup update checks",
            PrivacyLevel::Strict,
            State::On,
            format!("Codex checks for updates on launch. Sets check_for_update_on_startup = false in {label}."),
        )
        .local()
        .fixable()
    };

    vec![analytics, feedback, updates]
}

pub(crate) fn fix_local_at(config: &Path, level: PrivacyLevel) -> Result<()> {
    if level < PrivacyLevel::Private {
        return Ok(());
    }
    if let Some(parent) = config.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("making {}", tilde(parent)))?;
    }
    super::trust::edit_config_toml(config, |text| with_privacy(text, level)).with_context(|| format!("updating {}", tilde(config)))?;
    Ok(())
}

fn with_privacy(text: &str, level: PrivacyLevel) -> Result<Option<String>> {
    let mut doc: DocumentMut = text.parse()?;
    let mut changed = false;

    if level >= PrivacyLevel::Private {
        changed |= set_section_bool_false(&mut doc, "analytics", "enabled")?;
        changed |= set_section_bool_false(&mut doc, "feedback", "enabled")?;
    }
    if level >= PrivacyLevel::Strict && doc.get("check_for_update_on_startup").and_then(Item::as_bool) != Some(false) {
        doc.insert("check_for_update_on_startup", Item::Value(Value::from(false)));
        changed = true;
    }

    if !changed {
        return Ok(None);
    }
    Ok(Some(doc.to_string()))
}

fn set_section_bool_false(doc: &mut DocumentMut, section: &str, key: &str) -> Result<bool> {
    if doc.get(section).and_then(Item::as_table_like).and_then(|t| t.get(key)).and_then(Item::as_bool) == Some(false) {
        return Ok(false);
    }
    let entry = doc.entry(section).or_insert_with(|| Item::Table(Table::new()));
    let Some(tbl) = entry.as_table_like_mut() else {
        anyhow::bail!("`{section}` in config.toml isn't a table");
    };
    tbl.insert(key, Item::Value(Value::from(false)));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_fixes_codex_config_toml_preserving_comments_and_other_tables() {
        let dir = crate::fixtures::scratch("codex-privacy");
        let cfg = dir.join("config.toml");
        let before = "# my codex config\nmodel = \"gpt-5.4\"\n\n[projects.\"/tmp/app\"]\ntrust_level = \"trusted\"\n";
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&cfg, before).unwrap();

        let checks = read_local_at(&cfg);
        assert_eq!(checks.len(), 3);
        assert!(checks[0].fails_at(PrivacyLevel::Private));
        assert!(checks[1].fails_at(PrivacyLevel::Private));
        assert!(!checks[2].fails_at(PrivacyLevel::Private));
        assert!(checks[2].fails_at(PrivacyLevel::Strict));

        // Fixing at Private sets analytics & feedback false without touching check_for_update_on_startup.
        fix_local_at(&cfg, PrivacyLevel::Private).unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("# my codex config"));
        assert!(text.contains("trust_level = \"trusted\""));
        let after = read_local_at(&cfg);
        assert_eq!((after[0].state, after[1].state, after[2].state), (State::Off, State::Off, State::On));

        // Fixing at Strict also disables startup update checks.
        fix_local_at(&cfg, PrivacyLevel::Strict).unwrap();
        let strict = read_local_at(&cfg);
        assert_eq!((strict[0].state, strict[1].state, strict[2].state), (State::Off, State::Off, State::Off));

        // Fixing at Private again never weakens check_for_update_on_startup = false.
        fix_local_at(&cfg, PrivacyLevel::Private).unwrap();
        assert_eq!(read_local_at(&cfg)[2].state, State::Off);

        // Corrupt TOML fails without overwriting.
        std::fs::write(&cfg, "[broken").unwrap();
        assert_eq!(read_local_at(&cfg)[0].state, State::Unknown);
        assert!(fix_local_at(&cfg, PrivacyLevel::Private).is_err());
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "[broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
