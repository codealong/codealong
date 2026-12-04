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

use serde_json::{json, Value};

use crate::config::AccountCfg;
use crate::mcp::{plugin_folder, servers_in, Mcp, Server};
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

/// Chrome browser automation readiness for a Codex account: checks `[mcp_servers]` for
/// `chrome-devtools-mcp` / `@playwright/mcp` and `[plugins."browser@openai-bundled"]` + the
/// ChatGPT Chrome extension.
pub fn chrome_status(account: &AccountCfg, user_home: &Path, env: &crate::chrome::Env) -> crate::model::ChromeStatus {
    use crate::chrome::{Browser, BrowserMcp, ExtensionState};
    use crate::model::{ChromeSetupKind, ChromeState, ChromeStatus};
    let acct_home = crate::util::expand_in(&account.home, user_home);
    let file = acct_home.join("config.toml");
    let cfg = config(&file).unwrap_or(Value::Null);
    match crate::chrome::find_browser_mcp(&cfg["mcp_servers"]) {
        Some(BrowserMcp::ChromeDevToolsAutoConnect { name, uses_npx }) => {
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
        Some(BrowserMcp::ChromeDevTools { name, uses_npx }) => {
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
        Some(BrowserMcp::Playwright { name, uses_npx }) => {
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
    if has_bundled && crate::chrome::has_native_host_in(&env.data_dir, CODEX_NATIVE_HOST) {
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

/// Adds `[mcp_servers.chrome-devtools]` (`npx -y chrome-devtools-mcp@latest --autoConnect`) to a
/// Codex `config.toml`, keeping existing comments and formatting intact. Returns `false` if a
/// `chrome-devtools` MCP server is already configured.
pub fn add_chrome_devtools_mcp_in(file: &Path) -> anyhow::Result<bool> {
    use toml_edit::{table, value, Array, DocumentMut, Item, Table};
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    if let Ok(parsed) = config(file) {
        if matches!(crate::chrome::find_browser_mcp(&parsed["mcp_servers"]), Some(crate::chrome::BrowserMcp::ChromeDevToolsAutoConnect { .. } | crate::chrome::BrowserMcp::ChromeDevTools { .. })) {
            return Ok(false);
        }
    }
    let mut doc: DocumentMut = text.parse()?;
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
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
    let mut out = doc.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    crate::util::write_whole(file, &out)?;
    Ok(true)
}

pub fn setup_chrome(account: &AccountCfg, kind: crate::model::ChromeSetupKind) -> anyhow::Result<String> {
    use crate::model::ChromeSetupKind;
    match kind {
        ChromeSetupKind::EnableRemoteDebugging => {
            crate::chrome::open_remote_debugging()?;
            Ok(format!("Opened {} in Chrome. Turn on “Allow remote debugging for this browser instance”, then switch back here.", crate::chrome::REMOTE_DEBUGGING_URL))
        }
        ChromeSetupKind::AddChromeMcp => {
            let file = account.home_path().join("config.toml");
            let added = add_chrome_devtools_mcp_in(&file)?;
            let where_file = tilde(&file);
            if !crate::chrome::remote_debugging().is_enabled() {
                crate::chrome::open_remote_debugging()?;
                return Ok(format!("Added chrome-devtools MCP to {where_file} and opened {} in Chrome. Turn on remote debugging, then switch back here.", crate::chrome::REMOTE_DEBUGGING_URL));
            }
            Ok(if added {
                format!("Added chrome-devtools MCP to {where_file}. Codex is ready to drive Chrome.")
            } else {
                format!("chrome-devtools MCP is already configured in {where_file}.")
            })
        }
        ChromeSetupKind::InstallExtension => anyhow::bail!("Codex uses Chrome DevTools MCP or the ChatGPT browser extension."),
    }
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
        assert!(add_chrome_devtools_mcp_in(&file).unwrap());
        assert!(!add_chrome_devtools_mcp_in(&file).unwrap());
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
}
