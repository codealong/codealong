//! The gate's sockets: a port on this machine chrome-devtools-mcp connects to as it would to
//! Chrome, and for each connection to it one to Chrome, with `Gate` between them. It runs in
//! `codealong browser mcp`, on a thread of its own, so Chrome sees the relay itself connect
//! (devtools/allow.rs).
//!
//! As a connection is made, the server says which profiles the session reaches (`ask`), and what
//! context each of those with a window is in is found out before chrome-devtools-mcp hears
//! anything, so its first list of pages is whole: the default context's by `chrome://version`,
//! hidden, and any other's by a tab opened in that profile and closed again, which can show for a
//! moment and bring Chrome forward. Both hold while Chrome runs, so they're kept
//! (browser-contexts.json) under the address Chrome gives its debugging port, new each time it
//! starts, and a tab is opened once a profile. The server is asked again every `ASK_AGAIN`, and
//! where the answer differs the connection ends: chrome-devtools-mcp makes another at its next call.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_websockets::{ClientBuilder, Config, Limits, MaybeTlsStream, Message, ServerBuilder, WebSocketStream};

use super::{marker, Gate, Out, OPEN_WAIT};
use crate::devtools::reach::Reach;

/// How often the server is asked again what the session reaches, while it's connected.
const ASK_AGAIN: Duration = Duration::from_secs(30);

/// How long Chrome has to answer one of Codealong's own requests as a connection is made, and
/// chrome://version to say its profile.
const ANSWER_WAIT: Duration = Duration::from_secs(10);

/// What the gate asks of the rest of Codealong, or of its stand-ins in the tests.
pub struct Outside {
    /// What the session reaches now.
    pub reach: Box<dyn Fn() -> Reach + Send + Sync>,
    /// Opens a page in the profile whose folder is given.
    pub open: Box<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>,
    /// Chrome's data folder.
    pub data: PathBuf,
    /// Where the contexts found out are kept.
    pub kept: PathBuf,
}

/// browser-contexts.json: each context's profile folder, in the Chrome at `at`.
#[derive(Serialize, Deserialize, Default)]
struct Contexts {
    #[serde(default)]
    at: String,
    #[serde(default)]
    contexts: BTreeMap<String, String>,
}

/// The port the gate listens on, and why its last connection to Chrome couldn't be made, until
/// it's told (`take_trouble`).
pub struct Link {
    endpoint: String,
    trouble: Trouble,
}

/// Why the last connection to Chrome couldn't be made; none once one was.
type Trouble = Arc<Mutex<Option<String>>>;

fn tell(trouble: &Trouble, why: Option<String>) {
    *trouble.lock().unwrap_or_else(|e| e.into_inner()) = why;
}

impl Link {
    /// Listens on a port of this machine's own, at an address only chrome-devtools-mcp is told.
    pub fn listen(outside: Outside) -> std::io::Result<Link> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let path = format!("/devtools/browser/{}", crate::terminal_runner::new_token());
        let endpoint = format!("ws://{}{path}", listener.local_addr()?);
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()?;
        let trouble = Trouble::default();
        let told = trouble.clone();
        std::thread::spawn(move || rt.block_on(accept(listener, path, Arc::new(outside), told)));
        Ok(Link { endpoint, trouble })
    }

    /// What chrome-devtools-mcp is told to connect to.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Why the last connection couldn't be made, once.
    pub fn take_trouble(&self) -> Option<String> {
        self.trouble.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

async fn accept(listener: std::net::TcpListener, path: String, outside: Arc<Outside>, trouble: Trouble) {
    let Ok(listener) = TcpListener::from_std(listener) else { return };
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let (path, outside, trouble) = (path.clone(), outside.clone(), trouble.clone());
        tokio::spawn(async move { serve(stream, &path, outside, &trouble).await });
    }
}

type Chrome = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Client = WebSocketStream<TcpStream>;

/// Whole messages, however long: a page's screenshot or a trace, which chrome-devtools-mcp takes
/// from Chrome as they come.
fn framing() -> Config {
    Config::default().frame_size(usize::MAX)
}

/// Whether the first line of the request on `stream` is for `path`: what connects without knowing
/// it is turned away before Chrome is asked for anything.
async fn asks_for(stream: &TcpStream, path: &str) -> bool {
    let want = format!("GET {path} ");
    let mut head = vec![0; want.len()];
    for _ in 0..100 {
        match stream.peek(&mut head).await {
            Ok(n) if n == head.len() => return head == want.as_bytes(),
            Ok(0) | Err(_) => return false,
            Ok(_) => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
    false
}

/// Reads the request on `stream` to the end of its headers, which is all there is of it.
async fn hear_out(stream: &mut TcpStream) -> std::io::Result<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") && stream.read_buf(&mut head).await? > 0 {}
    Ok(())
}

/// One connection of chrome-devtools-mcp's, to its end. Where Chrome couldn't be connected to for
/// it, `trouble` says why before it's turned away: what it makes of that is said with the reason.
async fn serve(mut stream: TcpStream, path: &str, outside: Arc<Outside>, trouble: &Trouble) {
    if !asks_for(&stream, path).await {
        return;
    }
    let (mut chrome, at, reach, known) = match connect(&outside).await {
        Ok(made) => {
            tell(trouble, None);
            made
        }
        Err(why) => {
            tell(trouble, Some(why));
            // Closed with its request unread, the connection is reset, and the answer with it.
            let _ = tokio::time::timeout(Duration::from_secs(2), hear_out(&mut stream)).await;
            let _ = stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            return;
        }
    };
    let Ok((_, client)) = ServerBuilder::new().config(framing()).limits(Limits::unlimited()).accept(stream).await else { return };
    let gate = Gate::new(reach.clone(), known);
    // However it ends, both ends close: chrome-devtools-mcp connects again at its next call.
    let _ = pass(client, &mut chrome, gate, &reach, &at, &outside).await;
    let _ = chrome.close().await;
}

/// Connects to Chrome, and finds out which context each of the session's profiles is in.
async fn connect(outside: &Arc<Outside>) -> Result<(Chrome, String, Reach, BTreeMap<String, String>), String> {
    let reach = blocking(outside, |o| (o.reach)()).await?;
    if !reach.all && reach.profiles.is_empty() {
        return Err(reach.why);
    }
    let at = address(&outside.data).ok_or("Chrome isn't taking debugging connections: open it, and turn on remote debugging at chrome://inspect/#remote-debugging.")?;
    let to = ClientBuilder::new().uri(&at).map_err(|e| e.to_string())?.config(framing()).limits(Limits::unlimited());
    // Chrome answers once you've let the connection in.
    let (mut chrome, _) = to.connect().await.map_err(|e| format!("Chrome didn't let the connection in: {e}"))?;
    let mut known = kept(outside, &at);
    if !reach.all {
        find_out(&mut chrome, &reach, &mut known, outside).await?;
        keep(outside, &at, &known);
    }
    Ok((chrome, at, reach, known))
}

/// The address Chrome takes debugging connections at, from `DevToolsActivePort` in its data folder:
/// the port, and the browser's path on it, new each time Chrome starts.
fn address(data: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(data.join("DevToolsActivePort")).ok()?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let port: u16 = lines.next()?.parse().ok()?;
    Some(format!("ws://127.0.0.1:{port}{}", lines.next().filter(|p| p.starts_with('/'))?))
}

/// The contexts found out in the Chrome at `at` before.
fn kept(outside: &Outside, at: &str) -> BTreeMap<String, String> {
    let kept: Contexts = crate::store::read_or_default(&outside.kept);
    if kept.at == at { kept.contexts } else { BTreeMap::new() }
}

/// Keeps them, with those another session found out meanwhile. It's a cache: one that can't be
/// written has a tab opened again.
fn keep(outside: &Outside, at: &str, known: &BTreeMap<String, String>) {
    let Ok(_lock) = crate::store::lock(&outside.kept) else { return };
    let mut contexts = kept(outside, at);
    contexts.extend(known.clone());
    let _ = crate::store::save(&outside.kept, &Contexts { at: at.to_string(), contexts });
}

async fn blocking<T: Send + 'static>(outside: &Arc<Outside>, f: impl FnOnce(&Outside) -> T + Send + 'static) -> Result<T, String> {
    let outside = outside.clone();
    tokio::task::spawn_blocking(move || f(&outside)).await.map_err(|e| e.to_string())
}

/// Codealong's own talk with Chrome before chrome-devtools-mcp has the connection.
struct Talk<'a> {
    chrome: &'a mut Chrome,
    next: i64,
    /// What Chrome said meanwhile that answers nothing.
    events: Vec<Value>,
}

impl Talk<'_> {
    async fn heard(&mut self) -> Result<Value, String> {
        loop {
            let m = self.chrome.next().await.ok_or("Chrome closed the connection.")?.map_err(|e| e.to_string())?;
            if let Some(v) = m.as_text().and_then(|t| serde_json::from_str(t).ok()) {
                return Ok(v);
            }
        }
    }

    /// Chrome's answer to `method`: its result, or its words turning it down.
    async fn ask(&mut self, method: &str, params: Value, session: Option<&str>) -> Result<Value, String> {
        self.next += 1;
        let mut v = json!({ "id": self.next, "method": method, "params": params });
        if let Some(s) = session {
            v["sessionId"] = s.into();
        }
        self.chrome.send(Message::text(v.to_string())).await.map_err(|e| e.to_string())?;
        let answered = async {
            loop {
                let v = self.heard().await?;
                if v["id"].as_i64() == Some(self.next) {
                    return Ok::<Value, String>(v);
                }
                self.events.push(v);
            }
        };
        let v = tokio::time::timeout(ANSWER_WAIT, answered).await.map_err(|_| format!("Chrome didn't answer {method}."))??;
        match v.get("result") {
            Some(result) => Ok(result.clone()),
            None => Err(v.pointer("/error/message").and_then(Value::as_str).unwrap_or("Chrome turned it down.").to_string()),
        }
    }

    /// The folder of the profile context `context` is, where it's the default one: what
    /// chrome://version says in a tab nobody sees.
    async fn folder_of(&mut self, context: &str) -> Result<String, String> {
        let made = self.ask("Target.createTarget", json!({ "url": "chrome://version/", "browserContextId": context, "hidden": true }), None).await?;
        let target = made["targetId"].as_str().ok_or("Chrome opened no page.")?.to_string();
        let read = self.read_folder(&target).await;
        let _ = self.ask("Target.closeTarget", json!({ "targetId": target }), None).await;
        read
    }

    async fn read_folder(&mut self, target: &str) -> Result<String, String> {
        let attached = self.ask("Target.attachToTarget", json!({ "targetId": target, "flatten": true }), None).await?;
        let session = attached["sessionId"].as_str().ok_or("Chrome attached to nothing.")?.to_string();
        let since = Instant::now();
        loop {
            let said = self.ask("Runtime.evaluate", json!({ "expression": "document.getElementById('profile_path')?.textContent ?? ''" }), Some(&session)).await?;
            let path = said.pointer("/result/value").and_then(Value::as_str).unwrap_or_default().trim();
            // Its separators are the machine's, wherever this reads them.
            if let Some(dir) = path.rsplit(['/', '\\']).next().filter(|d| !d.is_empty()) {
                return Ok(dir.to_string());
            }
            if since.elapsed() > ANSWER_WAIT {
                return Err("chrome://version didn't say its profile.".into());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The context of the profile whose folder is `dir`, by a tab opened there and closed again.
    /// None when it didn't open in time.
    async fn context_of(&mut self, dir: &str, outside: &Arc<Outside>) -> Result<Option<String>, String> {
        let token = crate::terminal_runner::new_token();
        let (to, url) = (dir.to_string(), marker(&token));
        self.events.clear();
        self.ask("Target.setDiscoverTargets", json!({ "discover": true }), None).await?;
        blocking(outside, move |o| (o.open)(&to, &url)).await??;
        let shown = async {
            loop {
                let found = self.events.drain(..).find_map(|v| opened(&v, &token));
                if found.is_some() {
                    return Ok::<_, String>(found);
                }
                let v = self.heard().await?;
                self.events.push(v);
            }
        };
        let found = tokio::time::timeout(OPEN_WAIT, shown).await.unwrap_or(Ok(None))?;
        if let Some((target, _)) = &found {
            let _ = self.ask("Target.closeTarget", json!({ "targetId": target }), None).await;
        }
        self.ask("Target.setDiscoverTargets", json!({ "discover": false }), None).await?;
        Ok(found.map(|(_, context)| context))
    }
}

/// The page opened for `token`, when that's what Chrome's message `v` tells of, and its context.
fn opened(v: &Value, token: &str) -> Option<(String, String)> {
    let info = v.pointer("/params/targetInfo").filter(|i| i["type"] == "page")?;
    info["url"].as_str().filter(|u| u.contains(token))?;
    Some((info["targetId"].as_str()?.to_string(), info["browserContextId"].as_str()?.to_string()))
}

/// Finds out the contexts of the session's profiles that Chrome has a window of and that aren't
/// known yet: one whose windows were all closed and opened again has another context, so it's known
/// only by one that's there now. A profile that couldn't be found out stays hidden until the session
/// opens a tab in it.
async fn find_out(chrome: &mut Chrome, reach: &Reach, known: &mut BTreeMap<String, String>, outside: &Arc<Outside>) -> Result<(), String> {
    let mut talk = Talk { chrome, next: 0, events: Vec::new() };
    let contexts = talk.ask("Target.getBrowserContexts", json!({}), None).await?;
    if let Some(default) = contexts["defaultBrowserContextId"].as_str().filter(|d| !known.contains_key(*d)) {
        if let Ok(dir) = talk.folder_of(default).await {
            known.insert(default.to_string(), dir);
        }
    }
    let targets = talk.ask("Target.getTargets", json!({}), None).await?;
    let there: Vec<&str> = targets["targetInfos"].as_array().into_iter().flatten().filter_map(|t| t["browserContextId"].as_str()).collect();
    let open = crate::chrome::active_profiles_in(&outside.data).unwrap_or_default();
    for dir in reach.profiles.iter().filter(|d| open.contains(d)) {
        if known.iter().any(|(context, k)| k == dir && there.contains(&context.as_str())) {
            continue;
        }
        if let Some(context) = talk.context_of(dir, outside).await? {
            known.insert(context, dir.clone());
        }
    }
    Ok(())
}

/// Passes messages between the two until one closes, or the session's reach is another.
async fn pass(mut client: Client, chrome: &mut Chrome, mut gate: Gate, reach: &Reach, at: &str, outside: &Arc<Outside>) -> Result<(), tokio_websockets::Error> {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut asked = Instant::now();
    let mut asking: Option<tokio::task::JoinHandle<Result<Reach, String>>> = None;
    loop {
        let out = tokio::select! {
            m = client.next() => match m {
                Some(m) => m?.as_text().map(|t| gate.from_client(t)).unwrap_or_default(),
                None => return Ok(()),
            },
            m = chrome.next() => match m {
                Some(m) => m?.as_text().map(|t| gate.from_chrome(t, Instant::now())).unwrap_or_default(),
                None => return Ok(()),
            },
            _ = tick.tick() => {
                if asking.is_none() && asked.elapsed() >= ASK_AGAIN {
                    let outside = outside.clone();
                    asking = Some(tokio::spawn(async move { blocking(&outside, |o| (o.reach)()).await }));
                }
                if asking.as_ref().is_some_and(|a| a.is_finished()) {
                    asked = Instant::now();
                    if let Some(Ok(Ok(now))) = match asking.take() { Some(a) => Some(a.await), None => None } {
                        // In another order it's the same: a window of yours opened or closed.
                        if (now.all, sorted(&now)) != (reach.all, sorted(reach)) {
                            return Ok(());
                        }
                    }
                }
                gate.on_tick(Instant::now())
            }
        };
        for o in out {
            match o {
                Out::Client(text) => client.send(Message::text(text)).await?,
                Out::Chrome(text) => chrome.send(Message::text(text)).await?,
                // One that didn't open is said by the gate's own clock (`on_tick`).
                Out::Open { dir, url } => drop(tokio::spawn({
                    let outside = outside.clone();
                    async move { blocking(&outside, move |o| (o.open)(&dir, &url)).await }
                })),
                Out::Learned { context, dir } => keep(outside, at, &BTreeMap::from([(context, dir)])),
            }
        }
    }
}

fn sorted(reach: &Reach) -> Vec<&String> {
    let mut dirs: Vec<&String> = reach.profiles.iter().collect();
    dirs.sort();
    dirs
}

#[cfg(test)]
mod tests;
