//! What stands between a session's chrome-devtools-mcp and your Chrome where boundaries or
//! `[browser] chrome_profiles` say which profiles the session reaches (`Reach`): it speaks
//! Chrome's DevTools protocol to both, and leaves out of what Chrome says every tab of a profile
//! that isn't the session's. chrome-devtools-mcp is told to connect to it (`--wsEndpoint`) in place
//! of Chrome; link.rs has the sockets, and `Gate` here what's passed, changed or refused.
//!
//! One connection to Chrome sees every profile it has open (Chrome 159, 2026-12-30): each tab,
//! worker and extension says its profile's context (`browserContextId`), an id made up as Chrome
//! loads the profile, and nothing says which profile that is. Two things tell:
//!
//! - `chrome://version`, opened hidden in a context, has the profile's folder. Chrome opens a tab
//!   for a debugger only in its default context (`defaultBrowserContextId`, the profile whose
//!   window you used last) and answers "Failed to find browser context" for any other.
//! - A tab opened in a profile by its folder (chrome.rs `open`), at a URL only Codealong knows
//!   (`marker`), is in that profile's context. This is also how a session's new tab opens in a
//!   profile that isn't the default one.
//!
//! What's learned stays true while Chrome runs (link.rs keeps it). A context nothing told of yet is
//! hidden, and so is an incognito window, which has a context of its own.
//!
//! The rule for what the client sends: what names a tab or a context must name one it sees; in a
//! tab's session, any of the page's own domains; to the browser itself, only what's listed here
//! (`may_ask`), as the rest acts on the profile you used last or on all of them.

pub mod link;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::reach::Reach;

/// The ids of Codealong's own requests to Chrome start here, above any client's.
const OWN_IDS: i64 = 1 << 30;

/// How long Chrome has to show a tab it was asked to open in a profile.
pub const OPEN_WAIT: Duration = Duration::from_secs(20);

/// The page a tab opens at in a profile, which says it's the one opened for `token`.
pub fn marker(token: &str) -> String {
    format!("data:text/html,<title>Codealong</title><!--{token}-->")
}

/// What's done with a message.
#[derive(Debug, PartialEq)]
pub enum Out {
    Client(String),
    Chrome(String),
    /// Open a tab at `url` in the profile whose folder is `dir`.
    Open { dir: String, url: String },
    /// Context `context` is the profile whose folder is `dir`, to keep.
    Learned { context: String, dir: String },
}

/// A message as far as it's always read: its body is left as text, since most are the client's as
/// they are, and some long (a screenshot).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Head<'a> {
    id: Option<i64>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(borrow, default)]
    params: Option<&'a RawValue>,
}

/// What an answer of Chrome's to the client is read for.
enum Read {
    Targets,
    Contexts,
    NewContext,
}

/// A request of Codealong's own.
enum Own {
    /// Its answer is nothing to anyone.
    Aside,
    /// Which context is the default, for the client's `Target.createTarget`.
    DefaultFor(Value),
}

struct Target {
    context: String,
    info: Value,
    /// The client was told of it.
    told: bool,
    /// Chrome attached to it by itself for the client's `Target.setAutoAttach`, and was let go of.
    root: bool,
}

/// A tab being opened in a profile for the client's request `id`.
struct Opening {
    id: i64,
    session: Option<String>,
    token: String,
    dir: String,
    since: Instant,
}

pub struct Gate {
    reach: Reach,
    /// Context → the folder of its profile.
    known: BTreeMap<String, String>,
    /// Contexts the client made, which are its own.
    made: HashSet<String>,
    targets: BTreeMap<String, Target>,
    /// Sessions Chrome attached for the client to what it doesn't see.
    hidden: HashSet<String>,
    reading: HashMap<i64, Read>,
    own: HashMap<i64, Own>,
    next: i64,
    opening: Vec<Opening>,
}

impl Gate {
    pub fn new(reach: Reach, known: BTreeMap<String, String>) -> Gate {
        Gate { reach, known, made: HashSet::new(), targets: BTreeMap::new(), hidden: HashSet::new(), reading: HashMap::new(), own: HashMap::new(), next: OWN_IDS, opening: Vec::new() }
    }

    fn sees(&self, context: &str) -> bool {
        self.reach.all || self.made.contains(context) || self.known.get(context).is_some_and(|dir| self.reach.has(dir))
    }

    fn sees_target(&self, id: &str) -> bool {
        self.reach.all || self.targets.get(id).is_some_and(|t| self.sees(&t.context))
    }

    /// A request of Codealong's own, in `session` where it's a tab's.
    fn ask(&mut self, own: Own, method: &str, params: Value, session: Option<&str>) -> Out {
        self.next += 1;
        self.own.insert(self.next, own);
        let mut v = json!({ "id": self.next, "method": method, "params": params });
        if let Some(s) = session {
            v["sessionId"] = s.into();
        }
        Out::Chrome(v.to_string())
    }

    /// Takes a message from chrome-devtools-mcp.
    pub fn from_client(&mut self, text: &str) -> Vec<Out> {
        if self.reach.all {
            return vec![Out::Chrome(text.to_string())];
        }
        let Ok(v) = serde_json::from_str::<Value>(text) else { return Vec::new() };
        let (Some(id), Some(method)) = (v.get("id").and_then(Value::as_i64), v.get("method").and_then(Value::as_str)) else { return Vec::new() };
        let session = v.get("sessionId").and_then(Value::as_str);
        if let Err(why) = self.may_ask(id, method, v.get("params").unwrap_or(&Value::Null), session) {
            return vec![refusal(id, session, &why)];
        }
        let read = match method {
            "Target.createTarget" => return self.create(v.clone(), id, session),
            "Target.getTargets" => Some(Read::Targets),
            "Target.getBrowserContexts" => Some(Read::Contexts),
            "Target.createBrowserContext" => Some(Read::NewContext),
            _ => None,
        };
        if let Some(read) = read {
            self.reading.insert(id, read);
        }
        vec![Out::Chrome(text.to_string())]
    }

    /// Whether the client may send `method`, or why not.
    fn may_ask(&self, id: i64, method: &str, params: &Value, session: Option<&str>) -> Result<(), String> {
        if id >= OWN_IDS || session.is_some_and(|s| self.hidden.contains(s)) {
            return Err("Session with given id not found.".into());
        }
        if params.get("targetId").and_then(Value::as_str).is_some_and(|t| !self.sees_target(t)) {
            return Err("No target with given id found".into());
        }
        let context = params.get("browserContextId").and_then(Value::as_str);
        if let Some(c) = context.filter(|c| !self.sees(c)) {
            return Err(format!("Failed to find browser context with id {c}"));
        }
        let (domain, name) = method.split_once('.').unwrap_or((method, ""));
        let may = match domain {
            // These hand the client a way to Chrome, or messages, that aren't read here.
            "Target" => !matches!(name, "sendMessageToTarget" | "attachToBrowserTarget" | "exposeDevToolsProtocol" | "setRemoteLocations"),
            // Without a context, these are for the profile you used last.
            "Browser" => match name {
                "getVersion" | "getWindowForTarget" | "getWindowBounds" | "setWindowBounds" | "setContentsSize" => true,
                "setDownloadBehavior" | "setPermission" | "grantPermissions" | "resetPermissions" | "cancelDownload" => context.is_some(),
                _ => false,
            },
            "Storage" => session.is_some() || context.is_some() && matches!(name, "getCookies" | "setCookies" | "clearCookies"),
            "Extensions" => false,
            _ => session.is_some(),
        };
        if may { Ok(()) } else { Err(format!("Codealong doesn't pass on {method}. {}", self.reach.why)) }
    }

    /// The client's `Target.createTarget`: as it is in a context the client made; else once Chrome
    /// said which context is the default, the one it can open a tab in (`create_in`).
    fn create(&mut self, v: Value, id: i64, session: Option<&str>) -> Vec<Out> {
        let params = v.get("params").unwrap_or(&Value::Null);
        if params.get("browserContextId").and_then(Value::as_str).is_some_and(|c| self.made.contains(c)) {
            return vec![Out::Chrome(v.to_string())];
        }
        if self.reach.profiles.is_empty() {
            return vec![refusal(id, session, &self.reach.why)];
        }
        vec![self.ask(Own::DefaultFor(v), "Target.getBrowserContexts", json!({}), None)]
    }

    /// `create`, with Chrome's `default` context: there when it's the one the session named, or it
    /// named none and its new tabs open there (`Reach::opens_in`); else through Chrome's command line, in the profile it named or the
    /// session's first.
    fn create_in(&mut self, mut v: Value, default: &str, now: Instant) -> Vec<Out> {
        let id = v.get("id").and_then(Value::as_i64).unwrap_or_default();
        let session = v.get("sessionId").and_then(Value::as_str).map(str::to_string);
        let named = v.pointer("/params/browserContextId").and_then(Value::as_str).map(str::to_string);
        let there = match named.as_deref() {
            Some(n) => n == default,
            None => self.known.get(default).is_some_and(|dir| self.reach.opens_in(dir)),
        };
        if self.sees(default) && there {
            v["params"]["browserContextId"] = default.into();
            return vec![Out::Chrome(v.to_string())];
        }
        // Puppeteer opens every tab blank and goes to its page after.
        if v.pointer("/params/url").and_then(Value::as_str).is_some_and(|u| !matches!(u, "" | "about:blank")) {
            return vec![refusal(id, session.as_deref(), "Codealong opens a tab in this profile blank only: open it at about:blank, and go to the page then.")];
        }
        let dir = named.and_then(|n| self.known.get(&n).cloned()).or_else(|| self.reach.profiles.first().cloned());
        let Some(dir) = dir else { return vec![refusal(id, session.as_deref(), &self.reach.why)] };
        let token = crate::terminal_runner::new_token();
        let url = marker(&token);
        self.opening.push(Opening { id, session, token, dir: dir.clone(), since: now });
        vec![Out::Open { dir, url }]
    }

    /// Tells the client of tabs Chrome was asked to open and hasn't.
    pub fn on_tick(&mut self, now: Instant) -> Vec<Out> {
        let (late, waiting) = std::mem::take(&mut self.opening).into_iter().partition(|o| now.duration_since(o.since) >= OPEN_WAIT);
        self.opening = waiting;
        late.into_iter().map(|o: Opening| refusal(o.id, o.session.as_deref(), &format!("Chrome opened no tab in its {} profile in {} seconds.", o.dir, OPEN_WAIT.as_secs()))).collect()
    }

    /// Takes a message from Chrome.
    pub fn from_chrome(&mut self, text: &str, now: Instant) -> Vec<Out> {
        let pass = || vec![Out::Client(text.to_string())];
        if self.reach.all {
            return pass();
        }
        let Ok(head) = serde_json::from_str::<Head>(text) else { return Vec::new() };
        if let Some(id) = head.id {
            if id >= OWN_IDS {
                return self.answered(id, text, now);
            }
            return match self.reading.remove(&id) {
                Some(read) => vec![Out::Client(self.read(read, text))],
                None => pass(),
            };
        }
        if head.session_id.as_ref().is_some_and(|s| self.hidden.contains(s)) {
            return Vec::new();
        }
        let method = head.method.unwrap_or_default();
        if !method.starts_with("Target.") {
            return pass();
        }
        let params: Value = head.params.and_then(|p| serde_json::from_str(p.get()).ok()).unwrap_or_default();
        let session = head.session_id.as_deref();
        match method.as_str() {
            "Target.targetCreated" | "Target.targetInfoChanged" => self.on_target(&params["targetInfo"], session, text),
            "Target.targetDestroyed" | "Target.targetCrashed" => {
                let Some(id) = params["targetId"].as_str() else { return Vec::new() };
                let seen = self.sees_target(id);
                if method == "Target.targetDestroyed" && session.is_none() {
                    self.targets.remove(id);
                }
                if seen { pass() } else { Vec::new() }
            }
            "Target.attachedToTarget" => self.on_attached(&params, session, text),
            "Target.detachedFromTarget" => {
                let was_hidden = params["sessionId"].as_str().is_some_and(|s| self.hidden.remove(s));
                if was_hidden { Vec::new() } else { pass() }
            }
            _ => Vec::new(),
        }
    }

    /// Keeps what Chrome says of a target; its id and context, when it says both.
    fn note(&mut self, info: &Value) -> Option<(String, String)> {
        let id = info.get("targetId")?.as_str()?.to_string();
        let context = info.get("browserContextId")?.as_str()?.to_string();
        let t = self.targets.entry(id.clone()).or_insert_with(|| Target { context: context.clone(), info: Value::Null, told: false, root: false });
        (t.context, t.info) = (context.clone(), info.clone());
        Some((id, context))
    }

    /// Chrome told of a target, or of a change of one.
    fn on_target(&mut self, info: &Value, session: Option<&str>, text: &str) -> Vec<Out> {
        // What has no context is no profile's (the browser itself): nothing of a page's.
        let Some((id, context)) = self.note(info) else { return Vec::new() };
        let opened = info["url"].as_str().filter(|_| info["type"] == "page").and_then(|url| self.opening.iter().position(|o| url.contains(&o.token)));
        let opened = opened.map(|i| self.opening.remove(i));
        let mut out = Vec::new();
        if let Some(dir) = opened.as_ref().map(|o| o.dir.clone()).filter(|_| !self.known.contains_key(&context)) {
            out = self.learn(context.clone(), dir);
        } else if self.sees(&context) {
            let told = session.is_some() || self.targets.get_mut(&id).is_some_and(|t| std::mem::replace(&mut t.told, true));
            out.push(Out::Client(if told { text.to_string() } else { created(info) }));
        }
        if let Some(o) = opened {
            out.push(if self.sees(&context) { answer(o.id, o.session.as_deref(), json!({ "targetId": id })) } else { refusal(o.id, o.session.as_deref(), &self.reach.why) });
        }
        out
    }

    /// Context `context` is `dir`'s: where it's the session's, the client is told of the targets it
    /// has, and attached to those Chrome had attached to for it.
    fn learn(&mut self, context: String, dir: String) -> Vec<Out> {
        self.known.insert(context.clone(), dir.clone());
        let mut out = vec![Out::Learned { context: context.clone(), dir }];
        if !self.sees(&context) {
            return out;
        }
        let mut roots = Vec::new();
        for (id, t) in self.targets.iter_mut().filter(|(_, t)| t.context == context) {
            if !std::mem::replace(&mut t.told, true) {
                out.push(Out::Client(created(&t.info)));
            }
            if std::mem::take(&mut t.root) {
                roots.push(id.clone());
            }
        }
        out.extend(roots.into_iter().map(|id| self.ask(Own::Aside, "Target.attachToTarget", json!({ "targetId": id, "flatten": true }), None)));
        out
    }

    /// Chrome attached to a target for the client. One it doesn't see is let go of at once: a new
    /// tab waits for the debugger that attached to it, and it's yours.
    fn on_attached(&mut self, params: &Value, session: Option<&str>, text: &str) -> Vec<Out> {
        let noted = self.note(&params["targetInfo"]);
        if noted.as_ref().is_some_and(|(_, context)| self.sees(context)) {
            return vec![Out::Client(text.to_string())];
        }
        if let Some(t) = noted.and_then(|(id, _)| self.targets.get_mut(&id)).filter(|_| session.is_none()) {
            t.root = true;
        }
        let Some(attached) = params["sessionId"].as_str() else { return Vec::new() };
        self.hidden.insert(attached.to_string());
        vec![
            self.ask(Own::Aside, "Runtime.runIfWaitingForDebugger", json!({}), Some(attached)),
            self.ask(Own::Aside, "Target.detachFromTarget", json!({ "sessionId": attached }), session),
        ]
    }

    /// Chrome answered a request of Codealong's own.
    fn answered(&mut self, id: i64, text: &str, now: Instant) -> Vec<Out> {
        let Some(Own::DefaultFor(v)) = self.own.remove(&id) else { return Vec::new() };
        let answer: Value = serde_json::from_str(text).unwrap_or_default();
        let default = answer.pointer("/result/defaultBrowserContextId").and_then(Value::as_str).unwrap_or_default();
        self.create_in(v, default, now)
    }

    /// An answer of Chrome's to the client, without what the client doesn't see.
    fn read(&mut self, read: Read, text: &str) -> String {
        let Ok(mut v) = serde_json::from_str::<Value>(text) else { return text.to_string() };
        match read {
            Read::Targets => {
                if let Some(infos) = v.pointer_mut("/result/targetInfos").and_then(Value::as_array_mut) {
                    infos.retain(|i| i["browserContextId"].as_str().is_some_and(|c| self.sees(c)));
                }
            }
            Read::Contexts => {
                if let Some(result) = v.get_mut("result").and_then(Value::as_object_mut) {
                    if !result.get("defaultBrowserContextId").and_then(Value::as_str).is_some_and(|c| self.sees(c)) {
                        result.remove("defaultBrowserContextId");
                    }
                    if let Some(ids) = result.get_mut("browserContextIds").and_then(Value::as_array_mut) {
                        ids.retain(|c| c.as_str().is_some_and(|c| self.sees(c)));
                    }
                }
            }
            Read::NewContext => {
                if let Some(c) = v.pointer("/result/browserContextId").and_then(Value::as_str) {
                    self.made.insert(c.to_string());
                }
            }
        }
        v.to_string()
    }
}

fn created(info: &Value) -> String {
    json!({ "method": "Target.targetCreated", "params": { "targetInfo": info } }).to_string()
}

fn answer(id: i64, session: Option<&str>, result: Value) -> Out {
    said(json!({ "id": id, "result": result }), session)
}

/// Turns a request of the client's down, as Chrome does.
fn refusal(id: i64, session: Option<&str>, why: &str) -> Out {
    said(json!({ "id": id, "error": { "code": -32000, "message": why } }), session)
}

fn said(mut v: Value, session: Option<&str>) -> Out {
    if let Some(s) = session {
        v["sessionId"] = s.into();
    }
    Out::Client(v.to_string())
}

#[cfg(test)]
mod tests;
