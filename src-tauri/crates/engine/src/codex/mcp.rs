//! A Codex account's MCP servers (mcp.rs): the ChatGPT apps it has (Gmail, Google Drive,
//! GitHub…), the servers its `config.toml` adds, and its plugins'.
//!
//! The apps are what its app-server's `app/installed` lists, `{apps: [{id, runtimeName, enabled,
//! callable}]}`, answered at once from what the account keeps (0.160.1, 2026-10-20); `app/list`
//! would name every app ChatGPT has, 5,029 of them in 22 seconds. A server in `config.toml` is
//! `[mcp_servers.<name>]`, which `enabled = false` turns off. A plugin is
//! `[plugins."<name>@<marketplace>"]` with `enabled = true`, its files in
//! `plugins/cache/<marketplace>/<name>/<version>/`, where `.codex-plugin/plugin.json` names its
//! MCP file (`"mcpServers": "./.mcp.json"`) and `.app.json` its apps, which `app/installed`
//! already lists. The app-server's `mcpServerStatus/list` would name all of them, but it starts
//! every server to ask it (1.9 seconds here, one failing to start), so Codealong reads the files.

use std::path::{Path, PathBuf};

use anyhow::Context;
use serde_json::{json, Value};

use crate::config::AccountCfg;
use crate::mcp::{plugin_folder, servers_in, Mcp, Own, Server};
use crate::util::tilde;

pub fn read(account: &AccountCfg) -> Mcp {
    let home = account.home_path();
    let mut notes = Vec::new();
    let mut servers = apps(&home).unwrap_or_else(|why| {
        notes.push(why);
        Vec::new()
    });
    let file = home.join("config.toml");
    match config(&file) {
        Ok(config) => {
            servers.extend(servers_in(&config["mcp_servers"], &tilde(&file)));
            for (name, marketplace) in plugins(&config) {
                if let Some(dir) = plugin_dir(&home, &marketplace, &name) {
                    servers.extend(plugin_folder(&dir, ".codex-plugin", &name));
                }
            }
        }
        Err(why) => notes.push(why),
    }
    Mcp::new(account, servers, (!notes.is_empty()).then(|| notes.join("; ")))
}

/// The ChatGPT apps the account can call.
fn apps(home: &Path) -> Result<Vec<Server>, String> {
    let answer = super::appserver::call(home, "app/installed", json!({})).map_err(|e| format!("Couldn't ask Codex for its apps: {e}"))?;
    Ok(installed(&answer))
}

/// The apps the answer has turned on and callable, by name.
fn installed(answer: &Value) -> Vec<Server> {
    let mut out: Vec<Server> = answer["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["enabled"] == Value::Bool(true) && a["callable"] == Value::Bool(true))
        .filter_map(|a| a["runtimeName"].as_str().filter(|n| !n.trim().is_empty()).map(|n| Server::new(n, "ChatGPT app")))
        .collect();
    out.sort_by_key(|s| s.name.to_lowercase());
    out
}

/// The account's config.toml as JSON: empty when there's none, and why when it doesn't parse.
fn config(file: &Path) -> Result<Value, String> {
    let Ok(text) = std::fs::read_to_string(file) else { return Ok(Value::Null) };
    let table: toml::Table = toml::from_str(&text).map_err(|_| format!("{} doesn't parse", tilde(file)))?;
    Ok(serde_json::to_value(table).unwrap_or(Value::Null))
}

/// The plugins config.toml turns on, each `(name, marketplace)`.
fn plugins(config: &Value) -> Vec<(String, String)> {
    config["plugins"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, p)| p["enabled"] == Value::Bool(true))
        .filter_map(|(id, _)| id.split_once('@'))
        .filter(|(name, marketplace)| ![name, marketplace].iter().any(|p| p.is_empty() || p.contains(['/', '\\']) || **p == ".."))
        .map(|(name, marketplace)| (name.to_string(), marketplace.to_string()))
        .collect()
}

/// The version of a plugin Codex has latest: the one of its folders last written.
fn plugin_dir(home: &Path, marketplace: &str, name: &str) -> Option<PathBuf> {
    let versions = std::fs::read_dir(home.join("plugins/cache").join(marketplace).join(name)).ok()?;
    versions
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(".codex-plugin/plugin.json").is_file())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

const CODEX_EXTENSIONS: [&str; 2] = ["hehggadaopoacecdllhhajmbjkdcmajg", "odlomjlbamekndcpllcnffbgeohgkmjh"];
const CODEX_NATIVE_HOST: &str = "com.openai.codexextension";

/// Whether `account`'s Codex `config.toml` configures an enabled Playwright MCP server for a
/// non-Chrome browser (`--browser firefox`, `webkit`, etc.).
pub fn playwright_targets_non_chrome(account: &AccountCfg) -> bool {
    let file = account.home_path().join("config.toml");
    config(&file).ok().is_some_and(|cfg| crate::chrome::playwright_targets_non_chrome(&cfg["mcp_servers"]))
}

/// Chrome browser automation readiness for a Codex account: checks `[mcp_servers]` for
/// `chrome-devtools-mcp` / `@playwright/mcp` (Chrome) and `[plugins."browser@openai-bundled"]` +
/// the ChatGPT Chrome extension.
pub fn chrome_status(account: &AccountCfg, user_home: &Path, env: &crate::chrome::Env) -> crate::model::ChromeStatus {
    use crate::chrome::{Browser, BrowserMcp, BrowserMcpEntry, ExtensionState, NativeHostState};
    use crate::model::{ChromeSetupKind, ChromeState, ChromeStatus};
    let acct_home = crate::util::expand_in(&account.home, user_home);
    let file = acct_home.join("config.toml");
    let cfg = config(&file).unwrap_or(Value::Null);
    match crate::chrome::find_browser_mcp_entry(&cfg["mcp_servers"]) {
        Some(BrowserMcpEntry { mcp, enabled: false }) => {
            let name = mcp.name();
            return ChromeStatus {
                state: ChromeState::NeedsSetup,
                label: "Chrome MCP disabled".into(),
                detail: format!("{name} MCP is disabled in config.toml. Re-enable it to let Codex drive Chrome."),
                setup: Some(ChromeSetupKind::AddChromeMcp),
                setup_label: Some("Enable Chrome MCP".into()),
            };
        }
        Some(BrowserMcpEntry { mcp: BrowserMcp::ChromeDevToolsAutoConnect { name, uses_npx }, enabled: true }) => {
            if let Some(blocker) = env.remote.blocker(&format!("{name} MCP"), uses_npx) {
                return blocker;
            }
            return ChromeStatus {
                state: ChromeState::Ready,
                label: "Chrome ready".into(),
                detail: format!("Connected via {name} MCP with Chrome remote debugging on."),
                setup: None,
                setup_label: None,
            };
        }
        Some(BrowserMcpEntry { mcp: BrowserMcp::ChromeDevTools { name, uses_npx }, enabled: true }) => {
            if uses_npx && !env.remote.has_npx {
                return ChromeStatus {
                    state: ChromeState::NeedsSetup,
                    label: "No npx on PATH".into(),
                    detail: format!("Install Node.js so npx is on PATH for {name} MCP."),
                    setup: None,
                    setup_label: None,
                };
            }
            return ChromeStatus {
                state: ChromeState::Ready,
                label: "Chrome ready".into(),
                detail: format!("Configured via {name} MCP in config.toml."),
                setup: None,
                setup_label: None,
            };
        }
        Some(BrowserMcpEntry { mcp: BrowserMcp::Playwright { name, uses_npx }, enabled: true }) => {
            if uses_npx && !env.remote.has_npx {
                return ChromeStatus {
                    state: ChromeState::NeedsSetup,
                    label: "No npx on PATH".into(),
                    detail: format!("Install Node.js so npx is on PATH for {name} MCP."),
                    setup: None,
                    setup_label: None,
                };
            }
            return ChromeStatus {
                state: ChromeState::Ready,
                label: "Playwright ready".into(),
                detail: format!("Configured via {name} MCP in config.toml."),
                setup: None,
                setup_label: None,
            };
        }
        None => {}
    }
    let has_bundled = plugins(&cfg).iter().any(|(n, m)| n == "browser" && m == "openai-bundled");
    if has_bundled && crate::chrome::native_host_state_in(&env.data_dir, CODEX_NATIVE_HOST) == NativeHostState::Present {
        let wanted = account.chrome_profile.as_deref().and_then(|w| crate::chrome::find(&env.profiles, w)).filter(|p| p.browser == Browser::Chrome);
        let matched = wanted
            .into_iter()
            .chain(env.profiles.iter().filter(|p| p.browser == Browser::Chrome))
            .find(|p| crate::chrome::extension_state_in(&env.data_dir, &p.dir, &CODEX_EXTENSIONS) == ExtensionState::Enabled);
        if let Some(p) = matched {
            return ChromeStatus {
                state: ChromeState::Ready,
                label: "Chrome ready".into(),
                detail: format!("Connected via the ChatGPT browser extension in Chrome’s {} profile.", p.name),
                setup: None,
                setup_label: None,
            };
        }
    }
    if !env.remote.chrome_installed {
        return ChromeStatus {
            state: ChromeState::NotConfigured,
            label: "Chrome not installed".into(),
            detail: format!("Install Google Chrome ({}+) to drive Chrome from Codex.", crate::chrome::MIN_REMOTE_DEBUGGING_MAJOR),
            setup: None,
            setup_label: None,
        };
    }
    let detail = if has_bundled {
        "Codex’s in-app browser is enabled, but Chrome isn’t connected. Add Chrome DevTools MCP to drive Chrome tabs from Codealong or CLI."
    } else {
        "Add Chrome DevTools MCP to config.toml to let Codex drive your Chrome tabs."
    };
    ChromeStatus {
        state: ChromeState::NotConfigured,
        label: "Chrome not set up".into(),
        detail: detail.into(),
        setup: Some(ChromeSetupKind::AddChromeMcp),
        setup_label: Some("Set up Chrome".into()),
    }
}

/// Outcome of configuring Chrome MCP in a Codex `config.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpChange {
    Added,
    Reenabled,
    Unchanged,
}

/// Adds `[mcp_servers.chrome-devtools]` (`npx -y chrome-devtools-mcp@latest --autoConnect`) to a
/// Codex `config.toml` — or re-enables an existing disabled browser MCP entry in place without
/// discarding its custom command, arguments, or environment. Preserves comments, formatting, and
/// both standard and inline `mcp_servers` tables, serialized with `codex::trust::CONFIG_WRITES`.
pub fn add_chrome_devtools_mcp_in(file: &Path) -> anyhow::Result<McpChange> {
    let mut change = McpChange::Unchanged;
    super::trust::edit_config_toml(file, |text| {
        let (next, c) = with_chrome_mcp(text, file)?;
        change = c;
        Ok(next)
    })?;
    Ok(change)
}

fn with_chrome_mcp(text: &str, file: &Path) -> anyhow::Result<(Option<String>, McpChange)> {
    use crate::chrome::{find_browser_mcp_entry, BrowserMcpEntry};
    use toml_edit::{table, value, Array, DocumentMut, InlineTable, Item, Table, Value as TomlValue};

    let parsed = toml::from_str::<toml::Table>(text).ok().and_then(|t| serde_json::to_value(t).ok()).unwrap_or(Value::Null);
    let existing = find_browser_mcp_entry(&parsed["mcp_servers"]);
    if let Some(BrowserMcpEntry { enabled: true, .. }) = &existing {
        return Ok((None, McpChange::Unchanged));
    }

    let mut doc: DocumentMut = text.parse()?;
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    if servers.as_table_like().is_none() {
        anyhow::bail!("{}'s `mcp_servers` isn't a table", tilde(file));
    }

    // Re-enable an existing disabled browser MCP entry in place, keeping all custom fields intact.
    if let Some(BrowserMcpEntry { mcp, enabled: false }) = existing {
        let name = mcp.name().to_string();
        let Some(entry) = servers.as_table_like_mut().and_then(|t| t.get_mut(&name)).and_then(Item::as_table_like_mut) else {
            anyhow::bail!("{}'s `mcp_servers.{name}` isn't a table", tilde(file));
        };
        entry.insert("enabled", value(true));
        if entry.contains_key("disabled") {
            entry.remove("disabled");
        }
        return Ok((Some(ensure_trailing_newline(doc.to_string())), McpChange::Reenabled));
    }

    // Refuse to clobber an unrelated server that already occupies `chrome-devtools`.
    if servers.as_table_like().is_some_and(|t| t.get("chrome-devtools").is_some()) {
        anyhow::bail!("{} already defines `mcp_servers.chrome-devtools`; edit it directly to avoid losing its settings.", tilde(file));
    }

    match servers {
        Item::Value(TomlValue::InlineTable(inline)) => {
            let mut entry = InlineTable::new();
            entry.insert("command", "npx".into());
            let mut args = Array::new();
            for a in ["-y", "chrome-devtools-mcp@latest", "--autoConnect"] {
                args.push(a);
            }
            entry.insert("args", TomlValue::Array(args));
            inline.insert("chrome-devtools", TomlValue::InlineTable(entry));
        }
        _ => {
            let Some(map) = servers.as_table_mut() else {
                anyhow::bail!("{}'s `mcp_servers` isn't a table", tilde(file));
            };
            let mut entry = table();
            entry["command"] = value("npx");
            let mut args = Array::new();
            for a in ["-y", "chrome-devtools-mcp@latest", "--autoConnect"] {
                args.push(a);
            }
            entry["args"] = value(args);
            map.insert("chrome-devtools", entry);
        }
    }
    Ok((Some(ensure_trailing_newline(doc.to_string())), McpChange::Added))
}

fn ensure_trailing_newline(mut out: String) -> String {
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

pub fn setup_chrome(account: &AccountCfg, kind: crate::model::ChromeSetupKind) -> anyhow::Result<(String, bool)> {
    use crate::model::ChromeSetupKind;
    match kind {
        ChromeSetupKind::EnableRemoteDebugging => {
            crate::chrome::open_remote_debugging()?;
            Ok((
                format!("Opened {} in Chrome. Turn on “Allow remote debugging for this browser instance”, then switch back here.", crate::chrome::REMOTE_DEBUGGING_URL),
                false,
            ))
        }
        ChromeSetupKind::AddChromeMcp => {
            let file = account.home_path().join("config.toml");
            let change = add_chrome_devtools_mcp_in(&file)?;
            let changed = change != McpChange::Unchanged;
            let where_file = tilde(&file);
            let verb = match change {
                McpChange::Added => "Added",
                McpChange::Reenabled => "Re-enabled",
                McpChange::Unchanged => "Already configured",
            };
            if !crate::chrome::remote_debugging().is_enabled() {
                crate::chrome::open_remote_debugging()?;
                let msg = if changed {
                    format!("{verb} chrome-devtools MCP in {where_file} and opened {} in Chrome. Turn on remote debugging, then switch back here.", crate::chrome::REMOTE_DEBUGGING_URL)
                } else {
                    format!("chrome-devtools MCP is already configured in {where_file}; opened {} in Chrome. Turn on remote debugging, then switch back here.", crate::chrome::REMOTE_DEBUGGING_URL)
                };
                return Ok((msg, changed));
            }
            let msg = match change {
                McpChange::Added => format!("Added chrome-devtools MCP to {where_file}. Codex is ready to drive Chrome."),
                McpChange::Reenabled => format!("Re-enabled chrome-devtools MCP in {where_file}. Codex is ready to drive Chrome."),
                McpChange::Unchanged => format!("chrome-devtools MCP is already configured in {where_file}."),
            };
            Ok((msg, changed))
        }
        ChromeSetupKind::InstallExtension => anyhow::bail!("Codex uses Chrome DevTools MCP or the ChatGPT browser extension."),
    }
}

/// Puts Codealong's server `own` in the account's config.toml at `home`, or takes out the one
/// Codealong put there (`on` false); one of that name someone else wrote stays as it is. Whether
/// the file changed.
pub fn put_own(home: &Path, own: &Own, on: bool) -> anyhow::Result<bool> {
    let file = home.join("config.toml");
    let _writing = super::trust::CONFIG_WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", file.display())),
    };
    let Some(next) = with_own(&text, own, on).with_context(|| format!("{} isn't TOML Codealong can change", tilde(&file)))? else { return Ok(false) };
    crate::util::write_whole(&file, &next).with_context(|| format!("writing {}", file.display()))?;
    Ok(true)
}

/// How long Codex waits for Codealong's server to start, in seconds.
const STARTUP_TIMEOUT_SEC: i64 = 60;

/// `text`, a Codex config.toml, with `[mcp_servers.<name>]` running `own`, or without it (`on`
/// false); None where nothing changes or the server of that name is someone else's. Keys of yours
/// in Codealong's entry (`enabled`, `startup_timeout_sec`) and everything else keep their text,
/// comments included.
fn with_own(text: &str, own: &Own, on: bool) -> anyhow::Result<Option<String>> {
    use toml_edit::{value, Array, DocumentMut, Item, Table};
    let mut doc: DocumentMut = text.parse()?;
    let command = own.command();
    let there = doc.get("mcp_servers").and_then(|s| s.get(own.name));
    let args = |t: &Item| t.get("args").and_then(Item::as_array).map(|a| a.iter().map(|v| v.as_str().unwrap_or_default().to_string()).collect::<Vec<_>>());
    match there {
        Some(t) if t.get("command").and_then(Item::as_str) != Some(command.as_str()) => return Ok(None),
        Some(t) if on && args(t).as_ref() == Some(&own.args) => return Ok(None),
        None if !on => return Ok(None),
        _ => {}
    }
    if !on {
        if let Some(servers) = doc.get_mut("mcp_servers").and_then(Item::as_table_like_mut) {
            servers.remove(own.name);
        }
        return Ok(Some(doc.to_string()));
    }
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        // Each server its own `[mcp_servers.<name>]`, as `codex mcp add` writes them.
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let Some(servers) = servers.as_table_like_mut() else { anyhow::bail!("its `mcp_servers` isn't a table") };
    let new = !servers.contains_key(own.name);
    if new {
        servers.insert(own.name, Item::Table(Table::new()));
    }
    let Some(entry) = servers.get_mut(own.name).and_then(Item::as_table_like_mut) else { anyhow::bail!("its `mcp_servers.{}` isn't a table", own.name) };
    entry.insert("command", value(command));
    entry.insert("args", value(Array::from_iter(own.args.iter().map(String::as_str))));
    // Codex gives a server 10 seconds to start, and `npx` fetching chrome-devtools-mcp the first
    // time takes longer. Put in once, so a time of yours stays.
    if new {
        entry.insert("startup_timeout_sec", value(STARTUP_TIMEOUT_SEC));
    }
    Ok(Some(doc.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_it_can_call_are_listed() {
        // As 0.160.1's app-server answered, cut short.
        let answer = json!({ "apps": [
            { "id": "connector_0001", "runtimeName": "Gmail", "enabled": true, "callable": true },
            { "id": "asdk_app_0002", "runtimeName": "Kestrel", "enabled": false, "callable": true },
            { "id": "connector_0003", "runtimeName": "Drafts", "enabled": true, "callable": false },
        ] });
        assert_eq!(installed(&answer), vec![Server::new("Gmail", "ChatGPT app")]);
        assert!(installed(&json!({})).is_empty());
    }

    #[test]
    fn config_toml_gives_its_servers_and_the_plugins_it_turns_on() {
        let dir = std::env::temp_dir().join(format!("codealong-codex-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(
            &file,
            "model = \"gpt-6\"\n\n[plugins.\"atlas@acme-plugins\"]\nenabled = true\n\n[plugins.\"off@acme-plugins\"]\nenabled = false\n\n[plugins.\"../x@acme\"]\nenabled = true\n\n[mcp_servers.northwind]\ncommand = \"northwind\"\n\n[mcp_servers.northwind.env]\nKEY = \"1\"\n\n[mcp_servers.parked]\nurl = \"https://mcp.example.com\"\nenabled = false\n",
        )
        .unwrap();
        let read = config(&file).unwrap();
        assert_eq!(servers_in(&read["mcp_servers"], "f").iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["northwind"]);
        assert_eq!(plugins(&read), [("atlas".to_string(), "acme-plugins".to_string())]);
        assert_eq!(config(&dir.join("missing.toml")), Ok(Value::Null));
        std::fs::write(&file, "[[[").unwrap();
        assert!(config(&file).unwrap_err().ends_with("doesn't parse"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn codex_chrome_status_and_mcp_setup_preserve_existing_config_toml() {
        use crate::chrome::{Env, RemoteDebugging};
        use crate::model::{ChromeSetupKind, ChromeState};
        let dir = crate::fixtures::scratch("codex-chrome-status");
        let home = dir.join("codex");
        std::fs::create_dir_all(&home).unwrap();
        let file = home.join("config.toml");
        let before = "# keep me\nmodel = \"gpt-5.5\"\n";
        std::fs::write(&file, before).unwrap();

        let acct = AccountCfg {
            name: "codex".into(),
            harness: "codex".into(),
            home: home.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
        };
        let env_off = Env {
            data_dir: dir.join("Chrome"),
            profiles: Vec::new(),
            remote: RemoteDebugging { chrome_installed: true, chrome_major: Some(158), has_npx: true, ..Default::default() },
        };
        let unconfigured = chrome_status(&acct, &dir, &env_off);
        assert_eq!(unconfigured.state, ChromeState::NotConfigured);
        assert_eq!(unconfigured.setup, Some(ChromeSetupKind::AddChromeMcp));

        // Adding chrome-devtools MCP preserves comments and is idempotent.
        assert_eq!(add_chrome_devtools_mcp_in(&file).unwrap(), McpChange::Added);
        assert_eq!(add_chrome_devtools_mcp_in(&file).unwrap(), McpChange::Unchanged);
        let after = std::fs::read_to_string(&file).unwrap();
        assert!(after.contains("# keep me") && after.contains("chrome-devtools-mcp@latest"), "{after}");

        // With MCP present and remote debugging off => NeedsSetup + EnableRemoteDebugging.
        let needs_dbg = chrome_status(&acct, &dir, &env_off);
        assert_eq!(needs_dbg.state, ChromeState::NeedsSetup);
        assert_eq!(needs_dbg.setup, Some(ChromeSetupKind::EnableRemoteDebugging));

        // With remote debugging on => Ready.
        let env_on = Env { remote: RemoteDebugging { user_enabled: true, ..env_off.remote.clone() }, ..env_off };
        let ready = chrome_status(&acct, &dir, &env_on);
        assert_eq!(ready.state, ChromeState::Ready);
        assert_eq!(ready.setup, None);
    }

    #[test]
    fn codealongs_server_goes_in_beside_yours_and_comes_out_alone() {
        let own = Own { name: "chrome-devtools", command: PathBuf::from("/Users/me/Library/Application Support/Codealong/plugin-marketplace/plugin/bin/codealong"), args: vec!["browser".into(), "mcp".into()] };
        let names = |text: &str| {
            let mut names = servers_in(&serde_json::to_value(toml::from_str::<toml::Table>(text).unwrap()).unwrap()["mcp_servers"], "f").into_iter().map(|s| s.name).collect::<Vec<_>>();
            names.sort();
            names
        };
        // None yet: a table of its own, which reads back as a server.
        let ours = format!("[mcp_servers.chrome-devtools]\ncommand = \"{}\"\nargs = [\"browser\", \"mcp\"]\nstartup_timeout_sec = 60\n", own.command());
        let made = with_own("", &own, true).unwrap().unwrap();
        assert_eq!(made, ours);
        assert_eq!(names(&made), ["chrome-devtools"]);
        assert_eq!(with_own(&made, &own, true).unwrap(), None, "there already");

        // Yours stay as they were, comments and all.
        let yours = "# my settings\nmodel = \"gpt-6\"\n\n[mcp_servers.northwind]\ncommand = \"northwind\" # the one\n\n[projects.\"/r\"]\ntrust_level = \"trusted\"\n";
        let both = with_own(yours, &own, true).unwrap().unwrap();
        assert_eq!(both.replace(&format!("{ours}\n"), ""), yours, "beside your other servers: {both}");
        assert_eq!(names(&both), ["chrome-devtools", "northwind"]);
        // A key of yours in Codealong's entry stays as its command is brought up to date.
        let tuned = both.replace("args = [\"browser\", \"mcp\"]", "args = [\"browser\"]").replace("startup_timeout_sec = 60", "startup_timeout_sec = 90");
        let back = with_own(&tuned, &own, true).unwrap().unwrap();
        assert!(back.contains("startup_timeout_sec = 90") && !back.contains("= 60") && back.contains("args = [\"browser\", \"mcp\"]"), "{back}");

        // Out again: only Codealong's goes.
        let out = with_own(&both, &own, false).unwrap().unwrap();
        assert_eq!(names(&out), ["northwind"]);
        assert_eq!(out, yours);
        assert_eq!(with_own(yours, &own, false).unwrap(), None);
        assert_eq!(with_own(&with_own("", &own, false).unwrap().unwrap_or_default(), &own, false).unwrap(), None);

        // A chrome-devtools of your own is never changed or taken out.
        let theirs = "[mcp_servers.chrome-devtools]\ncommand = \"npx\"\nargs = [\"chrome-devtools-mcp@latest\"]\n";
        assert_eq!(with_own(theirs, &own, true).unwrap(), None);
        assert_eq!(with_own(theirs, &own, false).unwrap(), None);
        assert!(with_own("[[[", &own, true).is_err());

        // Through the file, in a made-up account folder.
        let home = crate::fixtures::scratch("codex-own-mcp");
        assert!(!put_own(&home, &own, false).unwrap());
        assert!(!home.join("config.toml").exists(), "nothing to take out makes no file");
        assert!(put_own(&home, &own, true).unwrap());
        let read = config(&home.join("config.toml")).unwrap();
        assert_eq!(servers_in(&read["mcp_servers"], "f"), vec![Server::new("chrome-devtools", "f")]);
        assert!(!put_own(&home, &own, true).unwrap());
        assert!(put_own(&home, &own, false).unwrap());
        assert!(servers_in(&config(&home.join("config.toml")).unwrap()["mcp_servers"], "f").is_empty());
    }

    #[test]
    fn codex_setup_preserves_disabled_custom_entry_inline_table_and_concurrent_trust() {
        use crate::chrome::{Env, RemoteDebugging};
        use crate::model::{ChromeSetupKind, ChromeState};
        let dir = crate::fixtures::scratch("codex-chrome-preserve");
        let env_on = Env {
            data_dir: dir.join("Chrome"),
            profiles: Vec::new(),
            remote: RemoteDebugging { chrome_installed: true, chrome_major: Some(158), user_enabled: true, has_npx: true, ..Default::default() },
        };

        // 1. Disabled chrome-devtools with custom command/args/env is re-enabled in place.
        let disabled_home = dir.join("disabled");
        std::fs::create_dir_all(&disabled_home).unwrap();
        let disabled_file = disabled_home.join("config.toml");
        std::fs::write(
            &disabled_file,
            "[mcp_servers.chrome-devtools]\ncommand = \"/opt/custom-devtools\"\nargs = [\"--browserUrl\", \"http://127.0.0.1:9333\"]\nenabled = false\n\n[mcp_servers.chrome-devtools.env]\nFOO = \"bar\"\n",
        )
        .unwrap();
        let disabled_acct = AccountCfg {
            name: "codex".into(),
            harness: "codex".into(),
            home: disabled_home.to_string_lossy().into_owned(),
            command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None,
        };
        let st = chrome_status(&disabled_acct, &dir, &env_on);
        assert_eq!(st.state, ChromeState::NeedsSetup);
        assert_eq!(st.label, "Chrome MCP disabled");
        assert_eq!(st.setup, Some(ChromeSetupKind::AddChromeMcp));

        assert_eq!(add_chrome_devtools_mcp_in(&disabled_file).unwrap(), McpChange::Reenabled);
        let text = std::fs::read_to_string(&disabled_file).unwrap();
        assert!(text.contains("/opt/custom-devtools") && text.contains("9333") && text.contains("FOO = \"bar\"") && text.contains("enabled = true"), "{text}");
        assert_eq!(chrome_status(&disabled_acct, &dir, &env_on).state, ChromeState::Ready);

        // 2. Inline mcp_servers table preserves existing inline servers.
        let inline_file = dir.join("inline.toml");
        std::fs::write(&inline_file, "mcp_servers = { northwind = { command = \"northwind\" } }\n").unwrap();
        assert_eq!(add_chrome_devtools_mcp_in(&inline_file).unwrap(), McpChange::Added);
        let inline_parsed = config(&inline_file).unwrap();
        assert_eq!(inline_parsed["mcp_servers"]["northwind"]["command"], "northwind");
        assert_eq!(inline_parsed["mcp_servers"]["chrome-devtools"]["command"], "npx");

        // 3. Playwright configured for Firefox is not reported as Chrome ready.
        let ff_home = dir.join("firefox");
        std::fs::create_dir_all(&ff_home).unwrap();
        std::fs::write(ff_home.join("config.toml"), "[mcp_servers.playwright]\ncommand = \"npx\"\nargs = [\"-y\", \"@playwright/mcp@latest\", \"--browser\", \"firefox\"]\n").unwrap();
        let ff_acct = AccountCfg { home: ff_home.to_string_lossy().into_owned(), ..disabled_acct.clone() };
        assert_eq!(chrome_status(&ff_acct, &dir, &env_on).state, ChromeState::NotConfigured);
        let ff_cfg = config(&ff_home.join("config.toml")).unwrap();
        assert!(crate::chrome::playwright_targets_non_chrome(&ff_cfg["mcp_servers"]));

        // 4. Concurrent trust_folder and add_chrome_devtools_mcp_in share one lock so both survive.
        let shared_home = dir.join("shared-home");
        let repo = shared_home.join("work").join("app");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let shared_cfg = dir.join("shared.toml");
        std::fs::write(&shared_cfg, "model = \"gpt-5.5\"\n").unwrap();
        let (cfg_a, cfg_b) = (shared_cfg.clone(), shared_cfg.clone());
        let (repo_a, home_a) = (repo.clone(), shared_home.clone());
        let t1 = std::thread::spawn(move || super::super::trust::trust_folder(&cfg_a, &repo_a, &home_a).unwrap());
        let t2 = std::thread::spawn(move || add_chrome_devtools_mcp_in(&cfg_b).unwrap());
        t1.join().unwrap();
        t2.join().unwrap();
        let merged = config(&shared_cfg).unwrap();
        assert!(merged["projects"].as_object().is_some_and(|p| !p.is_empty()), "{merged}");
        assert_eq!(merged["mcp_servers"]["chrome-devtools"]["command"], "npx", "{merged}");
    }
}
