//! Whether the account's provider may train its models on what the account sends. Asked by
//! training.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::Base;
use crate::config::AccountCfg;

/// Whether the account's provider may train its models on what the account sends.
pub trait Training: Base {
    /// Whether the account's provider may train its models on what the account sends, as the
    /// provider says now (training.rs). It can take seconds.
    fn training(&self, account: &AccountCfg) -> crate::training::Training {
        crate::training::Training::unknown(account, format!("Codealong can't read {}'s data settings yet.", self.harness().word()))
    }

    /// Turns training off for the account at its provider, where `training` says Codealong can.
    fn stop_training(&self, account: &AccountCfg) -> Result<()> {
        bail!("Codealong can't turn training off for {}; its provider's settings can.", account.name)
    }
}
