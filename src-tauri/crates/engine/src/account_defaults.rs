//! Reading and editing per-account defaults (default permission mode, default model, default
//! effort, and default start place) across harnesses and `config.toml`.
//!
//! Mode and model live in each harness's native config file (`Adapter::default_mode_info`,
//! `set_default_mode`, `set_default_model`); effort override and start place live in Codealong's
//! `config.toml` (`config::save_account_effort_with`, `config::save_account_start`). Nothing
//! here branches on which harness an account uses.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

use anyhow::{bail, Result};
use codealong_peer::api::Place;

use crate::config::{self, AccountCfg, Config};
use crate::model::{AccountDefaultChange, AccountDefaultSaved, AccountDefaults, DefaultModelOption, ModeKind};
use crate::util::tilde_in;

pub type FileStamp = Option<(SystemTime, u64)>;

impl crate::accountpoll::Reading for AccountDefaults {
    fn account(&self) -> &str {
        &self.account
    }

    fn keeping(&self, _prev: &Self) -> Option<Self> {
        None
    }
}

/// Reads the current defaults for one configured account against `cfg` and `home`.
/// `ran_models` lists model IDs observed in recent sessions so harnesses like Claude Code can
/// annotate versioned aliases (`opus[1m]` → `Opus 5.6 (1M context)`).
pub fn read_one(cfg: &Config, account: &AccountCfg, home: &Path, ran_models: &[&str]) -> AccountDefaults {
    let h = crate::harness::of(account);
    let mode_info = h.map(|h| h.default_mode_info(account, home)).unwrap_or_default();
    let mode_skips = mode_info.skips
        || mode_info
            .current
            .as_deref()
            .is_some_and(|id| mode_info.options.iter().any(|m| m.id == id && m.kind == ModeKind::Skips));
    let mode_source = mode_info.source.as_deref().map(|p| tilde_in(p, home));

    let model = h.and_then(|h| h.default_model(account));
    let model_source = h.and_then(|h| h.default_model_source(account)).map(|p| tilde_in(&p, home));
    let models: Vec<DefaultModelOption> = match h {
        Some(h) if model_source.is_some() => {
            let mut raw = h.models(account);
            h.name_versions(account, &mut raw, ran_models);
            raw.into_iter()
                .map(|m| {
                    let detail = h.default_model_detail(account, &m);
                    DefaultModelOption { id: m.id, label: m.label, detail, efforts: m.efforts }
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let model_label = model.as_deref().map(|id| {
        models
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.label.clone())
            .or_else(|| h.and_then(|h| h.default_model_label(account, id)))
            .unwrap_or_else(|| id.to_string())
    });

    let effort = account.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(str::to_string);
    let harness_effort = cfg
        .harnesses
        .get(&account.harness)
        .and_then(|hc| hc.effort.as_deref())
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_string);
    let native_effort = h.and_then(|h| h.default_effort(account));
    let start_places = h.and_then(|h| h.places(account, home).ok()).unwrap_or_default();
    let start = account.canonical_start().as_deref().and_then(parse_place).filter(|p| start_places.contains(p));
    let settings_path = h.and_then(|h| h.settings_path(account)).map(|p| {
        let shown = if p.exists() {
            p
        } else if let Some(parent) = p.parent().filter(|d| d.is_dir()) {
            parent.to_path_buf()
        } else {
            p
        };
        tilde_in(&shown, home)
    });

    AccountDefaults {
        account: account.name.clone(),
        mode: mode_info.current,
        mode_skips,
        modes: mode_info.options,
        mode_source,
        secondary_mode: mode_info.secondary,
        model,
        model_label,
        models,
        model_source,
        effort,
        harness_effort,
        native_effort,
        start,
        start_places,
        settings_path,
    }
}

/// Reads defaults for every account in `accounts`, in order.
pub fn read_all(cfg: &Config, accounts: &[AccountCfg], home: &Path, ran_models: &[&str]) -> Vec<AccountDefaults> {
    accounts.iter().map(|a| read_one(cfg, a, home, ran_models)).collect()
}

/// Attaches each configured account's live defaults onto `infos` (matching by `name`).
pub fn attach(cfg: &Config, infos: &mut [crate::model::AccountInfo], home: &Path, ran_models: &[&str]) {
    for info in infos {
        if let Some(acct) = cfg.accounts.iter().find(|a| a.name == info.name) {
            info.defaults = Some(read_one(cfg, acct, home, ran_models));
        }
    }
}

/// Cheap metadata stamp of every local file that feeds `read_all`, per enabled account, so the
/// engine rereads only when an external edit (terminal `/model`, `/permissions`, editor) changes
/// a file on disk.
pub fn stamp(accounts: &[AccountCfg]) -> BTreeMap<String, Vec<FileStamp>> {
    accounts
        .iter()
        .filter(|a| !a.disabled)
        .map(|a| {
            let paths = crate::harness::of(a).map(|h| h.defaults_watch_paths(a)).unwrap_or_default();
            let stamps = paths
                .into_iter()
                .map(|p| std::fs::metadata(&p).ok().and_then(|m| Some((m.modified().ok()?, m.len()))))
                .collect();
            (a.name.clone(), stamps)
        })
        .collect()
}

/// Applies one default change for `name`, writes to the harness's native config or Codealong's
/// `config.toml`, and returns the refreshed `AccountDefaults` plus where it was saved.
pub fn apply(cfg: &Config, name: &str, change: AccountDefaultChange, home: &Path, ran_models: &[&str]) -> Result<AccountDefaultSaved> {
    let Some(account) = cfg.accounts.iter().find(|a| a.name == name) else {
        bail!("Unknown account {name:?}.");
    };
    let Some(h) = crate::harness::of(account) else {
        bail!("Unknown harness {:?} for {}.", account.harness, account.name);
    };
    let saved_to = match change {
        AccountDefaultChange::Mode(mode) => {
            let path = h.set_default_mode(account, &mode)?;
            tilde_in(&path, home)
        }
        AccountDefaultChange::Model(model) => {
            let path = h.set_default_model(account, model.as_deref())?;
            tilde_in(&path, home)
        }
        AccountDefaultChange::Effort(effort) => {
            config::save_account_effort_with(&account.name, effort.as_deref(), crate::harness::efforts_of)?;
            "config.toml".to_string()
        }
        AccountDefaultChange::Start(place) => {
            if let Some(p) = place {
                let places = h.places(account, home).map_err(anyhow::Error::msg)?;
                if !places.contains(&p) {
                    bail!("{} can’t start sessions in {}.", account.name, place_str(p));
                }
            }
            config::save_account_start(&account.name, place.map(place_str))?;
            "config.toml".to_string()
        }
    };
    let fresh_cfg = config::current().ok();
    let active_cfg = fresh_cfg.as_deref().unwrap_or(cfg);
    let fresh_account = active_cfg.accounts.iter().find(|a| a.name == name).unwrap_or(account);
    let defaults = read_one(active_cfg, fresh_account, home, ran_models);
    Ok(AccountDefaultSaved { defaults, saved_to })
}

pub fn parse_place(s: &str) -> Option<Place> {
    match s {
        "codealong" => Some(Place::Codealong),
        "terminal" => Some(Place::Terminal),
        "background" => Some(Place::Background),
        "claude-app" => Some(Place::ClaudeApp),
        "codex-app" => Some(Place::CodexApp),
        _ => None,
    }
}

pub fn place_str(p: Place) -> &'static str {
    match p {
        Place::Codealong => "codealong",
        Place::Terminal => "terminal",
        Place::Background => "background",
        Place::ClaudeApp => "claude-app",
        Place::CodexApp => "codex-app",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_claude_and_codex_defaults_end_to_end() {
        let dir = crate::fixtures::scratch("account-defaults-read");
        let claude_home = dir.join(".claude");
        let codex_home = dir.join(".codex");
        std::fs::create_dir_all(&claude_home).unwrap();
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::write(
            claude_home.join("settings.json"),
            r#"{"permissions":{"defaultMode":"bypassPermissions"},"model":"opus[1m]","effortLevel":"xhigh","env":{"ANTHROPIC_DEFAULT_OPUS_MODEL":"claude-opus-5-6"}}"#,
        )
        .unwrap();
        std::fs::write(
            codex_home.join("config.toml"),
            "model = \"gpt-6.3-astra\"\nmodel_reasoning_effort = \"high\"\napproval_policy = \"on-request\"\napprovals_reviewer = \"guardian_subagent\"\nsandbox_mode = \"workspace-write\"\n",
        )
        .unwrap();
        let cfg = config::from_text(&format!(
            "[harnesses.claude]\neffort = \"high\"\n\n[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = \"{}\"\nstart = \"codealong\"\n\n[[accounts]]\nname = \"codex\"\nharness = \"codex\"\nhome = \"{}\"\n",
            claude_home.display(),
            codex_home.display(),
        ))
        .unwrap();

        let claude = read_one(&cfg, &cfg.accounts[0], &dir, &[]);
        assert_eq!(claude.mode.as_deref(), Some("bypassPermissions"));
        assert!(claude.mode_skips);
        assert_eq!(claude.model.as_deref(), Some("opus[1m]"));
        assert_eq!(claude.model_label.as_deref(), Some("Opus 5.6 (1M context)"));
        assert_eq!(claude.harness_effort.as_deref(), Some("high"));
        assert_eq!(claude.native_effort.as_deref(), Some("xhigh"));
        assert_eq!(claude.start, Some(Place::Codealong));
        assert!(claude.models.iter().any(|m| m.id == "haiku" && m.detail.as_deref() == Some("Takes no effort")));

        let codex = read_one(&cfg, &cfg.accounts[1], &dir, &[]);
        assert_eq!(codex.mode.as_deref(), Some("approve-for-me"));
        assert!(!codex.mode_skips);
        assert_eq!(codex.model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(codex.native_effort.as_deref(), Some("high"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
