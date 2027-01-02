//! Default permission mode and default model for a Cursor account (`<home>/cli-config.json`),
//! plus a read-only glimpse of Cursor desktop's auto-run mode from `state.vscdb` (never written by
//! Codealong).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{bail, Context, Result};
use serde_json::value::RawValue;
use serde_json::Value;

use crate::config::AccountCfg;
use crate::harness::DefaultModeInfo;
use crate::jsonedit::Node;
use crate::model::{DefaultModeOption, ModeKind, SecondaryMode};
use crate::util::{tilde, write_whole};

static CLI_WRITES: Mutex<()> = Mutex::new(());

/// Approval modes Cursor's CLI (`cli-config.json` `approvalMode`) accepts, in display order.
pub fn mode_options() -> Vec<DefaultModeOption> {
    let opt = |id: &str, kind: ModeKind, label: &str, detail: &str| DefaultModeOption {
        id: id.into(),
        kind,
        label: label.into(),
        detail: detail.into(),
        icon: None,
    };
    vec![
        opt("ask-every-time", ModeKind::Asks, "Ask Every Time", "Asks before running any command"),
        opt("allowlist", ModeKind::Edits, "Allowlist", "Runs allowlisted commands; asks before the rest"),
        opt("auto-review", ModeKind::Auto, "Auto-review", "A reviewer decides what runs unasked"),
        opt("unrestricted", ModeKind::Skips, "Run Everything", "Runs every command without asking"),
    ]
}

fn cli_config(account: &AccountCfg, home: &Path) -> PathBuf {
    crate::util::expand_in(&account.home, home).join("cli-config.json")
}

pub(super) fn read_mode(account: &AccountCfg, home: &Path) -> DefaultModeInfo {
    let dir = crate::util::expand_in(&account.home, home);
    let path = dir.join("cli-config.json");
    let mut info = read_cli_mode_at(&path);
    info.secondary = read_app_secondary(&dir);
    info
}

pub(crate) fn read_cli_mode_at(path: &Path) -> DefaultModeInfo {
    let options = mode_options();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return DefaultModeInfo { current: Some("allowlist".into()), options, source: Some(path.to_path_buf()), ..Default::default() };
        }
        Err(_) => return DefaultModeInfo { current: None, options, source: Some(path.to_path_buf()), ..Default::default() },
    };
    if text.trim().is_empty() {
        return DefaultModeInfo { current: Some("allowlist".into()), options, source: Some(path.to_path_buf()), ..Default::default() };
    }
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return DefaultModeInfo { current: None, options, source: Some(path.to_path_buf()), ..Default::default() };
    };
    let current = match v.get("approvalMode").and_then(Value::as_str).map(str::trim) {
        Some(m @ ("ask-every-time" | "allowlist" | "auto-review" | "unrestricted")) => m,
        _ => "allowlist",
    };
    DefaultModeInfo { current: Some(current.into()), options, source: Some(path.to_path_buf()), ..Default::default() }
}

fn read_app_secondary(dir: &Path) -> Option<SecondaryMode> {
    let enforced = super::app::enforced_approval(dir);
    let approval = enforced.or_else(|| {
        let db = super::app_db(dir).and_then(|p| crate::harness::open_database(&p))?;
        super::app::read_auto_run(&db).agent
    })?;
    let (kind, label) = match approval {
        "unrestricted" => (ModeKind::Skips, "Run Everything"),
        "auto-review" => (ModeKind::Auto, "Auto-review"),
        "allowlist" => (ModeKind::Edits, "Allowlist"),
        "ask-every-time" => (ModeKind::Asks, "Ask Every Time"),
        _ => return None,
    };
    Some(SecondaryMode { surface: "Cursor app".into(), kind, label: label.into(), hint: "edit in Cursor".into() })
}

pub(super) fn set_mode(account: &AccountCfg, mode: &str) -> Result<PathBuf> {
    let path = cli_config(account, &crate::util::home());
    set_mode_at(&path, mode)?;
    Ok(path)
}

pub(crate) fn set_mode_at(path: &Path, mode: &str) -> Result<()> {
    let mode = mode.trim();
    if !mode_options().iter().any(|m| m.id == mode) {
        bail!("{mode:?} isn’t a Cursor CLI approval mode.");
    }
    edit_cli_config(path, |top| {
        let raw = RawValue::from_string(serde_json::to_string(mode)?)?;
        match top.iter_mut().rev().find(|(k, _)| k == "approvalMode") {
            Some((_, v)) => *v = Node::Raw(raw),
            None => top.push(("approvalMode".to_string(), Node::Raw(raw))),
        }
        Ok(())
    })
}

/// The model configured in `<home>/cli-config.json` (`selectedModel.modelId`, else `model.modelId`),
/// returning `None` when set to Cursor's own `"default"` / `"auto"`.
pub(super) fn default_model(home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(home.join("cli-config.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let id = v
        .pointer("/selectedModel/modelId")
        .or_else(|| v.pointer("/model/modelId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty())?;
    if matches!(id, "default" | "auto") {
        None
    } else {
        Some(id.to_string())
    }
}

/// Friendly label saved inside `<home>/cli-config.json` (`model.displayNameShort` / `displayName`)
/// when `start_models` doesn't list the model (for example when Cursor desktop isn't installed).
pub(super) fn saved_model_label(home: &Path, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(home.join("cli-config.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    if v.pointer("/model/modelId").and_then(Value::as_str) != Some(id) {
        return None;
    }
    v.pointer("/model/displayNameShort")
        .or_else(|| v.pointer("/model/displayName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(super) fn model_source(account: &AccountCfg) -> Option<PathBuf> {
    Some(account.home_path().join("cli-config.json"))
}

pub(super) fn set_model(account: &AccountCfg, model: Option<&str>) -> Result<PathBuf> {
    let home = account.home_path();
    let path = home.join("cli-config.json");
    let chosen = model.map(str::trim).filter(|m| !m.is_empty() && !matches!(*m, "default" | "auto"));
    let display = chosen.map(|id| {
        super::app::start_models(&home)
            .into_iter()
            .find(|m| m.id == id)
            .map(|m| m.label)
            .unwrap_or_else(|| id.to_string())
    });
    set_model_at(&path, chosen, display.as_deref())?;
    Ok(path)
}

pub(crate) fn set_model_at(path: &Path, model: Option<&str>, display: Option<&str>) -> Result<()> {
    let id = match model.map(str::trim).filter(|m| !m.is_empty() && !matches!(*m, "default" | "auto")) {
        Some(m) => {
            if !crate::start::valid_model(m) {
                bail!("{m:?} isn’t a valid model name.");
            }
            m
        }
        None => "default",
    };
    let name = if id == "default" { "Auto" } else { display.unwrap_or(id) };
    edit_cli_config(path, |top| {
        let model_obj = Node::object_in(top, "model")?;
        set_str_field(model_obj, "modelId", id)?;
        set_str_field(model_obj, "displayModelId", id)?;
        set_str_field(model_obj, "displayName", name)?;
        set_str_field(model_obj, "displayNameShort", name)?;
        let selected = Node::object_in(top, "selectedModel")?;
        set_str_field(selected, "modelId", id)?;
        Ok(())
    })
}

pub(super) fn watch_paths(account: &AccountCfg) -> Vec<PathBuf> {
    let home = account.home_path();
    let mut paths = vec![home.join("cli-config.json"), home.join("permissions.json")];
    if let Some(db) = super::app_db(&home) {
        paths.push(db);
    }
    paths
}

fn set_str_field(entries: &mut Vec<(String, Node)>, key: &str, value: &str) -> Result<()> {
    let raw = RawValue::from_string(serde_json::to_string(value)?)?;
    match entries.iter_mut().rev().find(|(k, _)| k == key) {
        Some((_, v)) => *v = Node::Raw(raw),
        None => entries.push((key.to_string(), Node::Raw(raw))),
    }
    Ok(())
}

fn edit_cli_config(path: &Path, edit: impl FnOnce(&mut Vec<(String, Node)>) -> Result<()>) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("making {}", tilde(parent)))?;
    }
    let _writing = CLI_WRITES.lock().unwrap_or_else(|e| e.into_inner());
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
    fn reads_and_writes_cli_mode_and_model_preserving_other_keys() {
        let dir = crate::fixtures::scratch("cursor-defaults");
        let path = dir.join("cli-config.json");

        assert_eq!(read_cli_mode_at(&path).current.as_deref(), Some("allowlist"));
        assert_eq!(default_model(&dir), None);

        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "{\n  \"version\": 1,\n  \"approvalMode\": \"auto-review\",\n  \"model\": { \"modelId\": \"claude-opus-5-6\", \"displayNameShort\": \"Claude Opus 5.6\" },\n  \"selectedModel\": { \"modelId\": \"claude-opus-5-6\", \"parameters\": [] }\n}\n").unwrap();
        assert_eq!(read_cli_mode_at(&path).current.as_deref(), Some("auto-review"));
        assert_eq!(default_model(&dir).as_deref(), Some("claude-opus-5-6"));
        assert_eq!(saved_model_label(&dir, "claude-opus-5-6").as_deref(), Some("Claude Opus 5.6"));

        set_mode_at(&path, "unrestricted").unwrap();
        assert_eq!(read_cli_mode_at(&path).current.as_deref(), Some("unrestricted"));

        set_model_at(&path, Some("gemini-4-neon"), Some("Gemini 4 Neon")).unwrap();
        assert_eq!(default_model(&dir).as_deref(), Some("gemini-4-neon"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["selectedModel"]["parameters"], serde_json::json!([]));

        set_model_at(&path, None, None).unwrap();
        assert_eq!(default_model(&dir), None);

        // Broken JSON is never overwritten.
        std::fs::write(&path, "{ bad").unwrap();
        assert_eq!(read_cli_mode_at(&path).current, None);
        assert!(set_mode_at(&path, "auto-review").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ bad");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
