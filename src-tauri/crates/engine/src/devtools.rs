//! The pages a session drives through Chrome DevTools MCP (Google's `chrome-devtools-mcp`), which
//! a session on any account and harness runs as `codealong browser mcp` (cli/browser.rs). That
//! command starts chrome-devtools-mcp with the session's first call of a tool, answering for it
//! until then (`standin`), passes every line between the harness and it as it is, folds the
//! calls and their results into `Driven` here, and sends the server the session's pages as they
//! change. The server finds the session (`browser_pages_on`) by the command's process, as `whoami`
//! does (caller.rs), or by a call in the session's record where no process is the session's
//! (`Call`), and keeps what came (`Kept`, browser-pages.json) for the session's header chips
//! (`browser_tabs`).
//!
//! What chrome-devtools-mcp answers, as of `VERSION` (its `McpResponse.js` and `tools/pages.js`):
//! a result is text; structured content comes only with an experimental flag, and would change
//! what the agent reads. A result that lists the pages has a `## Pages` block, a page a line,
//! `<id>: <title> (<url>)`, or `<id>: <url>` for a page with no title, then ` [selected]` on the
//! page the next calls act on, and ` isolatedContext=<name>` and ` webauthn=<…>` where they
//! apply. `list_pages`, `select_page`, `new_page`, `navigate_page` and `close_page` add it. An
//! action that opened pages (a click on a link to a new tab) lists them under `## Opened pages`;
//! one that navigated says `Page navigated to <url>.`. Page ids are each server's own, counted
//! from 1, and one that lost Chrome and connected again says "Page ids have changed". A new page
//! is selected, in the foreground or not. A tool that acts on a page takes its `pageId`, which
//! the server requires (`pageIdRouting`, on by default); with that off, it acts on the selected
//! page.
//!
//! The list has every tab of the profile, the user's own among them: a session drove only the
//! pages it opened, selected or acted on, and only those are its.

pub mod allow;
pub mod gate;
pub mod reach;
pub mod standin;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::caller::{making_call_with, session_running_with};
use crate::config::Config;
use crate::engine;
use crate::model::{BrowserTab, TabBrowser};
use crate::util::now_ms;

/// The chrome-devtools-mcp `codealong browser mcp` runs, whose answers are read as above.
pub const VERSION: &str = "1.15.0";

/// chrome-devtools-mcp's arguments that pick the browser it drives, where `codealong browser mcp`
/// would otherwise connect it to the Chrome that's open (`--autoConnect`).
const PICKS_A_BROWSER: [&str; 10] = ["--browserUrl", "--browser-url", "-u", "--wsEndpoint", "--ws-endpoint", "-w", "--isolated", "--executablePath", "--executable-path", "-e"];

/// The one of them that picks the Chrome that's open, in both its spellings.
const AUTO_CONNECT: [&str; 2] = ["--autoConnect", "--auto-connect"];

/// Whether chrome-devtools-mcp's arguments `extra` pick its browser themselves.
pub fn picks_a_browser(extra: &[impl AsRef<str>]) -> bool {
    picks(extra, &AUTO_CONNECT) || picks(extra, &PICKS_A_BROWSER)
}

/// Whether one of `options` is among the arguments `extra`, as `--name` or `--name=value`.
fn picks(extra: &[impl AsRef<str>], options: &[&str]) -> bool {
    extra.iter().any(|a| options.iter().any(|p| a.as_ref() == *p || a.as_ref().starts_with(&format!("{p}="))))
}

/// Whether chrome-devtools-mcp, with arguments `extra`, connects to the Chrome that's open, which
/// asks you to allow it each time. Told not to (`--autoConnect=false`), it starts one of its own.
pub fn asks_to_connect(extra: &[impl AsRef<str>]) -> bool {
    let told_not_to = extra.iter().any(|a| AUTO_CONNECT.iter().any(|p| a.as_ref().strip_prefix(p) == Some("=false")));
    !told_not_to && (picks(extra, &AUTO_CONNECT) || !picks(extra, &PICKS_A_BROWSER))
}

/// chrome-devtools-mcp's options that pick another Chrome for `--autoConnect` than the one you have
/// open: another channel's, or another data folder's.
const ANOTHER_CHROME: [&str; 3] = ["--channel", "--userDataDir", "--user-data-dir"];

/// Whether chrome-devtools-mcp, with arguments `extra`, connects to the Chrome you have open, whose
/// profiles settings speak of.
pub fn connects_to_yours(extra: &[impl AsRef<str>]) -> bool {
    asks_to_connect(extra) && !picks(extra, &ANOTHER_CHROME)
}

/// `extra` without what tells chrome-devtools-mcp to connect to the Chrome you have open, for one
/// told to connect elsewhere: it takes only one of the two.
pub fn without_connecting(extra: &[String]) -> Vec<&String> {
    let connects = |a: &&String| AUTO_CONNECT.iter().any(|p| a.as_str() == *p || a.strip_prefix(p).is_some_and(|rest| rest.starts_with('=')));
    extra.iter().filter(|a| !connects(a)).collect()
}

/// Pages kept for a session, and calls waiting on their results.
const PAGES_KEPT: usize = 20;
const CALLS_KEPT: usize = 64;

/// How long a session's pages are kept after it last drove one.
const KEPT_FOR_MS: i64 = 30 * 24 * 3_600_000;

/// A page a session drove.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// chrome-devtools-mcp's id for it, while that server has it open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub open: bool,
    /// When the session last drove it (ms).
    #[serde(default)]
    pub at: i64,
}

/// A page as a `## Pages` line has it.
#[derive(Clone, Debug, PartialEq)]
struct Listed {
    id: i64,
    title: String,
    url: String,
    selected: bool,
}

/// What one chrome-devtools-mcp's calls and results say of the pages its session drove.
#[derive(Default, Debug)]
pub struct Driven {
    /// The latest driven first.
    pages: Vec<Page>,
    /// The server's pages as its last list had them, and the one it acts on: a call that names a
    /// page by id has none of its own, so its page is looked up here.
    listed: Vec<Listed>,
    selected: Option<i64>,
    /// Calls waiting on their results: the request's id as JSON, the tool, its `pageId`.
    calls: Vec<(String, String, Option<i64>)>,
    /// It acted on the selected page before a list said which that was.
    owed: bool,
}

impl Driven {
    pub fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// The server was stopped while idle, and the next one counts its pages from 1: the ids are
    /// let go of, and the pages, which may be open still, get theirs from its first list.
    pub fn restarted(&mut self) {
        for p in &mut self.pages {
            p.id = None;
        }
        self.listed.clear();
        self.calls.clear();
        (self.selected, self.owed) = (None, false);
    }

    /// Gives the open pages a restart left with no id the ones `listed` has for their URLs, where
    /// there's one tab and one page it can be: of two, one may be the user's own, and the session
    /// has it only once it acts on it.
    fn find_again(&mut self, listed: &[Listed]) {
        let lost: Vec<String> = self.pages.iter().filter(|p| p.open && p.id.is_none()).map(|p| p.url.clone()).collect();
        for p in self.pages.iter_mut().filter(|p| p.open && p.id.is_none()) {
            let mut tabs = listed.iter().filter(|l| l.url == p.url);
            let one = lost.iter().filter(|u| **u == p.url).count() == 1;
            if let (Some(tab), None, true) = (tabs.next(), tabs.next(), one) {
                p.id = Some(tab.id);
            }
        }
    }

    /// Takes a line the harness sent: a tool's call is kept until its result.
    pub fn sent(&mut self, line: &Value) {
        if line.get("method").and_then(Value::as_str) != Some("tools/call") {
            return;
        }
        let (Some(id), Some(tool)) = (line.get("id"), line.pointer("/params/name").and_then(Value::as_str)) else { return };
        if self.calls.len() >= CALLS_KEPT {
            self.calls.remove(0);
        }
        self.calls.push((id.to_string(), tool.to_string(), line.pointer("/params/arguments/pageId").and_then(Value::as_i64)));
    }

    /// Takes a line chrome-devtools-mcp wrote; says whether the session's pages changed.
    pub fn heard(&mut self, line: &Value, now: i64) -> bool {
        if line.get("method").is_some() {
            return false;
        }
        let Some(id) = line.get("id").map(Value::to_string) else { return false };
        let Some(i) = self.calls.iter().position(|(c, ..)| *c == id) else { return false };
        let (_, tool, page) = self.calls.remove(i);
        // A protocol error: the tool never ran.
        let Some(result) = line.get("result") else { return false };
        let text = text_of(result);
        let failed = result.get("isError").and_then(Value::as_bool) == Some(true);
        let before = self.pages.clone();
        self.take(&tool, page, &text, failed, now);
        self.pages != before
    }

    fn take(&mut self, tool: &str, page: Option<i64>, text: &str, failed: bool, now: i64) {
        if text.contains("Page ids have changed") {
            for p in &mut self.pages {
                (p.id, p.open) = (None, false);
            }
            self.listed.clear();
            self.selected = None;
        }
        if let Some(listed) = block(text, "## Pages") {
            self.selected = listed.iter().find(|l| l.selected).map(|l| l.id);
            self.find_again(&listed);
            for p in &mut self.pages {
                match p.id.and_then(|id| listed.iter().find(|l| l.id == id)) {
                    Some(l) => (p.url, p.title, p.open) = (l.url.clone(), l.title.clone(), true),
                    None => (p.id, p.open) = (None, false),
                }
            }
            self.listed = listed;
        }
        for l in block(text, "## Opened pages").unwrap_or_default() {
            self.touch(l.id, Some(&l), None, now);
        }
        let acts = !failed && !matches!(tool, "list_pages" | "close_page");
        let acted = match (acts, tool) {
            (false, _) => None,
            (true, "select_page") => page,
            (true, _) => page.or(self.selected),
        };
        let acted = match acted {
            Some(id) => Some(id),
            // It acted on the selected page, which a list will say.
            None if acts => {
                self.owed = true;
                None
            }
            None if self.owed && !failed => self.selected,
            None => None,
        };
        if let Some(id) = acted {
            self.owed = false;
            let navigated = text.lines().find_map(|l| l.strip_prefix("Page navigated to ")).map(|u| u.trim_end_matches(" within the same document.").trim_end_matches('.'));
            let listed = self.listed.iter().find(|l| l.id == id).cloned();
            self.touch(id, listed.as_ref(), navigated, now);
        }
    }

    /// The session drove page `id` now: it goes first. A list says what a page it hadn't had
    /// shows; one it has follows each list as it comes, and its own navigations between them.
    fn touch(&mut self, id: i64, listed: Option<&Listed>, navigated: Option<&str>, now: i64) {
        let mut p = match self.pages.iter().position(|p| p.id == Some(id)) {
            Some(i) => self.pages.remove(i),
            None => Page { id: Some(id), ..Page::default() },
        };
        if let Some(l) = listed.filter(|_| p.url.is_empty()) {
            (p.url, p.title) = (l.url.clone(), l.title.clone());
        }
        if let Some(url) = navigated.filter(|u| *u != p.url) {
            (p.url, p.title) = (url.to_string(), String::new());
        }
        (p.open, p.at) = (true, now);
        self.pages.insert(0, p);
        self.pages.truncate(PAGES_KEPT);
    }
}

/// A result's text, its parts joined.
fn text_of(result: &Value) -> String {
    let parts = result.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n")
}

/// The pages under a heading, one a line up to the first line that isn't one.
fn block(text: &str, heading: &str) -> Option<Vec<Listed>> {
    let mut lines = text.lines().skip_while(|l| l.trim_end() != heading);
    lines.next()?;
    Some(lines.map_while(page_line).collect())
}

/// `<id>: <title> (<url>)` or `<id>: <url>`, with what's added after it.
fn page_line(line: &str) -> Option<Listed> {
    let (id, rest) = line.split_once(": ")?;
    let id = id.trim().parse().ok()?;
    let mut rest = rest.trim_end();
    for label in [" webauthn=", " isolatedContext="] {
        if let Some(i) = rest.rfind(label) {
            rest = &rest[..i];
        }
    }
    let selected = rest.ends_with(" [selected]");
    let rest = rest.strip_suffix(" [selected]").unwrap_or(rest);
    // A title may have brackets of its own; a URL has no space.
    let titled = rest.strip_suffix(')').and_then(|r| r.rfind(" (").map(|i| (&r[..i], &r[i + 2..]))).filter(|(_, url)| is_url(url));
    let (title, url) = titled.unwrap_or(("", rest));
    Some(Listed { id, title: title.to_string(), url: url.to_string(), selected })
}

fn is_url(s: &str) -> bool {
    !s.contains(' ') && (s.contains("://") || ["about:", "chrome:", "data:", "blob:"].iter().any(|p| s.starts_with(p)))
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

/// A tool call the harness sent, which finds the session that made it where no process above
/// `codealong browser mcp` is the session's: an app's threads run their MCP servers under its one
/// app-server, and Codex gives them none of the thread's environment. Each thread starts its
/// own, so one call found in a thread's record says whose the server is.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub tool: String,
    #[serde(default)]
    pub arguments: Value,
}

impl Call {
    /// The tool call a line the harness sent is, if it's one.
    pub fn of(line: &Value) -> Option<Call> {
        if line.get("method").and_then(Value::as_str) != Some("tools/call") {
            return None;
        }
        let tool = line.pointer("/params/name").and_then(Value::as_str)?;
        Some(Call { tool: tool.to_string(), arguments: line.pointer("/params/arguments").cloned().unwrap_or_default() })
    }

    /// Whether a call a session recorded, its input whole (`Adapter::turn_calls`), is this one:
    /// the tool by the name harnesses give an MCP server's tools, `mcp__<server>__<tool>` (Codex
    /// calls `tools.mcp__chrome_devtools__new_page({url:"…"})` in the JavaScript a call runs),
    /// and every one-word string among its arguments (a URL, an element's uid) somewhere in it.
    /// Free text is left out, since quoting and escapes change how it's written.
    pub fn made_in(&self, input: &str) -> bool {
        let name = format!("__{}", self.tool);
        let named = input.match_indices(&name).any(|(i, _)| !input[i + name.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        named && words(&self.arguments).iter().all(|w| input.contains(w))
    }
}

/// The strings among a call's arguments that are written the same in any record of it.
fn words(v: &Value) -> Vec<&str> {
    match v {
        Value::String(s) if !s.is_empty() && s.is_ascii() && !s.contains(|c: char| c.is_whitespace() || "\"'`\\$".contains(c)) => vec![s.as_str()],
        Value::Array(a) => a.iter().flat_map(words).collect(),
        Value::Object(o) => o.values().flat_map(words).collect(),
        _ => Vec::new(),
    }
}

/// A session's pages as the server keeps them: those its current chrome-devtools-mcp sent, and
/// the ones earlier servers of its had, closed (a harness starts its MCP servers again as a
/// session resumes, and a new server's ids start over).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    /// The `codealong browser mcp` that sent `pages` (its pid and start).
    pub instance: String,
    pub pages: Vec<Page>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older: Vec<Page>,
}

impl Kept {
    /// What `instance` sent now.
    pub fn take(&mut self, instance: &str, pages: Vec<Page>) {
        if self.instance != instance {
            let gone = std::mem::take(&mut self.pages).into_iter().chain(std::mem::take(&mut self.older));
            self.older = gone.map(|p| Page { id: None, open: false, ..p }).collect();
            self.instance = instance.to_string();
        }
        self.pages = pages;
        let mut seen: Vec<String> = self.pages.iter().map(|p| p.url.clone()).collect();
        self.older.retain(|p| is_web(&p.url) && !seen.contains(&p.url) && {
            seen.push(p.url.clone());
            true
        });
        self.older.truncate(PAGES_KEPT);
    }

    fn at(&self) -> i64 {
        self.pages.iter().chain(&self.older).map(|p| p.at).max().unwrap_or(0)
    }

    /// The header's chips: each page open now, the latest first, or the last web page it drove,
    /// closed, to open again. A blank page isn't one to show.
    pub fn browser_tabs(&self) -> Vec<BrowserTab> {
        let tab = |p: &Page| BrowserTab { browser: TabBrowser::Chrome, url: p.url.clone(), title: p.title.clone(), open: p.open, at: p.at, ..BrowserTab::default() };
        let open: Vec<BrowserTab> = self.pages.iter().filter(|p| p.open && is_web(&p.url)).map(tab).collect();
        if !open.is_empty() {
            return open;
        }
        self.pages.iter().chain(&self.older).find(|p| is_web(&p.url)).map(|p| vec![BrowserTab { open: false, ..tab(p) }]).unwrap_or_default()
    }
}

/// Session key → its pages.
pub type Store = BTreeMap<String, Kept>;

pub fn path() -> PathBuf {
    crate::config::support_dir().join("browser-pages.json")
}

/// browser-pages.json; none in one that doesn't read (store.rs).
pub fn load() -> Store {
    crate::store::read_or_default(&path())
}

/// Takes what a session's `codealong browser mcp` sent into `store`, and lets go of sessions
/// that drove nothing for a month.
pub fn keep(store: &mut Store, key: &str, instance: &str, pages: Vec<Page>, now: i64) {
    store.retain(|k, kept| k == key || now - kept.at() < KEPT_FOR_MS);
    store.entry(key.to_string()).or_default().take(instance, pages);
}

/// The server's side: the session the command `pid` runs in, found as `whoami` finds it by the
/// board as it is, takes `pages`; else the `session` found for it before, else the one session
/// that could be making `call` now whose turn has it (an app's thread, which has no process of
/// its own and gives its MCP servers none of its environment). Answers its key, or none.
pub(crate) fn browser_pages_on(engine: &engine::Handle, pid: u32, var: Option<&str>, instance: &str, pages: Vec<Page>, session: Option<&str>, call: Option<&Call>) -> std::result::Result<Option<String>, String> {
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    let key = driving_session(engine, &cfg, pid, var, session, call, now_ms());
    if let Some(key) = &key {
        engine.browser_pages(key.clone(), instance.to_string(), pages);
    }
    Ok(key)
}

fn driving_session(engine: &engine::Handle, cfg: &Config, pid: u32, var: Option<&str>, session: Option<&str>, call: Option<&Call>, now: i64) -> Option<String> {
    let (board, archived) = engine.snapshot();
    let Ok((key, _)) = session_running_with(&board, archived.iter().map(|(_, s)| s), |k| Ok::<bool, std::convert::Infallible>(archived.contains(k)), cfg, pid, &[], var, now);
    let known = || session.filter(|k| board.session(k).is_some() || archived.contains(k)).map(String::from);
    let making = || call.and_then(|c| making_call_with(&board, archived.iter().map(|(_, s)| s), cfg, |input| c.made_in(input), now));
    key.or_else(known).or_else(making)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Board, Harness, Session, Status};
    use serde_json::json;

    /// A call of `tool` with `args`, and its result's text.
    fn call(d: &mut Driven, tool: &str, args: Value, text: &str, now: i64) -> bool {
        let id = now;
        d.sent(&json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":tool,"arguments":args}}));
        d.heard(&json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":text}]}}), now)
    }

    fn urls(d: &Driven) -> Vec<(Option<i64>, &str, bool)> {
        d.pages().iter().map(|p| (p.id, p.url.as_str(), p.open)).collect()
    }

    /// Only the Chrome that's open asks: one it starts, or finds at an address, doesn't.
    #[test]
    fn the_chrome_that_is_open_asks_before_it_lets_a_server_in() {
        for extra in [&[][..], &["--slim"], &["--autoConnect"], &["--auto-connect", "--userDataDir=/Users/me/chrome"]] {
            assert!(asks_to_connect(extra), "{extra:?}");
        }
        for extra in [&["--isolated"][..], &["--browserUrl=http://127.0.0.1:9333"], &["-w", "ws://127.0.0.1:9333/x"], &["--autoConnect=false"], &["--auto-connect=false"]] {
            assert!(!asks_to_connect(extra), "{extra:?}");
        }
    }

    /// Settings say which profiles of the Chrome you have open are reached, and nothing of another.
    #[test]
    fn only_the_chrome_you_have_open_has_the_profiles_settings_name() {
        assert!(connects_to_yours(&[] as &[&str]) && connects_to_yours(&["--autoConnect", "--slim"]));
        for extra in [&["--isolated"][..], &["--channel=beta"], &["--autoConnect", "--userDataDir=/Users/me/chrome"], &["--user-data-dir", "/Users/me/chrome"]] {
            assert!(!connects_to_yours(extra), "{extra:?}");
        }
        let extra = ["--autoConnect=true", "--slim", "--auto-connect"].map(String::from);
        assert_eq!(without_connecting(&extra), ["--slim"]);
    }

    #[test]
    fn reads_a_pages_line() {
        let l = page_line("3: Docs (v2) – Example (https://example.com/a_(b)?q=1) [selected] isolatedContext=clean").unwrap();
        assert_eq!(l, Listed { id: 3, title: "Docs (v2) – Example".into(), url: "https://example.com/a_(b)?q=1".into(), selected: true });
        let bare = page_line("1: about:blank").unwrap();
        assert_eq!((bare.title.as_str(), bare.url.as_str(), bare.selected), ("", "about:blank", false));
        // A page with no title, and a label after it.
        assert_eq!(page_line("2: chrome://newtab/ webauthn=ctap2/usb").unwrap().url, "chrome://newtab/");
        assert!(page_line("## Pages").is_none());
    }

    /// The user's own tabs are in every list: only what the session opened, picked or acted on
    /// is its.
    #[test]
    fn a_session_has_the_pages_it_drove_and_not_the_users_others() {
        let mut d = Driven::default();
        let list = "## Pages\n1: Mail (https://mail.example.com/) [selected]\n2: News (https://news.example.com/)";
        assert!(!call(&mut d, "list_pages", json!({}), list, 10));
        assert!(d.pages().is_empty());

        let opened = "Successfully opened page.\n## Pages\n1: Mail (https://mail.example.com/)\n2: News (https://news.example.com/)\n3: App (http://localhost:5173/) [selected]";
        assert!(call(&mut d, "new_page", json!({"url":"http://localhost:5173/"}), opened, 20));
        assert_eq!(urls(&d), [(Some(3), "http://localhost:5173/", true)]);

        // A click that navigates: the page follows, and its old title goes.
        assert!(call(&mut d, "click", json!({"uid":"1_4"}), "Successfully clicked on the element\nPage navigated to http://localhost:5173/settings.", 30));
        assert_eq!((d.pages()[0].url.as_str(), d.pages()[0].title.as_str()), ("http://localhost:5173/settings", ""));

        // A popup the click opened is the session's too, the latest first.
        let popup = "Successfully clicked on the element\n## Opened pages\n4: Sign in (https://auth.example.com/)";
        assert!(call(&mut d, "click", json!({"uid":"1_9"}), popup, 40));
        assert_eq!(urls(&d), [(Some(3), "http://localhost:5173/settings", true), (Some(4), "https://auth.example.com/", true)]);

        // Picking the user's tab and acting on it makes it the session's.
        let pick = "## Pages\n1: Mail (https://mail.example.com/) [selected]\n2: News (https://news.example.com/)\n3: App (http://localhost:5173/settings)\n4: Sign in (https://auth.example.com/)";
        assert!(call(&mut d, "select_page", json!({"pageId":1}), pick, 50));
        assert_eq!(d.pages()[0].url, "https://mail.example.com/");

        // A page closed is gone from the list: closed, kept to open again.
        let closed = "## Pages\n1: Mail (https://mail.example.com/) [selected]\n2: News (https://news.example.com/)\n3: App (http://localhost:5173/settings)";
        assert!(call(&mut d, "close_page", json!({"pageId":4}), closed, 60));
        assert_eq!(urls(&d)[2], (None, "https://auth.example.com/", false));
        assert!(!urls(&d).iter().any(|(_, u, _)| u.contains("news")));
    }

    /// Before any list, the session acts on whichever page the server had selected: the next list
    /// says which, and it's the session's then.
    #[test]
    fn acting_before_a_list_counts_once_the_list_comes() {
        let mut d = Driven::default();
        assert!(!call(&mut d, "take_snapshot", json!({}), "## Latest page snapshot\nuid=1_0 RootWebArea \"Docs\"", 10));
        assert!(call(&mut d, "list_pages", json!({}), "## Pages\n1: Docs (https://docs.example.com/) [selected]\n2: Mail (https://mail.example.com/)", 20));
        assert_eq!(urls(&d), [(Some(1), "https://docs.example.com/", true)]);
        // Once said, a later list alone takes nothing more.
        assert!(!call(&mut d, "list_pages", json!({}), "## Pages\n1: Docs (https://docs.example.com/)\n2: Mail (https://mail.example.com/) [selected]", 30));
        assert_eq!(d.pages().len(), 1);
    }

    /// What chrome-devtools-mcp 1.15.0 answered, run headless.
    #[test]
    fn follows_what_the_server_answers() {
        let mut d = Driven::default();
        assert!(call(&mut d, "new_page", json!({"url":"https://example.com/"}), "## Pages\n1: about:blank\n2: Example Domain (https://example.com/) [selected]", 10));
        let nav = "Successfully navigated to https://example.org/.\n## Pages\n1: about:blank\n2: Example Domain (https://example.org/) [selected]";
        assert!(call(&mut d, "navigate_page", json!({"pageId":2,"type":"url","url":"https://example.org/"}), nav, 20));
        assert!(call(&mut d, "take_snapshot", json!({"pageId":2}), "## Latest page snapshot\nuid=1_0 RootWebArea \"Example Domain\" url=\"https://example.org/\"", 30));
        assert!(call(&mut d, "click", json!({"pageId":2,"uid":"1_3"}), "Successfully clicked on the element", 40));
        let opened = "## Pages\n1: about:blank\n2: Example Domain (https://example.org/)\n3: Example Domain (https://example.net/) [selected]";
        assert!(call(&mut d, "new_page", json!({"url":"https://example.net/"}), opened, 50));
        let closed = "Note: the previously selected page was closed. Page 1 is now selected.\n## Pages\n1: about:blank [selected]\n2: Example Domain (https://example.org/)";
        assert!(call(&mut d, "close_page", json!({"pageId":3}), closed, 60));
        assert_eq!(urls(&d), [(None, "https://example.net/", false), (Some(2), "https://example.org/", true)]);
        // The blank page it was given at the start, never acted on, isn't its.
        let mut kept = Kept::default();
        kept.take("1-1", d.pages().to_vec());
        assert_eq!(kept.browser_tabs().iter().map(|t| (t.url.as_str(), t.title.as_str(), t.open)).collect::<Vec<_>>(), [("https://example.org/", "Example Domain", true)]);
    }

    /// A tab of the user's that the session acts on by its id, after listing them, is on its card
    /// at once, with the URL the list gave it.
    #[test]
    fn a_page_acted_on_by_id_takes_the_last_lists_url() {
        let mut d = Driven::default();
        assert!(!call(&mut d, "list_pages", json!({}), "## Pages\n1: Mail (https://mail.example.com/) [selected]\n2: Docs (https://docs.example.com/)", 10));
        assert!(call(&mut d, "take_snapshot", json!({"pageId":2}), "## Latest page snapshot\nuid=1_0 RootWebArea \"Docs\"", 20));
        let mut kept = Kept::default();
        kept.take("1-1", d.pages().to_vec());
        assert_eq!(kept.browser_tabs().iter().map(|t| (t.url.as_str(), t.title.as_str())).collect::<Vec<_>>(), [("https://docs.example.com/", "Docs")]);
        // A reconnect forgets the list: its ids are the old server's.
        call(&mut d, "list_console_messages", json!({"pageId":2}), "Page ids have changed.", 30);
        call(&mut d, "take_snapshot", json!({"pageId":1}), "## Latest page snapshot", 40);
        assert_eq!(d.pages()[0].url, "");
    }

    /// A server stopped while idle leaves its pages open in Chrome, and the next one numbers them
    /// its own way, the user's tabs among them.
    #[test]
    fn finds_its_pages_again_after_the_server_was_stopped_idle() {
        let mut d = Driven::default();
        call(&mut d, "new_page", json!({"url":"https://a.example.com/"}), "## Pages\n1: Mail (https://mail.example.com/)\n2: A (https://a.example.com/) [selected]", 10);
        call(&mut d, "new_page", json!({"url":"https://b.example.com/"}), "## Pages\n1: Mail (https://mail.example.com/)\n2: A (https://a.example.com/)\n3: B (https://b.example.com/) [selected]", 20);
        d.restarted();
        assert_eq!(urls(&d), [(None, "https://b.example.com/", true), (None, "https://a.example.com/", true)]);
        // The user closed B meanwhile, and the mail has the id A had.
        assert!(call(&mut d, "list_pages", json!({}), "## Pages\n1: A (https://a.example.com/) [selected]\n2: Mail (https://mail.example.com/)", 30));
        assert_eq!(urls(&d), [(None, "https://b.example.com/", false), (Some(1), "https://a.example.com/", true)]);
        // The user has the same page open: neither tab is the session's until it acts on one, so
        // where the user's goes from there isn't in its record.
        d.restarted();
        call(&mut d, "list_pages", json!({}), "## Pages\n1: A (https://a.example.com/) [selected]\n2: A (https://a.example.com/)", 40);
        assert!(urls(&d).iter().all(|(id, _, open)| id.is_none() && !open));
        call(&mut d, "list_pages", json!({}), "## Pages\n1: Bank (https://bank.example.com/) [selected]\n2: A (https://a.example.com/)", 50);
        assert!(!urls(&d).iter().any(|(_, u, _)| u.contains("bank")));
        call(&mut d, "take_snapshot", json!({"pageId":2}), "## Latest page snapshot", 60);
        assert_eq!(urls(&d)[0], (Some(2), "https://a.example.com/", true));
    }

    #[test]
    fn a_failed_call_and_a_reconnect() {
        let mut d = Driven::default();
        call(&mut d, "new_page", json!({"url":"https://a.example.com/"}), "## Pages\n1: A (https://a.example.com/) [selected]", 10);
        // A tool that failed acted on nothing.
        d.sent(&json!({"id":"x","method":"tools/call","params":{"name":"click","arguments":{}}}));
        assert!(!d.heard(&json!({"id":"x","result":{"isError":true,"content":[{"type":"text","text":"No such element"}]}}), 20));
        assert_eq!(d.pages()[0].at, 10);
        // A line that answers no call of a tool, and a notification, are passed over.
        assert!(!d.heard(&json!({"id":"y","result":{"content":[{"type":"text","text":"## Opened pages\n9: B (https://b.example.com/)"}]}}), 30));
        assert!(!d.heard(&json!({"method":"notifications/message","params":{}}), 30));
        // Chrome restarted: every id is the old server's, closed.
        let again = "Note: the browser was restarted or reconnected since the last call. Page ids have changed. Call list_pages to see open pages.";
        assert!(call(&mut d, "list_console_messages", json!({}), again, 40));
        assert_eq!(urls(&d)[0], (None, "https://a.example.com/", false));
    }

    #[test]
    fn the_chips_are_the_open_pages_else_the_last_one() {
        let page = |id: Option<i64>, url: &str, open: bool, at: i64| Page { id, url: url.into(), title: String::new(), open, at };
        let mut kept = Kept::default();
        kept.take("1-100", vec![page(Some(2), "https://b.example.com/", true, 20), page(Some(1), "about:blank", true, 15), page(None, "https://a.example.com/", false, 10)]);
        let tabs = kept.browser_tabs();
        assert_eq!(tabs.iter().map(|t| (t.url.as_str(), t.open, t.tab_id.is_none())).collect::<Vec<_>>(), [("https://b.example.com/", true, true)]);

        // The session resumed with a new server: what the old one had is closed, kept behind.
        kept.take("2-200", vec![page(Some(1), "about:blank", true, 30)]);
        assert_eq!(kept.older.iter().map(|p| (p.url.as_str(), p.open)).collect::<Vec<_>>(), [("https://b.example.com/", false), ("https://a.example.com/", false)]);
        assert_eq!(kept.browser_tabs().iter().map(|t| (t.url.as_str(), t.open)).collect::<Vec<_>>(), [("https://b.example.com/", false)]);
        // A page the new server has again isn't kept twice.
        kept.take("2-200", vec![page(Some(2), "https://a.example.com/", true, 40)]);
        assert_eq!(kept.older.iter().map(|p| p.url.as_str()).collect::<Vec<_>>(), ["https://b.example.com/"]);
    }

    #[test]
    fn keeps_a_month_of_sessions() {
        let page = |at: i64| vec![Page { id: Some(1), url: "https://a.example.com/".into(), title: String::new(), open: true, at }];
        let mut store = Store::new();
        keep(&mut store, "claude:claude:old", "1-1", page(1), 1);
        keep(&mut store, "codex:codex:new", "2-2", page(KEPT_FOR_MS), KEPT_FOR_MS);
        assert_eq!(store.len(), 2);
        keep(&mut store, "codex:codex:new", "2-2", page(KEPT_FOR_MS + 2), KEPT_FOR_MS + 2);
        assert_eq!(store.keys().collect::<Vec<_>>(), ["codex:codex:new"]);
    }

    #[test]
    fn finds_a_call_in_what_a_session_recorded() {
        let line = |tool: &str, args: Value| json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": tool, "arguments": args } });
        assert_eq!(Call::of(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })), None);
        let open = Call::of(&line("new_page", json!({ "url": "https://example.com/a?b=1", "background": true }))).unwrap();
        assert_eq!(open.tool, "new_page");
        // Codex 0.156's code mode, as a thread of its app-server records the call it runs.
        let codex = r#"const r=await tools.mcp__chrome_devtools__new_page({url:"https://example.com/a?b=1",background:true});text(r)"#;
        assert!(open.made_in(codex));
        // Claude Code's name for the tool, its input the arguments.
        assert!(open.made_in(r#"mcp__chrome-devtools__new_page {"url":"https://example.com/a?b=1"}"#));
        // Another page, another tool whose name starts the same, or the tool's name as a word of
        // something else: not this call.
        assert!(!open.made_in(&codex.replace("/a?b=1", "/c")));
        assert!(!open.made_in(&codex.replace("new_page", "new_pages")));
        let click = Call::of(&line("click", json!({ "uid": "1_23", "pageId": 2 }))).unwrap();
        assert!(!click.made_in(r#"document.querySelector("a").click(); // 1_23"#));
        assert!(click.made_in(r#"await tools.mcp__chrome_devtools__click({uid:"1_23",pageId:2})"#));
        // Text with spaces or quotes is written differently in each record, so it isn't looked for.
        let fill = Call::of(&line("fill", json!({ "uid": "1_4", "value": "Say \"hi\" there" }))).unwrap();
        assert!(fill.made_in(r#"await tools.mcp__chrome_devtools__fill({uid:"1_4",value:'Say "hi" there'})"#));
        let list = Call::of(&line("list_pages", Value::Null)).unwrap();
        assert!(list.made_in("text(await tools.mcp__chrome_devtools__list_pages({}))"));
    }

    fn new_page(url: &str) -> Call {
        Call { tool: "new_page".into(), arguments: serde_json::json!({ "url": url }) }
    }

    /// Two threads of an app's one app-server, neither with a process of its own: the wrapper's
    /// call finds the one whose turn made it.
    #[test]
    fn finds_an_app_thread_by_the_call_in_its_turn() {
        let home = crate::fixtures::scratch("browser-calling");
        let sessions = home.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let rollout = |id: &str, js: &str| {
            let call = serde_json::json!({ "type": "response_item", "payload": { "type": "custom_tool_call", "call_id": "c", "name": "exec", "input": js } });
            let lines = [r#"{"type":"event_msg","payload":{"type":"task_started"}}"#.to_string(), call.to_string()];
            std::fs::write(sessions.join(format!("rollout-2026-12-04-{id}.jsonl")), lines.join("\n") + "\n").unwrap();
        };
        rollout("one", r#"await tools.mcp__chrome_devtools__new_page({url:"https://a.example.com/"})"#);
        rollout("two", r#"await tools.exec_command({cmd:"cargo test"})"#);
        let cfg = Config {
            accounts: vec![crate::config::AccountCfg {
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
                effort: None,
            }],
            ..Config::default()
        };
        let thread = |id: &str| Session { harness: Harness::Codex, account: "codex".into(), id: id.into(), pid: None, status: Status::Working, last_activity: now_ms(), ..crate::fixtures::session(&format!("codex:codex:{id}")) };
        let board = Board { lanes: vec![crate::fixtures::lane("/p/north", vec![thread("one"), thread("two")])], ..Board::default() };
        let engine = crate::engine::Handle::for_tests_extracted(board);
        let find = |session: Option<&str>, call: Option<&Call>| driving_session(&engine, &cfg, u32::MAX, None, session, call, now_ms());
        assert_eq!(find(None, Some(&new_page("https://a.example.com/"))).as_deref(), Some("codex:codex:one"));
        // A call no thread's turn has, or none: no session; one found before is still the one.
        assert_eq!(find(None, Some(&new_page("https://b.example.com/"))), None);
        assert_eq!(find(None, None), None);
        assert_eq!(find(Some("codex:codex:one"), None).as_deref(), Some("codex:codex:one"));
        assert_eq!(find(Some("codex:codex:gone"), None), None);
        // Both threads made it: neither is taken.
        rollout("two", r#"await tools.mcp__chrome_devtools__new_page({url:"https://a.example.com/"})"#);
        assert_eq!(find(None, Some(&new_page("https://a.example.com/"))), None);
    }
}
