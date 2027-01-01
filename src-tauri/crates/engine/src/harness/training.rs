//! Whether the account's provider may train its models on what the account sends, and its local
//! privacy settings (error reporting, feedback, telemetry, sharing, update checks). Asked by
//! training.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{bail, Result};

use super::Base;
use crate::config::{AccountCfg, PrivacyLevel};

/// Whether the account's provider may train its models on what the account sends, and its local
/// privacy settings.
pub trait Training: Base {
    /// Short label for the account's cloud training check (`Model training`, `Privacy Mode`, …).
    fn training_label(&self) -> &'static str {
        "Model training"
    }

    /// Whether the account's provider may train its models on what the account sends, as the
    /// provider says now (training.rs). It can take seconds.
    fn training(&self, account: &AccountCfg) -> crate::training::Training {
        crate::training::Training::unknown(account, format!("Codealong can't read {}'s data settings yet.", self.harness().word()))
    }

    /// Turns training off for the account at its provider, where `training` says Codealong can.
    fn stop_training(&self, account: &AccountCfg) -> Result<()> {
        bail!("Codealong can't turn training off for {}; its provider's settings can.", account.name)
    }

    /// Environment variable names `local_privacy` checks in the user's login shell, batched by
    /// `training::read_local_all` into a single shell invocation across all accounts.
    fn privacy_env_vars(&self) -> &'static [&'static str] {
        &[]
    }

    /// Local privacy settings checked offline from the account's config files and `shell`
    /// (error reporting, feedback, analytics, sharing, update checks…). Fast; never makes network
    /// calls or spawns login shells itself.
    fn local_privacy(&self, _account: &AccountCfg, _shell: &ShellEnv) -> Vec<crate::training::PrivacyCheck> {
        Vec::new()
    }

    /// Applies every fixable local privacy setting required up to `level` for `account`.
    /// Never weakens stricter settings the user already configured.
    fn fix_local_privacy(&self, _account: &AccountCfg, _level: PrivacyLevel) -> Result<()> {
        Ok(())
    }

    /// Local config files whose modification changes `local_privacy` for `account`, so the engine
    /// detects manual edits on disk without re-polling providers.
    fn privacy_paths(&self, _account: &AccountCfg) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// Pre-fetched login-shell environment variables shared across one local-privacy read pass.
pub type ShellEnv = HashMap<String, String>;
