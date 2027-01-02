//! Default permission mode and default model for a Codex account (`<CODEX_HOME>/config.toml`).
//!
//! Uses `super::trust::edit_config_toml` (`toml_edit`) so comments and unrelated tables stay intact.
//! When `profile = "<name>"` is set and `[profiles.<name>]` exists, reads and writes follow that
//! active profile, matching `codex/models.rs` and Codex itself.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use toml_edit::{DocumentMut, Item, TableLike, Value};

use crate::config::AccountCfg;
use crate::harness::DefaultModeInfo;
use crate::model::{DefaultModeOption, ModeKind};
use crate::util::tilde;

/// Codex's four `/permissions` presets, matching `codex/rollout.rs` `PICKED`.
pub fn mode_options() -> Vec<DefaultModeOption> {
    let opt = |id: &str, kind: ModeKind, label: &str, detail: &str| DefaultModeOption {
        id: id.into(),
        kind,
        label: label.into(),
        detail: detail.into(),
        icon: None,
    };
    vec![
        opt("ask-for-approval", ModeKind::Edits, "Ask for approval", "Edits workspace files; asks before network or outside writes"),
        opt("approve-for-me", ModeKind::Auto, "Approve for me", "A reviewer agent answers for you"),
        opt("full-access", ModeKind::Skips, "Full Access", "Does everything without asking"),
        opt("read-only", ModeKind::ReadOnly, "Read Only", "Reads files; asks before edits or network"),
    ]
}

fn config_path(account: &AccountCfg, home: &Path) -> PathBuf {
    crate::util::expand_in(&account.home, home).join("config.toml")
}

pub(super) fn read_mode(account: &AccountCfg, home: &Path) -> DefaultModeInfo {
    let path = config_path(account, home);
    read_mode_at(&path)
}

pub(crate) fn read_mode_at(path: &Path) -> DefaultModeInfo {
    let options = mode_options();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return DefaultModeInfo { current: Some("ask-for-approval".into()), options, source: Some(path.to_path_buf()), ..Default::default() };
        }
        Err(_) => return DefaultModeInfo { current: None, options, source: Some(path.to_path_buf()), ..Default::default() },
    };
    if text.trim().is_empty() {
        return DefaultModeInfo { current: Some("ask-for-approval".into()), options, source: Some(path.to_path_buf()), ..Default::default() };
    }
    let Ok(cfg) = toml::from_str::<toml::Table>(&text) else {
        return DefaultModeInfo { current: None, options, source: Some(path.to_path_buf()), ..Default::default() };
    };
    let profile = cfg.get("profile").and_then(toml::Value::as_str).and_then(|p| cfg.get("profiles")?.get(p)?.as_table());
    let str_of = |key: &str| {
        profile
            .and_then(|t| t.get(key))
            .or_else(|| cfg.get(key))
            .and_then(toml::Value::as_str)
    };
    let sandbox = str_of("sandbox_mode");
    let approval = str_of("approval_policy");
    let reviewer = str_of("approvals_reviewer");
    // Match Codex's `/permissions` presets (including single-key `sandbox_mode = "danger-full-access"`
    // with no `approval_policy`). Custom combinations (such as `danger-full-access` + `untrusted` or
    // `on-request`) keep `current: None` so Undo never drops the approval policy, while still
    // setting `skips: true` to match `Codex::starts_skipping_permissions` and keep the warning bolt.
    let current = match (sandbox, approval, reviewer) {
        (Some("danger-full-access"), Some("never") | None, None | Some("user")) => Some("full-access"),
        (Some("read-only"), Some("on-request") | None, None | Some("user")) => Some("read-only"),
        (Some("workspace-write") | None, Some("on-request") | None, Some("guardian_subagent" | "auto_review")) => Some("approve-for-me"),
        (Some("workspace-write") | None, Some("on-request") | None, None | Some("user")) => Some("ask-for-approval"),
        _ => None,
    };
    DefaultModeInfo {
        current: current.map(str::to_string),
        skips: sandbox == Some("danger-full-access"),
        options,
        source: Some(path.to_path_buf()),
        secondary: None,
    }
}

pub(super) fn set_mode(account: &AccountCfg, mode: &str) -> Result<PathBuf> {
    let path = account.home_path().join("config.toml");
    set_mode_at(&path, mode)?;
    Ok(path)
}

pub(crate) fn set_mode_at(path: &Path, mode: &str) -> Result<()> {
    let (sandbox, approval, reviewer) = match mode.trim() {
        "ask-for-approval" => ("workspace-write", "on-request", "user"),
        "approve-for-me" => ("workspace-write", "on-request", "guardian_subagent"),
        "full-access" => ("danger-full-access", "never", "user"),
        "read-only" => ("read-only", "on-request", "user"),
        other => bail!("{other:?} isn’t a Codex permission mode."),
    };
    ensure_parent(path)?;
    super::trust::edit_config_toml(path, |text| {
        let mut doc: DocumentMut = text.parse()?;
        let target = active_target_mut(&mut doc);
        set_str(target, "approval_policy", approval);
        set_str(target, "approvals_reviewer", reviewer);
        set_str(target, "sandbox_mode", sandbox);
        Ok(Some(doc.to_string()))
    })
    .with_context(|| format!("updating {}", tilde(path)))?;
    Ok(())
}

pub(super) fn model_source(account: &AccountCfg) -> Option<PathBuf> {
    Some(account.home_path().join("config.toml"))
}

pub(super) fn set_model(account: &AccountCfg, model: Option<&str>) -> Result<PathBuf> {
    let path = account.home_path().join("config.toml");
    set_model_at(&path, model)?;
    Ok(path)
}

pub(crate) fn set_model_at(path: &Path, model: Option<&str>) -> Result<()> {
    let val = model.map(str::trim).filter(|m| !m.is_empty());
    if let Some(m) = val {
        if !crate::start::valid_model(m) {
            bail!("{m:?} isn’t a valid model name.");
        }
    }
    ensure_parent(path)?;
    super::trust::edit_config_toml(path, |text| {
        let mut doc: DocumentMut = text.parse()?;
        let target = active_target_mut(&mut doc);
        match val {
            Some(m) => set_str(target, "model", m),
            None => {
                target.remove("model");
            }
        }
        Ok(Some(doc.to_string()))
    })
    .with_context(|| format!("updating {}", tilde(path)))?;
    Ok(())
}

pub(super) fn watch_paths(account: &AccountCfg) -> Vec<PathBuf> {
    let home = account.home_path();
    vec![home.join("config.toml"), home.join("models_cache.json")]
}

fn ensure_parent(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("making {}", tilde(parent)))?;
    }
    Ok(())
}

fn active_target_mut(doc: &mut DocumentMut) -> &mut dyn TableLike {
    let profile_name = doc.get("profile").and_then(Item::as_str).map(str::to_string);
    if let Some(name) = profile_name {
        let has_profile = doc
            .get("profiles")
            .and_then(Item::as_table_like)
            .and_then(|p| p.get(&name))
            .and_then(Item::as_table_like)
            .is_some();
        if has_profile {
            return doc.get_mut("profiles").and_then(Item::as_table_like_mut).and_then(|p| p.get_mut(&name)).and_then(Item::as_table_like_mut).unwrap();
        }
    }
    doc.as_table_mut()
}

fn set_str(tbl: &mut dyn TableLike, key: &str, val: &str) {
    if let Some(existing) = tbl.get_mut(key).and_then(Item::as_value_mut) {
        let decor = existing.decor().clone();
        let mut next = Value::from(val);
        *next.decor_mut() = decor;
        *existing = next;
    } else {
        tbl.insert(key, Item::Value(Value::from(val)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_modes_and_model_preserving_comments_and_active_profile() {
        let dir = crate::fixtures::scratch("codex-defaults");
        let cfg = dir.join("config.toml");

        assert_eq!(read_mode_at(&cfg).current.as_deref(), Some("ask-for-approval"));

        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&cfg, "# codex settings\nmodel = \"gpt-6.3-astra\"\napproval_policy = \"on-request\"\napprovals_reviewer = \"guardian_subagent\"\nsandbox_mode = \"workspace-write\"\n").unwrap();
        assert_eq!(read_mode_at(&cfg).current.as_deref(), Some("approve-for-me"));

        set_mode_at(&cfg, "full-access").unwrap();
        assert_eq!(read_mode_at(&cfg).current.as_deref(), Some("full-access"));
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("# codex settings"));
        assert!(text.contains("sandbox_mode = \"danger-full-access\""));
        assert!(text.contains("approval_policy = \"never\""));

        set_mode_at(&cfg, "read-only").unwrap();
        assert_eq!(read_mode_at(&cfg).current.as_deref(), Some("read-only"));

        set_mode_at(&cfg, "approve-for-me").unwrap();
        assert_eq!(read_mode_at(&cfg).current.as_deref(), Some("approve-for-me"));

        set_model_at(&cfg, Some("gpt-6-luna")).unwrap();
        assert_eq!(super::super::models::default_model(&dir).as_deref(), Some("gpt-6-luna"));
        set_model_at(&cfg, None).unwrap();
        assert_eq!(super::super::models::default_model(&dir), None);

        // Active profile takes precedence for both reads and writes.
        std::fs::write(&cfg, "profile = \"work\"\nmodel = \"gpt-old\"\n\n[profiles.work]\nmodel = \"gpt-6.3-astra\"\nsandbox_mode = \"workspace-write\"\napproval_policy = \"on-request\"\n").unwrap();
        assert_eq!(read_mode_at(&cfg).current.as_deref(), Some("ask-for-approval"));
        set_mode_at(&cfg, "approve-for-me").unwrap();
        assert_eq!(read_mode_at(&cfg).current.as_deref(), Some("approve-for-me"));
        set_model_at(&cfg, Some("gpt-6.3-mini")).unwrap();
        assert_eq!(super::super::models::default_model(&dir).as_deref(), Some("gpt-6.3-mini"));

        // Single-key `sandbox_mode = "danger-full-access"` (without explicit approval_policy)
        // still reads as Full Access with the skipping-permissions warning.
        std::fs::write(&cfg, "sandbox_mode = \"danger-full-access\"\n").unwrap();
        let single_full = read_mode_at(&cfg);
        assert_eq!(single_full.current.as_deref(), Some("full-access"));
        assert!(single_full.skips);

        // Custom non-preset combinations (e.g. danger-full-access while still requiring approval)
        // stay unset (`None`) so Undo never drops approval_policy, while keeping `skips: true`
        // for the warning bolt to match `Codex::starts_skipping_permissions`.
        std::fs::write(&cfg, "sandbox_mode = \"danger-full-access\"\napproval_policy = \"untrusted\"\n").unwrap();
        let custom_untrusted = read_mode_at(&cfg);
        assert_eq!(custom_untrusted.current, None);
        assert!(custom_untrusted.skips);

        std::fs::write(&cfg, "sandbox_mode = \"danger-full-access\"\napproval_policy = \"on-request\"\n").unwrap();
        let custom_on_req = read_mode_at(&cfg);
        assert_eq!(custom_on_req.current, None);
        assert!(custom_on_req.skips);

        // Invalid TOML is never overwritten.
        std::fs::write(&cfg, "not = [valid").unwrap();
        assert_eq!(read_mode_at(&cfg).current, None);
        assert!(set_mode_at(&cfg, "approve-for-me").is_err());
        assert_eq!(std::fs::read_to_string(&cfg).unwrap(), "not = [valid");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
