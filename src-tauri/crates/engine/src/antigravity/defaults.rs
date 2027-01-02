//! Default permission mode and default model for an Antigravity account
//! (`~/.gemini/antigravity-cli/settings.json`).
//!
//! Shares `super::kept_mode::WRITES` with `kept_mode.rs` and `trust_folder`, and keeps
//! `toolPermission` and `agentMode` coherent so `agy acp` never silently ignores `auto` / `plan` /
//! `accept-edits` while `toolPermission` is `always-proceed` or `strict` (`antigravity/acp.rs`).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::value::RawValue;
use serde_json::Value;

use crate::config::AccountCfg;
use crate::harness::{DefaultModeInfo, Models as _};
use crate::jsonedit::Node;
use crate::model::{DefaultModeOption, ModeKind};
use crate::util::{tilde, write_whole};

/// All seven default modes Antigravity supports, strictest to most permissive.
pub fn mode_options() -> Vec<DefaultModeOption> {
    let opt = |id: &str, kind: ModeKind, label: &str, detail: &str, icon: Option<&str>| DefaultModeOption {
        id: id.into(),
        kind,
        label: label.into(),
        detail: detail.into(),
        icon: icon.map(str::to_string),
    };
    vec![
        opt("strict", ModeKind::Asks, "Strict", "Asks before reading, writing, commands or web", Some("lock")),
        opt("request-review", ModeKind::Asks, "Request review", "Asks before commands, writes, or reading outside workspace", None),
        opt("proceed-in-sandbox", ModeKind::Edits, "Sandbox", "Runs commands in its sandbox; asks before leaving it", Some("shield")),
        opt("accept-edits", ModeKind::Edits, "Accept edits", "Edits files without asking; asks before commands", None),
        opt("plan", ModeKind::Plan, "Plan", "Researches and plans without changing anything", None),
        opt("auto", ModeKind::Auto, "Auto", "Edits and safe commands go ahead", None),
        opt("always-proceed", ModeKind::Skips, "Always proceed", "Runs commands and edits files without asking", None),
    ]
}

fn settings_file(home: &Path) -> PathBuf {
    super::cli_settings(home)
        .or_else(|| super::folders(home).into_iter().find(|f| f.cli).map(|f| f.path.join("settings.json")))
        .unwrap_or_else(|| home.join("settings.json"))
}

pub(super) fn read_mode(account: &AccountCfg, home: &Path) -> DefaultModeInfo {
    let dir = crate::util::expand_in(&account.home, home);
    let path = settings_file(&dir);
    read_mode_at(&path)
}

pub(crate) fn read_mode_at(path: &Path) -> DefaultModeInfo {
    let options = mode_options();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return DefaultModeInfo { current: Some("request-review".into()), options, source: Some(path.to_path_buf()), ..Default::default() };
        }
        Err(_) => return DefaultModeInfo { current: None, options, source: Some(path.to_path_buf()), ..Default::default() },
    };
    if text.trim().is_empty() {
        return DefaultModeInfo { current: Some("request-review".into()), options, source: Some(path.to_path_buf()), ..Default::default() };
    }
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return DefaultModeInfo { current: None, options, source: Some(path.to_path_buf()), ..Default::default() };
    };
    let agent = v.get("agentMode").and_then(Value::as_str).map(str::trim).filter(|m| !m.is_empty() && *m != "default");
    let perm = v.get("toolPermission").and_then(Value::as_str).map(str::trim);
    let current = match agent {
        Some(m @ ("accept-edits" | "plan" | "auto")) => m,
        _ => match perm {
            Some(p @ ("strict" | "request-review" | "proceed-in-sandbox" | "always-proceed")) => p,
            _ => "request-review",
        },
    };
    DefaultModeInfo { current: Some(current.into()), options, source: Some(path.to_path_buf()), ..Default::default() }
}

pub(super) fn set_mode(account: &AccountCfg, mode: &str) -> Result<PathBuf> {
    let path = settings_file(&account.home_path());
    set_mode_at(&path, mode)?;
    Ok(path)
}

pub(crate) fn set_mode_at(path: &Path, mode: &str) -> Result<()> {
    let mode = mode.trim();
    if !mode_options().iter().any(|m| m.id == mode) {
        bail!("{mode:?} isn’t an Antigravity permission mode.");
    }
    edit_settings(path, |top| {
        match mode {
            "strict" | "request-review" | "proceed-in-sandbox" | "always-proceed" => {
                top.retain(|(k, _)| k != "agentMode");
                set_raw_key(top, "toolPermission", mode, false)?;
            }
            "accept-edits" | "plan" | "auto" => {
                set_raw_key(top, "agentMode", mode, true)?;
                // `agy acp` ignores Auto (and non-default modes conflict) when toolPermission is
                // `always-proceed` or `strict`, so reset toolPermission to `request-review`.
                let current_perm = top
                    .iter()
                    .rev()
                    .find(|(k, _)| k == "toolPermission")
                    .and_then(|(_, v)| match v {
                        Node::Raw(r) => serde_json::from_str::<Value>(r.get()).ok()?.as_str().map(str::to_string),
                        Node::Object(_) => None,
                    });
                if matches!(current_perm.as_deref(), Some("always-proceed" | "strict")) {
                    set_raw_key(top, "toolPermission", "request-review", false)?;
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    })
}

pub(super) fn model_source(account: &AccountCfg) -> Option<PathBuf> {
    Some(settings_file(&account.home_path()))
}

pub(super) fn set_model(account: &AccountCfg, model: Option<&str>) -> Result<PathBuf> {
    let path = settings_file(&account.home_path());
    let saved_label = model.map(str::trim).filter(|m| !m.is_empty()).map(|id| {
        let listed = super::Antigravity.models(account);
        listed
            .into_iter()
            .find(|m| m.id.eq_ignore_ascii_case(id) || m.label.trim().eq_ignore_ascii_case(id))
            .map(|m| m.label)
            .unwrap_or_else(|| id.to_string())
    });
    set_model_at(&path, saved_label.as_deref())?;
    Ok(path)
}

pub(crate) fn set_model_at(path: &Path, saved_name: Option<&str>) -> Result<()> {
    edit_settings(path, |top| {
        match saved_name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) => set_raw_key(top, "model", name, false)?,
            None => top.retain(|(k, _)| k != "model"),
        }
        Ok(())
    })
}

pub(super) fn watch_paths(account: &AccountCfg) -> Vec<PathBuf> {
    vec![settings_file(&account.home_path())]
}

fn set_raw_key(top: &mut Vec<(String, Node)>, key: &str, value: &str, insert_first: bool) -> Result<()> {
    let raw = RawValue::from_string(serde_json::to_string(value)?)?;
    match top.iter_mut().rev().find(|(k, _)| k == key) {
        Some((_, v)) => *v = Node::Raw(raw),
        None if insert_first => top.insert(0, (key.to_string(), Node::Raw(raw))),
        None => top.push((key.to_string(), Node::Raw(raw))),
    }
    Ok(())
}

fn edit_settings(path: &Path, edit: impl FnOnce(&mut Vec<(String, Node)>) -> Result<()>) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("making {}", tilde(parent)))?;
    }
    let _writing = super::kept_mode::WRITES.lock().unwrap_or_else(|e| e.into_inner());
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
    fn reads_and_writes_all_seven_modes_coherently_and_preserves_other_keys() {
        let dir = crate::fixtures::scratch("agy-defaults");
        let path = dir.join("settings.json");

        assert_eq!(read_mode_at(&path).current.as_deref(), Some("request-review"));
        assert_eq!(mode_options().len(), 7);

        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "{\n  \"model\": \"Gemini 4 Neon (XHigh)\",\n  \"toolPermission\": \"always-proceed\",\n  \"trustedWorkspaces\": [\"/r\"]\n}\n").unwrap();
        assert_eq!(read_mode_at(&path).current.as_deref(), Some("always-proceed"));

        // Switching to Auto clears always-proceed so agy acp honors Auto.
        set_mode_at(&path, "auto").unwrap();
        assert_eq!(read_mode_at(&path).current.as_deref(), Some("auto"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["agentMode"], "auto");
        assert_eq!(v["toolPermission"], "request-review");
        assert_eq!(v["trustedWorkspaces"][0], "/r");

        // Plan mode works too.
        set_mode_at(&path, "plan").unwrap();
        assert_eq!(read_mode_at(&path).current.as_deref(), Some("plan"));

        // Switching back to Always proceed removes agentMode and sets toolPermission.
        set_mode_at(&path, "always-proceed").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(v.get("agentMode").is_none());
        assert_eq!(v["toolPermission"], "always-proceed");

        // Switching from Strict to Auto also resets toolPermission away from strict.
        set_mode_at(&path, "strict").unwrap();
        set_mode_at(&path, "auto").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["toolPermission"], "request-review");

        // Model set & clear.
        set_model_at(&path, Some("Gemini 4 Neon (High)")).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["model"], "Gemini 4 Neon (High)");
        set_model_at(&path, None).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(v.get("model").is_none());

        // Broken JSON is never overwritten.
        std::fs::write(&path, "{bad").unwrap();
        assert_eq!(read_mode_at(&path).current, None);
        assert!(set_mode_at(&path, "auto").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{bad");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
