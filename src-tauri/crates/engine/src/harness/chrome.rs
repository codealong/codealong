//! Driving Chrome: the account's profile, its setup, and the browser calls in its records. Asked by
//! chrome.rs, chrometabs.rs, usage.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use anyhow::{bail, Result};

use super::Base;
use crate::config::AccountCfg;

/// Driving Chrome: the account's profile, its setup, and the browser calls in its records.
pub trait Chrome: Base {
    /// Applies an account's configured `chrome_profile` to the harness's own state where the
    /// harness drives a Chrome browser (e.g. Claude Code's `chromeExtension.pairedDeviceId` for
    /// Claude in Chrome). Returns `true` when the harness state was updated.
    fn sync_chrome_profile(&self, _account: &AccountCfg) -> Result<bool> {
        Ok(false)
    }

    /// Chrome browser automation readiness for `account`, shown in Settings › Accounts.
    fn chrome_status(&self, _account: &AccountCfg, _home: &Path, _env: &crate::chrome::Env) -> Option<crate::model::ChromeStatus> {
        None
    }

    /// Runs a one-click Chrome setup action from Settings › Accounts (`ChromeSetupKind`).
    /// Returns `(note, mcp_changed)` so the engine only rereads MCP servers when config changed.
    fn setup_chrome(&self, _account: &AccountCfg, _kind: crate::model::ChromeSetupKind) -> Result<(String, bool)> {
        bail!("{} has no Chrome setup action.", self.harness().word())
    }

    /// Decodes one transcript line from this harness into harness-neutral browser events for
    /// `chrometabs`. `scope` uniquely identifies the transcript file so step indices in nested
    /// subagents never collide with their parent.
    fn browser_events(&self, _line: &str, _scope: &str) -> Vec<crate::chrometabs::Event> {
        Vec::new()
    }
}
