//! Codealong going into an account (as a plugin, its permission hook, its MCP server), and the MCP
//! servers the account has. Asked by install.rs, mcp.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::PathBuf;

use anyhow::Result;
use serde_json::Value;

use super::Base;
use crate::config::AccountCfg;

/// Codealong going into an account (as a plugin, its permission hook, its MCP server), and the MCP
/// servers the account has.
pub trait Installing: Base {
    /// Puts Codealong's hook in an account, which hands it the account's permission prompts as
    /// they come up, where its harness runs such hooks and Codealong doesn't go in as a plugin
    /// (Codex's `PermissionRequest`, codex/hook.rs), or brings it up to date; `codealong` gives
    /// the command it runs, made ready as it's asked. Whether it changed anything; false where
    /// there's no such hook.
    fn install_prompt_hook(&self, _account: &AccountCfg, _codealong: &mut dyn FnMut() -> Result<PathBuf>) -> Result<bool> {
        Ok(false)
    }

    /// Puts Codealong's own MCP server among those an account's agents have everywhere, where
    /// Codealong doesn't go in as a plugin (install.rs `devtools_mcp`), or takes it out (`on`
    /// false); one of that name someone else wrote stays (mcp.rs `Own`). Whether it changed
    /// anything; false where Codealong doesn't know where the harness keeps them.
    fn install_mcp_server(&self, _account: &AccountCfg, _server: &Own, _on: bool) -> Result<bool> {
        Ok(false)
    }

    /// Whether Codealong goes into an account as a plugin of the harness's own rather than a
    /// copy of its skill (install.rs): one that carries the skill, the `codealong` command and
    /// the hooks that hand a session its todo.
    fn installs_plugin(&self) -> bool {
        false
    }

    /// The MCP servers the account's agents have wherever they run: its provider's connectors,
    /// its settings' servers and its plugins' (mcp.rs). It can take seconds.
    fn mcp(&self, account: &AccountCfg) -> crate::mcp::Mcp {
        crate::mcp::Mcp::unknown(account, format!("Codealong can't read {}'s MCP servers yet.", self.harness().word()))
    }
}

/// A server Codealong puts in accounts itself: run by `command` (Codealong's own, the plugin's
/// shim) with `args`, under `name`.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub name: &'static str,
    pub command: PathBuf,
    pub args: Vec<String>,
}

impl Own {
    pub fn command(&self) -> String {
        self.command.to_string_lossy().into_owned()
    }

    /// Whether a harness's entry for a server is this one as Codealong wrote it: its command,
    /// a string or a list's first word (OpenCode's), is Codealong's.
    pub fn wrote(&self, entry: &Value) -> bool {
        let command = match &entry["command"] {
            Value::Array(words) => words.first().and_then(Value::as_str),
            c => c.as_str(),
        };
        command == Some(self.command().as_str())
    }

    /// The entry most harnesses take: `{"command": …, "args": […]}`.
    pub fn entry(&self) -> Value {
        serde_json::json!({ "command": self.command(), "args": self.args })
    }
}
