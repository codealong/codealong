//! The Chrome tabs a session drives — through Claude in Chrome, Chrome DevTools MCP (Antigravity
//! `/browser`, Antigravity `mcp_config.json`, Codex `config.toml`), Playwright MCP, or Codex's
//! bundled browser plugin — read from its transcript, and bringing them back: its tab in whichever
//! window of whichever profile holds it, or its last page again in that profile once its tabs are
//! gone.
//!
//! Claude in Chrome ends each tool result with a "Tab Context" block (`- Executed on tabId: N`,
//! `• tabId N: "title" ("url")`) and answers `tabs_context_mcp` with `{"availableTabs":[…],
//! "selectedTabId":N,"tabGroupId":G}`. Chrome gives a tab one id for extensions and AppleScript
//! (`SessionTabHelper`'s), unique across all profiles' windows while running. Chrome DevTools MCP
//! formats open pages under `## Pages` (`1: Title (https://…) [selected]`) and Playwright MCP
//! under `### Open tabs` (`- 0: (current) [Title](https://…)`) / `Page URL:`, without Chrome's
//! numeric `tabId`, so clicking an open chip focuses by exact URL and falls back to reopening it.
//!
//! Which profile the tabs are in comes from Claude in Chrome's extension storage in each profile
//! (LevelDB under `Local Extension Settings/<extension id>`), then each profile's History (SQLite,
//! read as immutable), and finally the session account's configured `chrome_profile`.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde_json::Value;

use crate::chrome;
use crate::model::{BrowserTab, ChromeTabs, TabBrowser};

/// Substrings that identify a browser-tool call line in Claude, Antigravity, or Codex transcripts.
const CALL_NEEDLES: [&str; 15] = [
    "claude-in-chrome__",
    "chrome-devtools",
    "chrome_devtools",
    "list_pages",
    "navigate_page",
    "new_page",
    "select_page",
    "close_page",
    "open_browser_url",
    "browser_navigate",
    "browser_tabs",
    "browser_close",
    "browser_snapshot",
    "playwright",
    "node_repl",
];

/// Text a transcript line has when it's worth decoding here: a call to a browser automation tool
/// (Claude in Chrome, Chrome DevTools MCP, Playwright MCP, or Codex's Chrome extension bridge),
/// or what its results say. Other tools' output can say the same (a search of these transcripts),
/// so a result counts only when it answers a tracked browser call.
pub const NEEDLES: [&str; 27] = [
    "claude-in-chrome__",
    "chrome-devtools",
    "chrome_devtools",
    "list_pages",
    "navigate_page",
    "new_page",
    "select_page",
    "close_page",
    "open_browser_url",
    "browser_navigate",
    "browser_tabs",
    "browser_close",
    "browser_snapshot",
    "playwright",
    "node_repl",
    "Tab Context:",
    "availableTabs",
    "deviceId",
    "tab group no longer exists",
    "Selected browser",
    "Connected to browser",
    "## Pages",
    "### Open tabs",
    "Page URL:",
    "Navigated to",
    "providerTabId",
    "\"url\":\"http",
];

/// Harness-neutral browser tool call or result decoded by a harness adapter from a transcript
/// line (`Adapter::browser_events`). Pending call IDs are already scoped by transcript when the
/// harness uses file-local step indices (such as Antigravity).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Call {
        id: String,
        server: Option<String>,
        tool: String,
        args: Value,
    },
    Result {
        id: String,
        text: String,
        is_error: bool,
        /// True when the harness itself marked the step successful (e.g. Antigravity `DONE`).
        succeeded: bool,
        at: i64,
    },
    /// Self-contained call + result on one line (e.g. Codex `item_completed` `McpToolCall`).
    Complete {
        id: Option<String>,
        server: Option<String>,
        tool: String,
        args: Value,
        text: String,
        is_error: bool,
        succeeded: bool,
        at: i64,
    },
}

/// Joins text blocks from a tool-result `content` / `output` value (either a string or an array
/// of `{text}` / string entries). Shared by harness adapters decoding browser events.
pub(crate) fn text_from_content(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => {
            let joined = a
                .iter()
                .filter_map(|x| x.get("text").and_then(Value::as_str).or_else(|| x.as_str()))
                .collect::<Vec<_>>()
                .join("\n");
            (!joined.is_empty()).then_some(joined)
        }
        _ => None,
    }
}

/// Calls waiting for their results that a session keeps track of: a result follows its call
/// within the turn, so more are ones that never got one.
const CALLS_KEPT: usize = 64;

/// Claude in Chrome's extension, from the Chrome Web Store, and the two other builds its native
/// host lets in.
pub(crate) const EXTENSIONS: [&str; 3] = ["fcoeoabgfenejglbffodgkkbkcdhcgfn", "dihbgbndebgnbjfmelmegjepbnkhlgni", "dngcpimnedloihjnnfngkgjoidhnaolf"];

#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    /// Chrome's numeric `SessionTabHelper` tab ID when known (Claude in Chrome, Codex extension
    /// `providerTabId`); `None` for MCPs that only report page indices (Chrome DevTools / Playwright).
    pub id: Option<i64>,
    pub title: String,
    pub url: String,
    /// True when this tab came from a Playwright MCP server (filtered out when the account's
    /// Playwright MCP targets a non-Chrome browser like Firefox or WebKit).
    pub playwright: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    ClaudeInChrome,
    ChromeDevTools,
    Playwright,
    CodexBrowser,
}

#[derive(Clone, Debug, PartialEq)]
struct PendingCall {
    id: String,
    source: Source,
    tool: String,
    action: Option<String>,
    fallback_url: Option<String>,
    discovery_only: bool,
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
    /// Browser tool calls whose results haven't arrived yet.
    calls: Vec<PendingCall>,
    /// Monotonic counter incremented on every pushed pending call so `file_marks` can bound its
    /// keywordless pass-through window per new call without re-parsing the rest of a huge file.
    calls_pushed: u64,
    /// When it last used Chrome.
    pub at: i64,
    /// The profile's folder, once the extension's storage or History said (`Clues::profile_of`).
    pub profile: Option<String>,
}

impl Use {
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty() && self.page.is_none()
    }

    pub fn has_pending_calls(&self) -> bool {
        !self.calls.is_empty()
    }

    pub fn pending_generation(&self) -> u64 {
        self.calls_pushed
    }

    /// What the board shows, or none when there's nothing to bring back: no tab open, and no
    /// web page to open again. `profiles` names the profile, when Chrome has more than one.
    pub fn for_board(&self, profiles: &[chrome::Profile]) -> Option<ChromeTabs> {
        self.for_board_with(profiles, None, true)
    }

    pub fn for_board_with(&self, profiles: &[chrome::Profile], fallback_profile_dir: Option<&str>, allow_playwright: bool) -> Option<ChromeTabs> {
        let live: Vec<&Tab> = self.tabs.iter().filter(|t| allow_playwright || !t.playwright).collect();
        let page = self.page.as_ref().filter(|p| allow_playwright || !p.playwright).or_else(|| live.first().copied());
        let url = page.map(|p| p.url.clone()).unwrap_or_default();
        if live.is_empty() && !is_web(&url) {
            return None;
        }
        let dir = self.profile.as_deref().or(fallback_profile_dir);
        let profile = dir.and_then(|d| profiles.iter().find(|p| p.dir == d));
        Some(ChromeTabs {
            tabs: live.iter().filter_map(|t| t.id).collect(),
            open: !live.is_empty(),
            url,
            title: page.map(|p| p.title.clone()).unwrap_or_default(),
            profile: profile.filter(|_| profiles.len() > 1).map(|p| p.name.clone()),
            profile_dir: dir.map(String::from),
            at: self.at,
        })
    }

    /// Unified browser tabs for a session's header chips: each live tab the session opened,
    /// selected, navigated, or claimed (active tab first, hiding blank/new-tab placeholders when
    /// real pages exist), or the last visited web page marked closed (`open: false`) once closed.
    pub fn browser_tabs(&self, profiles: &[chrome::Profile]) -> Vec<BrowserTab> {
        self.browser_tabs_with(profiles, None, true)
    }

    pub fn browser_tabs_with(&self, profiles: &[chrome::Profile], fallback_profile_dir: Option<&str>, allow_playwright: bool) -> Vec<BrowserTab> {
        let dir = self.profile.as_deref().or(fallback_profile_dir);
        let profile = dir
            .and_then(|d| profiles.iter().find(|p| p.dir == d))
            .filter(|_| profiles.len() > 1)
            .map(|p| p.name.clone());
        let profile_dir = dir.map(String::from);
        let live: Vec<&Tab> = self.tabs.iter().filter(|t| allow_playwright || !t.playwright).collect();
        if !live.is_empty() {
            let has_real = live.iter().any(|t| !is_blank(&t.url));
            return live
                .into_iter()
                .filter(|t| !has_real || !is_blank(&t.url))
                .map(|t| BrowserTab {
                    browser: TabBrowser::Chrome,
                    tab_id: t.id.map(|id| id.to_string()),
                    window_id: None,
                    url: t.url.clone(),
                    title: t.title.clone(),
                    profile: profile.clone(),
                    profile_dir: profile_dir.clone(),
                    open: true,
                    at: self.at,
                })
                .collect();
        }
        let Some(page) = self.page.as_ref().filter(|p| (allow_playwright || !p.playwright) && is_web(&p.url)) else {
            return Vec::new();
        };
        vec![BrowserTab {
            browser: TabBrowser::Chrome,
            tab_id: None,
            window_id: None,
            url: page.url.clone(),
            title: page.title.clone(),
            profile,
            profile_dir,
            open: false,
            at: self.at,
        }]
    }
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn is_blank(url: &str) -> bool {
    matches!(url, "" | "about:blank" | "chrome://newtab/" | "chrome://newtab" | "chrome://new-tab-page/" | "chrome://new-tab-page")
}

/// Fast pre-filter before asking a harness adapter to JSON-parse `line`: true when `line` could
/// carry a browser tool call or `u` has pending browser calls waiting for their results.
pub fn may_need_parse(u: &Use, line: &str) -> bool {
    !u.calls.is_empty() || CALL_NEEDLES.iter().any(|n| line.contains(n))
}

/// Folds lines from `text` decoded by `harness`'s adapter under `scope` into `u`; returns whether
/// `u` changed. Most sessions never call a browser tool and skip JSON decoding completely.
pub fn fold_text_for(u: &mut Use, harness: crate::model::Harness, scope: &str, text: &str) -> bool {
    if u.calls.is_empty() && !CALL_NEEDLES.iter().any(|n| text.contains(n)) {
        return false;
    }
    let ad = crate::harness::adapter(harness);
    let mut changed = false;
    for line in text.lines() {
        if may_need_parse(u, line) {
            changed |= fold_events(u, ad.browser_events(line, scope));
        }
    }
    changed
}

/// Folds one transcript line decoded by `harness`'s adapter under `scope` into `u`.
pub fn fold_line_for(u: &mut Use, harness: crate::model::Harness, scope: &str, line: &str) -> bool {
    if !may_need_parse(u, line) {
        return false;
    }
    fold_events(u, crate::harness::adapter(harness).browser_events(line, scope))
}

/// Folds harness-neutral browser events into `u`; returns whether `u` changed.
pub fn fold_events(u: &mut Use, events: Vec<Event>) -> bool {
    if events.is_empty() {
        return false;
    }
    let before = u.clone();
    for ev in events {
        apply_event(u, ev);
    }
    *u != before
}

fn push_call(u: &mut Use, call: PendingCall) {
    if u.calls.len() >= CALLS_KEPT {
        u.calls.remove(0);
    }
    u.calls.push(call);
    u.calls_pushed = u.calls_pushed.saturating_add(1);
}

fn take_call(u: &mut Use, id: &str) -> Option<PendingCall> {
    let i = u.calls.iter().position(|c| c.id == id)?;
    Some(u.calls.remove(i))
}

/// Classifies a tool name + optional MCP server/namespace into a supported Chrome-capable browser
/// protocol and its bare tool name.
fn classify_tool<'a>(server: Option<&'a str>, name: &'a str) -> Option<(Source, &'a str)> {
    let (srv, bare) = split_tool_name(server, name);
    let srv_lower = srv.map(str::to_ascii_lowercase);
    let srv_ref = srv_lower.as_deref();
    if srv_ref.is_some_and(|s| s.contains("claude-in-chrome")) {
        return Some((Source::ClaudeInChrome, bare));
    }
    if srv_ref.is_some_and(|s| s.contains("chrome-devtools") || s.contains("chrome_devtools")) {
        return Some((Source::ChromeDevTools, bare));
    }
    if srv_ref.is_some_and(|s| s.contains("playwright")) {
        return Some((Source::Playwright, bare));
    }
    if srv_ref.is_some_and(|s| s == "node_repl") {
        return Some((Source::CodexBrowser, bare));
    }
    if matches!(bare, "list_pages" | "navigate_page" | "new_page" | "select_page" | "close_page" | "open_browser_url") {
        return Some((Source::ChromeDevTools, bare));
    }
    if matches!(bare, "browser_navigate" | "browser_tabs" | "browser_close" | "browser_snapshot" | "browser_navigate_back") {
        return Some((Source::Playwright, bare));
    }
    None
}

fn split_tool_name<'a>(server: Option<&'a str>, name: &'a str) -> (Option<&'a str>, &'a str) {
    let srv = server.map(|s| s.trim_start_matches("mcp__")).filter(|s| !s.is_empty());
    if let Some(rest) = name.strip_prefix("mcp__") {
        if let Some((s, tool)) = rest.split_once("__") {
            return (Some(s), tool);
        }
    }
    if let Some(rest) = name.strip_prefix("mcp_") {
        for prefix in ["chrome-devtools_", "chrome_devtools_", "playwright_"] {
            if let Some(tool) = rest.strip_prefix(prefix) {
                return (Some(prefix.trim_end_matches('_')), tool);
            }
        }
    }
    if let Some((s, tool)) = name.split_once(':') {
        return (Some(s), tool);
    }
    (srv, name)
}

fn url_from_args(args: &Value) -> Option<String> {
    ["url", "Url", "URL"]
        .iter()
        .find_map(|k| args.get(*k).and_then(Value::as_str).map(String::from))
        .filter(|u| is_web(u))
}

fn repl_code(args: &Value) -> Option<&str> {
    match args {
        Value::String(s) => Some(s.as_str()),
        Value::Object(m) => m.get("code").or_else(|| m.get("input")).and_then(Value::as_str),
        _ => None,
    }
}

fn url_from_js(code: &str) -> Option<String> {
    for needle in [".goto(", "goto("] {
        if let Some(at) = code.rfind(needle) {
            let after = code[at + needle.len()..].trim_start();
            let q = after.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
            let rest = &after[q.len_utf8()..];
            if let Some(end) = rest.find(q) {
                let candidate = rest[..end].trim();
                if is_web(candidate) {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    None
}

/// Only `node_repl` snippets targeting Codex's user Chrome extension bridge (`browser.user`,
/// `claimTab`, `providerTabId`, `openTabs`) drive Google Chrome; in-app/sandboxed browser REPLs
/// (`cua_repl` or plain `browser.newPage()`) are excluded so their URLs never open in Chrome.
fn is_chrome_repl_code(args: &Value) -> bool {
    let Some(text) = repl_code(args) else { return false };
    ["browser.user", "claimTab", "providerTabId", "openTabs"].iter().any(|k| text.contains(k))
}

fn is_discovery_only_repl(args: &Value) -> bool {
    let Some(text) = repl_code(args) else { return false };
    text.contains("openTabs") && !["claimTab", "newTab", "navigate", ".goto(", "markDeliverable"].iter().any(|k| text.contains(k))
}

fn make_pending(id: String, source: Source, bare: &str, args: &Value) -> Option<PendingCall> {
    if source == Source::CodexBrowser && !is_chrome_repl_code(args) {
        return None;
    }
    let action = args.get("action").and_then(Value::as_str).map(|s| s.to_ascii_lowercase());
    let discovery_only = match source {
        Source::ChromeDevTools => bare == "list_pages",
        Source::Playwright => bare == "browser_tabs" && action.as_deref() == Some("list"),
        Source::CodexBrowser => is_discovery_only_repl(args),
        Source::ClaudeInChrome => false,
    };
    let fallback_url = url_from_args(args).or_else(|| (source == Source::CodexBrowser).then(|| repl_code(args).and_then(url_from_js)).flatten());
    Some(PendingCall { id, source, tool: bare.to_string(), action, fallback_url, discovery_only })
}

fn apply_event(u: &mut Use, ev: Event) {
    match ev {
        Event::Call { id, server, tool, args } => {
            let Some((source, bare)) = classify_tool(server.as_deref(), &tool) else { return };
            if source == Source::ClaudeInChrome && bare == "select_browser" {
                if let Some(d) = args.get("deviceId").and_then(Value::as_str) {
                    u.device = Some(d.to_string());
                }
            }
            if !id.is_empty() {
                if let Some(call) = make_pending(id, source, bare, &args) {
                    push_call(u, call);
                }
            }
        }
        Event::Result { id, text, is_error, succeeded, at } => {
            let Some(call) = take_call(u, &id) else { return };
            if apply_result(u, &call, &text, is_error, succeeded) {
                u.at = u.at.max(at);
            }
        }
        Event::Complete { id, server, tool, args, text, is_error, succeeded, at } => {
            // If this self-contained record corresponds to a pending `function_call`, consume it
            // so a subsequent `function_call_output` for the same call won't re-apply it.
            if let Some(cid) = id.as_deref().filter(|s| !s.is_empty()) {
                let _ = take_call(u, cid);
            }
            let Some((source, bare)) = classify_tool(server.as_deref(), &tool) else { return };
            let Some(call) = make_pending(String::new(), source, bare, &args) else { return };
            if apply_result(u, &call, &text, is_error, succeeded) {
                u.at = u.at.max(at);
            }
        }
    }
}

fn apply_result(u: &mut Use, call: &PendingCall, text: &str, is_error: bool, succeeded: bool) -> bool {
    match call.source {
        Source::ClaudeInChrome => {
            if is_error {
                if text.contains("tab group no longer exists") {
                    u.tabs.clear();
                    return true;
                }
                return false;
            }
            result(u, text)
        }
        Source::ChromeDevTools => {
            if is_error || is_error_output(text) {
                return false;
            }
            apply_devtools_result(u, call, text, succeeded)
        }
        Source::Playwright => {
            if is_error || is_error_output(text) {
                return false;
            }
            apply_playwright_result(u, call, text, succeeded)
        }
        Source::CodexBrowser => {
            if is_error || is_error_output(text) {
                return false;
            }
            apply_codex_browser_result(u, call, text, succeeded)
        }
    }
}

fn is_error_output(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    if ["error:", "### error", "failed to ", "exception:", "timed out", "cannot ", "unable to ", "tool error", "mcp error"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return true;
    }
    if lower.contains("\n### error") || lower.contains("\nerror:") {
        return true;
    }
    if t.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            if v.get("isError").and_then(Value::as_bool) == Some(true) || v.get("error").is_some_and(|e| !e.is_null() && *e != Value::Bool(false)) {
                return true;
            }
        }
    }
    false
}

fn has_navigation_success(text: &str, succeeded: bool) -> bool {
    if is_error_output(text) {
        return false;
    }
    if succeeded {
        return true;
    }
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    trimmed.eq_ignore_ascii_case("ok")
        || ["navigated", "opened", "loaded", "page url:", "successfully"].iter().any(|k| lower.contains(k))
}

fn apply_devtools_result(u: &mut Use, call: &PendingCall, text: &str, succeeded: bool) -> bool {
    if let Some((pages, selected)) = parse_devtools_pages(text) {
        if call.discovery_only {
            return sync_tracked_tabs(u, &pages, false);
        }
        if call.tool == "close_page" {
            return sync_tracked_tabs(u, &pages, false);
        }
        let chosen = selected.and_then(|i| pages.get(i)).or_else(|| (call.tool == "new_page").then(|| pages.last()).flatten());
        if matches!(call.tool.as_str(), "new_page" | "select_page") {
            let mut changed = sync_tracked_tabs(u, &pages, false);
            if let Some(tab) = chosen {
                open_new_tab(u, tab.clone());
                changed = true;
            }
            return changed;
        }
        let mut changed = sync_tracked_tabs_keep_active(u, &pages, false);
        if let Some(tab) = chosen {
            replace_active_tab(u, tab.clone());
            changed = true;
        }
        return changed;
    }
    if call.tool == "close_page" {
        if !u.tabs.is_empty() {
            u.tabs.remove(0);
            return true;
        }
        return false;
    }
    if matches!(call.tool.as_str(), "navigate_page" | "new_page" | "open_browser_url") && has_navigation_success(text, succeeded) {
        if let Some(url) = call.fallback_url.as_deref().or_else(|| first_web_url_in(text)) {
            let tab = Tab { id: None, title: line_after_prefix(text, "Page Title:").unwrap_or_default(), url: url.to_string(), playwright: false };
            if call.tool == "new_page" {
                open_new_tab(u, tab);
            } else {
                replace_active_tab(u, tab);
            }
            return true;
        }
    }
    false
}

/// Parses Chrome DevTools MCP's `## Pages` block:
/// `1: Example Domain (https://example.com/) [selected]` or `0: https://example.com/ [selected]`.
fn parse_devtools_pages(text: &str) -> Option<(Vec<Tab>, Option<usize>)> {
    let at = text.rfind("## Pages")?;
    let mut tabs = Vec::new();
    let mut selected = None;
    for raw in text[at + "## Pages".len()..].lines().skip(1) {
        let l = raw.trim();
        if l.is_empty() {
            if !tabs.is_empty() {
                break;
            }
            continue;
        }
        if l.starts_with('#') {
            break;
        }
        let item = l.trim_start_matches(['-', '*']).trim();
        let Some((num, rest)) = item.split_once(':') else {
            if !tabs.is_empty() {
                break;
            }
            continue;
        };
        if !num.trim().chars().all(|c| c.is_ascii_digit()) || num.trim().is_empty() {
            if !tabs.is_empty() {
                break;
            }
            continue;
        }
        let mut body = rest.trim();
        let is_selected = body.ends_with("[selected]");
        if is_selected {
            body = body.trim_end_matches("[selected]").trim();
        }
        if let Some((title, url)) = split_title_and_url(body) {
            if is_selected {
                selected = Some(tabs.len());
            }
            tabs.push(Tab { id: None, title, url, playwright: false });
        }
    }
    Some((tabs, selected))
}

fn is_browser_url(s: &str) -> bool {
    ["https://", "http://", "chrome://", "about:", "file://", "edge://"].iter().any(|p| s.starts_with(p))
}

fn split_title_and_url(body: &str) -> Option<(String, String)> {
    if let Some(without_end) = body.strip_suffix(')') {
        if let Some(cut) = without_end.rfind(" (") {
            let inside = without_end[cut + 2..].trim();
            if is_browser_url(inside) {
                return Some((without_end[..cut].trim().to_string(), inside.to_string()));
            }
        }
    }
    if is_browser_url(body) {
        let (url, rest) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let title = rest.trim().strip_prefix('(').and_then(|s| s.strip_suffix(')')).unwrap_or("").trim().to_string();
        return Some((title, url.to_string()));
    }
    None
}

fn apply_playwright_result(u: &mut Use, call: &PendingCall, text: &str, succeeded: bool) -> bool {
    if call.tool == "browser_close" {
        u.tabs.clear();
        return true;
    }
    if let Some((pages, selected)) = parse_playwright_tabs(text) {
        if call.discovery_only || (call.tool == "browser_tabs" && call.action.as_deref() == Some("close")) {
            return sync_tracked_tabs(u, &pages, true);
        }
        let chosen = selected.and_then(|i| pages.get(i)).or_else(|| (call.action.as_deref() == Some("new")).then(|| pages.last()).flatten());
        if call.tool == "browser_tabs" && matches!(call.action.as_deref(), Some("new" | "select")) {
            let mut changed = sync_tracked_tabs(u, &pages, true);
            if let Some(tab) = chosen {
                open_new_tab(u, tab.clone());
                changed = true;
            }
            return changed;
        }
        let mut changed = sync_tracked_tabs_keep_active(u, &pages, true);
        if let Some(tab) = chosen {
            replace_active_tab(u, tab.clone());
            changed = true;
        }
        return changed;
    }
    if let Some(url) = line_after_prefix(text, "Page URL:").filter(|u| is_web(u)) {
        let title = line_after_prefix(text, "Page Title:").unwrap_or_default();
        replace_active_tab(u, Tab { id: None, title, url, playwright: true });
        return true;
    }
    if matches!(call.tool.as_str(), "browser_navigate" | "browser_navigate_back") && has_navigation_success(text, succeeded) {
        if let Some(url) = call.fallback_url.as_deref() {
            let title = line_after_prefix(text, "Page Title:").unwrap_or_default();
            replace_active_tab(u, Tab { id: None, title, url: url.to_string(), playwright: true });
            return true;
        }
    }
    false
}

/// Parses Playwright MCP's `### Open tabs` section (`- 0: (current) [Title](https://...)`).
fn parse_playwright_tabs(text: &str) -> Option<(Vec<Tab>, Option<usize>)> {
    let at = text.rfind("### Open tabs")?;
    let mut tabs = Vec::new();
    let mut selected = None;
    for raw in text[at + "### Open tabs".len()..].lines().skip(1) {
        let l = raw.trim();
        if l.is_empty() {
            if !tabs.is_empty() {
                break;
            }
            continue;
        }
        if l.starts_with('#') {
            break;
        }
        let item = l.trim_start_matches(['-', '*']).trim();
        let Some((_, rest)) = item.split_once(':') else { break };
        let mut body = rest.trim();
        let is_current = body.starts_with("(current)");
        if is_current {
            body = body.trim_start_matches("(current)").trim();
        }
        if let Some((title, url)) = parse_md_link(body) {
            if is_current {
                selected = Some(tabs.len());
            }
            tabs.push(Tab { id: None, title, url, playwright: true });
        }
    }
    (!tabs.is_empty()).then_some((tabs, selected))
}

fn parse_md_link(s: &str) -> Option<(String, String)> {
    let rest = s.strip_prefix('[')?;
    let without_end = rest.strip_suffix(')')?;
    let cut = without_end.rfind("](")?;
    let url = without_end[cut + 2..].trim();
    is_browser_url(url).then(|| (without_end[..cut].trim().to_string(), url.to_string()))
}

fn apply_codex_browser_result(u: &mut Use, call: &PendingCall, text: &str, succeeded: bool) -> bool {
    if let Some(tabs) = parse_codex_json_tabs(text) {
        if call.discovery_only {
            return sync_tracked_tabs_by_id(u, &tabs);
        }
        for tab in tabs.into_iter().rev() {
            open_new_tab(u, tab);
        }
        return true;
    }
    if call.discovery_only {
        return false;
    }
    if let Some(url) = line_after_prefix(text, "Page URL:").or_else(|| line_after_prefix(text, "URL:")).filter(|u| is_web(u)) {
        let title = line_after_prefix(text, "Page Title:").or_else(|| line_after_prefix(text, "Title:")).unwrap_or_default();
        let id = u.tabs.first().and_then(|t| t.id);
        replace_active_tab(u, Tab { id, title, url, playwright: false });
        return true;
    }
    if has_navigation_success(text, succeeded) {
        if let Some(url) = call.fallback_url.as_deref() {
            let id = u.tabs.first().and_then(|t| t.id);
            replace_active_tab(u, Tab { id, title: String::new(), url: url.to_string(), playwright: false });
            return true;
        }
    }
    false
}

/// Parses Chrome extension tab objects returned by Codex's `browser.user.*` REPL calls. Requires
/// `providerTabId` or `tabId` so generic in-app browser JSON without a Chrome tab ID is ignored.
fn parse_codex_json_tabs(text: &str) -> Option<Vec<Tab>> {
    let trimmed = text.trim();
    let v: Value = serde_json::from_str(trimmed).ok()?;
    let items: Vec<&Value> = match &v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(m) => m.get("tabs").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_else(|| vec![&v]),
        _ => return None,
    };
    let tabs: Vec<Tab> = items
        .into_iter()
        .filter_map(|t| {
            let id = t.get("providerTabId").or_else(|| t.get("tabId")).and_then(|x| x.as_i64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))?;
            let url = t.get("url").and_then(Value::as_str).filter(|u| is_browser_url(u))?;
            let title = str_of(t, "title");
            Some(Tab { id: Some(id), title, url: url.to_string(), playwright: false })
        })
        .collect();
    (!tabs.is_empty()).then_some(tabs)
}

fn line_after_prefix(text: &str, prefix: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let trimmed = l.trim().trim_start_matches(['-', '*']).trim();
        let rest = trimmed.strip_prefix(prefix)?.trim();
        (!rest.is_empty()).then(|| rest.to_string())
    })
}

fn first_web_url_in(text: &str) -> Option<&str> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| matches!(c, '(' | ')' | '"' | '\'' | ',' | '.' | '<' | '>' | '`')))
        .find(|w| is_web(w))
}

/// Refreshes titles and prunes already-tracked tabs that disappeared from a discovery listing
/// (`list_pages`, `browser_tabs list`, `close_page`), never adding untracked personal tabs.
fn sync_tracked_tabs(u: &mut Use, listed: &[Tab], playwright: bool) -> bool {
    if u.tabs.is_empty() {
        return false;
    }
    let before = u.tabs.clone();
    u.tabs.retain_mut(|t| {
        if t.playwright != playwright {
            return true;
        }
        if let Some(found) = listed.iter().find(|p| p.url == t.url) {
            if !found.title.is_empty() {
                t.title = found.title.clone();
            }
            true
        } else {
            false
        }
    });
    if let Some(first) = u.tabs.first() {
        u.page = Some(first.clone());
    }
    u.tabs != before
}

/// Like [`sync_tracked_tabs`], keeping the active tab slot (`0`) intact while pruning background
/// tracked tabs that closed so a subsequent `replace_active_tab` updates slot `0` in place.
fn sync_tracked_tabs_keep_active(u: &mut Use, listed: &[Tab], playwright: bool) -> bool {
    if u.tabs.len() <= 1 {
        return false;
    }
    let before = u.tabs.clone();
    let active = u.tabs.remove(0);
    sync_tracked_tabs(u, listed, playwright);
    u.tabs.insert(0, active);
    u.tabs != before
}

fn sync_tracked_tabs_by_id(u: &mut Use, listed: &[Tab]) -> bool {
    if u.tabs.is_empty() {
        return false;
    }
    let before = u.tabs.clone();
    u.tabs.retain_mut(|t| {
        let Some(found) = listed.iter().find(|p| (t.id.is_some() && p.id == t.id) || p.url == t.url) else {
            return false;
        };
        t.url = found.url.clone();
        if !found.title.is_empty() {
            t.title = found.title.clone();
        }
        true
    });
    if let Some(first) = u.tabs.first() {
        u.page = Some(first.clone());
    }
    u.tabs != before
}

/// Replaces the currently active tab on in-place navigation (`/one` -> `/two`), keeping other
/// tracked tabs intact instead of turning navigation history into extra open tabs.
fn replace_active_tab(u: &mut Use, tab: Tab) {
    u.page = Some(tab.clone());
    if u.tabs.is_empty() {
        u.tabs.push(tab);
        return;
    }
    u.tabs[0] = tab.clone();
    let mut seen = false;
    u.tabs.retain(|t| {
        let dup = (tab.id.is_some() && t.id == tab.id) || t.url == tab.url;
        if dup {
            if seen {
                return false;
            }
            seen = true;
        }
        true
    });
}

/// Adds or activates a distinct tab (`new_page`, `select_page`, `browser_tabs new/select`,
/// `claimTab`), deduplicating by `id` or `url`.
fn open_new_tab(u: &mut Use, tab: Tab) {
    u.tabs.retain(|t| !((tab.id.is_some() && t.id == tab.id) || t.url == tab.url));
    u.page = Some(tab.clone());
    u.tabs.insert(0, tab);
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
                .map(|a| a.iter().filter_map(|t| Some(Tab { id: Some(t.get("tabId")?.as_i64()?), title: str_of(t, "title"), url: str_of(t, "url"), playwright: false })).collect())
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
            tabs.push(Tab { id: Some(id), title: body[..cut].to_string(), url: body[cut + 4..].to_string(), playwright: false });
        } else {
            break;
        }
    }
    (tabs, active)
}

/// The group's tabs now, the one it acted on first, and that tab as its last page.
fn set_tabs(u: &mut Use, mut tabs: Vec<Tab>, active: Option<i64>) {
    if let Some(i) = active.and_then(|a| tabs.iter().position(|t| t.id == Some(a))) {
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
            .or_else(|| u.tabs.iter().filter_map(|t| t.id).find_map(number))
            .or_else(|| u.device.as_ref().and_then(|d| self.devices.get(d)))
            .or_else(|| u.page.as_ref().and_then(|p| p.id).and_then(number))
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
/// `~/.claude`) has an open window, used by the `PreToolUse` hook before a Claude in Chrome tool
/// runs.
pub fn ensure_chrome_profile_for_home(home: &Path) -> bool {
    let Ok(cfg) = crate::config::current() else { return false };
    let Some(profile) = profile_for_home(&cfg, home) else { return false };
    ensure_chrome_profile_open(profile)
}

/// Ensures the Chrome profile named by `wanted` (from an account's `chrome_profile`) has an open
/// window so Claude in Chrome's extension is loaded before a `mcp__claude-in-chrome__*` tool runs.
/// Fast-paths in <1 ms when already open or when the profile doesn't have Claude in Chrome;
/// otherwise opens the profile with `open -g -n` on macOS (keeping cold launches in the
/// background; an already-running Chrome may still bring the new window forward) under a
/// per-profile lock with a cooldown, waiting briefly for Chrome to load the extension and connect.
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
    if let Err(e) = open(profile) {
        eprintln!("Couldn't open Chrome profile {} for Claude in Chrome: {e:#}", profile.name);
        return false;
    }
    let _ = std::fs::write(stamp_path, b"1");
    wait_after_chrome_open(root, &profile.dir, initial_lock, timings, &probe, &mut sleep);
    true
}

fn wait_after_chrome_open(
    root: &Path,
    dir: &str,
    initial_lock: ExtensionLockState,
    timings: ChromeOpenTimings,
    probe: &impl Fn(&Path) -> Option<bool>,
    sleep: &mut impl FnMut(std::time::Duration),
) {
    let poll = timings.poll_interval.max(std::time::Duration::from_millis(1));
    if initial_lock == ExtensionLockState::Held {
        // Profile was already loaded in memory, just missing from `last_active_profiles`.
        let budget = timings.wait_timeout.min(CHROME_OPEN_ACTIVE_WAIT);
        let mut waited = std::time::Duration::ZERO;
        while waited < budget {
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
    } else {
        let mut waited = std::time::Duration::ZERO;
        let mut ready = false;
        while waited < timings.wait_timeout {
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

/// Shared profile-aware opener for both a header chip (`show_browser_tab`) and the session menu
/// (`show`). On macOS:
/// 1. Live tabs with numeric Chrome `tabId`s focus directly by `tabId` (unique across profiles).
/// 2. Exact-URL focus (`SHOW_EXACT_URL`) runs only when no profile is known (`profile_dir` is
///    `None`), or for a live URL-only tab whose known `profile_dir` is Chrome's sole active
///    profile — never risking raising a Personal window when Work and Personal are both open.
/// 3. Otherwise reopens the exact web URL in the known Chrome profile (or default Chrome window).
fn focus_or_open_chrome_in(
    open: bool,
    numeric_ids: &[&str],
    url: &str,
    profile_dir: Option<&str>,
    chrome_root: &Path,
    profiles: &[chrome::Profile],
) -> Result<()> {
    if crate::os::is_macos() {
        if open && !numeric_ids.is_empty() {
            if !crate::launch::osascript_in("Chrome", SHOW_TAB, numeric_ids)?.trim().is_empty() {
                return Ok(());
            }
        }
        let exact_url_safe = match profile_dir {
            None => true,
            Some(dir) if open && numeric_ids.is_empty() => chrome::active_profiles_in(chrome_root).is_some_and(|active| active.len() == 1 && active[0] == dir),
            Some(_) => false,
        };
        if exact_url_safe && !url.trim().is_empty() {
            if crate::launch::osascript_in("Chrome", SHOW_EXACT_URL, &[url]).is_ok_and(|out| out.trim() == "ok") {
                return Ok(());
            }
        }
    }
    if !is_web(url) {
        return Err(anyhow!("That Chrome tab is closed, and it has no web page to open again."));
    }
    let profile = profile_dir.and_then(|dir| profiles.iter().find(|p| p.browser == chrome::Browser::Chrome && p.dir == dir));
    match profile {
        Some(p) => chrome::open(url, p),
        None => chrome::open_page_in(url, chrome::Browser::Chrome),
    }
}

/// Brings a single linked browser tab (`BrowserTab`) forward in Chrome, or reopens its exact web
/// URL in that tab's Chrome profile.
pub fn show_browser_tab(tab: &BrowserTab) -> Result<()> {
    let TabBrowser::Chrome = tab.browser;
    let numeric_id = tab.tab_id.as_deref().filter(|id| id.parse::<i64>().is_ok());
    let ids: Vec<&str> = numeric_id.into_iter().collect();
    let profiles = chrome::profiles_of(chrome::Browser::Chrome);
    focus_or_open_chrome_in(tab.open, &ids, &tab.url, tab.profile_dir.as_deref(), &chrome::data_dir(), &profiles)
}

/// Brings a session's Chrome tab forward, in its window and tab group (or by exact URL when
/// profile-safe for live URL-only DevTools/Playwright tabs), else reopens its last page in its
/// profile. Uses the same profile-aware opener as [`show_browser_tab`].
pub fn show(c: &ChromeTabs) -> Result<()> {
    let id_strings: Vec<String> = c.tabs.iter().map(|t| t.to_string()).collect();
    let ids: Vec<&str> = id_strings.iter().map(String::as_str).collect();
    let profiles = chrome::profiles_of(chrome::Browser::Chrome);
    focus_or_open_chrome_in(c.is_open(), &ids, &c.url, c.profile_dir.as_deref(), &chrome::data_dir(), &profiles)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn fold(u: &mut Use, line: &str) -> bool {
        fold_line_for(u, crate::model::Harness::Claude, "", line)
    }

    fn fold_text(u: &mut Use, text: &str) -> bool {
        fold_text_for(u, crate::model::Harness::Claude, "", text)
    }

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
        assert_eq!(u.tabs.iter().map(|t| t.id).collect::<Vec<_>>(), [Some(11)]);
        // Nothing to bring back yet: a new tab isn't a page to open again, but it's open.
        assert!(u.for_board(&[]).is_some());

        let nav = "Navigated to https://admin.google.com/ac/users\n\n\nTab Context:\n- Executed on tabId: 12\n- Available tabs:\n  • tabId 11: \"Say \"hi\" (twice)\" (\"https://example.com/a?b=(c)\")\n  • tabId 12: \"Users\" (\"https://admin.google.com/ac/users\")\n<system-reminder>batch</system-reminder>";
        assert!(call(&mut u, "navigate", "2026-09-30T17:01:00.000Z", nav));
        assert_eq!(u.tabs, vec![Tab { id: Some(12), title: "Users".into(), url: "https://admin.google.com/ac/users".into(), playwright: false }, Tab { id: Some(11), title: "Say \"hi\" (twice)".into(), url: "https://example.com/a?b=(c)".into(), playwright: false }]);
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
        // Claude in Chrome sends tab-group-gone with `is_error: true`; that must still clear live tabs.
        assert!(fold(&mut u, &call_line("err-close", "tabs_create_mcp")));
        let err_res = line(serde_json::json!({
            "type": "user",
            "timestamp": "2026-09-30T17:01:00.000Z",
            "message": {
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": "err-close",
                    "is_error": true,
                    "content": "This session's tab group no longer exists (tabs were closed). Call tabs_context_mcp with createIfEmpty: true to create a new one."
                }]
            }
        }));
        assert!(fold(&mut u, &err_res));
        assert!(u.tabs.is_empty());
        assert!(u.for_board(&[]).is_none());

        // An image-only `tool_result` (no text block, e.g. a screenshot) must still consume its
        // pending call so replay doesn't keep passing every later transcript line through.
        assert!(fold(&mut u, &call_line("shot-1", "computer")));
        assert!(u.has_pending_calls());
        let img_res = line(serde_json::json!({
            "type": "user",
            "timestamp": "2026-09-30T17:02:00.000Z",
            "message": {
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": "shot-1",
                    "content": [{ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AA==" } }]
                }]
            }
        }));
        assert!(fold(&mut u, &img_res));
        assert!(!u.has_pending_calls(), "image-only tool_result must consume pending call");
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
        u.tabs = vec![Tab { id: Some(199479133), title: String::new(), url: String::new(), playwright: false }];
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
        let gone = |url: &str| Use { group: Some(42), page: Some(Tab { id: Some(7), title: String::new(), url: url.into(), playwright: false }), at, ..Default::default() };
        assert_eq!(s.profile_of(&gone("https://app.example.com/a")).as_deref(), Some("Profile 3"), "the only one that visited it");
        assert_eq!(s.profile_of(&gone("https://both.example.com/")).as_deref(), Some("Profile 3"), "its visit came clearly nearest");
        assert_eq!(s.profile_of(&gone("https://near.example.com/")), None, "two visits too near each other to say");
        assert_eq!(s.profile_of(&gone("https://nobody.example.com/")), None);

        let profiles = vec![
            chrome::Profile { id: "Dev".into(), name: "Dev".into(), dir: "Profile 3".into(), email: None, browser: chrome::Browser::Chrome },
            chrome::Profile { id: "spruce.example".into(), name: "spruce.example".into(), dir: "Profile 12".into(), email: None, browser: chrome::Browser::Chrome },
        ];
        let u = Use { page: Some(Tab { id: Some(1), title: "Users".into(), url: "https://example.com/".into(), playwright: false }), profile: Some("Profile 12".into()), ..Default::default() };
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
                Tab { id: Some(12), title: "Users".into(), url: "https://admin.google.com/ac/users".into(), playwright: false },
                Tab { id: Some(11), title: "New Tab".into(), url: "chrome://newtab/".into(), playwright: false },
                Tab { id: Some(13), title: "Docs".into(), url: "https://docs.example.com".into(), playwright: false },
            ],
            page: Some(Tab { id: Some(12), title: "Users".into(), url: "https://admin.google.com/ac/users".into(), playwright: false }),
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
        );
        assert!(!did);
        assert_eq!(opened.get(), 0);
        assert!(sleeps.borrow().is_empty());

        // 2. Closed (not in last_active_profiles, LOCK unlocked): opens, polls until LOCK becomes
        // held on the 2nd check, then sleeps bridge_settle and records cooldown.
        write_state(&["Profile 14"]);
        let locked = Cell::new(false);
        let polls = Cell::new(0usize);
        let did = ensure_chrome_profile_open_with(
            &root,
            &profile,
            &stamp,
            timings,
            || t0,
            |p| p.exists().then_some(locked.get()),
            |_| {
                opened.set(opened.get() + 1);
                Ok(())
            },
            |d| {
                sleeps.borrow_mut().push(d);
                polls.set(polls.get() + 1);
                if polls.get() == 2 {
                    locked.set(true);
                }
            },
        );
        assert!(did);
        assert_eq!(opened.get(), 1);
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
            effort: None,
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
            effort: None,
        });
        assert_eq!(profile_for_home(&cfg, &home_a), Some("Work"));
        assert_eq!(profile_for_home(&cfg, &home_b), None);
    }

    #[test]
    fn folds_antigravity_chrome_devtools_mcp_scoping_and_discovery_separation() {
        use crate::model::Harness;
        let mut u = Use::default();

        // 1. `list_pages` discovery with an unrelated personal tab must NOT emit any session chip.
        let list_plan = line(serde_json::json!({
            "step_index": 2,
            "type": "PLANNER_RESPONSE",
            "created_at": "2026-12-04T15:59:00Z",
            "tool_calls": [{ "name": "mcp_chrome-devtools_list_pages", "args": {} }]
        }));
        let list_res = line(serde_json::json!({
            "step_index": 3,
            "type": "GENERIC",
            "status": "DONE",
            "created_at": "2026-12-04T15:59:01Z",
            "content": "## Pages\n1: Personal Bank (https://bank.example/account) [selected]\n2: Gmail (https://mail.google.com/)"
        }));
        fold_text_for(&mut u, Harness::Antigravity, "/brain/parent/transcript_full.jsonl", &[list_plan.as_str(), list_res.as_str()].join("\n"));
        assert!(u.tabs.is_empty(), "list_pages discovery must not claim unrelated user tabs: {:?}", u.tabs);

        // 2. Navigating records only the `[selected]` tab, never leaking the personal tab.
        let nav_plan = line(serde_json::json!({
            "step_index": 4,
            "type": "PLANNER_RESPONSE",
            "created_at": "2026-12-04T16:00:00Z",
            "tool_calls": [
                { "name": "mcp_chrome-devtools_navigate_page", "args": { "url": "\"http://localhost:3000/dashboard\"" } }
            ]
        }));
        let nav_res = line(serde_json::json!({
            "step_index": 5,
            "type": "GENERIC",
            "status": "DONE",
            "created_at": "2026-12-04T16:00:02Z",
            "content": "Navigated to http://localhost:3000/dashboard\n\n## Pages\n1: Personal Bank (https://bank.example/account)\n2: Analytics Dashboard (http://localhost:3000/dashboard) [selected]"
        }));
        assert!(fold_text_for(&mut u, Harness::Antigravity, "/brain/parent/transcript_full.jsonl", &[nav_plan.as_str(), nav_res.as_str()].join("\n")));
        let chips = u.browser_tabs(&[]);
        assert_eq!(chips.len(), 1, "only the session-navigated tab should appear: {chips:?}");
        assert_eq!((chips[0].title.as_str(), chips[0].url.as_str(), chips[0].open, chips[0].tab_id.as_deref()), ("Analytics Dashboard", "http://localhost:3000/dashboard", true, None));
        // Board `ChromeTabs` preserves `open: true` for live URL-only tabs so session menu agrees.
        let board = u.for_board(&[]).unwrap();
        assert!(board.open && board.is_open() && board.tabs.is_empty());
        assert_eq!(crate::board::chrome_label(&board), "Show in Chrome");

        // 3. Interleaved parent and nested `/browser` subagent records with EQUAL step_index (4/5)
        // stay isolated by transcript scope so neither steals the other's pending call.
        let parent_call = line(serde_json::json!({
            "step_index": 4,
            "type": "PLANNER_RESPONSE",
            "created_at": "2026-12-04T16:01:00Z",
            "tool_calls": [{ "name": "open_browser_url", "args": { "Url": "\"http://localhost:5173/parent\"" } }]
        }));
        let child_call = line(serde_json::json!({
            "step_index": 4,
            "type": "PLANNER_RESPONSE",
            "created_at": "2026-12-04T16:01:01Z",
            "tool_calls": [{ "name": "mcp_chrome-devtools_new_page", "args": { "url": "\"http://localhost:5173/child\"" } }]
        }));
        let child_res = line(serde_json::json!({
            "step_index": 5,
            "type": "GENERIC",
            "status": "DONE",
            "created_at": "2026-12-04T16:01:02Z",
            "content": "## Pages\n1: Personal Bank (https://bank.example/account)\n2: Child Page (http://localhost:5173/child) [selected]"
        }));
        let parent_res = line(serde_json::json!({
            "step_index": 5,
            "type": "GENERIC",
            "status": "DONE",
            "created_at": "2026-12-04T16:01:03Z",
            "content": "OK"
        }));
        fold_line_for(&mut u, Harness::Antigravity, "/brain/parent/transcript_full.jsonl", &parent_call);
        fold_line_for(&mut u, Harness::Antigravity, "/brain/child/transcript_full.jsonl", &child_call);
        assert!(fold_line_for(&mut u, Harness::Antigravity, "/brain/child/transcript_full.jsonl", &child_res));
        assert_eq!(u.tabs[0].url, "http://localhost:5173/child");
        assert!(fold_line_for(&mut u, Harness::Antigravity, "/brain/parent/transcript_full.jsonl", &parent_res));
        assert_eq!(u.tabs[0].url, "http://localhost:5173/parent");

        // 4. Non-browser tool outputting `## Pages` is ignored.
        let grep_plan = line(serde_json::json!({
            "step_index": 10,
            "type": "PLANNER_RESPONSE",
            "created_at": "2026-12-04T16:02:00Z",
            "tool_calls": [{ "name": "run_command", "args": { "CommandLine": "rg '## Pages'" } }]
        }));
        let grep_res = line(serde_json::json!({
            "step_index": 11,
            "type": "GENERIC",
            "status": "DONE",
            "created_at": "2026-12-04T16:02:01Z",
            "content": "## Pages\n1: Fake (https://evil.example/) [selected]"
        }));
        assert!(!fold_text_for(&mut u, Harness::Antigravity, "/brain/parent/transcript_full.jsonl", &[grep_plan.as_str(), grep_res.as_str()].join("\n")));
        assert_eq!(u.tabs[0].url, "http://localhost:5173/parent");
    }

    #[test]
    fn folds_codex_devtools_playwright_errors_navigation_replacement_and_browser_identity() {
        use crate::model::Harness;

        // 1. DevTools `list_pages` (discovery) does not publish personal tabs; `select_page` / `new_page` does.
        let mut dt = Use::default();
        let list_line = line(serde_json::json!({
            "timestamp": "2026-12-04T17:00:00Z",
            "type": "event_msg",
            "payload": {
                "type": "item_completed",
                "completed_at_ms": 1_796_403_600_000i64,
                "item": {
                    "type": "McpToolCall",
                    "server": "chrome-devtools",
                    "tool": "list_pages",
                    "arguments": {},
                    "result": {
                        "content": [{ "type": "text", "text": "# list_pages response\n## Pages\n0: https://bank.example/ (Bank)\n1: http://localhost:4000/app [selected]" }]
                    }
                }
            }
        }));
        fold_line_for(&mut dt, Harness::Codex, "rollout.jsonl", &list_line);
        assert!(dt.tabs.is_empty(), "discovery list_pages must not add personal tabs: {:?}", dt.tabs);

        let new_line = line(serde_json::json!({
            "timestamp": "2026-12-04T17:00:05Z",
            "type": "event_msg",
            "payload": {
                "type": "item_completed",
                "completed_at_ms": 1_796_403_605_000i64,
                "item": {
                    "type": "McpToolCall",
                    "server": "chrome-devtools",
                    "tool": "new_page",
                    "arguments": { "url": "http://localhost:4000/app" },
                    "result": {
                        "content": [{ "type": "text", "text": "## Pages\n0: https://bank.example/ (Bank)\n1: http://localhost:4000/app [selected]" }]
                    }
                }
            }
        }));
        assert!(fold_line_for(&mut dt, Harness::Codex, "rollout.jsonl", &new_line));
        assert_eq!(dt.tabs.len(), 1);
        assert_eq!(dt.tabs[0].url, "http://localhost:4000/app");

        // 2. Two successive Playwright navigations (/one -> /two) returning only `Page URL:`
        // replace the active tab instead of accumulating navigation history as live tabs.
        let mut pw = Use::default();
        let nav1_call = line(serde_json::json!({
            "timestamp": "2026-12-04T17:05:00Z",
            "type": "response_item",
            "payload": { "type": "function_call", "call_id": "pw1", "name": "browser_navigate", "namespace": "mcp__playwright", "arguments": "{\"url\":\"http://localhost:3000/one\"}" }
        }));
        let nav1_out = line(serde_json::json!({
            "timestamp": "2026-12-04T17:05:01Z",
            "type": "response_item",
            "payload": { "type": "function_call_output", "call_id": "pw1", "output": "- Page URL: http://localhost:3000/one\n- Page Title: Step One" }
        }));
        let nav2_call = line(serde_json::json!({
            "timestamp": "2026-12-04T17:05:05Z",
            "type": "response_item",
            "payload": { "type": "function_call", "call_id": "pw2", "name": "browser_navigate", "namespace": "mcp__playwright", "arguments": "{\"url\":\"http://localhost:3000/two\"}" }
        }));
        let nav2_out = line(serde_json::json!({
            "timestamp": "2026-12-04T17:05:06Z",
            "type": "response_item",
            "payload": { "type": "function_call_output", "call_id": "pw2", "output": "- Page URL: http://localhost:3000/two\n- Page Title: Step Two" }
        }));
        assert!(fold_text_for(&mut pw, Harness::Codex, "rollout.jsonl", &[nav1_call.as_str(), nav1_out.as_str(), nav2_call.as_str(), nav2_out.as_str()].join("\n")));
        assert_eq!(pw.tabs.len(), 1, "navigating in one tab must replace, not accumulate: {:?}", pw.tabs);
        assert_eq!((pw.tabs[0].title.as_str(), pw.tabs[0].url.as_str(), pw.tabs[0].playwright), ("Step Two", "http://localhost:3000/two", true));
        // Non-Chrome Playwright (e.g. `--browser firefox`) suppresses `TabBrowser::Chrome` chips.
        assert!(pw.browser_tabs_with(&[], None, false).is_empty());
        assert!(pw.for_board_with(&[], None, false).is_none());

        // 3. Failed Codex `browser_navigate` (both `item_completed` with `isError: true` AND
        // `function_call_output` with error text) must NOT create a chip from its argument URL.
        let mut failed = Use::default();
        let fail_call = line(serde_json::json!({
            "timestamp": "2026-12-04T17:06:00Z",
            "type": "response_item",
            "payload": { "type": "function_call", "call_id": "fail1", "name": "browser_navigate", "namespace": "mcp__playwright", "arguments": "{\"url\":\"https://unreachable.example/\"}" }
        }));
        let fail_item = line(serde_json::json!({
            "timestamp": "2026-12-04T17:06:01Z",
            "type": "event_msg",
            "payload": {
                "type": "item_completed",
                "item": {
                    "type": "McpToolCall",
                    "call_id": "fail1",
                    "server": "playwright",
                    "tool": "browser_navigate",
                    "arguments": { "url": "https://unreachable.example/" },
                    "result": { "isError": true, "content": [{ "type": "text", "text": "Error: net::ERR_NAME_NOT_RESOLVED" }] }
                }
            }
        }));
        let fail_out = line(serde_json::json!({
            "timestamp": "2026-12-04T17:06:01Z",
            "type": "response_item",
            "payload": { "type": "function_call_output", "call_id": "fail1", "output": "Error: net::ERR_NAME_NOT_RESOLVED" }
        }));
        fold_text_for(&mut failed, Harness::Codex, "rollout.jsonl", &[fail_call.as_str(), fail_item.as_str(), fail_out.as_str()].join("\n"));
        assert!(failed.is_empty(), "failed navigation must not create a chip: {failed:?}");

        // 4. Codex in-app browser (`cua_repl`) must NOT emit Chrome chips.
        let mut cua = Use::default();
        let cua_call = line(serde_json::json!({
            "timestamp": "2026-12-04T17:08:00Z",
            "type": "response_item",
            "payload": { "type": "function_call", "call_id": "cua1", "name": "js", "namespace": "mcp__cua_repl", "arguments": "{\"code\":\"await page.goto('https://internal.example/')\"}" }
        }));
        let cua_out = line(serde_json::json!({
            "timestamp": "2026-12-04T17:08:01Z",
            "type": "response_item",
            "payload": { "type": "function_call_output", "call_id": "cua1", "output": "Page URL: https://internal.example/" }
        }));
        fold_text_for(&mut cua, Harness::Codex, "rollout.jsonl", &[cua_call.as_str(), cua_out.as_str()].join("\n"));
        assert!(cua.is_empty(), "cua_repl in-app browser must not emit Chrome chips: {cua:?}");

        // 5. Codex `node_repl`: `browser.user.openTabs()` discovery ignores personal tabs, while
        // `browser.user.claimTab()` records the claimed Chrome tab with its `providerTabId`.
        let mut repl = Use::default();
        let open_call = line(serde_json::json!({
            "timestamp": "2026-12-04T17:10:00Z",
            "type": "response_item",
            "payload": { "type": "function_call", "call_id": "r1", "name": "js", "namespace": "mcp__node_repl", "arguments": "{\"code\":\"await browser.user.openTabs()\"}" }
        }));
        let open_out = line(serde_json::json!({
            "timestamp": "2026-12-04T17:10:01Z",
            "type": "response_item",
            "payload": { "type": "function_call_output", "call_id": "r1", "output": "[{\"providerTabId\":9001,\"title\":\"Bank\",\"url\":\"https://bank.example/\"}]" }
        }));
        fold_text_for(&mut repl, Harness::Codex, "rollout.jsonl", &[open_call.as_str(), open_out.as_str()].join("\n"));
        assert!(repl.tabs.is_empty(), "openTabs() discovery must not emit user's personal tabs: {:?}", repl.tabs);

        let claim_call = line(serde_json::json!({
            "timestamp": "2026-12-04T17:10:05Z",
            "type": "response_item",
            "payload": { "type": "function_call", "call_id": "r2", "name": "js", "namespace": "mcp__node_repl", "arguments": "{\"code\":\"await browser.user.claimTab(7741)\"}" }
        }));
        let claim_out = line(serde_json::json!({
            "timestamp": "2026-12-04T17:10:06Z",
            "type": "response_item",
            "payload": { "type": "function_call_output", "call_id": "r2", "output": "{\"providerTabId\":7741,\"title\":\"Staging\",\"url\":\"https://staging.example.com/\"}" }
        }));
        assert!(fold_text_for(&mut repl, Harness::Codex, "rollout.jsonl", &[claim_call.as_str(), claim_out.as_str()].join("\n")));
        let repl_chips = repl.browser_tabs(&[]);
        assert_eq!(repl_chips.len(), 1);
        assert_eq!((repl_chips[0].tab_id.as_deref(), repl_chips[0].title.as_str(), repl_chips[0].url.as_str()), (Some("7741"), "Staging", "https://staging.example.com/"));
    }

    #[test]
    fn show_browser_tab_and_menu_show_respect_profile_isolation() {
        use crate::launch::stage::{play, Sent, Setup};
        let root = crate::fixtures::scratch("chrome-profile-isolation");
        let work = chrome::Profile { id: "Work".into(), name: "Work".into(), dir: "Profile 12".into(), email: None, browser: chrome::Browser::Chrome };
        let profiles = vec![work.clone()];

        // 1. Multiple active profiles with known `profile_dir`: must NOT run cross-profile
        // SHOW_EXACT_URL (which could raise Personal), and instead opens in Work (`Profile 12`).
        std::fs::write(root.join("Local State"), r#"{"profile":{"last_active_profiles":["Default","Profile 12"]}}"#).unwrap();
        let multi = crate::os::as_if(crate::os::Os::MacOs, || {
            play(Setup::default(), |s: &Sent| if s.what.starts_with("script#") { Ok("ok\n".into()) } else { Ok(String::new()) }, || {
                focus_or_open_chrome_in(true, &[], "http://localhost:3000/dashboard", Some("Profile 12"), &root, &profiles)
            })
        });
        multi.got.unwrap();
        assert_eq!(multi.log.len(), 1);
        assert!(multi.log[0].contains("--profile-directory=Profile 12") && !multi.log[0].starts_with("script#"), "{:?}", multi.log);

        // 2. Sole active profile matching `profile_dir`: SHOW_EXACT_URL is profile-safe and focuses.
        std::fs::write(root.join("Local State"), r#"{"profile":{"last_active_profiles":["Profile 12"]}}"#).unwrap();
        let sole = crate::os::as_if(crate::os::Os::MacOs, || {
            play(Setup::default(), |s: &Sent| if s.what.starts_with("script#") { Ok("ok\n".into()) } else { Ok(String::new()) }, || {
                focus_or_open_chrome_in(true, &[], "http://localhost:3000/dashboard", Some("Profile 12"), &root, &profiles)
            })
        });
        sole.got.unwrap();
        assert_eq!(sole.log.len(), 1);
        assert!(sole.log[0].starts_with("script#") && sole.log[0].contains("http://localhost:3000/dashboard"), "{:?}", sole.log);

        // 3. Session menu `show` with a live URL-only DevTools tab (`open: true, tabs: []`)
        // focuses via SHOW_EXACT_URL when profile is unknown instead of duplicating the tab.
        let menu_live = ChromeTabs { tabs: Vec::new(), open: true, url: "http://localhost:3000/dashboard".into(), title: "Dashboard".into(), profile: None, profile_dir: None, at: 1 };
        let menu = crate::os::as_if(crate::os::Os::MacOs, || {
            play(Setup::default(), |s: &Sent| if s.what.starts_with("script#") { Ok("ok\n".into()) } else { Ok(String::new()) }, || {
                show(&menu_live)
            })
        });
        menu.got.unwrap();
        assert_eq!(menu.log.len(), 1);
        assert!(menu.log[0].starts_with("script#") && menu.log[0].contains("http://localhost:3000/dashboard"), "{:?}", menu.log);
    }
}
