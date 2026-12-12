//! What `codealong browser mcp` answers by itself until its session first calls one of the
//! browser's tools, so that chrome-devtools-mcp (npx's `npm exec` and its node, some 90 MB
//! between them) runs only in the sessions that drive Chrome. With `[browser] devtools_mcp` on,
//! every session of every account starts the server, and most never call it.
//!
//! The harness's `initialize` and `tools/list` are answered with what chrome-devtools-mcp
//! answered them the last time it ran with the same arguments, config file and protocol version
//! (`Known`, browser-mcp.json, under a digest of them: the arguments can carry a token); `ping` and `logging/setLevel` as it answers them, with nothing; a request
//! of a kind its `capabilities` leave out (`resources/list`, `prompts/list`) as its MCP library
//! does, not found; so is `server/discover`, with which Claude Code, Codex and Antigravity ask,
//! before anything else, for the MCP version that has no `initialize` (2026-07-28): refused, as
//! chrome-devtools-mcp refuses it, they go on to `initialize`. The notifications that come meanwhile are the harness's `initialized`,
//! which the server is told as it starts, and cancellations of what was answered here. Anything
//! else (a tool's call) starts it (`Step::Pass`): it's told the harness's own `initialize`
//! under an id of Codealong's (`hello_again`), then `notifications/initialized`, and asked its
//! tools; when they aren't what the harness was told, the harness is told they changed
//! (`notifications/tools/list_changed`, which chrome-devtools-mcp says it sends) and the next
//! session gets the new ones (`check`). With nothing known for them yet (the first session after
//! a new version, or after its config file changed), the server starts with its session, as it
//! always did, and its answers are kept (`heard`); so it does where it's told to watch its config
//! file (`--watchConfig`, or the file's own `watchConfig`), whose changes only a running server
//! hears. The config file is read again as a server starts, since it can have changed since the
//! session began: what that server answered is kept under the config it read.
//!
//! A server that sat idle is stopped (cli/browser.rs `REST_AFTER`), and the stand-in answers for
//! it again (`rest`), where it can (`can_rest`). The next one counts its pages from 1 as that one
//! did, so an id the agent remembers could be another page's, a tab of the user's among them:
//! a call on a page is refused until the agent has had a list from the new one (`relisted`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::devtools::VERSION;

/// The ids of Codealong's own requests to chrome-devtools-mcp as it starts, whose answers aren't
/// passed on (`is_own`).
const HELLO_ID: &str = "codealong:initialize";
pub const TOOLS_ID: &str = "codealong:tools";

/// Whether `id` is one of Codealong's own requests' ids.
pub fn is_own(id: &str) -> bool {
    id == HELLO_ID || id == TOOLS_ID
}

/// How long answers kept for a command line no session has started a server for are kept.
const KEPT_FOR_MS: i64 = 30 * 24 * 3_600_000;

/// What chrome-devtools-mcp answered a harness's `initialize` and `tools/list` with, their
/// results, and when it last did (ms).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Answers {
    pub initialize: Value,
    pub tools: Value,
    #[serde(default)]
    pub at: i64,
}

/// A command line and protocol version (`key`) → what chrome-devtools-mcp answered for them.
pub type Known = BTreeMap<String, Answers>;

pub fn path() -> PathBuf {
    crate::config::support_dir().join("browser-mcp.json")
}

/// The key for chrome-devtools-mcp's arguments after Codealong's, `extra`, its config file as it
/// is now (`config`, its text, or none), and the protocol version a harness asked for: its
/// answers depend on all three. The first two go in as a digest.
pub fn key(extra: &[String], config: Option<&[u8]>, protocol: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut put = |b: &[u8]| {
        h.update((b.len() as u64).to_le_bytes());
        h.update(b);
    };
    for a in extra {
        put(a.as_bytes());
    }
    put(b"config");
    if let Some(config) = config {
        put(config);
    }
    let digest: String = h.finalize()[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("chrome-devtools-mcp@{VERSION} {digest} protocol {protocol}")
}

/// The config file chrome-devtools-mcp reads with arguments `extra`, as its `ConfigParser.js` and
/// `config/ConfigLocator.js` find it: `--config`'s, else, unless
/// `CHROME_DEVTOOLS_MCP_NO_CONFIG_DISCOVERY` is set, the first there of `$PLUGIN_DATA`'s
/// `cd4a.config.json` and the global one, `cd4a/config.json` in `$XDG_CONFIG_HOME` (when it's a
/// full path) or `~/.config`, or on Windows in `%LOCALAPPDATA%\Google`. `env` reads a variable.
pub fn config_file(extra: &[String], env: impl Fn(&str) -> Option<String>, home: &Path) -> Option<PathBuf> {
    if let Some(given) = flag(extra, "config") {
        return Some(PathBuf::from(given));
    }
    if env("CHROME_DEVTOOLS_MCP_NO_CONFIG_DISCOVERY").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    let plugin = set("PLUGIN_DATA").map(|d| Path::new(&d).join("cd4a.config.json"));
    let windows = set("LOCALAPPDATA").filter(|_| crate::os::is_windows()).map(|d| Path::new(&d).join("Google").join("cd4a").join("config.json"));
    let xdg = set("XDG_CONFIG_HOME").filter(|d| !crate::os::is_windows() && Path::new(d).is_absolute()).map(|d| Path::new(&d).join("cd4a").join("config.json"));
    let global = windows.or(xdg).unwrap_or_else(|| home.join(".config").join("cd4a").join("config.json"));
    plugin.into_iter().chain([global]).find(|p| p.is_file())
}

/// The value of chrome-devtools-mcp's option `name` among `extra` (`--name value`, `--name=value`),
/// as yargs reads it, its kebab-case spelling too.
fn flag<'a>(extra: &'a [String], name: &str) -> Option<&'a str> {
    let kebab: String = name.chars().flat_map(|c| if c.is_ascii_uppercase() { vec!['-', c.to_ascii_lowercase()] } else { vec![c] }).collect();
    let names = [format!("--{name}"), format!("--{kebab}")];
    extra.iter().enumerate().find_map(|(i, a)| {
        names.iter().find_map(|n| match a.strip_prefix(n.as_str()) {
            Some("") => extra.get(i + 1).map(String::as_str).or(Some("")),
            Some(rest) => rest.strip_prefix('='),
            None => None,
        })
    })
}

/// Whether chrome-devtools-mcp is told to watch its config file, which changes its tools while it
/// runs: no answer kept from before can say what they are. Its arguments say (`--watchConfig`,
/// `--no-watchConfig`), else the file itself (`"watchConfig": true`; `ServerConfig.js` lays the
/// arguments over the file's settings).
fn watches_config(extra: &[String], config: Option<&[u8]>) -> bool {
    if extra.iter().any(|a| a == "--no-watchConfig" || a == "--no-watch-config") {
        return false;
    }
    if let Some(v) = flag(extra, "watchConfig") {
        return !matches!(v, "false" | "0");
    }
    // A file it can't read stops it as it starts: no answer was kept for it to begin with.
    let text = String::from_utf8_lossy(config.unwrap_or_default());
    let settings = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    settings.get("watchConfig").and_then(Value::as_bool).unwrap_or(false)
}

/// Puts `answers` in `known` under `key`, and lets go of what wasn't answered for a month.
pub fn keep(known: &mut Known, key: &str, answers: Answers) {
    known.retain(|k, a| k == key || answers.at - a.at < KEPT_FOR_MS);
    known.insert(key.to_string(), answers);
}

/// What's done with a line the harness sent.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// This goes back to the harness: the answer to its request.
    Answer(Value),
    /// It's chrome-devtools-mcp's, which is started first when it isn't running.
    Pass,
    /// Nothing: a notification for a server that isn't running.
    Drop,
}

/// Whose answer the harness waits for that's kept in `Known`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Initialize,
    Tools,
}

/// The tools that act on no page, and whose answers list the pages with their ids: every other
/// one of chrome-devtools-mcp's takes a `pageId`, or acts on the page it has selected.
const LISTS_PAGES: [&str; 2] = ["list_pages", "new_page"];

/// Whether an answer to a call of `tool` gives the agent the pages' ids.
pub fn lists_pages(tool: &str) -> bool {
    LISTS_PAGES.contains(&tool)
}

/// One session's stand-in.
#[derive(Debug)]
pub struct Standin {
    extra: Vec<String>,
    /// The text of chrome-devtools-mcp's config file, if it has one.
    config: Option<Vec<u8>>,
    known: Known,
    /// The harness's `initialize`, once it came.
    hello: Option<Value>,
    /// What the harness was answered from `known`, for checking once the server runs.
    told: Option<Answers>,
    running: bool,
    /// The harness's requests whose answers are to be kept, and what came of them so far.
    asked: Vec<(Value, Asked)>,
    heard_initialize: Option<Value>,
    /// An idle server was stopped, and the agent hasn't had a list of pages since: the ids it
    /// knows are that one's.
    ids_gone: bool,
}

impl Standin {
    pub fn new(extra: &[String], config: Option<Vec<u8>>, known: Known) -> Standin {
        Standin { extra: extra.to_vec(), config, known, hello: None, told: None, running: false, asked: Vec::new(), heard_initialize: None, ids_gone: false }
    }

    /// The key for this session's protocol version, once the harness said it.
    pub fn key(&self) -> Option<String> {
        let protocol = self.hello.as_ref()?.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or_default();
        Some(key(&self.extra, self.config.as_deref(), protocol))
    }

    /// Whether the harness was answered here, so a server started for it is told what it said.
    pub fn lazy(&self) -> bool {
        self.told.is_some()
    }

    /// Takes a line the harness sent.
    pub fn sent(&mut self, line: &Value) -> Step {
        let method = line.get("method").and_then(Value::as_str);
        let id = line.get("id").filter(|id| !id.is_null());
        // Comes before `initialize`, so it can't wait on what's known for the session; and a
        // server that took it would have a session whose answers here say nothing of.
        if let (Some("server/discover"), Some(id)) = (method, id) {
            return Step::Answer(not_found(id));
        }
        if method == Some("initialize") && !self.running {
            self.hello = Some(line.clone());
            self.told = self.key().filter(|_| !watches_config(&self.extra, self.config.as_deref())).and_then(|k| self.known.get(&k)).cloned();
        }
        if let (true, Some("tools/call"), Some(id)) = (self.ids_gone, method, id) {
            if !line.pointer("/params/name").and_then(Value::as_str).is_some_and(lists_pages) {
                return Step::Answer(ids_gone(id));
            }
        }
        if self.running || self.told.is_none() {
            self.asking(method, id);
            return Step::Pass;
        }
        let Some(told) = &self.told else { return Step::Pass };
        match (method, id) {
            (Some("initialize"), Some(id)) => Step::Answer(answer(id, told.initialize.clone())),
            (Some("tools/list"), Some(id)) if line.pointer("/params/cursor").is_none() => Step::Answer(answer(id, told.tools.clone())),
            (Some("ping" | "logging/setLevel"), Some(id)) => Step::Answer(answer(id, json!({}))),
            (Some(m), Some(id)) if !offers(&told.initialize, m) => Step::Answer(not_found(id)),
            (Some(_), Some(_)) => Step::Pass,
            // A notification, or an answer to nothing asked: the server isn't running.
            _ => Step::Drop,
        }
    }

    /// Notes a request whose answer goes into `known`, where nothing was known for it.
    fn asking(&mut self, method: Option<&str>, id: Option<&Value>) {
        let (Some(id), false) = (id, self.lazy()) else { return };
        match method {
            Some("initialize") => self.asked.push((id.clone(), Asked::Initialize)),
            Some("tools/list") => self.asked.push((id.clone(), Asked::Tools)),
            _ => {}
        }
    }

    /// chrome-devtools-mcp runs now.
    pub fn started(&mut self) {
        self.running = true;
    }

    /// Whether the server can be stopped and answered for: what it answers is known, the agent
    /// has the tool that gives it the next one's page ids (`--slim` has `navigate`, `evaluate`
    /// and `screenshot` alone, all of them on the selected page), and it isn't there to hear its
    /// config file change.
    pub fn can_rest(&self) -> bool {
        let known = self.told.as_ref().or_else(|| self.known.get(&self.key()?));
        let lists = known.and_then(|a| a.tools.get("tools")?.as_array()).is_some_and(|tools| tools.iter().any(|t| t["name"] == "list_pages"));
        lists && !watches_config(&self.extra, self.config.as_deref())
    }

    /// An idle server was stopped: what it answered is answered here again.
    pub fn rest(&mut self) {
        if self.told.is_none() {
            self.told = self.key().and_then(|k| self.known.get(&k)).cloned();
        }
        (self.running, self.ids_gone) = (false, true);
    }

    /// The agent had a list of pages from the server that runs now.
    pub fn relisted(&mut self) {
        self.ids_gone = false;
    }

    /// The harness's `initialize`, under Codealong's own id, for a server started after the
    /// harness was answered here.
    pub fn hello_again(&self) -> Option<Value> {
        let mut hello = self.hello.clone()?;
        hello["id"] = Value::from(HELLO_ID);
        Some(hello)
    }

    /// Takes a line chrome-devtools-mcp wrote that went on to the harness: the answers asked
    /// for there, once both came, go into `known`, which is to be saved with what's returned.
    pub fn heard(&mut self, line: &Value, now: i64) -> Option<(String, Answers)> {
        if line.get("method").is_some() {
            return None;
        }
        let id = line.get("id")?;
        let i = self.asked.iter().position(|(a, _)| a == id)?;
        let (_, asked) = self.asked.remove(i);
        let result = line.get("result")?.clone();
        match asked {
            Asked::Initialize => {
                self.heard_initialize = Some(result);
                None
            }
            // A list in pages can't be answered from one.
            Asked::Tools if result.get("nextCursor").is_some() => None,
            Asked::Tools => {
                let answers = Answers { initialize: self.heard_initialize.clone()?, tools: result, at: now };
                let key = self.key()?;
                keep(&mut self.known, &key, answers.clone());
                Some((key, answers))
            }
        }
    }

    /// What a server started after the harness was answered here answered to `hello_again` and
    /// to `tools/list`, with its config file as it read it (`config`, which may have changed since
    /// the session began): whether its tools aren't the ones the harness was told, and the
    /// answers to keep in their place, under that config's key, with when.
    pub fn check(&mut self, initialize: Value, tools: Value, config: Option<Vec<u8>>, now: i64) -> (bool, Option<(String, Answers)>) {
        let changed = self.told.as_ref().is_some_and(|t| t.tools != tools);
        let answers = Answers { initialize, tools, at: now };
        self.config = config;
        let key = self.key();
        if let Some(key) = &key {
            keep(&mut self.known, key, answers.clone());
        }
        if changed {
            self.told = Some(answers.clone());
        }
        (changed, key.map(|k| (k, answers)))
    }
}

/// The answer to request `id`.
fn answer(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// The answer to call `id` on a page whose id is a stopped server's (`Standin::ids_gone`). It says
/// what to do next: the agent reads it, as it does chrome-devtools-mcp's own "Page ids have
/// changed" when Chrome was restarted under it.
fn ids_gone(id: &Value) -> Value {
    let text = "Nothing was done: the browser tools' server was stopped after a while without a call, so the page ids, element uids, console messages and network requests from before are gone. Call list_pages to see the open pages, then try again with the new ids.";
    answer(id, json!({ "content": [{ "type": "text", "text": text }], "isError": true }))
}

/// The answer to request `id`, of a method chrome-devtools-mcp hasn't.
fn not_found(id: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } })
}

/// Whether a server whose `initialize` answered `hello` takes requests of `method`: those of a
/// kind of its `capabilities` (`resources/list` needs `resources`), and the rest, which no
/// capability says.
fn offers(hello: &Value, method: &str) -> bool {
    let kind = match method.split('/').next().unwrap_or_default() {
        "resources" => "resources",
        "prompts" => "prompts",
        "completion" => "completions",
        _ => return true,
    };
    hello.pointer(&format!("/capabilities/{kind}")).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROTOCOL: &str = "2025-06-18";

    fn hello(id: i64, protocol: &str) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": "initialize", "params": { "protocolVersion": protocol, "capabilities": { "roots": {} }, "clientInfo": { "name": "harness", "version": "1" } } })
    }

    fn request(id: i64, method: &str) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": {} })
    }

    fn note(method: &str) -> Value {
        json!({ "jsonrpc": "2.0", "method": method })
    }

    fn served() -> Answers {
        Answers {
            initialize: json!({ "protocolVersion": PROTOCOL, "capabilities": { "logging": {}, "tools": { "listChanged": true } }, "serverInfo": { "name": "chrome_devtools", "version": VERSION } }),
            tools: json!({ "tools": [{ "name": "list_pages" }, { "name": "new_page" }, { "name": "click" }] }),
            at: 1,
        }
    }

    fn known_for(extra: &[String], protocol: &str) -> Known {
        Known::from([(key(extra, None, protocol), served())])
    }

    fn result_of(step: Step) -> Value {
        match step {
            Step::Answer(a) => a,
            other => panic!("not answered here: {other:?}"),
        }
    }

    /// A session that never calls a tool is answered all it asks, and nothing starts.
    #[test]
    fn answers_what_a_session_asks_before_its_first_call() {
        let mut s = Standin::new(&[], None, known_for(&[], PROTOCOL));
        let hi = result_of(s.sent(&hello(0, PROTOCOL)));
        assert_eq!((hi["id"].clone(), hi["result"].clone()), (json!(0), served().initialize));
        assert!(s.lazy());
        assert_eq!(s.sent(&note("notifications/initialized")), Step::Drop);
        assert_eq!(result_of(s.sent(&request(1, "tools/list")))["result"], served().tools);
        assert_eq!(result_of(s.sent(&request(2, "ping")))["result"], json!({}));
        assert_eq!(result_of(s.sent(&request(3, "logging/setLevel")))["result"], json!({}));
        // What its capabilities leave out, as its MCP library answers it.
        assert_eq!(result_of(s.sent(&request(4, "resources/list")))["error"]["code"], -32601);
        assert_eq!(result_of(s.sent(&request(5, "prompts/list")))["error"]["code"], -32601);
        assert_eq!(s.sent(&note("notifications/cancelled")), Step::Drop);
        assert!(!s.running);
        // A tool's call is the server's.
        assert_eq!(s.sent(&request(6, "tools/call")), Step::Pass);
        // Started, it's told what the harness said, under an id of Codealong's own.
        let again = s.hello_again().unwrap();
        assert_eq!((again["id"].clone(), again["params"].clone()), (json!(HELLO_ID), hello(0, PROTOCOL)["params"].clone()));
        s.started();
        assert_eq!(s.sent(&request(7, "tools/list")), Step::Pass);
        assert_eq!(s.sent(&note("notifications/cancelled")), Step::Pass);
    }

    /// What Claude Code 2.1.346, Codex 0.177.1 and Antigravity 1.5.29 send first. Passed on, it
    /// started the server at every session's launch.
    #[test]
    fn refuses_the_newer_protocols_probe_itself() {
        let probe = json!({ "jsonrpc": "2.0", "id": "server-discover-probe-1", "method": "server/discover", "params": { "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } } });
        for known in [known_for(&[], PROTOCOL), Known::new()] {
            let lazy = !known.is_empty();
            let mut s = Standin::new(&[], None, known);
            let refused = result_of(s.sent(&probe));
            assert_eq!((refused["id"].clone(), refused["error"]["code"].clone()), (json!("server-discover-probe-1"), json!(-32601)));
            assert!(!s.running);
            // `initialize` follows, and goes as it would have without it.
            assert_eq!(matches!(s.sent(&hello(0, PROTOCOL)), Step::Answer(_)), lazy);
        }
    }

    /// The first session after a new version, or with other arguments or another protocol
    /// version, starts the server with it, and what it answers is kept for the next.
    #[test]
    fn keeps_what_the_server_answered_where_nothing_was_known() {
        let isolated = ["--isolated".to_string()];
        let mut s = Standin::new(&isolated, None, known_for(&[], PROTOCOL));
        assert_eq!(s.sent(&hello(0, PROTOCOL)), Step::Pass);
        assert!(!s.lazy());
        s.started();
        assert_eq!(s.sent(&note("notifications/initialized")), Step::Pass);
        assert_eq!(s.sent(&request(1, "tools/list")), Step::Pass);
        assert_eq!(s.heard(&answer(&json!(0), served().initialize), 50), None);
        // A request the server makes of the harness isn't an answer.
        assert_eq!(s.heard(&json!({ "id": 1, "method": "roots/list" }), 50), None);
        let (key, kept) = s.heard(&answer(&json!(1), served().tools), 50).unwrap();
        assert_eq!(key, super::key(&isolated, None, PROTOCOL));
        assert_eq!(kept, Answers { at: 50, ..served() });
        // The next session with those arguments is answered from them.
        let mut next = Standin::new(&isolated, None, s.known.clone());
        assert!(matches!(next.sent(&hello(0, PROTOCOL)), Step::Answer(_)));
        // Another protocol version isn't: its answer may say otherwise.
        let mut other = Standin::new(&isolated, None, s.known.clone());
        assert_eq!(other.sent(&hello(0, "2024-11-05")), Step::Pass);
    }

    /// A list in pages isn't kept: only a whole one can be answered here.
    #[test]
    fn a_list_in_pages_is_not_kept() {
        let mut s = Standin::new(&[], None, Known::new());
        s.sent(&hello(0, PROTOCOL));
        s.started();
        s.sent(&request(1, "tools/list"));
        s.heard(&answer(&json!(0), served().initialize), 50);
        assert_eq!(s.heard(&answer(&json!(1), json!({ "tools": [], "nextCursor": "2" })), 50), None);
    }

    #[test]
    fn says_when_the_started_servers_tools_are_not_what_the_harness_was_told() {
        let mut s = Standin::new(&[], None, known_for(&[], PROTOCOL));
        s.sent(&hello(0, PROTOCOL));
        let (changed, kept) = s.check(served().initialize, served().tools, None, 70);
        assert!(!changed);
        assert_eq!(kept.unwrap().1.at, 70);
        // A config file of chrome-devtools-mcp's own can turn tools on and off.
        let fewer = json!({ "tools": [{ "name": "new_page" }] });
        let (changed, kept) = s.check(served().initialize, fewer.clone(), None, 80);
        assert!(changed);
        assert_eq!(kept.unwrap().1.tools, fewer);
        // Told once, it's what the harness has.
        assert!(!s.check(served().initialize, fewer.clone(), None, 90).0);
        // A config file changed since the session began is what the server read: its tools go
        // under its key, and the one the session began with keeps what it had.
        let edited = br#"{"slim":true}"#.to_vec();
        let (_, kept) = s.check(served().initialize, fewer, Some(edited.clone()), 95);
        assert_eq!(kept.unwrap().0, key(&[], Some(&edited), PROTOCOL));
    }

    /// The arguments can carry a token (`--wsHeaders`): the key has a digest of them, with the
    /// config file's text, whose tools can be other ones.
    #[test]
    fn the_key_holds_no_argument_and_follows_the_config_file() {
        let with = |token: &str| vec!["--wsHeaders".to_string(), format!("{{\"Authorization\":\"Bearer {token}\"}}")];
        let one = key(&with("s3cret-one"), None, PROTOCOL);
        assert!(!one.contains("s3cret") && !one.contains("Bearer"), "{one}");
        assert_ne!(one, key(&with("s3cret-two"), None, PROTOCOL));
        assert_eq!(one, key(&with("s3cret-one"), None, PROTOCOL));
        let slim = key(&[], Some(br#"{"slim":true}"#), PROTOCOL);
        assert_ne!(slim, key(&[], None, PROTOCOL));
        assert_ne!(slim, key(&[], Some(br#"{"slim":false}"#), PROTOCOL));
        // One argument isn't two that run together.
        assert_ne!(key(&["--a".into(), "b".into()], None, PROTOCOL), key(&["--ab".into()], None, PROTOCOL));
    }

    /// A config file chrome-devtools-mcp watches can change its tools while it runs, so a server
    /// told to starts with its session.
    #[test]
    fn a_server_that_watches_its_config_starts_with_its_session() {
        for extra in [vec!["--watchConfig".to_string()], vec!["--watch-config".to_string()], vec!["--watchConfig=true".to_string()]] {
            let mut s = Standin::new(&extra, None, known_for(&extra, PROTOCOL));
            assert_eq!(s.sent(&hello(0, PROTOCOL)), Step::Pass, "{extra:?}");
        }
        let off = vec!["--watchConfig=false".to_string()];
        assert!(matches!(Standin::new(&off, None, known_for(&off, PROTOCOL)).sent(&hello(0, PROTOCOL)), Step::Answer(_)));
        // The config file can say so itself, a byte order mark before it, and the arguments
        // say otherwise over it.
        let watching = "\u{feff}{\"watchConfig\": true}".as_bytes().to_vec();
        let known = |extra: &[String]| Known::from([(key(extra, Some(&watching), PROTOCOL), served())]);
        let mut by_file = Standin::new(&[], Some(watching.clone()), known(&[]));
        assert_eq!(by_file.sent(&hello(0, PROTOCOL)), Step::Pass);
        for not in [vec!["--watchConfig=false".to_string()], vec!["--no-watch-config".to_string()]] {
            let mut overridden = Standin::new(&not, Some(watching.clone()), known(&not));
            assert!(matches!(overridden.sent(&hello(0, PROTOCOL)), Step::Answer(_)), "{not:?}");
        }
    }

    #[test]
    fn finds_the_config_file_as_chrome_devtools_mcp_does() {
        let home = crate::fixtures::scratch("standin-config");
        let file = |dir: &Path| {
            std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
            std::fs::write(dir, "{}").unwrap();
            dir.to_path_buf()
        };
        let vars = |pairs: &[(&str, String)]| {
            let pairs: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
            move |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
        };
        let none = vars(&[]);
        assert_eq!(config_file(&[], &none, &home), None);
        let global = file(&home.join(".config/cd4a/config.json"));
        assert_eq!(config_file(&[], &none, &home), Some(global.clone()));
        // On Linux and macOS, an XDG folder that's a full path is the global one's; a relative one
        // isn't.
        let xdg = home.join("xdg");
        let in_xdg = file(&xdg.join("cd4a/config.json"));
        crate::os::as_if(crate::os::Os::Linux, || {
            assert_eq!(config_file(&[], vars(&[("XDG_CONFIG_HOME", xdg.to_string_lossy().into_owned())]), &home), Some(in_xdg));
            assert_eq!(config_file(&[], vars(&[("XDG_CONFIG_HOME", "xdg".into())]), &home), Some(global.clone()));
        });
        // The plugin's comes first, `--config`'s before any, and discovery can be turned off.
        let plugin = file(&home.join("plugin/cd4a.config.json"));
        assert_eq!(config_file(&[], vars(&[("PLUGIN_DATA", home.join("plugin").to_string_lossy().into_owned())]), &home), Some(plugin));
        assert_eq!(config_file(&["--config".into(), "/elsewhere.json".into()], &none, &home), Some(PathBuf::from("/elsewhere.json")));
        assert_eq!(config_file(&["--config=/elsewhere.json".into()], &none, &home), Some(PathBuf::from("/elsewhere.json")));
        assert_eq!(config_file(&[], vars(&[("CHROME_DEVTOOLS_MCP_NO_CONFIG_DISCOVERY", "1".into())]), &home), None);
        // Windows keeps it in the local AppData.
        let local = home.join("local");
        let on_windows = file(&local.join("Google/cd4a/config.json"));
        let found = crate::os::as_if(crate::os::Os::Windows, || config_file(&[], vars(&[("LOCALAPPDATA", local.to_string_lossy().into_owned())]), &home));
        assert_eq!(found, Some(on_windows));
    }

    /// A new server counts its pages from 1 again: a call with an id from before could act on a
    /// tab of the user's, so none goes to it until the agent has had its list.
    #[test]
    fn refuses_calls_on_pages_after_a_rest_until_they_are_listed() {
        let call = |id: i64, tool: &str| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": {} } });
        let mut s = Standin::new(&[], None, known_for(&[], PROTOCOL));
        s.sent(&hello(0, PROTOCOL));
        s.started();
        assert_eq!(s.sent(&call(1, "click")), Step::Pass);
        assert!(s.can_rest());
        s.rest();
        assert_eq!(result_of(s.sent(&request(2, "tools/list")))["result"], served().tools);
        let refused = result_of(s.sent(&call(3, "click")));
        assert_eq!(refused["result"]["isError"], true);
        assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("list_pages"), "{refused}");
        // Listing them starts the next one; till its answer comes, the ids are still the old ones.
        assert_eq!(s.sent(&call(4, "list_pages")), Step::Pass);
        s.started();
        assert!(matches!(s.sent(&call(5, "click")), Step::Answer(_)));
        s.relisted();
        assert_eq!(s.sent(&call(6, "click")), Step::Pass);
    }

    #[test]
    fn rests_only_where_it_can_answer_for_the_server() {
        // Started with its session: once what it answered is kept.
        let mut s = Standin::new(&[], None, Known::new());
        s.sent(&hello(0, PROTOCOL));
        s.started();
        s.heard(&answer(&json!(0), served().initialize), 50);
        assert!(!s.can_rest());
        s.sent(&request(1, "tools/list"));
        s.heard(&answer(&json!(1), served().tools), 50);
        assert!(s.can_rest());
        s.rest();
        assert_eq!(result_of(s.sent(&request(2, "tools/list")))["result"], served().tools);
        // `--slim` has no tool that lists the pages: stopped, none of its calls could go again.
        let slim = ["--slim".to_string()];
        let tools = json!({ "tools": [{ "name": "screenshot" }, { "name": "navigate" }, { "name": "evaluate" }] });
        let mut s = Standin::new(&slim, None, Known::from([(key(&slim, None, PROTOCOL), Answers { tools, ..served() })]));
        assert!(matches!(s.sent(&hello(0, PROTOCOL)), Step::Answer(_)));
        s.started();
        assert!(!s.can_rest());
        // One that watches its config file is there to hear it change.
        let watch = ["--watchConfig".to_string()];
        let mut s = Standin::new(&watch, None, known_for(&watch, PROTOCOL));
        s.sent(&hello(0, PROTOCOL));
        assert!(!s.can_rest());
    }

    #[test]
    fn lets_go_of_answers_not_given_for_a_month() {
        let mut known = Known::new();
        keep(&mut known, "old", Answers { at: 1, ..served() });
        keep(&mut known, "new", Answers { at: KEPT_FOR_MS, ..served() });
        assert_eq!(known.len(), 2);
        keep(&mut known, "new", Answers { at: KEPT_FOR_MS + 2, ..served() });
        assert_eq!(known.keys().collect::<Vec<_>>(), ["new"]);
    }
}
