//! Chromium browser profiles (Google Chrome and Aside Browser), and opening a page in one of
//! them. A worktree's app often signs in with one Google account and not another, so a preview
//! can name the profile it opens in: its project's `chrome_profile` in config.toml, or its
//! worktree's own (previews.rs). A link into the app, in a conversation or a PR's description,
//! opens there too (`board::app_of_link`). An account can name the profile signed in to it, and
//! the pages its sessions made open there (`AccountCfg::chrome_profile`, `engine::link_opens`).
//! A link's right-click menu offers every Chrome and Aside profile (lib.rs `chrome_profiles`,
//! `open_in_chrome`), listing whichever matches `[apps] browser` first.
//!
//! Both Chrome and Aside (a Chromium fork) list their profiles in `Local State` (JSON) under
//! `profile.info_cache`, keyed by folder (`Default`, `Profile 12`), each with the `name` its
//! profile picker shows and the account signed in to it (`user_name`); `profile.profiles_order`
//! is the picker's order. Chrome profiles keep plain IDs (`"Work"`) for backwards compatibility;
//! Aside profiles prefix `"aside:"` (`"aside:Work"`) so identically named profiles across both
//! browsers never collide.
//!
//! A running app only gets arguments when a new copy starts, so the page opens through `open -n`
//! with `--profile-directory`: the new copy hands the URL to the running browser, which opens it
//! in that profile's window, and quits. LaunchServices starts it, so it's never Codealong's child.
//! On Linux and Windows the browser's command takes the same arguments (`os::open::start_detached`).

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use crate::os::{self, open::App, Os};
use crate::util::home;

pub const BUNDLE_ID: &str = "com.google.Chrome";
pub const ASIDE_BUNDLE_ID: &str = "at.studio.AsideBrowser";
pub const REMOTE_DEBUGGING_URL: &str = "chrome://inspect/#remote-debugging";
pub const EXTENSIONS_URL: &str = "chrome://extensions";
pub const MIN_REMOTE_DEBUGGING_MAJOR: u32 = 144;

/// Which Chromium browser owns a profile or opens links.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BrowserKind"))]
#[serde(rename_all = "lowercase")]
pub enum Browser {
    #[default]
    Chrome,
    Aside,
}

impl Browser {
    pub fn word(self) -> &'static str {
        match self {
            Browser::Chrome => "Chrome",
            Browser::Aside => "Aside",
        }
    }

    pub fn from_id(id: &str) -> Option<Browser> {
        match id.trim().to_ascii_lowercase().as_str() {
            "chrome" => Some(Browser::Chrome),
            "aside" => Some(Browser::Aside),
            _ => None,
        }
    }

    pub fn bundle_id(self) -> &'static str {
        match self {
            Browser::Chrome => BUNDLE_ID,
            Browser::Aside => ASIDE_BUNDLE_ID,
        }
    }

    pub fn data_dir(self) -> PathBuf {
        match self {
            Browser::Chrome => data_dir(),
            Browser::Aside => aside_data_dir(),
        }
    }

    pub fn installed(self) -> bool {
        match self {
            Browser::Chrome => crate::detect::app("Google Chrome.app").is_some() || data_dir().join("Local State").is_file(),
            Browser::Aside => crate::detect::app("Aside.app").is_some() || aside_data_dir().join("Local State").is_file(),
        }
    }
}

/// A Chrome or Aside Browser profile, as config.toml and the pickers name it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ChromeProfile"))]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// What config.toml names it by: for Chrome, its name (or folder when duplicated); for Aside,
    /// `"aside:<name>"` (or `"aside:<folder>"`) so identical names across browsers don't collide.
    pub id: String,
    /// The name the browser's profile picker shows.
    pub name: String,
    /// Its folder in the browser's data folder: `Default`, `Profile 12`.
    pub dir: String,
    /// The account signed in to it.
    pub email: Option<String>,
    /// Which browser owns this profile (`"chrome"` or `"aside"`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub browser: Browser,
}

/// Chrome's data folder, with a folder for each profile and `Local State`.
pub fn data_dir() -> PathBuf {
    crate::os::dirs::app_data(&home(), "Google/Chrome", "google-chrome", "Local/Google/Chrome/User Data")
}

/// The port Chrome takes debugging connections on while remote debugging is on: the first line of
/// `DevToolsActivePort` in its data folder, which chrome-devtools-mcp's `--autoConnect` reads too
/// (the second is the browser's path on it).
pub fn debugging_port() -> Option<u16> {
    port_in(&std::fs::read_to_string(data_dir().join("DevToolsActivePort")).ok()?)
}

fn port_in(active_port: &str) -> Option<u16> {
    active_port.lines().next()?.trim().parse().ok().filter(|&p| p > 0)
}

/// Aside Browser's Chromium data folder, with a folder for each profile and `Local State`.
pub fn aside_data_dir() -> PathBuf {
    crate::os::dirs::app_data(&home(), "Aside", "aside", "Local/Aside/User Data")
}

/// Profiles of one Chromium browser in its picker's order; none when not set up here.
pub fn profiles_of(browser: Browser) -> Vec<Profile> {
    std::fs::read_to_string(browser.data_dir().join("Local State")).map(|t| parse_for(&t, browser)).unwrap_or_default()
}

/// Profile folders Chrome currently records as active (`profile.last_active_profiles` in
/// `Local State`), or `None` when `Local State` isn't present or has no list.
pub fn active_profiles_in(root: &std::path::Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(root.join("Local State")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let arr = v.pointer("/profile/last_active_profiles")?.as_array()?;
    Some(arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
}

/// Chrome's profiles in its picker's order; none when Chrome isn't set up here.
pub fn profiles() -> Vec<Profile> {
    profiles_of(Browser::Chrome)
}

/// All Chromium browser profiles (Chrome and Aside), ordering `preferred`'s browser first
/// (Chrome first when `None`).
pub fn all_profiles(preferred: Option<Browser>) -> Vec<Profile> {
    let order = match preferred {
        Some(Browser::Aside) => [Browser::Aside, Browser::Chrome],
        _ => [Browser::Chrome, Browser::Aside],
    };
    order.into_iter().flat_map(profiles_of).collect()
}

/// Choices for `[apps] browser` in Settings › General: system default plus installed browsers.
pub fn browser_profiles() -> Vec<crate::config::Profile> {
    let mut out = vec![crate::config::Profile { id: String::new(), name: "System default".into() }];
    if Browser::Aside.installed() {
        out.push(crate::config::Profile { id: "aside".into(), name: "Aside".into() });
    }
    if Browser::Chrome.installed() {
        out.push(crate::config::Profile { id: "chrome".into(), name: "Chrome".into() });
    }
    out
}

pub fn parse_for(text: &str, browser: Browser) -> Vec<Profile> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    let Some(cache) = v.pointer("/profile/info_cache").and_then(|c| c.as_object()) else { return Vec::new() };
    let order: Vec<&str> = v.pointer("/profile/profiles_order").and_then(|o| o.as_array()).map(|o| o.iter().filter_map(|d| d.as_str()).collect()).unwrap_or_default();
    let mut dirs: Vec<&String> = cache.keys().collect();
    // The picker's order, then any it doesn't list by folder.
    dirs.sort_by_key(|d| (order.iter().position(|o| o == d).unwrap_or(usize::MAX), d.as_str()));
    let text = |d: &serde_json::Value, key: &str| d.get(key).and_then(|x| x.as_str()).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string);
    let mut out: Vec<Profile> = dirs
        .into_iter()
        .map(|dir| {
            let d = &cache[dir];
            Profile { id: String::new(), name: text(d, "name").unwrap_or_else(|| dir.clone()), dir: dir.clone(), email: text(d, "user_name"), browser }
        })
        .collect();
    let names: Vec<String> = out.iter().map(|p| p.name.to_lowercase()).collect();
    for p in &mut out {
        let shared = names.iter().filter(|n| **n == p.name.to_lowercase()).count() > 1;
        let base = if shared { p.dir.clone() } else { p.name.clone() };
        p.id = match browser {
            Browser::Chrome => base,
            Browser::Aside => format!("aside:{base}"),
        };
    }
    out
}

fn strip_browser_prefix(wanted: &str) -> (Option<Browser>, &str) {
    let w = wanted.trim();
    if let Some((head, rest)) = w.split_once(':') {
        if let Some(browser) = Browser::from_id(head) {
            return (Some(browser), rest.trim());
        }
    }
    (None, w)
}

fn find_in_browser<'a>(profiles: &'a [Profile], browser: Browser, q: &str) -> Option<&'a Profile> {
    let of = |p: &&Profile| p.browser == browser;
    profiles
        .iter()
        .filter(of)
        .find(|p| p.name.eq_ignore_ascii_case(q))
        .or_else(|| profiles.iter().filter(of).find(|p| p.email.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(q))))
        .or_else(|| profiles.iter().filter(of).find(|p| p.dir.eq_ignore_ascii_case(q)))
}

/// The profile `wanted` names: `"aside:<name>"` matches Aside profiles only, `"chrome:<name>"`
/// Chrome only, and a bare name prefers Chrome (for backwards compatibility) then Aside.
pub fn find<'a>(profiles: &'a [Profile], wanted: &str) -> Option<&'a Profile> {
    let (explicit, q) = strip_browser_prefix(wanted);
    if q.is_empty() {
        return None;
    }
    match explicit {
        Some(browser) => find_in_browser(profiles, browser, q),
        None => find_in_browser(profiles, Browser::Chrome, q).or_else(|| find_in_browser(profiles, Browser::Aside, q)),
    }
}

/// The profile `wanted` names on this machine, or why there's none, in words.
pub fn resolve(wanted: &str) -> Result<Profile> {
    let all = all_profiles(None);
    resolve_in(&all, wanted)
}

fn resolve_in(all: &[Profile], wanted: &str) -> Result<Profile> {
    let (explicit, q) = strip_browser_prefix(wanted);
    let browser = explicit.unwrap_or(Browser::Chrome);
    if let Some(p) = find(all, wanted) {
        return Ok(p.clone());
    }
    let matching: Vec<&Profile> = all.iter().filter(|p| p.browser == browser).collect();
    if matching.is_empty() {
        bail!("{} lists no profiles on this machine, so nothing can open in “{}”.", browser.word(), q);
    }
    let names: Vec<&str> = matching.iter().map(|p| p.name.as_str()).collect();
    Err(anyhow!("{} has no profile named “{}”. Its profiles: {}.", browser.word(), q, names.join(", ")))
}

/// Formats a browser profile setting (e.g. `"Work"`, `"aside:Work"`) as `"Chrome's Work profile"`
/// or `"Aside's Work profile"`, using a matched profile when `profiles` is supplied, else the
/// `aside:` / `chrome:` prefix (defaulting to Chrome for bare names).
pub fn profile_phrase(wanted: &str, profiles: Option<&[Profile]>) -> String {
    if let Some(list) = profiles {
        if let Some(p) = find(list, wanted) {
            return format!("{}'s {} profile", p.browser.word(), p.name);
        }
    }
    let (browser, q) = strip_browser_prefix(wanted);
    let b = browser.unwrap_or(Browser::Chrome);
    format!("{}'s {q} profile", b.word())
}

/// Opens a web page in one of Chrome's or Aside's profiles, starting the browser if it isn't running.
pub fn open(url: &str, profile: &Profile) -> Result<()> {
    let dir = format!("--profile-directory={}", profile.dir);
    let opened = match os::current() {
        Os::MacOs => os::open::launch(App::Id(profile.browser.bundle_id()), true, &[&dir, url], Duration::from_secs(10)),
        Os::Linux => linux_command(profile.browser).and_then(|cmd| os::open::start_detached(cmd, &[&dir, url], Duration::from_secs(10))),
        Os::Windows => os::open::start_detached(&windows_command(profile.browser), &[&dir, url], Duration::from_secs(10)),
    };
    opened.map_err(|e| anyhow!("Couldn't open {url} in {}'s {} profile: {e}", profile.browser.word(), profile.name))
}

/// `open` behind the window you're in, as far as Chrome lets it: one that's running may still bring
/// its own window forward (`open_profile_background`).
pub fn open_background(url: &str, profile: &Profile) -> Result<()> {
    if os::current() != Os::MacOs {
        return open(url, profile);
    }
    let dir = format!("--profile-directory={}", profile.dir);
    let opened = os::open::launch_background(App::Id(profile.browser.bundle_id()), true, &[&dir, url], Duration::from_secs(10));
    opened.map_err(|e| anyhow!("Couldn't open {url} in {}'s {} profile: {e}", profile.browser.word(), profile.name))
}

/// Opens a browser window for `profile` without navigating to a URL, using `open -g -n` on macOS
/// so a cold browser launch stays in the background. When Chrome is already running, its own
/// singleton handoff can still bring the new window forward (macOS doesn't let a background hook
/// process force focus back to another app).
pub fn open_profile_background(profile: &Profile) -> Result<()> {
    let dir = format!("--profile-directory={}", profile.dir);
    let opened = match os::current() {
        Os::MacOs => os::open::launch_background(App::Id(profile.browser.bundle_id()), true, &[&dir], Duration::from_secs(10)),
        Os::Linux => linux_command(profile.browser).and_then(|cmd| os::open::start_detached(cmd, &[&dir], Duration::from_secs(10))),
        Os::Windows => os::open::start_detached(&windows_command(profile.browser), &[&dir], Duration::from_secs(10)),
    };
    opened.map_err(|e| anyhow!("Couldn't open {}'s {} profile: {e}", profile.browser.word(), profile.name))
}

/// Opens a web page in `browser`, in whichever profile it opens pages in.
pub fn open_page_in(url: &str, browser: Browser) -> Result<()> {
    let opened = match os::current() {
        Os::MacOs => os::open::in_app(App::Id(browser.bundle_id()), Some(url), Duration::from_secs(10)),
        Os::Linux => linux_command(browser).and_then(|cmd| os::open::start_detached(cmd, &[url], Duration::from_secs(10))),
        Os::Windows => os::open::start_detached(&windows_command(browser), &[url], Duration::from_secs(10)),
    };
    opened.map_err(|e| anyhow!("Couldn't open {url} in {}: {e}", browser.word()))
}

/// Opens a web page in Chrome, in whichever profile it opens pages in.
pub fn open_page(url: &str) -> Result<()> {
    open_page_in(url, Browser::Chrome)
}

/// Opens `chrome://inspect/#remote-debugging` in Google Chrome so the user can toggle native
/// remote debugging on. Passes the `chrome://` URL via `--args` on macOS so LaunchServices hands
/// it directly to Chrome instead of rejecting the `chrome:` scheme.
pub fn open_remote_debugging() -> Result<()> {
    let opened = match os::current() {
        Os::MacOs => os::open::launch(App::Id(BUNDLE_ID), true, &[REMOTE_DEBUGGING_URL], Duration::from_secs(10)),
        Os::Linux => linux_command(Browser::Chrome).and_then(|cmd| os::open::start_detached(cmd, &[REMOTE_DEBUGGING_URL], Duration::from_secs(10))),
        Os::Windows => os::open::start_detached(&windows_command(Browser::Chrome), &[REMOTE_DEBUGGING_URL], Duration::from_secs(10)),
    };
    opened.map_err(|e| anyhow!("Couldn't open {REMOTE_DEBUGGING_URL} in Chrome: {e}"))
}

/// Install/enable state of a Chrome extension inside one Chrome profile directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionState {
    Missing,
    Disabled,
    Enabled,
}

/// Checks whether any extension in `ext_ids` is installed and enabled in `root/<dir>` by reading
/// Chrome's `Secure Preferences` / `Preferences` and `Extensions/<id>` directory. `Enabled` wins
/// over `Disabled` wins over `Missing` across multiple IDs.
pub fn extension_state_in(root: &std::path::Path, dir: &str, ext_ids: &[&str]) -> ExtensionState {
    let profile_path = root.join(dir);
    let prefs: Vec<serde_json::Value> = ["Secure Preferences", "Preferences"]
        .iter()
        .filter_map(|name| std::fs::read_to_string(profile_path.join(name)).ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    let mut best = ExtensionState::Missing;
    for id in ext_ids {
        let state = one_extension_state(&profile_path, &prefs, id);
        if state == ExtensionState::Enabled {
            return ExtensionState::Enabled;
        }
        if state == ExtensionState::Disabled {
            best = ExtensionState::Disabled;
        }
    }
    best
}

fn one_extension_state(profile_path: &std::path::Path, prefs: &[serde_json::Value], ext_id: &str) -> ExtensionState {
    let entry = prefs.iter().find_map(|p| p.pointer(&format!("/extensions/settings/{ext_id}")).filter(|v| v.is_object()));
    let Some(ext) = entry else { return ExtensionState::Missing };
    let ext_dir = profile_path.join("Extensions").join(ext_id);
    let has_version = std::fs::read_dir(&ext_dir).ok().is_some_and(|rd| rd.flatten().any(|e| e.file_type().is_ok_and(|t| t.is_dir())));
    let pref_path_ok = ext.get("path").and_then(|v| v.as_str()).is_some_and(|p| {
        let raw = std::path::Path::new(p);
        raw.is_dir() || profile_path.join("Extensions").join(raw).is_dir()
    });
    if !has_version && !pref_path_ok {
        return ExtensionState::Missing;
    }
    let state_disabled = ext.get("state").and_then(|v| v.as_i64()) == Some(0);
    let reasons_disabled = match ext.get("disable_reasons") {
        Some(serde_json::Value::Array(a)) => !a.is_empty(),
        Some(serde_json::Value::Number(n)) => n.as_i64().is_some_and(|v| v != 0),
        _ => false,
    };
    if state_disabled || reasons_disabled { ExtensionState::Disabled } else { ExtensionState::Enabled }
}

/// Registration state of a Chromium native messaging host manifest (`<name>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeHostState {
    Present,
    Missing,
    /// Couldn't verify registration (e.g. `reg.exe` wasn't reachable on Windows).
    Unverified,
}

/// Checks whether a Chromium native messaging host (`name`) is registered: under
/// `root/NativeMessagingHosts/<name>.json` on macOS/Linux, or in the Windows Registry
/// (`HKCU`/`HKLM` `Software\Google\Chrome\NativeMessagingHosts\<name>`) on Windows.
pub fn native_host_state_in(root: &std::path::Path, name: &str) -> NativeHostState {
    if os::current() == Os::Windows {
        return match crate::os::system::chrome_native_host_registered(name) {
            Some(true) => NativeHostState::Present,
            Some(false) => NativeHostState::Missing,
            None => NativeHostState::Unverified,
        };
    }
    if root.join("NativeMessagingHosts").join(format!("{name}.json")).is_file() {
        NativeHostState::Present
    } else {
        NativeHostState::Missing
    }
}

/// Machine-wide Chrome DevTools remote-debugging readiness (Chrome 144+ `chrome://inspect/#remote-debugging`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteDebugging {
    pub chrome_installed: bool,
    pub chrome_major: Option<u32>,
    /// `Local State` `devtools.remote_debugging.user-enabled` (persisted toggle).
    pub user_enabled: bool,
    /// `DevToolsActivePort` exists (debugging endpoint currently active).
    pub active_port: bool,
    /// `Local State` `devtools.remote_debugging.allowed == false` (blocked by enterprise policy).
    pub policy_blocked: bool,
    /// `npx` is reachable on `PATH` / login shell (required to launch `chrome-devtools-mcp`).
    pub has_npx: bool,
}

impl RemoteDebugging {
    pub fn is_enabled(&self) -> bool {
        self.user_enabled || self.active_port
    }

    pub fn is_too_old(&self) -> bool {
        self.chrome_major.is_some_and(|v| v < MIN_REMOTE_DEBUGGING_MAJOR)
    }

    pub fn is_ready(&self) -> bool {
        self.chrome_installed && !self.policy_blocked && !self.is_too_old() && self.is_enabled() && self.has_npx
    }

    /// Returns a `ChromeStatus` describing why Chrome remote debugging isn't ready yet for
    /// `subject` (e.g. "Antigravity" or "chrome-devtools MCP"), or `None` when ready.
    pub fn blocker(&self, subject: &str, uses_npx: bool) -> Option<crate::model::ChromeStatus> {
        use crate::model::{ChromeSetupKind, ChromeState, ChromeStatus};
        if !self.chrome_installed {
            return Some(ChromeStatus {
                state: ChromeState::NotConfigured,
                label: "Chrome not installed".into(),
                detail: format!("Install Google Chrome ({MIN_REMOTE_DEBUGGING_MAJOR}+) to let {subject} drive Chrome."),
                setup: None,
                setup_label: None,
            });
        }
        if self.policy_blocked {
            return Some(ChromeStatus {
                state: ChromeState::NeedsSetup,
                label: "Blocked by policy".into(),
                detail: "Chrome’s enterprise policy disables remote debugging (RemoteDebuggingAllowed).".into(),
                setup: None,
                setup_label: None,
            });
        }
        if let Some(major) = self.chrome_major.filter(|&v| v < MIN_REMOTE_DEBUGGING_MAJOR) {
            return Some(ChromeStatus {
                state: ChromeState::NeedsSetup,
                label: "Update Chrome".into(),
                detail: format!("Remote debugging needs Google Chrome {MIN_REMOTE_DEBUGGING_MAJOR} or later (found {major})."),
                setup: None,
                setup_label: None,
            });
        }
        if uses_npx && !self.has_npx {
            return Some(ChromeStatus {
                state: ChromeState::NeedsSetup,
                label: "No npx on PATH".into(),
                detail: format!("Install Node.js so npx is on PATH for {subject}."),
                setup: None,
                setup_label: None,
            });
        }
        if !self.is_enabled() {
            return Some(ChromeStatus {
                state: ChromeState::NeedsSetup,
                label: "Remote debugging off".into(),
                detail: format!("Turn on remote debugging in Chrome ({REMOTE_DEBUGGING_URL}) so {subject} can attach to your Chrome tabs."),
                setup: Some(ChromeSetupKind::EnableRemoteDebugging),
                setup_label: Some("Enable in Chrome".into()),
            });
        }
        None
    }
}

/// Reads Chrome's `Local State` and `DevToolsActivePort` under `root`.
pub fn remote_debugging_in(root: &std::path::Path, chrome_installed: bool, chrome_major: Option<u32>, has_npx: bool) -> RemoteDebugging {
    let mut out = RemoteDebugging {
        chrome_installed,
        chrome_major,
        active_port: root.join("DevToolsActivePort").is_file(),
        has_npx,
        ..Default::default()
    };
    if let Ok(text) = std::fs::read_to_string(root.join("Local State")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            out.user_enabled = v.pointer("/devtools/remote_debugging/user-enabled").and_then(|x| x.as_bool()) == Some(true)
                || v.pointer("/devtools/remote_debugging/enabled").and_then(|x| x.as_bool()) == Some(true);
            out.policy_blocked = v.pointer("/devtools/remote_debugging/allowed").and_then(|x| x.as_bool()) == Some(false);
        }
    }
    out
}

/// Reads Chrome's major version from `Google Chrome.app/Contents/Info.plist` on macOS (pure file
/// read, no subprocess). Returns `None` on other platforms or if unreadable.
pub fn chrome_major_version() -> Option<u32> {
    if os::current() != Os::MacOs {
        return None;
    }
    let plist = crate::detect::app("Google Chrome.app")?.join("Contents/Info.plist");
    let text = std::fs::read_to_string(plist).ok()?;
    chrome_major_version_from_plist(&text)
}

fn chrome_major_version_from_plist(text: &str) -> Option<u32> {
    let key = "<key>CFBundleShortVersionString</key>";
    let after = text.split_once(key)?.1;
    let start = after.find("<string>")? + "<string>".len();
    let end = after[start..].find("</string>")?;
    after[start..start + end].trim().split('.').next()?.parse().ok()
}

pub fn remote_debugging() -> RemoteDebugging {
    let has_npx = crate::detect::on_user_path("npx") || crate::detect::shell_finds("npx");
    remote_debugging_in(&data_dir(), Browser::Chrome.installed(), chrome_major_version(), has_npx)
}

/// Snapshot of local Chrome state read once per `accounts()` call and injected directly in tests
/// so harness `chrome_status` checks never read real Chrome state under tests.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub data_dir: PathBuf,
    pub profiles: Vec<Profile>,
    pub remote: RemoteDebugging,
}

impl Env {
    pub fn read() -> Self {
        let dir = data_dir();
        let profiles = all_profiles(None);
        let remote = remote_debugging();
        Self { data_dir: dir, profiles, remote }
    }
}

/// A browser-automation MCP server recognized in a harness's MCP config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserMcp {
    /// `chrome-devtools-mcp` configured with `--autoConnect` / `--auto-connect` (uses Chrome's
    /// native remote debugging).
    ChromeDevToolsAutoConnect { name: String, uses_npx: bool },
    /// `chrome-devtools-mcp` running standalone / with `--browserUrl` or `--userDataDir`.
    ChromeDevTools { name: String, uses_npx: bool },
    /// `@playwright/mcp` / Playwright MCP server.
    Playwright { name: String, uses_npx: bool },
}

/// A recognized Chrome-compatible browser MCP server and whether it is currently enabled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserMcpEntry {
    pub mcp: BrowserMcp,
    pub enabled: bool,
}

impl BrowserMcp {
    pub fn name(&self) -> &str {
        match self {
            BrowserMcp::ChromeDevToolsAutoConnect { name, .. } | BrowserMcp::ChromeDevTools { name, .. } | BrowserMcp::Playwright { name, .. } => name,
        }
    }
}

fn is_mcp_entry_enabled(cfg: &serde_json::Value) -> bool {
    cfg.get("disabled").and_then(|v| v.as_bool()) != Some(true) && cfg.get("enabled").and_then(|v| v.as_bool()) != Some(false)
}

/// Classifies an MCP server map (`mcpServers` JSON or `[mcp_servers]` TOML converted to JSON)
/// into the best Chrome-compatible browser automation server, preferring enabled entries over
/// disabled ones so callers can offer an explicit re-enable without overwriting custom settings.
/// Playwright servers explicitly configured for a non-Chrome browser (`--browser firefox|webkit|…`)
/// are ignored.
pub fn find_browser_mcp_entry(map: &serde_json::Value) -> Option<BrowserMcpEntry> {
    let obj = map.as_object()?;
    let mut enabled_fallback = None;
    let mut disabled_devtools = None;
    let mut disabled_fallback = None;
    for (name, cfg) in obj {
        let Some(found) = classify_mcp_entry(name, cfg) else { continue };
        if is_mcp_entry_enabled(cfg) {
            if matches!(found, BrowserMcp::ChromeDevToolsAutoConnect { .. }) {
                return Some(BrowserMcpEntry { mcp: found, enabled: true });
            }
            enabled_fallback.get_or_insert(BrowserMcpEntry { mcp: found, enabled: true });
        } else if matches!(found, BrowserMcp::ChromeDevToolsAutoConnect { .. } | BrowserMcp::ChromeDevTools { .. }) {
            disabled_devtools.get_or_insert(BrowserMcpEntry { mcp: found, enabled: false });
        } else {
            disabled_fallback.get_or_insert(BrowserMcpEntry { mcp: found, enabled: false });
        }
    }
    enabled_fallback.or(disabled_devtools).or(disabled_fallback)
}

/// Classifies an enabled MCP server map into the first recognized Chrome-compatible browser server.
#[cfg(test)]
pub fn find_browser_mcp(map: &serde_json::Value) -> Option<BrowserMcp> {
    find_browser_mcp_entry(map).filter(|e| e.enabled).map(|e| e.mcp)
}

/// Returns true when an enabled Playwright MCP entry in `map` explicitly targets a non-Chrome
/// browser (such as Firefox, WebKit, or Edge), so Playwright transcripts from that account don't
/// emit Chrome chips that would open in the user's signed-in Chrome profile.
pub fn playwright_targets_non_chrome(map: &serde_json::Value) -> bool {
    let Some(obj) = map.as_object() else { return false };
    obj.iter().any(|(name, cfg)| {
        if !is_mcp_entry_enabled(cfg) {
            return false;
        }
        let cmd = cfg.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let args: Vec<&str> = cfg.get("args").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        is_playwright_mcp(name, cmd, &args) && playwright_browser_arg(cfg, &args).is_some_and(|b| !is_chrome_playwright_browser(&b))
    })
}

fn is_playwright_mcp(name: &str, cmd: &str, args: &[&str]) -> bool {
    let joined = format!("{} {}", cmd, args.join(" ")).to_ascii_lowercase();
    let lname = name.to_ascii_lowercase();
    joined.contains("@playwright/mcp") || joined.contains("playwright-mcp") || lname == "playwright" || lname.contains("playwright-mcp")
}

fn playwright_browser_arg(cfg: &serde_json::Value, args: &[&str]) -> Option<String> {
    let mut it = args.iter().copied();
    while let Some(a) = it.next() {
        let lower = a.to_ascii_lowercase();
        if lower == "--browser" {
            if let Some(val) = it.next().map(str::trim).filter(|v| !v.is_empty()) {
                return Some(val.to_string());
            }
        } else if let Some(val) = lower.strip_prefix("--browser=").map(str::trim).filter(|v| !v.is_empty()) {
            return Some(val.to_string());
        }
    }
    cfg.pointer("/env/PLAYWRIGHT_MCP_BROWSER").and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

fn is_chrome_playwright_browser(browser: &str) -> bool {
    matches!(browser.to_ascii_lowercase().as_str(), "chrome" | "chromium" | "chrome-beta" | "chrome-canary" | "chrome-dev" | "chrome-for-testing")
}

fn classify_mcp_entry(name: &str, cfg: &serde_json::Value) -> Option<BrowserMcp> {
    let cmd = cfg.get("command").and_then(|v| v.as_str()).unwrap_or("");
    let args: Vec<&str> = cfg.get("args").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let uses_npx = std::path::Path::new(cmd).file_name().and_then(|f| f.to_str()).is_some_and(|f| f.eq_ignore_ascii_case("npx") || f.eq_ignore_ascii_case("npx.cmd"));
    let joined = format!("{} {}", cmd, args.join(" ")).to_ascii_lowercase();
    let lname = name.to_ascii_lowercase();
    // `codealong browser mcp` ([browser] devtools_mcp) runs chrome-devtools-mcp by npx, connected
    // to the open Chrome unless what follows `--` picks another (cli/browser.rs).
    let program = std::path::Path::new(cmd).file_stem().and_then(|f| f.to_str()).unwrap_or("");
    if program == "codealong" && args.starts_with(&["browser", "mcp"]) {
        let name = name.to_string();
        return Some(if picks_a_browser(&args[2..]) { BrowserMcp::ChromeDevTools { name, uses_npx: true } } else { BrowserMcp::ChromeDevToolsAutoConnect { name, uses_npx: true } });
    }
    if joined.contains("chrome-devtools-mcp") || lname.contains("chrome-devtools") || lname.contains("chrome_devtools") {
        let auto = args.iter().any(|a| matches!(a.to_ascii_lowercase().as_str(), "--autoconnect" | "--auto-connect"));
        return Some(if auto {
            BrowserMcp::ChromeDevToolsAutoConnect { name: name.to_string(), uses_npx }
        } else {
            BrowserMcp::ChromeDevTools { name: name.to_string(), uses_npx }
        });
    }
    if is_playwright_mcp(name, cmd, &args) {
        if playwright_browser_arg(cfg, &args).is_some_and(|b| !is_chrome_playwright_browser(&b)) {
            return None;
        }
        return Some(BrowserMcp::Playwright { name: name.to_string(), uses_npx });
    }
    None
}

fn linux_command(browser: Browser) -> Result<&'static str> {
    match browser {
        Browser::Chrome => Ok("google-chrome"),
        // Aside Browser is not supported on Linux; `aside` on PATH is the agent CLI (`aside::CLI`),
        // where `aside <url>` would start an agent run instead of opening a browser window.
        Browser::Aside => Err(os::only_on_macos("Opening Aside Browser")),
    }
}

pub(crate) fn windows_command(browser: Browser) -> String {
    match browser {
        Browser::Chrome => ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|d| std::path::PathBuf::from(d).join("Google/Chrome/Application/chrome.exe"))
            .find(|p| p.is_file())
            .map_or_else(|| "chrome".to_string(), |p| p.to_string_lossy().into_owned()),
        Browser::Aside => ["LOCALAPPDATA", "ProgramFiles"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|d| PathBuf::from(d).join("Aside/Application/aside.exe"))
            .find(|p| p.is_file())
            .map_or_else(|| "aside".to_string(), |p| p.to_string_lossy().into_owned()),
    }
}

/// chrome-devtools-mcp's arguments that pick the browser it drives, where `codealong browser mcp`
/// would otherwise connect it to the Chrome that's open (`--autoConnect`).
pub(crate) const PICKS_A_BROWSER: [&str; 10] = ["--browserUrl", "--browser-url", "-u", "--wsEndpoint", "--ws-endpoint", "-w", "--isolated", "--executablePath", "--executable-path", "-e"];

/// The one of them that picks the Chrome that's open, in both its spellings.
pub(crate) const AUTO_CONNECT: [&str; 2] = ["--autoConnect", "--auto-connect"];

/// Whether chrome-devtools-mcp's arguments `extra` pick its browser themselves.
pub fn picks_a_browser(extra: &[impl AsRef<str>]) -> bool {
    picks(extra, &AUTO_CONNECT) || picks(extra, &PICKS_A_BROWSER)
}

/// Whether one of `options` is among the arguments `extra`, as `--name` or `--name=value`.
pub(crate) fn picks(extra: &[impl AsRef<str>], options: &[&str]) -> bool {
    extra.iter().any(|a| options.iter().any(|p| a.as_ref() == *p || a.as_ref().starts_with(&format!("{p}="))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `DevToolsActivePort` as Chrome writes it: the port, then the browser's path on it.
    #[test]
    fn the_debugging_port_is_the_files_first_line() {
        assert_eq!(port_in("9222\n/devtools/browser/abc\n"), Some(9222));
        assert_eq!(port_in("0\n"), None);
        assert_eq!(port_in(""), None);
        assert_eq!(port_in("nine\n"), None);
    }

    const STATE: &str = r#"{"profile": {
        "profiles_order": ["Default", "Profile 12", "Profile 3", "Profile 4"],
        "info_cache": {
            "Profile 3": {"name": "Dev", "user_name": ""},
            "Default": {"name": "Gwen", "user_name": "me@example.com"},
            "Profile 12": {"name": "Work", "user_name": "me@work.example"},
            "Profile 4": {"name": "dev"},
            "Profile 9": {"name": "Spare"}
        }
    }}"#;

    const ASIDE_STATE: &str = r#"{"profile": {
        "profiles_order": ["Default", "Profile 1"],
        "info_cache": {
            "Default": {"name": "Work", "user_name": "me@work.example"},
            "Profile 1": {"name": "Personal", "user_name": "me@home.example"}
        }
    }}"#;

    #[test]
    fn reads_profiles_in_the_pickers_order() {
        let all = parse_for(STATE, Browser::Chrome);
        let dirs: Vec<&str> = all.iter().map(|p| p.dir.as_str()).collect();
        assert_eq!(dirs, ["Default", "Profile 12", "Profile 3", "Profile 4", "Profile 9"]);
        assert_eq!(all[0].email.as_deref(), Some("me@example.com"));
        assert_eq!(all[2].email, None);
        // Two profiles share a name, so config.toml names each by its folder.
        let ids: Vec<&str> = all.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["Gwen", "Work", "Profile 3", "Profile 4", "Spare"]);
        assert!(parse_for("{}", Browser::Chrome).is_empty());
        assert!(parse_for("not json", Browser::Chrome).is_empty());

        // Aside profiles prefix "aside:" so identically named Work profiles never collide.
        let aside = parse_for(ASIDE_STATE, Browser::Aside);
        assert_eq!(aside.iter().map(|p| (p.id.as_str(), p.browser)).collect::<Vec<_>>(), vec![("aside:Work", Browser::Aside), ("aside:Personal", Browser::Aside)]);
    }

    #[test]
    fn finds_a_profile_by_name_account_folder_or_browser_prefix() {
        let mut all = parse_for(STATE, Browser::Chrome);
        all.extend(parse_for(ASIDE_STATE, Browser::Aside));
        let hit = |w: &str| find(&all, w).map(|p| (p.browser, p.dir.as_str()));
        // Bare name prefers Chrome for backwards compatibility.
        assert_eq!(hit("work"), Some((Browser::Chrome, "Profile 12")));
        assert_eq!(hit(" Work "), Some((Browser::Chrome, "Profile 12")));
        assert_eq!(hit("me@work.example"), Some((Browser::Chrome, "Profile 12")));
        assert_eq!(hit("profile 3"), Some((Browser::Chrome, "Profile 3")));
        assert_eq!(hit("Default"), Some((Browser::Chrome, "Default")));
        // Explicit "aside:" targets Aside even when Chrome shares the name or email.
        assert_eq!(hit("aside:Work"), Some((Browser::Aside, "Default")));
        assert_eq!(hit("aside:me@home.example"), Some((Browser::Aside, "Profile 1")));
        assert_eq!(hit("aside:Profile 1"), Some((Browser::Aside, "Profile 1")));
        // Bare name only in Aside falls back cleanly to Aside.
        assert_eq!(hit("Personal"), Some((Browser::Aside, "Profile 1")));
        assert_eq!(hit("Nope"), None);
        assert!(resolve_in(&all, "Nope").unwrap_err().to_string().contains("Its profiles: Gwen, Work, Dev"));
        assert!(resolve_in(&all, "aside:Nope").unwrap_err().to_string().contains("Aside has no profile named “Nope”"));
        assert!(resolve_in(&[], "Work").unwrap_err().to_string().contains("no profiles"));
    }

    #[test]
    fn formats_profile_phrases_for_chrome_and_aside() {
        let mut all = parse_for(STATE, Browser::Chrome);
        all.extend(parse_for(ASIDE_STATE, Browser::Aside));
        assert_eq!(profile_phrase("Work", None), "Chrome's Work profile");
        assert_eq!(profile_phrase("aside:Work", None), "Aside's Work profile");
        assert_eq!(profile_phrase("chrome:Dev", None), "Chrome's Dev profile");
        assert_eq!(profile_phrase("aside:me@home.example", Some(&all)), "Aside's Personal profile");
        assert_eq!(profile_phrase("Personal", Some(&all)), "Aside's Personal profile");
    }

    /// A page opens in a Chrome or Aside profile through macOS's `open`, with the browser's own
    /// arguments, and a failure says where it was going.
    #[test]
    fn a_page_opens_in_a_chrome_or_aside_profile_through_macos_open() {
        use crate::launch::stage::{play, Sent, Setup};
        let ok = |_: &Sent| Ok(String::new());
        let no = |s: &Sent| if s.what == "/usr/bin/open" { Err("/usr/bin/open no such app".to_string()) } else { Ok(String::new()) };
        let profile = Profile { id: "Work".into(), name: "Work".into(), dir: "Profile 12".into(), email: None, browser: Browser::Chrome };
        let aside_profile = Profile { id: "aside:Work".into(), name: "Work".into(), dir: "Default".into(), email: None, browser: Browser::Aside };
        let other = profile.clone();
        let p = play(Setup::default(), ok, move || (open("http://localhost:3000", &profile), open("http://localhost:3000", &aside_profile)));
        p.got.0.unwrap();
        p.got.1.unwrap();
        assert_eq!(
            p.log,
            [
                r#"/usr/bin/open ["-n", "-b", "com.google.Chrome", "--args", "--profile-directory=Profile 12", "http://localhost:3000"] (10s)"#,
                r#"/usr/bin/open ["-n", "-b", "at.studio.AsideBrowser", "--args", "--profile-directory=Default", "http://localhost:3000"] (10s)"#,
            ]
        );
        let p = play(Setup::default(), no, move || open("http://localhost:3000", &other));
        assert_eq!(p.got.unwrap_err().to_string(), "Couldn't open http://localhost:3000 in Chrome's Work profile: /usr/bin/open no such app");
    }

    #[test]
    fn linux_refuses_aside_browser_instead_of_running_the_aside_cli() {
        let aside_profile = Profile { id: "aside:Work".into(), name: "Work".into(), dir: "Default".into(), email: None, browser: Browser::Aside };
        let played = crate::launch::stage::play(
            Default::default(),
            |_| Ok(String::new()),
            || {
                os::as_if(Os::Linux, || {
                    let page_err = open_page_in("https://example.com", Browser::Aside).unwrap_err().to_string();
                    let prof_err = open("https://example.com", &aside_profile).unwrap_err().to_string();
                    (page_err, prof_err)
                })
            },
        );
        assert!(played.log.is_empty(), "must not spawn `aside` CLI on Linux: {:?}", played.log);
        assert!(played.got.0.contains("Couldn't open https://example.com in Aside"));
        assert!(played.got.1.contains("Couldn't open https://example.com in Aside's Work profile"));
    }

    #[test]
    fn reads_active_profiles_and_opens_profile_in_background() {
        let root = crate::fixtures::scratch("chrome-active-profiles");
        std::fs::write(
            root.join("Local State"),
            r#"{"profile":{"last_active_profiles":["Profile 12","Profile 14"]}}"#,
        )
        .unwrap();
        assert_eq!(active_profiles_in(&root), Some(vec!["Profile 12".into(), "Profile 14".into()]));

        let work = Profile { id: "Work".into(), name: "Work".into(), dir: "Profile 12".into(), email: None, browser: Browser::Chrome };
        let played = crate::launch::stage::play(Default::default(), |_| Ok(String::new()), || {
            os::as_if(Os::MacOs, || open_profile_background(&work))
        });
        played.got.unwrap();
        assert_eq!(played.log.len(), 1);
        assert!(played.log[0].contains("-g") && played.log[0].contains("-n") && played.log[0].contains("--profile-directory=Profile 12"), "{:?}", played.log);
    }

    #[test]
    fn reads_remote_debugging_extension_state_and_plist_version() {
        let root = crate::fixtures::scratch("chrome-readiness");
        assert!(!remote_debugging_in(&root, true, Some(158), true).is_ready());

        // Local State user-enabled toggle makes remote debugging ready.
        std::fs::write(root.join("Local State"), r#"{"devtools":{"remote_debugging":{"user-enabled":true}}}"#).unwrap();
        let ready = remote_debugging_in(&root, true, Some(158), true);
        assert!(ready.user_enabled && ready.is_ready() && !ready.policy_blocked && !ready.is_too_old());

        // Enterprise policy block overrides user-enabled.
        std::fs::write(root.join("Local State"), r#"{"devtools":{"remote_debugging":{"user-enabled":true,"allowed":false}}}"#).unwrap();
        let blocked = remote_debugging_in(&root, true, Some(158), true);
        assert!(blocked.policy_blocked && !blocked.is_ready());

        // Active DevToolsActivePort counts even before Local State flushes.
        std::fs::write(root.join("Local State"), r#"{}"#).unwrap();
        std::fs::write(root.join("DevToolsActivePort"), "9222\n/devtools/browser/abc\n").unwrap();
        assert!(remote_debugging_in(&root, true, Some(144), true).is_ready());
        assert!(!remote_debugging_in(&root, true, Some(143), true).is_ready());

        // Extension enabled vs disabled vs missing in Secure Preferences.
        let ext = "fcoeoabgfenejglbffodgkkbkcdhcgfn";
        let prof = root.join("Profile 1");
        std::fs::create_dir_all(prof.join("Extensions").join(ext).join("1.0.0_0")).unwrap();
        std::fs::write(
            prof.join("Secure Preferences"),
            format!(r#"{{"extensions":{{"settings":{{"{ext}":{{"disable_reasons":[],"path":"{ext}/1.0.0_0"}}}}}}}}"#),
        )
        .unwrap();
        assert_eq!(extension_state_in(&root, "Profile 1", &[ext]), ExtensionState::Enabled);

        std::fs::write(
            prof.join("Secure Preferences"),
            format!(r#"{{"extensions":{{"settings":{{"{ext}":{{"disable_reasons":[1],"state":0,"path":"{ext}/1.0.0_0"}}}}}}}}"#),
        )
        .unwrap();
        assert_eq!(extension_state_in(&root, "Profile 1", &[ext]), ExtensionState::Disabled);
        assert_eq!(extension_state_in(&root, "Profile 1", &["otherext"]), ExtensionState::Missing);

        // Info.plist major version extraction.
        let plist = "<plist><dict><key>CFBundleShortVersionString</key>\n\t<string>158.0.8127.108</string></dict></plist>";
        assert_eq!(chrome_major_version_from_plist(plist), Some(158));

        // Opening remote debugging passes chrome:// URL via --args on macOS.
        let played = crate::launch::stage::play(Default::default(), |_| Ok(String::new()), || {
            os::as_if(Os::MacOs, open_remote_debugging)
        });
        played.got.unwrap();
        assert!(played.log[0].contains("--args") && played.log[0].contains(REMOTE_DEBUGGING_URL), "{:?}", played.log);
    }

    #[test]
    fn classifies_browser_mcp_servers() {
        let map = serde_json::json!({
            "disabled-chrome": { "command": "npx", "args": ["-y", "chrome-devtools-mcp@latest", "--autoConnect"], "disabled": true },
            "pw": { "command": "npx", "args": ["-y", "@playwright/mcp@latest"] },
            "chrome-devtools": { "command": "npx", "args": ["-y", "chrome-devtools-mcp@latest", "--autoConnect"] },
        });
        assert_eq!(
            find_browser_mcp(&map),
            Some(BrowserMcp::ChromeDevToolsAutoConnect { name: "chrome-devtools".into(), uses_npx: true })
        );
        let pw_only = serde_json::json!({
            "pw": { "command": "npx", "args": ["-y", "@playwright/mcp@latest"] },
            "off": { "command": "npx", "args": ["chrome-devtools-mcp"], "enabled": false },
        });
        assert_eq!(
            find_browser_mcp(&pw_only),
            Some(BrowserMcp::Playwright { name: "pw".into(), uses_npx: true })
        );
        // Codealong's own, which runs chrome-devtools-mcp by npx, connected to the open Chrome.
        let shim = "/Users/me/Library/Application Support/Codealong/plugin-marketplace/plugin/bin/codealong";
        let own = serde_json::json!({ "chrome-devtools": { "command": shim, "args": ["browser", "mcp"] } });
        assert_eq!(find_browser_mcp(&own), Some(BrowserMcp::ChromeDevToolsAutoConnect { name: "chrome-devtools".into(), uses_npx: true }));
        let isolated = serde_json::json!({ "browser": { "command": "codealong", "args": ["browser", "mcp", "--", "--isolated"] } });
        assert_eq!(find_browser_mcp(&isolated), Some(BrowserMcp::ChromeDevTools { name: "browser".into(), uses_npx: true }));

        // Non-Chrome Playwright (--browser firefox / webkit) is not reported as Chrome-ready.
        let pw_firefox = serde_json::json!({
            "playwright": { "command": "npx", "args": ["-y", "@playwright/mcp@latest", "--browser", "firefox"] },
        });
        assert_eq!(find_browser_mcp_entry(&pw_firefox), None);
        assert!(playwright_targets_non_chrome(&pw_firefox));
        assert!(!playwright_targets_non_chrome(&pw_only));

        // Disabled chrome-devtools entry is still surfaced with enabled = false so setup re-enables
        // it in place instead of overwriting custom settings.
        let disabled_only = serde_json::json!({
            "chrome-devtools": { "command": "custom-devtools", "args": ["--autoConnect"], "enabled": false },
        });
        assert_eq!(
            find_browser_mcp_entry(&disabled_only),
            Some(BrowserMcpEntry {
                mcp: BrowserMcp::ChromeDevToolsAutoConnect { name: "chrome-devtools".into(), uses_npx: false },
                enabled: false,
            })
        );
    }

    #[test]
    fn windows_native_host_state_distinguishes_missing_and_unverified() {
        let root = crate::fixtures::scratch("win-nmh-state");
        crate::procs::stand_in::set(Some(Box::new(|_, _, _, _| Err(anyhow!("reg.exe ERROR: The system was unable to find the specified registry key or value.")))));
        assert_eq!(os::as_if(Os::Windows, || native_host_state_in(&root, "com.anthropic.claude_code_browser_extension")), NativeHostState::Missing);

        crate::procs::stand_in::set(Some(Box::new(|_, _, _, _| Err(anyhow!("couldn't start reg.exe: not found")))));
        assert_eq!(os::as_if(Os::Windows, || native_host_state_in(&root, "com.anthropic.claude_code_browser_extension")), NativeHostState::Unverified);

        let manifest = root.join("host.json");
        std::fs::write(&manifest, "{}").unwrap();
        let manifest_str = manifest.to_string_lossy().into_owned();
        crate::procs::stand_in::set(Some(Box::new(move |_, args, _, _| {
            Ok(format!("\n{}\n    (Default)    REG_SZ    {manifest_str}\n", args[1]))
        })));
        assert_eq!(os::as_if(Os::Windows, || native_host_state_in(&root, "com.anthropic.claude_code_browser_extension")), NativeHostState::Present);
        crate::procs::stand_in::set(None);
    }
}
