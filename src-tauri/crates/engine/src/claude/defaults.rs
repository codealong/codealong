//! Default permission mode and default model for a Claude Code account (`<home>/settings.json`).
//!
//! Edits share `super::trust::StateLock` with `claude/privacy.rs`, `claude/held.rs`, and Claude
//! Code itself, and use `jsonedit::Node` so every untouched key and order stays as written.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::value::RawValue;
use serde_json::Value;

use crate::config::AccountCfg;
use crate::harness::DefaultModeInfo;
use crate::jsonedit::Node;
use crate::model::{DefaultModeOption, ModeKind};
use crate::util::{tilde, write_whole};

/// All default modes Claude Code accepts in `permissions.defaultMode`, in display order.
pub fn mode_options() -> Vec<DefaultModeOption> {
    let opt = |id: &str, kind: ModeKind, label: &str, detail: &str| DefaultModeOption {
        id: id.into(),
        kind,
        label: label.into(),
        detail: detail.into(),
        icon: None,
    };
    vec![
        opt("default", ModeKind::Asks, "Manual", "Asks before editing files or running commands"),
        opt("acceptEdits", ModeKind::Edits, "Accept edits", "Edits files without asking; asks before commands"),
        opt("plan", ModeKind::Plan, "Plan", "Plans without changing anything until you approve"),
        opt("auto", ModeKind::Auto, "Auto", "A classifier allows what looks safe"),
        opt("bypassPermissions", ModeKind::Skips, "Bypass", "Does everything without asking"),
        opt("dontAsk", ModeKind::Other, "Don’t Ask", "Does only what settings allow; refuses the rest"),
    ]
}

fn own_settings(account: &AccountCfg, home: &Path) -> PathBuf {
    crate::util::expand_in(&account.home, home).join("settings.json")
}

fn managed_settings(account: &AccountCfg, home: &Path) -> PathBuf {
    let dir = crate::util::expand_in(&account.home, home);
    let [_, _, _, managed] = super::mode::settings_files(&dir, &dir);
    managed
}

fn read_json_value(path: &Path) -> std::result::Result<Option<Value>, ()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<Value>(&text).map(Some).map_err(|_| ())
}

fn json_str<'a>(v: Option<&'a Value>, path: &str) -> Option<&'a str> {
    v.and_then(|v| v.pointer(path)).and_then(Value::as_str)
}

fn filtered_options(own: Option<&Value>, managed: Option<&Value>) -> Vec<DefaultModeOption> {
    let no_bypass = [own, managed].into_iter().any(|v| json_str(v, "/permissions/disableBypassPermissionsMode") == Some("disable"));
    let no_auto = [own, managed].into_iter().any(|v| json_str(v, "/disableAutoMode") == Some("disable") || json_str(v, "/permissions/disableAutoMode") == Some("disable"));
    mode_options()
        .into_iter()
        .filter(|m| (!no_bypass || m.id != "bypassPermissions") && (!no_auto || m.id != "auto"))
        .collect()
}

pub(super) fn read_mode(account: &AccountCfg, home: &Path) -> DefaultModeInfo {
    let own_path = own_settings(account, home);
    let managed_path = managed_settings(account, home);
    read_mode_in(&own_path, &managed_path)
}

pub(crate) fn read_mode_in(own_path: &Path, managed_path: &Path) -> DefaultModeInfo {
    let managed = read_json_value(managed_path).ok().flatten();
    let Ok(own) = read_json_value(own_path) else {
        return DefaultModeInfo { current: None, options: filtered_options(None, managed.as_ref()), source: Some(own_path.to_path_buf()), ..Default::default() };
    };
    let options = filtered_options(own.as_ref(), managed.as_ref());
    let raw = managed
        .as_ref()
        .and_then(|v| v.pointer("/permissions/defaultMode"))
        .and_then(Value::as_str)
        .or_else(|| own.as_ref().and_then(|v| v.pointer("/permissions/defaultMode")).and_then(Value::as_str));
    // When `permissions.defaultMode` is unset, Claude Code / claude-agent-acp starts in Auto when
    // offered and Manual otherwise (acp.md), so report `None` rather than falsely claiming Manual.
    let current = raw
        .map(super::mode::mode_id)
        .filter(|id| options.iter().any(|m| m.id == *id))
        .map(str::to_string);
    DefaultModeInfo { current, options, source: Some(own_path.to_path_buf()), ..Default::default() }
}

pub(super) fn set_mode(account: &AccountCfg, mode: &str) -> Result<PathBuf> {
    let home = crate::util::home();
    let own_path = own_settings(account, &home);
    let managed_path = managed_settings(account, &home);
    set_mode_in(&own_path, &managed_path, mode)?;
    Ok(own_path)
}

pub(crate) fn set_mode_in(own_path: &Path, managed_path: &Path, mode: &str) -> Result<()> {
    let mode = super::mode::mode_id(mode.trim());
    let managed = read_json_value(managed_path).ok().flatten();
    let own = read_json_value(own_path).ok().flatten();
    let allowed = filtered_options(own.as_ref(), managed.as_ref());
    if !allowed.iter().any(|m| m.id == mode) {
        bail!("{mode:?} isn’t an available default mode for this account.");
    }
    edit_settings_json(own_path, |top| {
        let perms = Node::object_in(top, "permissions")?;
        let raw = RawValue::from_string(serde_json::to_string(mode)?)?;
        match perms.iter_mut().rev().find(|(k, _)| k == "defaultMode") {
            Some((_, v)) => *v = Node::Raw(raw),
            None => perms.push(("defaultMode".to_string(), Node::Raw(raw))),
        }
        Ok(())
    })
}

pub(super) fn model_source(account: &AccountCfg) -> Option<PathBuf> {
    Some(account.home_path().join("settings.json"))
}

pub(super) fn set_model(account: &AccountCfg, model: Option<&str>) -> Result<PathBuf> {
    let own_path = account.home_path().join("settings.json");
    set_model_in(&own_path, model)?;
    Ok(own_path)
}

pub(crate) fn set_model_in(own_path: &Path, model: Option<&str>) -> Result<()> {
    let val = model.map(str::trim).filter(|m| !m.is_empty());
    if let Some(m) = val {
        if !crate::start::valid_model(m) {
            bail!("{m:?} isn’t a valid model name.");
        }
    }
    edit_settings_json(own_path, |top| {
        match val {
            Some(m) => {
                let raw = RawValue::from_string(serde_json::to_string(m)?)?;
                match top.iter_mut().rev().find(|(k, _)| k == "model") {
                    Some((_, v)) => *v = Node::Raw(raw),
                    None => top.push(("model".to_string(), Node::Raw(raw))),
                }
            }
            None => {
                top.retain(|(k, _)| k != "model");
            }
        }
        Ok(())
    })
}

pub(super) fn model_detail(model: &crate::start::ModelOption) -> Option<String> {
    let base = model.id.to_ascii_lowercase();
    (base == "haiku" || base.starts_with("haiku[") || base.contains("haiku")).then(|| "Takes no effort".to_string())
}

pub(super) fn watch_paths(account: &AccountCfg) -> Vec<PathBuf> {
    let home = account.home_path();
    let [own, _, _, managed] = super::mode::settings_files(&home, &home);
    vec![own, managed]
}

fn edit_settings_json(path: &Path, edit: impl FnOnce(&mut Vec<(String, Node)>) -> Result<()>) -> Result<()> {
    if let Some(parent) = path.parent() {
        crate::os::files::dir_mode(std::fs::DirBuilder::new().recursive(true), 0o700)
            .create(parent)
            .with_context(|| format!("making {}", tilde(parent)))?;
    }
    let _lock = super::trust::StateLock::take(path).with_context(|| format!("locking {}", tilde(path)))?;
    let text = match std::fs::read_to_string(path) {
        Ok(t) if !t.trim().is_empty() => t,
        Ok(_) => "{}\n".to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "{}\n".to_string(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", tilde(path))),
    };
    let mut top = Node::entries(&text).with_context(|| format!("{} doesn’t parse as JSON", tilde(path)))?;
    edit(&mut top)?;
    let mut out = serde_json::to_string_pretty(&Node::Object(top))?;
    if text.ends_with('\n') {
        out.push('\n');
    }
    write_whole(path, &out).with_context(|| format!("writing {}", tilde(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_mode_and_model_preserving_other_keys() {
        let dir = crate::fixtures::scratch("claude-defaults");
        let own = dir.join("settings.json");
        let managed = dir.join("managed-settings.json");

        // Missing file leaves defaultMode unset (`None`), so Manual can still be picked explicitly.
        let initial = read_mode_in(&own, &managed);
        assert_eq!(initial.current, None);
        assert_eq!(initial.options.len(), 6);

        // Explicitly setting Manual ("default") writes defaultMode and reads back as Some("default").
        set_mode_in(&own, &managed, "default").unwrap();
        assert_eq!(read_mode_in(&own, &managed).current.as_deref(), Some("default"));

        // Existing keys and order survive mode + model writes.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&own, "{\n  \"theme\": \"dark\",\n  \"permissions\": {\n    \"defaultMode\": \"bypassPermissions\",\n    \"deny\": [\"Bash(rm -rf /)\"]\n  }\n}\n").unwrap();
        assert_eq!(read_mode_in(&own, &managed).current.as_deref(), Some("bypassPermissions"));

        set_mode_in(&own, &managed, "auto").unwrap();
        assert_eq!(read_mode_in(&own, &managed).current.as_deref(), Some("auto"));
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&own).unwrap()).unwrap();
        assert_eq!(saved["theme"], "dark");
        assert_eq!(saved["permissions"]["deny"][0], "Bash(rm -rf /)");

        set_model_in(&own, Some("opus[1m]")).unwrap();
        let after_model: Value = serde_json::from_str(&std::fs::read_to_string(&own).unwrap()).unwrap();
        assert_eq!(after_model["model"], "opus[1m]");

        set_model_in(&own, None).unwrap();
        let cleared: Value = serde_json::from_str(&std::fs::read_to_string(&own).unwrap()).unwrap();
        assert!(cleared.get("model").is_none());

        // Managed disableBypassPermissionsMode hides and refuses bypassPermissions.
        std::fs::write(&managed, r#"{"permissions":{"disableBypassPermissionsMode":"disable"}}"#).unwrap();
        let restricted = read_mode_in(&own, &managed);
        assert!(restricted.options.iter().all(|m| m.id != "bypassPermissions"));
        assert!(set_mode_in(&own, &managed, "bypassPermissions").is_err());

        // Unparseable settings.json is never overwritten.
        std::fs::write(&own, "{ broken").unwrap();
        assert_eq!(read_mode_in(&own, &managed).current, None);
        assert!(set_mode_in(&own, &managed, "auto").is_err());
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "{ broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
