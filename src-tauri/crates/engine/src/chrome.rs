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
pub const ASIDE_BUNDLE_ID: &str = crate::aside::APP_BUNDLE_ID;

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

/// Opens a browser window for `profile` without navigating to a URL, using `open -g -n` on macOS
/// so a cold browser launch stays in the background. When Chrome is already running, its singleton
/// handoff can still activate Chrome as it creates the new window, so callers that want focus to
/// stay on the user's current app restore the previous frontmost app (`chrometabs.rs`).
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

fn linux_command(browser: Browser) -> Result<&'static str> {
    match browser {
        Browser::Chrome => Ok("google-chrome"),
        // Aside Browser is not supported on Linux; `aside` on PATH is the agent CLI (`aside::CLI`),
        // where `aside <url>` would start an agent run instead of opening a browser window.
        Browser::Aside => Err(os::only_on_macos("Opening Aside Browser")),
    }
}

fn windows_command(browser: Browser) -> String {
    match browser {
        Browser::Chrome => ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|d| std::path::PathBuf::from(d).join("Google/Chrome/Application/chrome.exe"))
            .find(|p| p.is_file())
            .map_or_else(|| "chrome".to_string(), |p| p.to_string_lossy().into_owned()),
        Browser::Aside => crate::aside::windows_command(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
