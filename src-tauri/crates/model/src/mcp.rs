//! The MCP servers an account's agents have, as the board shows them: the engine's mcp.rs reads
//! them where each harness keeps them.

use serde::{Deserialize, Serialize};

use crate::config_types::AccountCfg;
use codealong_sys::util::now_ms;

/// One server an account's agents can call.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "McpServer"))]
#[serde(rename_all = "camelCase")]
pub struct Server {
    /// As its harness names it: "Gmail", "figma".
    pub name: String,
    /// Where it comes from, in words: "claude.ai connector", "figma plugin", "~/.cursor/mcp.json".
    pub from: String,
    /// Its tools' names, where the harness lists them without starting it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

impl Server {
    pub fn new(name: impl Into<String>, from: impl Into<String>) -> Server {
        Server { name: name.into(), from: from.into(), tools: Vec::new() }
    }
}

/// One account's servers, for the board.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Mcp {
    pub account: String,
    /// Connectors first, then its settings' servers, then its plugins', each once.
    pub servers: Vec<Server>,
    /// Why some or all of them couldn't be read: the connectors when the sign-in expired, a
    /// settings file that doesn't parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// When it was read. A read that couldn't tell keeps the last answer that could, and its
    /// time, with why in `stale`.
    pub as_of: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<String>,
    /// True when the account's MCP config runs Playwright against a non-Chrome browser (Firefox,
    /// WebKit, Edge), computed on the background `read_mcp` thread so `with_chrome` suppresses
    /// `TabBrowser::Chrome` chips without touching disk on the engine thread.
    #[serde(skip)]
    #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub playwright_non_chrome: bool,
}

impl Mcp {
    /// What was read, each service once: a connector and a plugin's server for one service
    /// (claude.ai's Figma and the figma plugin) are the same to the agent.
    pub fn new(account: &AccountCfg, servers: Vec<Server>, note: Option<String>) -> Mcp {
        let mut seen = std::collections::HashSet::new();
        let servers = servers.into_iter().filter(|s| seen.insert(key(&s.name))).collect();
        Mcp { account: account.name.clone(), servers, note, as_of: Some(now_ms()), stale: None, playwright_non_chrome: false }
    }

    pub fn unknown(account: &AccountCfg, note: impl Into<String>) -> Mcp {
        Mcp { account: account.name.clone(), servers: Vec::new(), note: Some(note.into()), as_of: None, stale: None, playwright_non_chrome: false }
    }
}

/// What a service is called whoever names it: "Google Calendar" and `google-calendar` are one.
pub fn key(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}
