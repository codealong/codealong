//! The Chrome tabs a Claude Code session drives through Claude in Chrome, read from its
//! transcript, and bringing them back: its tab in whichever window of whichever profile holds
//! it, or its last page again in that profile once its tabs are gone.
//!
//! Each result of the extension's tools ends with a "Tab Context" block: the tab the call acted
//! on (`- Executed on tabId: N`) and the tabs of the session's tab group, one a line (`• tabId N:
//! "title" ("url")`), none once they're closed. `tabs_context_mcp` also answers JSON with the
//! group's id (`{"availableTabs":[…],"selectedTabId":N,"tabGroupId":G}`). Chrome gives a tab one
//! id for extensions and for AppleScript (both `SessionTabHelper`'s), unique across all its
//! profiles' windows while it runs, so AppleScript finds the tab by it.
//!
//! Which profile the tabs are in comes from the extension's storage in each profile (LevelDB
//! under `Local Extension Settings/<extension id>`): its `tabGroups` record has each group it
//! made, `{"<main tab id>":{"chromeGroupId":G,…}}`, and `bridgeDeviceId` is the id
//! `list_connected_browsers` and `select_browser` name that profile's browser by. The files are
//! read as bytes: the log is plain, and the tables' compression leaves most numbers whole. The
//! extension forgets a group once it's gone, and a few days on its storage no longer has it;
//! then each profile's History (SQLite, which Chrome holds locked, so it's read as immutable)
//! says which profile visited the session's last page, and when.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde_json::Value;

use crate::chrome;
use crate::model::{BrowserTab, ChromeTabs, TabBrowser};

/// Text a transcript line has when it's worth decoding here: a call to one of Claude in Chrome's
/// tools, or what its results say. Other tools' output can say the same (a search of these very
/// transcripts), so a result counts only when it answers one of its calls.
pub const NEEDLES: [&str; 7] = ["claude-in-chrome__", "Tab Context:", "availableTabs", "deviceId", "tab group no longer exists", "Selected browser", "Connected to browser"];

/// Calls waiting for their results that a session keeps track of: a result follows its call
/// within the turn, so more are ones that never got one.
const CALLS_KEPT: usize = 64;

/// Claude in Chrome's extension, from the Chrome Web Store, and the two other builds its native
/// host lets in.
const EXTENSIONS: [&str; 3] = ["fcoeoabgfenejglbffodgkkbkcdhcgfn", "dihbgbndebgnbjfmelmegjepbnkhlgni", "dngcpimnedloihjnnfngkgjoidhnaolf"];

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub id: i64,
    pub title: String,
    pub url: String,
}

/// What a session's lines say about its Chrome tabs, as of the last of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Use {
    /// Its group's tabs, the one it last acted on first; empty once they're closed.
    pub tabs: Vec<Tab>,
    /// The page it last acted on, kept after its tabs close.
    pub page: Option<Tab>,
    pub group: Option<i64>,
    /// The browser it picked, by the extension's device id.
    pub device: Option<String>,
    /// The browsers the last `list_connected_browsers` named, as (device id, name):
    /// `switch_browser` answers with a name.
    browsers: Vec<(String, String)>,
    /// Claude in Chrome's calls whose results haven't come, by tool-use id.
    calls: Vec<String>,
    /// When it last used Chrome.
    pub at: i64,
    /// The profile's folder, once the extension's storage said (`Storage::profile_of`).
    pub profile: Option<String>,
}

impl Use {
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty() && self.page.is_none()
    }

    /// What the board shows, or none when there's nothing to bring back: no tab open, and no
    /// web page to open again. `profiles` names the profile, when Chrome has more than one.
    pub fn for_board(&self, profiles: &[chrome::Profile]) -> Option<ChromeTabs> {
        let page = self.page.as_ref().or(self.tabs.first());
        let url = page.map(|p| p.url.clone()).unwrap_or_default();
        if self.tabs.is_empty() && !is_web(&url) {
            return None;
        }
        let profile = self.profile.as_ref().and_then(|dir| profiles.iter().find(|p| &p.dir == dir));
        Some(ChromeTabs {
            tabs: self.tabs.iter().map(|t| t.id).collect(),
            url,
            title: page.map(|p| p.title.clone()).unwrap_or_default(),
            profile: profile.filter(|_| profiles.len() > 1).map(|p| p.name.clone()),
            profile_dir: self.profile.clone(),
            at: self.at,
        })
    }
    /// Unified browser tabs for a session's header chips: each live tab in its tab group
    /// (active tab first, hiding blank/new-tab placeholders when real pages exist), or the last
    /// visited web page marked closed (`open: false`) once the group's tabs have closed.
    pub fn browser_tabs(&self, profiles: &[chrome::Profile]) -> Vec<BrowserTab> {
        let profile = self
            .profile
            .as_ref()
            .and_then(|dir| profiles.iter().find(|p| &p.dir == dir))
            .filter(|_| profiles.len() > 1)
            .map(|p| p.name.clone());
        if !self.tabs.is_empty() {
            let has_real = self.tabs.iter().any(|t| !is_blank(&t.url));
            return self
                .tabs
                .iter()
                .filter(|t| !has_real || !is_blank(&t.url))
                .map(|t| BrowserTab {
                    browser: TabBrowser::Chrome,
                    tab_id: Some(t.id.to_string()),
                    window_id: None,
                    url: t.url.clone(),
                    title: t.title.clone(),
                    profile: profile.clone(),
                    profile_dir: self.profile.clone(),
                    open: true,
                    at: self.at,
                })
                .collect();
        }
        let Some(page) = self.page.as_ref().filter(|p| is_web(&p.url)) else {
            return Vec::new();
        };
        vec![BrowserTab {
            browser: TabBrowser::Chrome,
            tab_id: None,
            window_id: None,
            url: page.url.clone(),
            title: page.title.clone(),
            profile,
            profile_dir: self.profile.clone(),
            open: false,
            at: self.at,
        }]
    }
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn is_blank(url: &str) -> bool {
    url.is_empty() || url == "about:blank" || url == "chrome://newtab/" || url == "chrome://newtab"
}

/// Folds lines a session just wrote into `u`; says whether they changed anything. Most
/// sessions never call Claude in Chrome, and their lines are passed over whole.
pub fn fold_text(u: &mut Use, text: &str) -> bool {
    if u.calls.is_empty() && !text.contains(NEEDLES[0]) {
        return false;
    }
    let mut changed = false;
    for line in text.lines() {
        changed |= fold(u, line);
    }
    changed
}

/// Folds one transcript line into `u`; says whether it changed anything. A line is decoded when
/// it calls one of Claude in Chrome's tools, or may be the result of a call waiting for one.
pub fn fold(u: &mut Use, line: &str) -> bool {
    let call = line.contains(NEEDLES[0]);
    if !call && (u.calls.is_empty() || !NEEDLES[1..].iter().any(|n| line.contains(n))) {
        return false;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else { return false };
    let Some(parts) = v.pointer("/message/content").and_then(Value::as_array) else { return false };
    let before = u.clone();
    let at = v.get("timestamp").and_then(Value::as_str).and_then(crate::util::parse_rfc3339_ms).unwrap_or(0);
    for p in parts {
        match p.get("type").and_then(Value::as_str) {
            Some("tool_use") => {
                let Some(name) = p.get("name").and_then(Value::as_str).filter(|n| n.contains("claude-in-chrome__")) else { continue };
                if let Some(id) = p.get("id").and_then(Value::as_str) {
                    if u.calls.len() >= CALLS_KEPT {
                        u.calls.remove(0);
                    }
                    u.calls.push(id.to_string());
                }
                if name.ends_with("__select_browser") {
                    if let Some(d) = p.pointer("/input/deviceId").and_then(Value::as_str) {
                        u.device = Some(d.to_string());
                    }
                }
            }
            Some("tool_result") => {
                let Some(i) = p.get("tool_use_id").and_then(Value::as_str).and_then(|id| u.calls.iter().position(|c| c == id)) else { continue };
                u.calls.remove(i);
                let text = match p.get("content") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(a)) => a.iter().filter_map(|x| x.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
                    _ => continue,
                };
                if result(u, &text) {
                    u.at = u.at.max(at);
                }
            }
            _ => {}
        }
    }
    *u != before
}

/// Takes in one tool result's text; says whether it was one of Claude in Chrome's.
fn result(u: &mut Use, text: &str) -> bool {
    let mut seen = false;
    if let Some(i) = text.find("{\"availableTabs\"") {
        if let Some(Ok(v)) = serde_json::Deserializer::from_str(&text[i..]).into_iter::<Value>().next() {
            if let Some(g) = v.get("tabGroupId").and_then(Value::as_i64) {
                u.group = Some(g);
            }
            let active = v.get("selectedTabId").and_then(Value::as_i64);
            let tabs: Vec<Tab> = v
                .get("availableTabs")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|t| Some(Tab { id: t.get("tabId")?.as_i64()?, title: str_of(t, "title"), url: str_of(t, "url") })).collect())
                .unwrap_or_default();
            set_tabs(u, tabs, active);
            seen = true;
        }
    }
    if let Some(i) = text.rfind("Tab Context:") {
        let (tabs, active) = tab_context(&text[i..]);
        set_tabs(u, tabs, active);
        seen = true;
    }
    if text.contains("tab group no longer exists") {
        u.tabs.clear();
        seen = true;
    }
    if text.trim_start().starts_with('[') && text.contains("\"deviceId\"") {
        if let Ok(list) = serde_json::from_str::<Vec<Value>>(text.trim()) {
            u.browsers = list.iter().filter_map(|b| Some((str_of(b, "deviceId"), b.get("name")?.as_str()?.to_string()))).collect();
            if let Some(b) = list.iter().find(|b| b.get("inUse").and_then(Value::as_bool) == Some(true)) {
                u.device = Some(str_of(b, "deviceId"));
            }
            seen = true;
        }
    }
    // `switch_browser` and `select_browser` answer with the browser's name.
    for lead in ["Selected browser \"", "Connected to browser \""] {
        if let Some(name) = text.strip_prefix(lead).and_then(|r| r.split('"').next()) {
            if let Some((d, _)) = u.browsers.iter().find(|(_, n)| n == name) {
                u.device = Some(d.clone());
            }
            seen = true;
        }
    }
    seen
}

fn str_of(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// The tabs listed after "Tab Context:" and the one the call acted on.
fn tab_context(block: &str) -> (Vec<Tab>, Option<i64>) {
    let mut tabs = Vec::new();
    let mut active = None;
    for line in block.lines().skip(1) {
        let l = line.trim();
        if l.is_empty() || l == "- Available tabs:" {
            continue;
        }
        if let Some(n) = l.strip_prefix("- Executed on tabId:") {
            active = n.trim().parse().ok();
        } else if let Some(rest) = l.strip_prefix("• tabId ") {
            // `N: "title" ("url")`. A URL has no quote in it; a title may.
            let Some((id, rest)) = rest.split_once(": ") else { break };
            let Some(body) = rest.strip_prefix('"').and_then(|r| r.strip_suffix("\")")) else { break };
            let Some(cut) = body.rfind("\" (\"") else { break };
            let Ok(id) = id.parse() else { break };
            tabs.push(Tab { id, title: body[..cut].to_string(), url: body[cut + 4..].to_string() });
        } else {
            break;
        }
    }
    (tabs, active)
}

/// The group's tabs now, the one it acted on first, and that tab as its last page.
fn set_tabs(u: &mut Use, mut tabs: Vec<Tab>, active: Option<i64>) {
    if let Some(i) = active.and_then(|a| tabs.iter().position(|t| t.id == a)) {
        let t = tabs.remove(i);
        tabs.insert(0, t);
    }
    if let Some(first) = tabs.first() {
        u.page = Some(first.clone());
    }
    u.tabs = tabs;
}

/// What names the Chrome profile a session's tabs are in. The extension's storage in each
/// profile: every number of six digits or more in it (group and tab ids) and each
/// `bridgeDeviceId`, by the profile folder whose files have it, the newest file winning. Then
/// each profile's History, opened when first needed.
#[derive(Default)]
pub struct Clues {
    numbers: HashMap<i64, usize>,
    devices: HashMap<String, usize>,
    root: std::path::PathBuf,
    dirs: Vec<String>,
    history: Option<Vec<Option<Connection>>>,
}

/// How near a visit to a session's last page has to be to the time it used it, for History
/// to say which profile when more than one visited that page.
const VISIT_NEAR_MS: i64 = 30 * 60_000;

impl Clues {
    pub fn read() -> Clues {
        Self::read_in(&chrome::data_dir(), &chrome::profiles().into_iter().map(|p| p.dir).collect::<Vec<_>>())
    }

    fn read_in(root: &Path, dirs: &[String]) -> Clues {
        let mut s = Clues { root: root.to_path_buf(), dirs: dirs.to_vec(), ..Default::default() };
        let mut files: Vec<(std::time::SystemTime, usize, std::path::PathBuf)> = Vec::new();
        for (i, dir) in dirs.iter().enumerate() {
            for ext in EXTENSIONS {
                let Ok(entries) = std::fs::read_dir(root.join(dir).join("Local Extension Settings").join(ext)) else { continue };
                for e in entries.flatten() {
                    let p = e.path();
                    if matches!(p.extension().and_then(|x| x.to_str()), Some("log" | "ldb")) {
                        let at = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
                        files.push((at, i, p));
                    }
                }
            }
        }
        files.sort();
        let mut device_seqs: HashMap<(usize, String), (u64, u8)> = HashMap::new();
        for (_, i, p) in files {
            if let Ok(bytes) = std::fs::read(&p) {
                s.take(&bytes, i);
                if let Some(entries) = decode_leveldb_file(&p, &bytes) {
                    for (k, seq, typ, v) in entries {
                        if k == b"bridgeDeviceId" {
                            if typ == 1 {
                                if let Some(id) = uuid_in(&v) {
                                    let slot = device_seqs.entry((i, id)).or_insert((0, 0));
                                    if seq >= slot.0 {
                                        *slot = (seq, typ);
                                    }
                                }
                            }
                        } else if typ == 1 && k == b"tabGroups" {
                            s.take(&v, i);
                        }
                    }
                }
            }
        }
        for ((i, id), (_, typ)) in device_seqs {
            if typ == 1 {
                s.devices.insert(id, i);
            }
        }
        s
    }

    fn take(&mut self, b: &[u8], dir: usize) {
        let mut i = 0;
        while i < b.len() {
            if b[i].is_ascii_digit() {
                let start = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if (6..=18).contains(&(i - start)) {
                    if let Some(n) = std::str::from_utf8(&b[start..i]).ok().and_then(|t| t.parse().ok()) {
                        self.numbers.insert(n, dir);
                    }
                }
            } else {
                i += 1;
            }
        }
        for at in memchr::memmem::find_iter(b, b"bridgeDeviceId") {
            let after = &b[at + 14..b.len().min(at + 14 + 48)];
            if let Some(id) = uuid_in(after) {
                self.devices.insert(id, dir);
            }
        }
    }

    /// The profile folder a session's tabs are in: by its group, its tabs or the browser it
    /// picked in the extension's storage, else by who visited its last page in History.
    pub fn profile_of(&mut self, u: &Use) -> Option<String> {
        let number = |n: i64| self.numbers.get(&n.abs()).filter(|_| n.abs() >= 100_000);
        let stored = u
            .group
            .and_then(number)
            .or_else(|| u.tabs.iter().find_map(|t| number(t.id)))
            .or_else(|| u.device.as_ref().and_then(|d| self.devices.get(d)))
            .or_else(|| u.page.as_ref().and_then(|p| number(p.id)))
            .copied();
        let i = match stored {
            Some(i) => i,
            None => self.by_history(u.page.as_ref()?.url.as_str(), u.at)?,
        };
        Some(self.dirs[i].clone())
    }

    /// The profile whose History has `url`: the only one that visited it, or the one whose visit
    /// came clearly nearest `at` (ms).
    fn by_history(&mut self, url: &str, at: i64) -> Option<usize> {
        if !is_web(url) {
            return None;
        }
        let (root, dirs) = (&self.root, &self.dirs);
        let dbs = self.history.get_or_insert_with(|| dirs.iter().map(|d| open_history(&root.join(d).join("History"))).collect());
        // Chrome's times are microseconds since 1601.
        let at_us = (at + 11_644_473_600_000) * 1000;
        let mut near: Vec<(i64, usize)> = dbs
            .iter()
            .enumerate()
            .filter_map(|(i, db)| {
                let q = "SELECT MIN(ABS(v.visit_time - ?1)) FROM visits v JOIN urls u ON v.url = u.id WHERE u.url = ?2";
                let us: Option<i64> = db.as_ref()?.query_row(q, rusqlite::params![at_us, url], |r| r.get(0)).ok()?;
                us.map(|us| (us / 1000, i))
            })
            .collect();
        near.sort();
        match near.as_slice() {
            [(_, i)] => Some(*i),
            [(a, i), (b, _), ..] if *a <= VISIT_NEAR_MS && *b >= 3 * *a => Some(*i),
            _ => None,
        }
    }
}

/// A profile's History, read in place via the shared read-only SQLite opener (`harness::open_database`):
/// Chrome holds it locked while it runs, and `open_database` falls back to `?immutable=1`.
fn open_history(path: &Path) -> Option<Connection> {
    crate::harness::open_database(path)
}

/// Claude in Chrome's bridge identity stored in a Chrome profile's extension storage
/// (`Local Extension Settings/<ext>`): `device_id` matches `chromeExtension.pairedDeviceId` in
/// Claude Code's state file and `CLAUDE_CHROME_PAIRED_DEVICE_ID`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeDevice {
    pub device_id: String,
    pub display_name: Option<String>,
}

/// One decoded LevelDB record: `(user_key, sequence_number, value_type, value)`.
/// `value_type` is `1` for Put and `0` for Delete.
type LdbRecord = (Vec<u8>, u64, u8, Vec<u8>);

/// Reads the Claude in Chrome `bridgeDeviceId` and display name for Chrome profile folder `dir`
/// (`Default`, `Profile 12`, …) under `root`, or `None` when the extension isn't set up there or
/// its LevelDB files cannot be decoded cleanly. Tracks the highest LevelDB sequence number per
/// key strictly within each extension's database so deletions and replacements always win, and
/// chooses across separate extension builds by each folder's newest `.ldb`/`.log` modification
/// time (declining to pair on an ambiguous tie between distinct IDs).
pub fn profile_bridge_device_in(root: &Path, dir: &str) -> Option<BridgeDevice> {
    let mut candidates: Vec<(Option<std::time::SystemTime>, Option<BridgeDevice>)> = Vec::new();
    for ext in EXTENSIONS {
        let ext_dir = root.join(dir).join("Local Extension Settings").join(ext);
        let Ok(entries) = std::fs::read_dir(&ext_dir) else { continue };
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        for e in entries.flatten() {
            let p = e.path();
            if matches!(p.extension().and_then(|x| x.to_str()), Some("log" | "ldb")) {
                files.push(p);
            }
        }
        if files.is_empty() {
            continue;
        }
        files.sort();
        // Track highest `(seq, typ, value)` per key strictly within this extension's LevelDB
        // database, and newest `.ldb`/`.log` mtime to compare across separate extension builds.
        let mut latest: HashMap<&'static [u8], (u64, u8, Vec<u8>)> = HashMap::new();
        let mut newest_mtime: Option<std::time::SystemTime> = None;
        let mut ok = true;
        for p in files {
            if let Ok(mtime) = std::fs::metadata(&p).and_then(|m| m.modified()) {
                if newest_mtime.is_none_or(|prev| mtime > prev) {
                    newest_mtime = Some(mtime);
                }
            }
            let Ok(bytes) = std::fs::read(&p) else {
                ok = false;
                break;
            };
            let Some(records) = decode_leveldb_file(&p, &bytes) else {
                ok = false;
                break;
            };
            for (k, seq, typ, v) in records {
                let target: &'static [u8] = match k.as_slice() {
                    b"bridgeDeviceId" => b"bridgeDeviceId",
                    b"bridgeDisplayName" => b"bridgeDisplayName",
                    b"bridgeDefaultDisplayName" => b"bridgeDefaultDisplayName",
                    _ => continue,
                };
                match latest.get(target) {
                    Some((prev_seq, _, _)) if *prev_seq > seq => {}
                    _ => {
                        latest.insert(target, (seq, typ, v));
                    }
                }
            }
        }
        if !ok {
            // Fail closed on undecodable storage so we never write a stale or deleted pairing.
            return None;
        }
        // Record every cleanly decoded extension database in the mtime comparison (with `None`
        // when `bridgeDeviceId` is deleted, cleared, or absent after compaction) so an older
        // extension build can never override a more recently written one.
        let device = latest
            .get(b"bridgeDeviceId".as_slice())
            .filter(|(_, typ, _)| *typ == 1)
            .and_then(|(_, _, val)| uuid_in(val))
            .map(|device_id| {
                let get_str = |key: &[u8]| latest.get(key).filter(|(_, typ, _)| *typ == 1).and_then(|(_, _, v)| parse_json_str(v));
                let display_name = get_str(b"bridgeDisplayName").or_else(|| get_str(b"bridgeDefaultDisplayName"));
                BridgeDevice { device_id, display_name }
            });
        candidates.push((newest_mtime, device));
    }
    pick_extension_device(candidates)
}

/// Picks the active extension database's `BridgeDevice` among all existing Claude in Chrome
/// extension databases in one profile. A single database returns its device directly; across
/// multiple databases, every database must have a readable modification time and the newest
/// database(s) must agree on a single live device ID (otherwise pairing is declined).
fn pick_extension_device(mut dbs: Vec<(Option<std::time::SystemTime>, Option<BridgeDevice>)>) -> Option<BridgeDevice> {
    if dbs.len() <= 1 {
        return dbs.pop().and_then(|(_, dev)| dev);
    }
    let max_mtime = dbs.iter().map(|(t, _)| *t).collect::<Option<Vec<_>>>()?.into_iter().max()?;
    let mut live: Vec<BridgeDevice> = dbs
        .into_iter()
        .filter_map(|(t, d)| (t == Some(max_mtime)).then_some(d))
        .collect::<Option<Vec<_>>>()?;
    let first_id = live.first()?.device_id.clone();
    if live.iter().all(|d| d.device_id == first_id) {
        live.sort_by_key(|d| d.display_name.is_none());
        live.into_iter().next()
    } else {
        None
    }
}

/// Kernel lock state of Claude in Chrome's LevelDB `LOCK` files inside one Chrome profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExtensionLockState {
    /// At least one Claude in Chrome extension `LOCK` file is currently held by Chrome.
    Held,
    /// At least one extension `LOCK` file exists, and none are held.
    Unlocked,
    /// No Claude in Chrome extension `LOCK` file exists in this profile yet.
    Absent,
}

fn profile_extension_lock_state_with(root: &Path, dir: &str, probe: &impl Fn(&Path) -> Option<bool>) -> ExtensionLockState {
    let mut saw_any = false;
    for ext in EXTENSIONS {
        let lock = root.join(dir).join("Local Extension Settings").join(ext).join("LOCK");
        match probe(&lock) {
            Some(true) => return ExtensionLockState::Held,
            Some(false) => saw_any = true,
            None => {}
        }
    }
    if saw_any { ExtensionLockState::Unlocked } else { ExtensionLockState::Absent }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileWakeState {
    /// Already open with Claude in Chrome loaded.
    Ready,
    /// Profile has no Claude in Chrome extension storage, so opening it wouldn't help.
    Ineligible,
    /// Profile has Claude in Chrome storage and needs a window opened.
    NeedsOpen(ExtensionLockState),
}

fn profile_wake_state_with(root: &Path, dir: &str, probe: &impl Fn(&Path) -> Option<bool>) -> ProfileWakeState {
    let lock = profile_extension_lock_state_with(root, dir, probe);
    if lock == ExtensionLockState::Absent {
        return ProfileWakeState::Ineligible;
    }
    let active = chrome::active_profiles_in(root);
    let in_active = active.as_ref().is_some_and(|list| list.iter().any(|p| p == dir));
    match lock {
        ExtensionLockState::Held if active.is_none() || in_active => ProfileWakeState::Ready,
        _ => ProfileWakeState::NeedsOpen(lock),
    }
}

fn chrome_ready_stamp_path(profile_dir: &str) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    let hash = data_encoding::HEXLOWER.encode(&Sha256::digest(profile_dir.as_bytes()));
    crate::config::support_dir().join("chrome-ready").join(format!("{}.stamp", &hash[..16]))
}

#[derive(Clone, Copy)]
struct ChromeOpenTimings {
    cooldown: std::time::Duration,
    wait_timeout: std::time::Duration,
    poll_interval: std::time::Duration,
    bridge_settle: std::time::Duration,
}

const CHROME_OPEN_TIMINGS: ChromeOpenTimings = ChromeOpenTimings {
    cooldown: std::time::Duration::from_secs(20),
    wait_timeout: std::time::Duration::from_secs(5),
    poll_interval: std::time::Duration::from_millis(150),
    bridge_settle: std::time::Duration::from_millis(1500),
};
const CHROME_OPEN_ACTIVE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
const CHROME_ACTIVE_SETTLE: std::time::Duration = std::time::Duration::from_millis(500);

/// Returns the configured `chrome_profile` for the account whose `home_path()` matches `home`.
fn profile_for_home<'a>(cfg: &'a crate::config::Config, home: &Path) -> Option<&'a str> {
    let same = |a: &Path| a == home || dunce::canonicalize(a).ok().zip(dunce::canonicalize(home).ok()).is_some_and(|(x, y)| x == y);
    cfg.accounts
        .iter()
        .find(|a| !a.disabled && same(&a.home_path()))
        .and_then(|a| a.chrome_profile.as_deref())
        .map(str::trim)
        .filter(|p| !p.is_empty())
}

/// Ensures the Chrome profile configured for the account at `home` (`CLAUDE_CONFIG_DIR` or
/// `~/.claude`) has an open window (in the background), used by the `PreToolUse` hook before a
/// Claude in Chrome tool runs.
pub fn ensure_chrome_profile_for_home(home: &Path) -> bool {
    let Ok(cfg) = crate::config::current() else { return false };
    let Some(profile) = profile_for_home(&cfg, home) else { return false };
    ensure_chrome_profile_open(profile)
}

/// Ensures the Chrome profile named by `wanted` (from an account's `chrome_profile`) has an open
/// window so Claude in Chrome's extension is loaded before a `mcp__claude-in-chrome__*` tool runs.
/// Fast-paths in <1 ms when already open or when the profile doesn't have Claude in Chrome;
/// otherwise opens the profile in the background under a per-profile lock with a cooldown,
/// restores the prior frontmost app if an already-running Chrome took focus, and waits briefly
/// for Chrome to load the extension and connect.
/// Returns `true` when it launched Chrome, `false` when already ready, skipped, or cooled down.
pub fn ensure_chrome_profile_open(wanted: &str) -> bool {
    let Ok(profile) = chrome::resolve(wanted) else { return false };
    if profile.browser != chrome::Browser::Chrome {
        return false;
    }
    let root = chrome::data_dir();
    let stamp = chrome_ready_stamp_path(&profile.dir);
    ensure_chrome_profile_open_with(
        &root,
        &profile,
        &stamp,
        CHROME_OPEN_TIMINGS,
        std::time::SystemTime::now,
        crate::os::files::write_locked,
        chrome::open_profile_background,
        std::thread::sleep,
        crate::os::app_info::frontmost,
        crate::os::app_info::activate_force,
    )
}

#[allow(clippy::too_many_arguments)]
fn ensure_chrome_profile_open_with(
    root: &Path,
    profile: &chrome::Profile,
    stamp_path: &Path,
    timings: ChromeOpenTimings,
    now: impl Fn() -> std::time::SystemTime,
    probe: impl Fn(&Path) -> Option<bool>,
    mut open: impl FnMut(&chrome::Profile) -> Result<()>,
    mut sleep: impl FnMut(std::time::Duration),
    frontmost: impl Fn() -> Option<String>,
    mut restore_frontmost: impl FnMut(&str),
) -> bool {
    if profile.browser != chrome::Browser::Chrome {
        return false;
    }
    if !matches!(profile_wake_state_with(root, &profile.dir, &probe), ProfileWakeState::NeedsOpen(_)) {
        return false;
    }
    let _lock = match crate::store::lock(stamp_path) {
        Ok(l) => l,
        Err(_) => return false,
    };
    let ProfileWakeState::NeedsOpen(initial_lock) = profile_wake_state_with(root, &profile.dir, &probe) else {
        return false;
    };
    if let Ok(mtime) = std::fs::metadata(stamp_path).and_then(|m| m.modified()) {
        if now().duration_since(mtime).is_ok_and(|age| age < timings.cooldown) {
            return false;
        }
    }
    // Skip profiles that don't actually have a paired Claude in Chrome extension (e.g. a
    // `chrome_profile` set only for opening links, or one whose extension was uninstalled).
    if profile_bridge_device_in(root, &profile.dir).is_none() {
        return false;
    }
    let mut prev_front = frontmost().filter(|id| id != chrome::BUNDLE_ID);
    if let Err(e) = open(profile) {
        eprintln!("Couldn't open Chrome profile {} for Claude in Chrome: {e:#}", profile.name);
        return false;
    }
    let _ = std::fs::write(stamp_path, b"1");
    wait_after_chrome_open(root, &profile.dir, initial_lock, timings, &probe, &mut sleep, &frontmost, &mut prev_front, &mut restore_frontmost);
    true
}

#[allow(clippy::too_many_arguments)]
fn wait_after_chrome_open(
    root: &Path,
    dir: &str,
    initial_lock: ExtensionLockState,
    timings: ChromeOpenTimings,
    probe: &impl Fn(&Path) -> Option<bool>,
    sleep: &mut impl FnMut(std::time::Duration),
    frontmost: &impl Fn() -> Option<String>,
    prev_front: &mut Option<String>,
    restore_frontmost: &mut impl FnMut(&str),
) {
    let mut maybe_restore = || {
        if let Some(prev) = prev_front.as_deref() {
            if frontmost().as_deref() == Some(chrome::BUNDLE_ID) {
                restore_frontmost(prev);
                *prev_front = None;
            }
        }
    };
    let poll = timings.poll_interval.max(std::time::Duration::from_millis(1));
    if initial_lock == ExtensionLockState::Held {
        // Profile was already loaded in memory, just missing from `last_active_profiles`.
        let budget = timings.wait_timeout.min(CHROME_OPEN_ACTIVE_WAIT);
        let mut waited = std::time::Duration::ZERO;
        while waited < budget {
            maybe_restore();
            if chrome::active_profiles_in(root).is_some_and(|list| list.iter().any(|p| p == dir)) {
                break;
            }
            sleep(poll);
            waited += poll;
        }
        let settle = timings.bridge_settle.min(CHROME_ACTIVE_SETTLE);
        if !settle.is_zero() {
            sleep(settle);
        }
        maybe_restore();
    } else {
        let mut waited = std::time::Duration::ZERO;
        let mut ready = false;
        while waited < timings.wait_timeout {
            maybe_restore();
            if profile_extension_lock_state_with(root, dir, probe) == ExtensionLockState::Held {
                ready = true;
                break;
            }
            sleep(poll);
            waited += poll;
        }
        if ready && !timings.bridge_settle.is_zero() {
            sleep(timings.bridge_settle);
        }
        maybe_restore();
    }
}

fn parse_json_str(b: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(b).ok()?.trim();
    if let Ok(Value::String(decoded)) = serde_json::from_str::<Value>(s) {
        let t = decoded.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    (!s.is_empty()).then(|| s.to_string())
}

/// Decodes key/value records `(user_key, seq, value_type, value)` from a LevelDB `.ldb` SSTable
/// or `.log` WAL file. Returns `None` on corrupt or unreadable files.
fn decode_leveldb_file(path: &Path, bytes: &[u8]) -> Option<Vec<LdbRecord>> {
    match path.extension().and_then(|x| x.to_str()) {
        Some("ldb") => decode_ldb_entries(bytes),
        Some("log") => decode_log_entries(bytes),
        _ => Some(Vec::new()),
    }
}

fn read_varint(src: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < src.len() && shift < 64 {
        let b = src[*pos];
        *pos += 1;
        val |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

/// Minimal Snappy block decompressor for LevelDB `.ldb` data/index blocks.
fn snappy_decompress(src: &[u8]) -> Option<Vec<u8>> {
    const MAX_BLOCK: usize = 16 * 1024 * 1024;
    let mut i = 0;
    let ulen = usize::try_from(read_varint(src, &mut i)?).ok()?;
    if ulen > MAX_BLOCK {
        return None;
    }
    let mut out = Vec::with_capacity(ulen.min(64 * 1024));
    while i < src.len() {
        let tag = *src.get(i)?;
        i += 1;
        match tag & 3 {
            0 => {
                let len = match (tag >> 2) as usize {
                    l if l < 60 => l + 1,
                    l => {
                        let n = l - 59;
                        let len_bytes = src.get(i..i.checked_add(n)?)?;
                        let mut v = 0usize;
                        for (k, &b) in len_bytes.iter().enumerate() {
                            v |= usize::from(b) << (k * 8);
                        }
                        i = i.checked_add(n)?;
                        v.checked_add(1)?
                    }
                };
                let next_i = i.checked_add(len)?;
                let lit = src.get(i..next_i)?;
                if out.len().checked_add(len)? > ulen {
                    return None;
                }
                out.extend_from_slice(lit);
                i = next_i;
            }
            t => {
                let (len, off) = match t {
                    1 => {
                        let b = *src.get(i)?;
                        i += 1;
                        ((((tag >> 2) & 7) as usize) + 4, ((usize::from(tag & 0xe0)) << 3) | usize::from(b))
                    }
                    2 => {
                        let bytes: [u8; 2] = src.get(i..i.checked_add(2)?)?.try_into().ok()?;
                        i += 2;
                        (((tag >> 2) as usize) + 1, usize::from(u16::from_le_bytes(bytes)))
                    }
                    _ => {
                        let bytes: [u8; 4] = src.get(i..i.checked_add(4)?)?.try_into().ok()?;
                        i += 4;
                        (((tag >> 2) as usize) + 1, usize::try_from(u32::from_le_bytes(bytes)).ok()?)
                    }
                };
                if off == 0 || off > out.len() || out.len().checked_add(len)? > ulen {
                    return None;
                }
                for _ in 0..len {
                    let b = out[out.len() - off];
                    out.push(b);
                }
            }
        }
    }
    (out.len() == ulen).then_some(out)
}

fn decode_ldb_block(data: &[u8], off: usize, sz: usize) -> Option<Vec<(Vec<u8>, Vec<u8>)>> {
    let block_end = off.checked_add(sz)?;
    let raw = data.get(off..block_end)?;
    let ctype = *data.get(block_end)?;
    let owned;
    let blk: &[u8] = match ctype {
        0 => raw,
        1 => {
            owned = snappy_decompress(raw)?;
            &owned
        }
        _ => return None,
    };
    let tail_start = blk.len().checked_sub(4)?;
    let n_restarts = u32::from_le_bytes(blk.get(tail_start..)?.try_into().ok()?) as usize;
    let end = tail_start.checked_sub(n_restarts.checked_mul(4)?)?;
    let mut p = 0;
    let mut key = Vec::new();
    let mut rows = Vec::new();
    while p < end {
        let shared = usize::try_from(read_varint(blk, &mut p)?).ok()?;
        let non_shared = usize::try_from(read_varint(blk, &mut p)?).ok()?;
        let vlen = usize::try_from(read_varint(blk, &mut p)?).ok()?;
        let key_end = p.checked_add(non_shared)?;
        let val_end = key_end.checked_add(vlen)?;
        if shared > key.len() || val_end > end {
            return None;
        }
        key.truncate(shared);
        key.extend_from_slice(blk.get(p..key_end)?);
        let val = blk.get(key_end..val_end)?.to_vec();
        p = val_end;
        rows.push((key.clone(), val));
    }
    Some(rows)
}

fn decode_ldb_entries(data: &[u8]) -> Option<Vec<LdbRecord>> {
    const MAGIC: &[u8; 8] = b"\x57\xfb\x80\x8b\x24\x75\x47\xdb";
    let footer_start = data.len().checked_sub(48)?;
    let magic_start = data.len().checked_sub(8)?;
    if data.get(magic_start..)? != MAGIC {
        return None;
    }
    let footer = data.get(footer_start..magic_start)?;
    let mut pos = 0;
    let _meta_off = read_varint(footer, &mut pos)?;
    let _meta_sz = read_varint(footer, &mut pos)?;
    let idx_off = usize::try_from(read_varint(footer, &mut pos)?).ok()?;
    let idx_sz = usize::try_from(read_varint(footer, &mut pos)?).ok()?;
    let index_rows = decode_ldb_block(data, idx_off, idx_sz)?;
    let mut out = Vec::new();
    for (_, handle) in index_rows {
        let mut hp = 0;
        let off = usize::try_from(read_varint(&handle, &mut hp)?).ok()?;
        let sz = usize::try_from(read_varint(&handle, &mut hp)?).ok()?;
        let rows = decode_ldb_block(data, off, sz)?;
        for (k, v) in rows {
            let user_len = k.len().checked_sub(8)?;
            let tag = u64::from_le_bytes(k.get(user_len..)?.try_into().ok()?);
            let typ = (tag & 0xff) as u8;
            let seq = tag >> 8;
            out.push((k[..user_len].to_vec(), seq, typ, v));
        }
    }
    Some(out)
}

fn decode_log_entries(data: &[u8]) -> Option<Vec<LdbRecord>> {
    const BLOCK: usize = 32 * 1024;
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut in_frag = false;
    let mut block_start = 0;
    while block_start < data.len() {
        let block = &data[block_start..(block_start + BLOCK).min(data.len())];
        let mut p: usize = 0;
        while let Some(hdr) = block.get(p..p.checked_add(7)?) {
            let len = u16::from_le_bytes([hdr[4], hdr[5]]) as usize;
            let rtype = hdr[6];
            if len == 0 && rtype == 0 {
                break;
            }
            let payload_start = p.checked_add(7)?;
            let payload_end = payload_start.checked_add(len)?;
            let Some(payload) = block.get(payload_start..payload_end) else {
                // Incomplete trailing WAL record at end of file; stop reading instead of failing.
                if block_start + BLOCK >= data.len() {
                    break;
                }
                return None;
            };
            p = payload_end;
            match rtype {
                1 => {
                    cur.clear();
                    in_frag = false;
                    decode_write_batch(payload, &mut out)?;
                }
                2 => {
                    cur.clear();
                    cur.extend_from_slice(payload);
                    in_frag = true;
                }
                3 if in_frag => cur.extend_from_slice(payload),
                4 if in_frag => {
                    cur.extend_from_slice(payload);
                    decode_write_batch(&cur, &mut out)?;
                    cur.clear();
                    in_frag = false;
                }
                _ => return None,
            }
        }
        block_start += BLOCK;
    }
    Some(out)
}

fn decode_write_batch(batch: &[u8], out: &mut Vec<LdbRecord>) -> Option<()> {
    let base_seq = u64::from_le_bytes(batch.get(0..8)?.try_into().ok()?);
    let count = u32::from_le_bytes(batch.get(8..12)?.try_into().ok()?) as usize;
    let mut p = 12;
    for idx in 0..count {
        let seq = base_seq.checked_add(idx as u64)?;
        let &typ = batch.get(p)?;
        p = p.checked_add(1)?;
        let klen = usize::try_from(read_varint(batch, &mut p)?).ok()?;
        let key_end = p.checked_add(klen)?;
        let key = batch.get(p..key_end)?;
        p = key_end;
        match typ {
            1 => {
                let vlen = usize::try_from(read_varint(batch, &mut p)?).ok()?;
                let val_end = p.checked_add(vlen)?;
                let val = batch.get(p..val_end)?;
                p = val_end;
                out.push((key.to_vec(), seq, 1, val.to_vec()));
            }
            0 => out.push((key.to_vec(), seq, 0, Vec::new())),
            _ => return None,
        }
    }
    Some(())
}

/// The first UUID in `b`, lowercase as the extension writes them.
fn uuid_in(b: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(b);
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len().saturating_sub(35)).find_map(|s| {
        let w = &chars[s..s + 36];
        let ok = w.iter().enumerate().all(|(i, &c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { hex(c) });
        ok.then(|| w.iter().collect())
    })
}

/// Chrome's script to bring a tab forward: the first of the ids given that's open in any window,
/// selected there and its window raised. Says the id it found, or nothing. Windows are held by
/// id (`every window` answers `window id N`), and every window's tab ids are asked for before
/// anything moves.
const SHOW_TAB: &str = r#"on run argv
	if application id "com.google.Chrome" is not running then return ""
	tell application id "com.google.Chrome"
		set wins to every window
		set tabIds to {}
		repeat with w in wins
			set end of tabIds to (id of every tab of w)
		end repeat
		repeat with want in argv
			repeat with k from 1 to count of wins
				set ids to item k of tabIds
				repeat with i from 1 to count of ids
					if ((item i of ids) as text) is (want as text) then
						set w to item k of wins
						try
							if minimized of w then set minimized of w to false
						end try
						set active tab index of w to i
						set index of w to 1
						activate
						return want as text
					end if
				end repeat
			end repeat
		end repeat
	end tell
	return ""
end run"#;

/// AppleScript for focusing an already-open tab in Chrome by exact URL when the session's
/// Chrome profile is unknown (`profile_dir` is `None`). Matches exact URL only so hash-routed
/// SPAs never jump to a different route.
const SHOW_EXACT_URL: &str = r#"on run argv
	if application id "com.google.Chrome" is not running then return ""
	set wantUrl to item 1 of argv
	tell application id "com.google.Chrome"
		repeat with w in every window
			set ts to every tab of w
			repeat with i from 1 to count of ts
				if (URL of item i of ts) is wantUrl then
					try
						if minimized of w then set minimized of w to false
					end try
					set active tab index of w to i
					set index of w to 1
					activate
					return "ok"
				end if
			end repeat
		end repeat
	end tell
	return ""
end run"#;

/// Brings a single linked browser tab (`BrowserTab`) forward in Chrome, or reopens its exact web
/// URL in that tab's Chrome profile when closed. Never searches across profiles by URL when
/// `profile_dir` is known, so a closed Work tab won't raise a Personal window with the same URL.
pub fn show_browser_tab(tab: &BrowserTab) -> Result<()> {
    let TabBrowser::Chrome = tab.browser;
    if crate::os::is_macos() {
        // For live Chrome tabs, try exact tabId first (unique across all profiles' windows).
        if tab.open {
            if let Some(tid) = tab.tab_id.as_deref().filter(|id| id.parse::<i64>().is_ok()) {
                if !crate::launch::osascript_in("Chrome", SHOW_TAB, &[tid])?.trim().is_empty() {
                    return Ok(());
                }
            }
        }
        // Only match by exact URL across Chrome windows when no specific profile is known.
        if tab.profile_dir.is_none() && !tab.url.trim().is_empty() {
            if crate::launch::osascript_in("Chrome", SHOW_EXACT_URL, &[tab.url.as_str()]).is_ok_and(|out| out.trim() == "ok") {
                return Ok(());
            }
        }
    }
    if !is_web(&tab.url) {
        return Err(anyhow!("That Chrome tab is closed, and it has no web page to open again."));
    }
    let profile = tab
        .profile_dir
        .as_ref()
        .and_then(|dir| chrome::profiles_of(chrome::Browser::Chrome).into_iter().find(|p| &p.dir == dir));
    match profile {
        Some(p) => chrome::open(&tab.url, &p),
        None => chrome::open_page_in(&tab.url, chrome::Browser::Chrome),
    }
}

/// Brings a session's Chrome tab forward, in its window and tab group. When none of its tabs is
/// open any more (closed, or Chrome restarted and gave them new ids), its last page opens again
/// in its profile. Only macOS's Chrome takes scripts, so on Linux the page opens again always.
pub fn show(c: &ChromeTabs) -> Result<()> {
    if crate::os::is_macos() && !c.tabs.is_empty() {
        let ids: Vec<String> = c.tabs.iter().map(|t| t.to_string()).collect();
        let args: Vec<&str> = ids.iter().map(String::as_str).collect();
        if !crate::launch::osascript_in("Chrome", SHOW_TAB, &args)?.trim().is_empty() {
            return Ok(());
        }
    }
    if !is_web(&c.url) {
        return Err(anyhow!("Its Chrome tabs are closed, and it left no web page to open again."));
    }
    let profile = c.profile_dir.as_ref().and_then(|dir| chrome::profiles().into_iter().find(|p| &p.dir == dir));
    match profile {
        Some(p) => chrome::open(&c.url, &p),
        None => chrome::open_page(&c.url),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn line(v: serde_json::Value) -> String {
        v.to_string()
    }

    fn call_line(id: &str, tool: &str) -> String {
        line(serde_json::json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":format!("mcp__claude-in-chrome__{tool}"),"input":{}}]}}))
    }

    fn result_line(at: &str, id: &str, text: &str) -> String {
        line(serde_json::json!({"type":"user","timestamp":at,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":id,"content":[{"type":"text","text":text}]}]}}))
    }

    /// A call to `tool` and its result.
    fn call(u: &mut Use, tool: &str, at: &str, text: &str) -> bool {
        let id = format!("toolu_{}", u.calls.len() + 1);
        fold(u, &call_line(&id, tool));
        fold(u, &result_line(at, &id, text))
    }

    #[test]
    fn follows_a_sessions_tabs() {
        let mut u = Use::default();
        let ctx = r#"{"availableTabs":[{"tabId":11,"title":"New Tab","url":"chrome://newtab/"}],"tabGroupId":1858426758}"#;
        assert!(call(&mut u, "tabs_context_mcp", "2026-09-30T17:00:53.116Z", ctx));
        assert_eq!(u.group, Some(1858426758));
        assert_eq!(u.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [11]);
        // Nothing to bring back yet: a new tab isn't a page to open again, but it's open.
        assert!(u.for_board(&[]).is_some());

        let nav = "Navigated to https://admin.google.com/ac/users\n\n\nTab Context:\n- Executed on tabId: 12\n- Available tabs:\n  • tabId 11: \"Say \"hi\" (twice)\" (\"https://example.com/a?b=(c)\")\n  • tabId 12: \"Users\" (\"https://admin.google.com/ac/users\")\n<system-reminder>batch</system-reminder>";
        assert!(call(&mut u, "navigate", "2026-09-30T17:01:00.000Z", nav));
        assert_eq!(u.tabs, vec![Tab { id: 12, title: "Users".into(), url: "https://admin.google.com/ac/users".into() }, Tab { id: 11, title: "Say \"hi\" (twice)".into(), url: "https://example.com/a?b=(c)".into() }]);
        assert_eq!(u.at, crate::util::parse_rfc3339_ms("2026-09-30T17:01:00.000Z").unwrap());

        // Closing the last tab empties the group; its page stays, to open again.
        let closed = "Closed tab 12. Group is now empty (auto-removed).\n\n\nTab Context:\n- Available tabs:\n";
        assert!(call(&mut u, "tabs_close_mcp", "2026-09-30T17:02:00.000Z", closed));
        assert!(u.tabs.is_empty());
        let board = u.for_board(&[]).unwrap();
        assert_eq!((board.tabs.len(), board.url.as_str(), board.title.as_str()), (0, "https://admin.google.com/ac/users", "Users"));

        // Other tools' output that looks like Chrome's leaves it alone: a search of transcripts.
        let bash = line(serde_json::json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"b1","name":"Bash","input":{"command":"grep -r mcp__claude-in-chrome__navigate ~/.claude"}}]}}));
        fold(&mut u, &bash);
        assert!(!fold(&mut u, &result_line("2026-09-30T17:03:00.000Z", "b1", nav)));
        assert!(!fold_text(&mut u, &[bash.as_str(), &result_line("2026-09-30T17:03:00.000Z", "b1", nav)].join("\n")));
        assert!(u.tabs.is_empty());
        assert!(!fold(&mut u, r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Tab Context: none"}]}}"#));
    }

    #[test]
    fn a_closed_group_with_no_page_shows_nothing() {
        let mut u = Use::default();
        call(&mut u, "tabs_context_mcp", "2026-09-30T17:00:00.000Z", r#"{"availableTabs":[{"tabId":11,"title":"New Tab","url":"chrome://newtab/"}],"tabGroupId":5}"#);
        call(&mut u, "tabs_create_mcp", "2026-09-30T17:01:00.000Z", "This session's tab group no longer exists (tabs were closed). Call tabs_context_mcp with createIfEmpty: true to create a new one.");
        assert!(u.tabs.is_empty());
        assert!(u.for_board(&[]).is_none());
    }

    #[test]
    fn follows_the_browser_it_picks() {
        let mut u = Use::default();
        let list = r#"[{"deviceId":"aaaaaaaa-0000-4000-8000-000000000001","name":"Browser 1","inUse":true},{"deviceId":"bbbbbbbb-0000-4000-8000-000000000002","name":"Main work","inUse":false}]"#;
        call(&mut u, "list_connected_browsers", "2026-09-30T17:00:00.000Z", list);
        assert_eq!(u.device.as_deref(), Some("aaaaaaaa-0000-4000-8000-000000000001"));
        call(&mut u, "switch_browser", "2026-09-30T17:01:00.000Z", "Selected browser \"Main work\".");
        assert_eq!(u.device.as_deref(), Some("bbbbbbbb-0000-4000-8000-000000000002"));
        let pick = line(serde_json::json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t","name":"mcp__claude-in-chrome__select_browser","input":{"deviceId":"cccccccc-0000-4000-8000-000000000003"}}]}}));
        assert!(fold(&mut u, &pick));
        assert_eq!(u.device.as_deref(), Some("cccccccc-0000-4000-8000-000000000003"));
    }

    #[test]
    fn finds_the_profile_the_tabs_are_in() {
        let root = crate::fixtures::scratch("chrometabs");
        let store = |dir: &str, file: &str, bytes: &[u8]| {
            let d = root.join(dir).join("Local Extension Settings").join(EXTENSIONS[0]);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(file), bytes).unwrap();
        };
        store("Profile 3", "000061.ldb", b"\x00&bridgeDeviceId\x8c\x01\x40\x01\"ab08c4a2-ed95-4e5c-a5c5-3c249283f197\"\x05");
        store("Profile 12", "000017.log", br#"tabGroups..{"199479133":{"chromeGroupId":1858426758,"createdAt":1.790787652991e+12,"mainTabId":199479133}}"#);
        let mut s = Clues::read_in(&root, &["Profile 3".to_string(), "Profile 12".to_string(), "Default".to_string()]);
        let mut u = Use { group: Some(1858426758), ..Default::default() };
        assert_eq!(s.profile_of(&u).as_deref(), Some("Profile 12"));
        u.group = Some(-1858426758);
        assert_eq!(s.profile_of(&u).as_deref(), Some("Profile 12"));
        u.group = Some(42);
        assert_eq!(s.profile_of(&u), None);
        u.tabs = vec![Tab { id: 199479133, title: String::new(), url: String::new() }];
        assert_eq!(s.profile_of(&u).as_deref(), Some("Profile 12"));
        let picked = Use { device: Some("ab08c4a2-ed95-4e5c-a5c5-3c249283f197".into()), ..Default::default() };
        assert_eq!(s.profile_of(&picked).as_deref(), Some("Profile 3"));

        // A group the extension has forgotten: History says who visited its last page, and when.
        let history = |dir: &str, visits: &[(&str, i64)]| {
            let db = Connection::open(root.join(dir).join("History")).unwrap();
            db.execute_batch("CREATE TABLE urls (id INTEGER PRIMARY KEY, url TEXT); CREATE TABLE visits (id INTEGER PRIMARY KEY, url INTEGER, visit_time INTEGER);").unwrap();
            for (i, (url, at)) in visits.iter().enumerate() {
                db.execute("INSERT INTO urls (id, url) VALUES (?1, ?2)", rusqlite::params![i as i64 + 1, url]).unwrap();
                db.execute("INSERT INTO visits (url, visit_time) VALUES (?1, ?2)", rusqlite::params![i as i64 + 1, (at + 11_644_473_600_000) * 1000]).unwrap();
            }
        };
        let at = 1_790_000_000_000;
        history("Profile 3", &[("https://app.example.com/a", at - 60_000), ("https://both.example.com/", at - 120_000)]);
        history("Profile 12", &[("https://both.example.com/", at - 5 * 3_600_000), ("https://near.example.com/", at - 20 * 60_000)]);
        std::fs::create_dir_all(root.join("Default")).unwrap();
        history("Default", &[("https://near.example.com/", at - 40 * 60_000)]);
        let mut s = Clues::read_in(&root, &["Profile 3".to_string(), "Profile 12".to_string(), "Default".to_string()]);
        let gone = |url: &str| Use { group: Some(42), page: Some(Tab { id: 7, title: String::new(), url: url.into() }), at, ..Default::default() };
        assert_eq!(s.profile_of(&gone("https://app.example.com/a")).as_deref(), Some("Profile 3"), "the only one that visited it");
        assert_eq!(s.profile_of(&gone("https://both.example.com/")).as_deref(), Some("Profile 3"), "its visit came clearly nearest");
        assert_eq!(s.profile_of(&gone("https://near.example.com/")), None, "two visits too near each other to say");
        assert_eq!(s.profile_of(&gone("https://nobody.example.com/")), None);

        let profiles = vec![
            chrome::Profile { id: "Dev".into(), name: "Dev".into(), dir: "Profile 3".into(), email: None, browser: chrome::Browser::Chrome },
            chrome::Profile { id: "spruce.example".into(), name: "spruce.example".into(), dir: "Profile 12".into(), email: None, browser: chrome::Browser::Chrome },
        ];
        let u = Use { page: Some(Tab { id: 1, title: "Users".into(), url: "https://example.com/".into() }), profile: Some("Profile 12".into()), ..Default::default() };
        assert_eq!(u.for_board(&profiles).unwrap().profile.as_deref(), Some("spruce.example"));
        // With one profile there's no need to say which.
        assert_eq!(u.for_board(&profiles[1..]).unwrap().profile, None);
    }

    #[test]
    fn browser_tabs_maps_live_group_and_closed_fallback() {
        let profiles = vec![
            chrome::Profile { id: "Dev".into(), name: "Dev".into(), dir: "Profile 3".into(), email: None, browser: chrome::Browser::Chrome },
            chrome::Profile { id: "Work".into(), name: "Work".into(), dir: "Profile 12".into(), email: None, browser: chrome::Browser::Chrome },
        ];
        let u = Use {
            tabs: vec![
                Tab { id: 12, title: "Users".into(), url: "https://admin.google.com/ac/users".into() },
                Tab { id: 11, title: "New Tab".into(), url: "chrome://newtab/".into() },
                Tab { id: 13, title: "Docs".into(), url: "https://docs.example.com".into() },
            ],
            page: Some(Tab { id: 12, title: "Users".into(), url: "https://admin.google.com/ac/users".into() }),
            profile: Some("Profile 12".into()),
            at: 1_790_000_000_000,
            ..Default::default()
        };
        let tabs = u.browser_tabs(&profiles);
        // Blank new-tab placeholders are filtered when real pages exist; order preserves active tab first.
        assert_eq!(tabs.len(), 2);
        assert_eq!((tabs[0].browser, tabs[0].tab_id.as_deref(), tabs[0].open, tabs[0].profile.as_deref()), (TabBrowser::Chrome, Some("12"), true, Some("Work")));
        assert_eq!(tabs[1].url, "https://docs.example.com");

        // Once tabs close, last web page remains as a closed tab to reopen.
        let closed = Use { tabs: Vec::new(), ..u };
        let reopened = closed.browser_tabs(&profiles);
        assert_eq!(reopened.len(), 1);
        assert_eq!((reopened[0].open, reopened[0].tab_id.as_deref(), reopened[0].url.as_str()), (false, None, "https://admin.google.com/ac/users"));
    }

    /// Encodes a minimal uncompressed LevelDB SSTable (`.ldb`) with prefix compression, matching
    /// Chrome's real `Local Extension Settings` storage where `bridgeDeviceId` shares the
    /// `bridgeDe` prefix with `bridgeDefaultDisplayName`.
    fn make_ldb(entries: &[(&[u8], u64, u8, &[u8])]) -> Vec<u8> {
        fn put_varint(buf: &mut Vec<u8>, mut v: u64) {
            loop {
                let mut b = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    b |= 0x80;
                }
                buf.push(b);
                if v == 0 {
                    break;
                }
            }
        }
        fn make_block(rows: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
            let mut blk = Vec::new();
            let mut prev: Vec<u8> = Vec::new();
            for (k, v) in rows {
                let shared = prev.iter().zip(k.iter()).take_while(|(a, b)| a == b).count();
                put_varint(&mut blk, shared as u64);
                put_varint(&mut blk, (k.len() - shared) as u64);
                put_varint(&mut blk, v.len() as u64);
                blk.extend_from_slice(&k[shared..]);
                blk.extend_from_slice(v);
                prev = k.clone();
            }
            blk.extend_from_slice(&0u32.to_le_bytes()); // restart[0] = 0
            blk.extend_from_slice(&1u32.to_le_bytes()); // num_restarts = 1
            blk
        }
        let data_rows: Vec<(Vec<u8>, Vec<u8>)> = entries
            .iter()
            .map(|(k, seq, typ, v)| {
                let mut ik = k.to_vec();
                let tag = (*seq << 8) | u64::from(*typ);
                ik.extend_from_slice(&tag.to_le_bytes());
                (ik, v.to_vec())
            })
            .collect();
        let data_blk = make_block(&data_rows);
        let mut out = Vec::new();
        out.extend_from_slice(&data_blk);
        out.push(0); // compression = none
        out.extend_from_slice(&0u32.to_le_bytes()); // crc placeholder
        let mut handle = Vec::new();
        put_varint(&mut handle, 0);
        put_varint(&mut handle, data_blk.len() as u64);
        let idx_off = out.len();
        let idx_blk = make_block(&[(data_rows.last().unwrap().0.clone(), handle)]);
        out.extend_from_slice(&idx_blk);
        out.push(0);
        out.extend_from_slice(&0u32.to_le_bytes());
        let mut footer = Vec::new();
        put_varint(&mut footer, 0);
        put_varint(&mut footer, 0);
        put_varint(&mut footer, idx_off as u64);
        put_varint(&mut footer, idx_blk.len() as u64);
        footer.resize(40, 0);
        footer.extend_from_slice(b"\x57\xfb\x80\x8b\x24\x75\x47\xdb");
        out.extend_from_slice(&footer);
        out
    }

    /// Encodes a LevelDB WAL (`.log`) full record containing one WriteBatch starting at `base_seq`.
    pub(crate) fn make_log(base_seq: u64, ops: &[(&[u8], u8, &[u8])]) -> Vec<u8> {
        fn put_varint(buf: &mut Vec<u8>, mut v: u64) {
            loop {
                let mut b = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    b |= 0x80;
                }
                buf.push(b);
                if v == 0 {
                    break;
                }
            }
        }
        let mut batch = Vec::new();
        batch.extend_from_slice(&base_seq.to_le_bytes());
        batch.extend_from_slice(&(ops.len() as u32).to_le_bytes());
        for (k, typ, v) in ops {
            batch.push(*typ);
            put_varint(&mut batch, k.len() as u64);
            batch.extend_from_slice(k);
            if *typ == 1 {
                put_varint(&mut batch, v.len() as u64);
                batch.extend_from_slice(v);
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(&0u32.to_le_bytes()); // crc placeholder
        out.extend_from_slice(&(batch.len() as u16).to_le_bytes());
        out.push(1); // kFullType
        out.extend_from_slice(&batch);
        out
    }

    #[test]
    fn decodes_prefix_compressed_ldb_snappy_and_sequence_ordered_updates() {
        const ID_OLD: &str = "11111111-2222-4333-8444-555555555555";
        const ID_NEW: &str = "22222222-3333-4444-8555-666666666666";
        const ID_WAL: &str = "33333333-4444-4555-8666-777777777777";
        let root = crate::fixtures::scratch("chrometabs-ldb");
        let dir = root.join("Profile 12").join("Local Extension Settings").join(EXTENSIONS[0]);
        std::fs::create_dir_all(&dir).unwrap();
        // LevelDB sorts same-key versions newest first (descending seq): seq 20 must beat seq 10
        // even though seq 10 appears later in the block.
        let ldb = make_ldb(&[
            (b"bridgeDefaultDisplayName", 5, 1, br#""Test MacBook""#),
            (b"bridgeDeviceId", 20, 1, format!("\"{ID_NEW}\"").as_bytes()),
            (b"bridgeDeviceId", 10, 1, format!("\"{ID_OLD}\"").as_bytes()),
            (b"bridgeDisplayName", 21, 1, br#""Work Profile""#),
        ]);
        // Verify raw bytes really don't contain the literal "bridgeDeviceId" string.
        assert!(memchr::memmem::find(&ldb, b"bridgeDeviceId").is_none());
        let ldb_path = dir.join("000141.ldb");
        std::fs::write(&ldb_path, &ldb).unwrap();

        let dev = profile_bridge_device_in(&root, "Profile 12").unwrap();
        assert_eq!(dev.device_id, ID_NEW);
        assert_eq!(dev.display_name.as_deref(), Some("Work Profile"));

        // Clues also maps that device ID to Profile 12.
        let mut clues = Clues::read_in(&root, &["Profile 12".to_string()]);
        let u = Use { device: Some(ID_NEW.into()), ..Default::default() };
        assert_eq!(clues.profile_of(&u).as_deref(), Some("Profile 12"));

        // A WAL replacement with higher seq (30) supersedes the compacted table even if the table
        // has a newer file mtime.
        let log_path = dir.join("000142.log");
        std::fs::write(&log_path, make_log(30, &[(b"bridgeDeviceId", 1, format!("\"{ID_WAL}\"").as_bytes())])).unwrap();
        let dev2 = profile_bridge_device_in(&root, "Profile 12").unwrap();
        assert_eq!(dev2.device_id, ID_WAL);

        // A WAL deletion tombstone with higher seq (40) clears the device ID instead of restoring
        // the older `.ldb` record.
        std::fs::write(&log_path, make_log(40, &[(b"bridgeDeviceId", 0, b"")])).unwrap();
        assert_eq!(profile_bridge_device_in(&root, "Profile 12"), None);

        // Corrupt `.ldb` fails closed (`None`) instead of resurrecting stale raw bytes.
        std::fs::write(&log_path, make_log(50, &[(b"bridgeDeviceId", 1, format!("\"{ID_WAL}\"").as_bytes())])).unwrap();
        std::fs::write(&ldb_path, b"corrupt-table-with-bridgeDeviceId-11111111-2222-4333-8444-555555555555").unwrap();
        assert_eq!(profile_bridge_device_in(&root, "Profile 12"), None);

        // Malformed block with overflowing varint lengths returns None without panicking.
        let mut bad_block = vec![0x00]; // shared = 0
        bad_block.extend_from_slice(&[0xff; 9]);
        bad_block.push(0x01); // non_shared = u64::MAX
        bad_block.extend_from_slice(&[0xff; 9]);
        bad_block.push(0x01); // vlen = u64::MAX
        bad_block.extend_from_slice(&0u32.to_le_bytes()); // restart[0]
        bad_block.extend_from_slice(&1u32.to_le_bytes()); // num_restarts = 1
        let blk_len = bad_block.len();
        bad_block.push(0); // uncompressed
        assert_eq!(decode_ldb_block(&bad_block, 0, blk_len), None);

        // Verify Snappy literal + copy decompression round-trip.
        let snappy = [12u8, 20, b'h', b'e', b'l', b'l', b'o', b' ', 5, 6, 0, b'!'];
        assert_eq!(snappy_decompress(&snappy).as_deref(), Some(&b"hello hello!"[..]));
    }

    #[test]
    fn picks_most_recently_modified_extension_db_regardless_of_cross_db_sequence_numbers() {
        const ID_STALE: &str = "44444444-5555-4666-8777-888888888888";
        const ID_ACTIVE: &str = "55555555-6666-4777-8888-999999999999";
        let root = crate::fixtures::scratch("chrometabs-multi-ext");
        let stale_dir = root.join("Profile 1").join("Local Extension Settings").join(EXTENSIONS[0]);
        let active_dir = root.join("Profile 1").join("Local Extension Settings").join(EXTENSIONS[1]);
        std::fs::create_dir_all(&stale_dir).unwrap();
        std::fs::create_dir_all(&active_dir).unwrap();

        let stale_path = stale_dir.join("000500.ldb");
        let active_path = active_dir.join("000010.log");
        // Stale build has a much higher LevelDB sequence number (5000 vs 40) from its own counter,
        // while the active build was written more recently.
        std::fs::write(&stale_path, make_ldb(&[(b"bridgeDeviceId", 5000, 1, format!("\"{ID_STALE}\"").as_bytes()), (b"bridgeDisplayName", 5001, 1, br#""Stale Build""#)])).unwrap();
        std::fs::write(&active_path, make_log(40, &[(b"bridgeDeviceId", 1, format!("\"{ID_ACTIVE}\"").as_bytes()), (b"bridgeDisplayName", 1, br#""Active Build""#)])).unwrap();

        let now = std::time::SystemTime::now();
        let older = now - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&stale_path).unwrap().set_modified(older).unwrap();
        std::fs::File::options().write(true).open(&active_path).unwrap().set_modified(now).unwrap();

        let dev = profile_bridge_device_in(&root, "Profile 1").unwrap();
        assert_eq!(dev.device_id, ID_ACTIVE);
        assert_eq!(dev.display_name.as_deref(), Some("Active Build"));

        // When two extension databases have distinct device IDs and the exact same mtime,
        // decline to pair rather than guessing.
        std::fs::File::options().write(true).open(&stale_path).unwrap().set_modified(now).unwrap();
        assert_eq!(profile_bridge_device_in(&root, "Profile 1"), None);

        // When the newer extension database puts then deletes `bridgeDeviceId`, the deletion
        // wins over an older extension database's stale ID (instead of falling back to it).
        let del_path = active_dir.join("000011.log");
        std::fs::write(&del_path, make_log(41, &[(b"bridgeDeviceId", 0, b"")])).unwrap();
        let newer = now + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&stale_path).unwrap().set_modified(older).unwrap();
        std::fs::File::options().write(true).open(&del_path).unwrap().set_modified(newer).unwrap();
        assert_eq!(profile_bridge_device_in(&root, "Profile 1"), None);

        // A tie at the newest mtime between a deletion and a live ID also declines pairing.
        std::fs::File::options().write(true).open(&stale_path).unwrap().set_modified(newer).unwrap();
        assert_eq!(profile_bridge_device_in(&root, "Profile 1"), None);

        // Conversely, when the deletion belongs to an older database and a newer database holds
        // a live ID, the newer live database wins.
        std::fs::File::options().write(true).open(&active_path).unwrap().set_modified(older).unwrap();
        std::fs::File::options().write(true).open(&del_path).unwrap().set_modified(older).unwrap();
        std::fs::File::options().write(true).open(&stale_path).unwrap().set_modified(newer).unwrap();
        let dev2 = profile_bridge_device_in(&root, "Profile 1").unwrap();
        assert_eq!(dev2.device_id, ID_STALE);

        // Once LevelDB compacts the newer extension database and drops the deletion tombstone
        // (leaving only other keys like `bridgeDisplayName`), it still beats the older build so
        // pairing stays declined instead of reviving the stale ID.
        std::fs::remove_file(&active_path).unwrap();
        std::fs::remove_file(&del_path).unwrap();
        let compacted_path = active_dir.join("000012.ldb");
        std::fs::write(&compacted_path, make_ldb(&[(b"bridgeDisplayName", 42, 1, br#""Active Build""#)])).unwrap();
        let newest = newer + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&stale_path).unwrap().set_modified(older).unwrap();
        std::fs::File::options().write(true).open(&compacted_path).unwrap().set_modified(newest).unwrap();
        assert_eq!(profile_bridge_device_in(&root, "Profile 1"), None);
    }

    #[test]
    fn show_browser_tab_focuses_by_id_and_avoids_cross_profile_url_hijack() {
        use crate::launch::stage::{play, Sent, Setup};
        let chrome_tab = BrowserTab {
            browser: TabBrowser::Chrome,
            tab_id: Some("412".into()),
            window_id: None,
            url: "http://localhost:5173/welcome".into(),
            title: "Welcome".into(),
            profile: Some("Work".into()),
            profile_dir: Some("Profile 1".into()),
            open: true,
            at: 2,
        };
        // Open tab focuses by numeric tabId directly.
        let hit_id = crate::os::as_if(crate::os::Os::MacOs, || {
            play(Setup::default(), |s: &Sent| if s.what.starts_with("script#") { Ok("412\n".into()) } else { Ok(String::new()) }, || {
                show_browser_tab(&chrome_tab)
            })
        });
        hit_id.got.unwrap();
        assert_eq!(hit_id.log.len(), 1);
        assert!(hit_id.log[0].contains("412"));

        // Closed tab WITH a known `profile_dir` skips cross-profile URL search and reopens directly.
        let closed_profiled = BrowserTab { open: false, tab_id: None, ..chrome_tab.clone() };
        let reopened = crate::os::as_if(crate::os::Os::MacOs, || {
            play(Setup::default(), |_: &Sent| Ok(String::new()), || {
                show_browser_tab(&closed_profiled)
            })
        });
        reopened.got.unwrap();
        assert!(!reopened.log.iter().any(|l| l.starts_with("script#")), "must not search other profiles by URL: {:?}", reopened.log);
        assert!(reopened.log.iter().any(|l| l.contains("http://localhost:5173/welcome")));

        // Closed tab WITHOUT a known `profile_dir` checks exact URL match in Chrome first.
        let closed_unprofiled = BrowserTab { open: false, tab_id: None, profile: None, profile_dir: None, ..chrome_tab };
        let hit_url = crate::os::as_if(crate::os::Os::MacOs, || {
            play(Setup::default(), |s: &Sent| if s.what.starts_with("script#") { Ok("ok\n".into()) } else { Ok(String::new()) }, || {
                show_browser_tab(&closed_unprofiled)
            })
        });
        hit_url.got.unwrap();
        assert_eq!(hit_url.log.len(), 1);
        assert!(hit_url.log[0].starts_with("script#") && hit_url.log[0].contains("http://localhost:5173/welcome"));
    }

    #[test]
    fn ensure_chrome_profile_open_fast_paths_launches_settles_and_respects_cooldown() {
        use std::cell::{Cell, RefCell};
        use std::time::{Duration, SystemTime};

        let root = crate::fixtures::scratch("chrometabs-ensure-open");
        let ext_dir = root.join("Profile 12").join("Local Extension Settings").join(EXTENSIONS[0]);
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(ext_dir.join("LOCK"), b"").unwrap();
        std::fs::write(
            ext_dir.join("000005.ldb"),
            make_ldb(&[(b"bridgeDeviceId", 10, 1, br#""11111111-2222-4333-8444-555555555555""#)]),
        )
        .unwrap();
        let stamp = root.join("stamp.flag");
        let profile = chrome::Profile {
            id: "Work".into(),
            name: "Work".into(),
            dir: "Profile 12".into(),
            email: None,
            browser: chrome::Browser::Chrome,
        };
        let timings = ChromeOpenTimings {
            cooldown: Duration::from_secs(20),
            wait_timeout: Duration::from_millis(500),
            poll_interval: Duration::from_millis(50),
            bridge_settle: Duration::from_millis(150),
        };
        let t0 = SystemTime::now();
        let write_state = |active: &[&str]| {
            let list: Vec<String> = active.iter().map(|s| format!("\"{s}\"")).collect();
            std::fs::write(root.join("Local State"), format!(r#"{{"profile":{{"last_active_profiles":[{}]}}}}"#, list.join(","))).unwrap();
        };

        // 1. Already open (LOCK held + in last_active_profiles): fast-paths without opening or sleeping.
        write_state(&["Profile 12", "Profile 14"]);
        let opened = Cell::new(0usize);
        let sleeps = RefCell::new(Vec::new());
        let did = ensure_chrome_profile_open_with(
            &root,
            &profile,
            &stamp,
            timings,
            || t0,
            |p| p.exists().then_some(true),
            |_| {
                opened.set(opened.get() + 1);
                Ok(())
            },
            |d| sleeps.borrow_mut().push(d),
            || Some("com.example.editor".into()),
            |_| panic!("must not restore focus when no launch happened"),
        );
        assert!(!did);
        assert_eq!(opened.get(), 0);
        assert!(sleeps.borrow().is_empty());

        // 2. Closed (not in last_active_profiles, LOCK unlocked): opens in background, restores
        // focus once if already-running Chrome activates itself, polls until LOCK becomes held on
        // the 2nd check, then sleeps bridge_settle and records cooldown.
        write_state(&["Profile 14"]);
        let locked = Cell::new(false);
        let polls = Cell::new(0usize);
        let front = RefCell::new(Some("com.example.editor".to_string()));
        let restored = RefCell::new(Vec::<String>::new());
        let did = ensure_chrome_profile_open_with(
            &root,
            &profile,
            &stamp,
            timings,
            || t0,
            |p| p.exists().then_some(locked.get()),
            |_| {
                opened.set(opened.get() + 1);
                // Simulate an already-running Chrome activating itself when creating the window.
                *front.borrow_mut() = Some(chrome::BUNDLE_ID.to_string());
                Ok(())
            },
            |d| {
                sleeps.borrow_mut().push(d);
                polls.set(polls.get() + 1);
                if polls.get() == 2 {
                    locked.set(true);
                }
            },
            || front.borrow().clone(),
            |id| {
                restored.borrow_mut().push(id.to_string());
                *front.borrow_mut() = Some(id.to_string());
            },
        );
        assert!(did);
        assert_eq!(opened.get(), 1);
        assert_eq!(*restored.borrow(), vec!["com.example.editor".to_string()]);
        assert_eq!(*sleeps.borrow(), vec![Duration::from_millis(50), Duration::from_millis(50), Duration::from_millis(150)]);
        assert!(stamp.is_file());

        // 3. Second call within cooldown skips launching even if still unlocked.
        sleeps.borrow_mut().clear();
        let did_cool = ensure_chrome_profile_open_with(
            &root,
            &profile,
            &stamp,
            timings,
            || SystemTime::now(),
            |p| p.exists().then_some(false),
            |_| {
                opened.set(opened.get() + 1);
                Ok(())
            },
            |d| sleeps.borrow_mut().push(d),
            || None,
            |_| {},
        );
        assert!(!did_cool);
        assert_eq!(opened.get(), 1);
        assert!(sleeps.borrow().is_empty());

        // 4. Launch failure does not write a cooldown stamp, allowing a retry.
        let stamp_fail = root.join("stamp-fail.flag");
        let did_err = ensure_chrome_profile_open_with(
            &root,
            &profile,
            &stamp_fail,
            timings,
            || t0,
            |p| p.exists().then_some(false),
            |_| Err(anyhow!("boom")),
            |_| {},
            || None,
            |_| {},
        );
        assert!(!did_err);
        assert!(!stamp_fail.exists());

        // 5. Inactive profile without Claude in Chrome extension storage (`Absent`) does not launch.
        let no_ext = chrome::Profile { dir: "Profile 99".into(), ..profile.clone() };
        let did_no_ext = ensure_chrome_profile_open_with(
            &root,
            &no_ext,
            &stamp_fail,
            timings,
            || t0,
            |p| p.exists().then_some(false),
            |_| {
                opened.set(opened.get() + 1);
                Ok(())
            },
            |d| sleeps.borrow_mut().push(d),
            || None,
            |_| {},
        );
        assert!(!did_no_ext);
        assert_eq!(opened.get(), 1);
        assert!(sleeps.borrow().is_empty());

        // 6. Inactive profile with extension LOCK but no paired `bridgeDeviceId` also does not launch.
        let unpaired_dir = root.join("Profile 98").join("Local Extension Settings").join(EXTENSIONS[0]);
        std::fs::create_dir_all(&unpaired_dir).unwrap();
        std::fs::write(unpaired_dir.join("LOCK"), b"").unwrap();
        let unpaired = chrome::Profile { dir: "Profile 98".into(), ..profile.clone() };
        let did_unpaired = ensure_chrome_profile_open_with(
            &root,
            &unpaired,
            &stamp_fail,
            timings,
            || t0,
            |p| p.exists().then_some(false),
            |_| {
                opened.set(opened.get() + 1);
                Ok(())
            },
            |d| sleeps.borrow_mut().push(d),
            || None,
            |_| {},
        );
        assert!(!did_unpaired);
        assert_eq!(opened.get(), 1);
        assert!(sleeps.borrow().is_empty());

        // 7. Non-Chrome profiles (Aside) are ignored.
        let aside = chrome::Profile { browser: chrome::Browser::Aside, ..profile.clone() };
        let did_aside = ensure_chrome_profile_open_with(
            &root,
            &aside,
            &stamp_fail,
            timings,
            || t0,
            |_| Some(false),
            |_| {
                opened.set(opened.get() + 1);
                Ok(())
            },
            |_| {},
            || None,
            |_| {},
        );
        assert!(!did_aside);
        assert_eq!(opened.get(), 1);

        // 6. Account home lookup resolves enabled accounts' chrome_profile and ignores disabled ones.
        let mut cfg = crate::config::Config::default();
        let home_a = root.join("claude-a");
        let home_b = root.join("claude-b");
        std::fs::create_dir_all(&home_a).unwrap();
        std::fs::create_dir_all(&home_b).unwrap();
        cfg.accounts.push(crate::config::AccountCfg {
            name: "a".into(),
            harness: "claude".into(),
            home: home_a.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: Some("Work".into()),
        });
        cfg.accounts.push(crate::config::AccountCfg {
            name: "b".into(),
            harness: "claude".into(),
            home: home_b.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: true,
            chrome_profile: Some("Personal".into()),
        });
        assert_eq!(profile_for_home(&cfg, &home_a), Some("Work"));
        assert_eq!(profile_for_home(&cfg, &home_b), None);
    }
}
