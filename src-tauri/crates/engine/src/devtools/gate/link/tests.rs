use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A Chrome with a window of `Profile 2` (context WORK, the one used last) and one of `Default`
/// (HOME), a tab in each, which answers what the gate and its client ask of it. `opens` takes the
/// pages it's asked to open in `Default` by its command line.
struct Fake {
    data: crate::fixtures::Scratch,
    opens: tokio::sync::mpsc::UnboundedSender<String>,
    opened: Arc<AtomicUsize>,
    versions: Arc<AtomicUsize>,
}

const WORK: &str = "AAAA";
const HOME: &str = "BBBB";

fn info(id: &str, context: &str, url: &str) -> Value {
    json!({ "targetId": id, "type": "page", "title": "", "url": url, "attached": false, "browserContextId": context })
}

fn fake(tag: &str) -> Fake {
    let data = crate::fixtures::scratch(tag);
    std::fs::write(data.join("Local State"), json!({ "profile": { "last_active_profiles": ["Default", "Profile 2"] } }).to_string()).unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::fs::write(data.join("DevToolsActivePort"), format!("{}\n/devtools/browser/one", listener.local_addr().unwrap().port())).unwrap();
    let (opens, asked) = tokio::sync::mpsc::unbounded_channel::<String>();
    let versions = Arc::new(AtomicUsize::new(0));
    let counted = versions.clone();
    std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(run(listener, asked, counted)));
    Fake { data, opens, opened: Arc::default(), versions }
}

async fn run(listener: std::net::TcpListener, mut opens: tokio::sync::mpsc::UnboundedReceiver<String>, versions: Arc<AtomicUsize>) {
    let listener = TcpListener::from_std(listener).unwrap();
    while let Ok((stream, _)) = listener.accept().await {
        let Ok((_, mut ws)) = ServerBuilder::new().accept(stream).await else { continue };
        loop {
            let said = tokio::select! {
                m = ws.next() => {
                    let Some(Ok(m)) = m else { break };
                    let Some(v) = m.as_text().and_then(|t| serde_json::from_str::<Value>(t).ok()) else { continue };
                    let mut a = answer(&v, &versions);
                    a["id"] = v["id"].clone();
                    a
                }
                Some(url) = opens.recv() => json!({ "method": "Target.targetCreated", "params": { "targetInfo": info("m1", HOME, &url) } }),
            };
            if ws.send(Message::text(said.to_string())).await.is_err() {
                break;
            }
        }
    }
}

fn answer(v: &Value, versions: &AtomicUsize) -> Value {
    let result = match v["method"].as_str().unwrap_or_default() {
        "Target.getBrowserContexts" => json!({ "browserContextIds": [], "defaultBrowserContextId": WORK }),
        "Target.createTarget" if v["params"]["browserContextId"] != WORK => return json!({ "error": { "code": -32000, "message": "Failed to find browser context" } }),
        "Target.createTarget" => {
            versions.fetch_add(1, Ordering::SeqCst);
            json!({ "targetId": "v1" })
        }
        "Target.attachToTarget" => json!({ "sessionId": "vs" }),
        "Runtime.evaluate" => json!({ "result": { "type": "string", "value": "/Users/me/Chrome/Profile 2" } }),
        "Target.getTargets" => json!({ "targetInfos": [info("t1", WORK, "https://mail.example.com/"), info("t2", HOME, "https://news.example.com/")] }),
        _ => json!({}),
    };
    json!({ "result": result })
}

impl Fake {
    fn link(&self, reach: Reach) -> Link {
        let (opens, opened) = (self.opens.clone(), self.opened.clone());
        let open = move |dir: &str, url: &str| {
            assert_eq!(dir, "Default");
            opened.fetch_add(1, Ordering::SeqCst);
            opens.send(url.to_string()).map_err(|e| e.to_string())
        };
        Link::listen(Outside { reach: Box::new(move || reach.clone()), open: Box::new(open), data: self.data.to_path_buf(), kept: self.data.join("browser-contexts.json") }).unwrap()
    }
}

fn home() -> Reach {
    Reach { profiles: vec!["Default".into()], ..Reach::default() }
}

/// Connects to `at` as chrome-devtools-mcp does and asks for the targets: their ids, or none
/// where the connection isn't let in.
fn targets(at: &str) -> Option<Vec<String>> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let (mut ws, _) = ClientBuilder::new().uri(at).unwrap().connect().await.ok()?;
        ws.send(Message::text(r#"{"id":1,"method":"Target.getTargets","params":{}}"#)).await.ok()?;
        let m = tokio::time::timeout(Duration::from_secs(30), ws.next()).await.ok()??.ok()?;
        let v: Value = serde_json::from_str(m.as_text()?).ok()?;
        Some(v["result"]["targetInfos"].as_array()?.iter().map(|t| t["targetId"].as_str().unwrap().to_string()).collect())
    })
}

#[test]
fn a_connection_has_the_sessions_profiles_alone_and_finds_each_out_once() {
    let fake = fake("gate-link");
    let link = fake.link(home());
    assert_eq!(targets(link.endpoint()).unwrap(), ["t2"]);
    assert_eq!((fake.versions.load(Ordering::SeqCst), fake.opened.load(Ordering::SeqCst)), (1, 1));
    // Another session goes by what this one found out, opening nothing.
    let next = fake.link(Reach { profiles: vec!["Profile 2".into()], ..Reach::default() });
    assert_eq!(targets(next.endpoint()).unwrap(), ["t1"]);
    assert_eq!((fake.versions.load(Ordering::SeqCst), fake.opened.load(Ordering::SeqCst)), (1, 1));
    // With no rule left, all of it.
    assert_eq!(targets(fake.link(Reach { all: true, ..Reach::default() }).endpoint()).unwrap(), ["t1", "t2"]);
}

/// Chrome gives its profiles other contexts each time it starts.
#[test]
fn what_was_found_out_goes_with_the_chrome_it_was_found_in() {
    let fake = fake("gate-link-restarted");
    let at = address(&fake.data).unwrap();
    let outside = |f: &Fake| Outside { reach: Box::new(home), open: Box::new(|_, _| Ok(())), data: f.data.to_path_buf(), kept: f.data.join("browser-contexts.json") };
    keep(&outside(&fake), "ws://127.0.0.1:1/devtools/browser/before", &BTreeMap::from([(HOME.to_string(), "Profile 2".to_string())]));
    assert!(kept(&outside(&fake), &at).is_empty());
    keep(&outside(&fake), &at, &BTreeMap::from([(WORK.to_string(), "Profile 2".to_string())]));
    keep(&outside(&fake), &at, &BTreeMap::from([(HOME.to_string(), "Default".to_string())]));
    assert_eq!(kept(&outside(&fake), &at).len(), 2);
}

/// A profile closed and opened again while Chrome runs has another context than the one kept.
#[test]
fn a_profile_opened_again_is_found_out_again() {
    let fake = fake("gate-link-reopened");
    let at = address(&fake.data).unwrap();
    let gone = Contexts { at, contexts: BTreeMap::from([("GONE".to_string(), "Default".to_string())]) };
    crate::store::save(&fake.data.join("browser-contexts.json"), &gone).unwrap();
    assert_eq!(targets(fake.link(home()).endpoint()).unwrap(), ["t2"]);
    assert_eq!(fake.opened.load(Ordering::SeqCst), 1);
}

#[test]
fn says_why_a_connection_couldnt_be_made() {
    let fake = fake("gate-link-shut");
    // A session no profile is open to: Chrome isn't asked for a connection at all.
    let shut = fake.link(Reach { why: "None is open to it.".into(), ..Reach::default() });
    assert_eq!(targets(shut.endpoint()), None);
    assert_eq!(shut.take_trouble().as_deref(), Some("None is open to it."));
    assert_eq!(shut.take_trouble(), None, "said once");
    // What doesn't know the gate's address isn't let in, and is nothing to say.
    let link = fake.link(home());
    let (port, _) = link.endpoint().split_once("/devtools").unwrap();
    assert_eq!(targets(&format!("{port}/devtools/browser/guess")), None);
    assert_eq!((link.take_trouble(), fake.versions.load(Ordering::SeqCst)), (None, 0));
    // Chrome closed, or not taking debugging connections.
    let port = fake.data.join("DevToolsActivePort");
    let taking = std::fs::read(&port).unwrap();
    std::fs::remove_file(&port).unwrap();
    assert_eq!(targets(link.endpoint()), None);
    assert!(link.take_trouble().unwrap().contains("chrome://inspect/#remote-debugging"));
    // One it got over before anyone asked isn't said of what goes wrong later.
    assert_eq!(targets(link.endpoint()), None);
    std::fs::write(&port, taking).unwrap();
    assert_eq!(targets(link.endpoint()).unwrap(), ["t2"]);
    assert_eq!(link.take_trouble(), None);
}

/// A real Chrome with two profiles, driven by the real chrome-devtools-mcp behind the gate: a
/// Chrome of its own, in a scratch folder, whose windows show behind yours for a minute. Opt-in:
/// `scripts/cargo.sh test -p codealong-engine --lib a_real_chrome -- --ignored --nocapture`.
#[test]
#[ignore = "opens windows of a scratch Chrome, and needs Google Chrome and npx"]
fn a_real_chrome_shows_a_session_its_own_profile_alone() {
    let data = PathBuf::from(format!("/tmp/ca-gate-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let opener = {
        let data = data.clone();
        move |dir: &str, url: &str| {
            let args = [format!("--user-data-dir={}", data.display()), format!("--profile-directory={dir}"), "--remote-debugging-port=0".into(), "--no-first-run".into(), "--no-default-browser-check".into(), "--use-mock-keychain".into(), url.to_string()];
            let status = std::process::Command::new("/usr/bin/open").args(["-g", "-n", "-b", crate::chrome::BUNDLE_ID, "--args"]).args(args).status();
            status.map_err(|e| e.to_string()).and_then(|s| if s.success() { Ok(()) } else { Err(s.to_string()) })
        }
    };
    let titled = |t: &str| format!("data:text/html,<title>{t}</title>");
    opener("Default", &titled("home tab")).unwrap();
    std::thread::sleep(Duration::from_secs(5));
    opener("Profile 2", &titled("work tab")).unwrap();
    std::thread::sleep(Duration::from_secs(5));
    let chrome = crate::procs::sockets_on(address(&data).unwrap().split(['/', ':']).nth(4).unwrap().parse().unwrap()).into_iter().find(|s| s.listening).unwrap().pid;
    let outcome = std::panic::catch_unwind(|| {
        let session = |reach: Reach, calls: &[(&str, Value)]| {
            let link = Link::listen(Outside { reach: Box::new(move || reach.clone()), open: Box::new(opener.clone()), data: data.clone(), kept: data.join("contexts.json") }).unwrap();
            let said = drive(link.endpoint(), calls);
            println!("{said:#?}\ntrouble: {:?}", link.take_trouble());
            said
        };
        let only = |dir: &str| Reach { profiles: vec![dir.to_string()], ..Reach::default() };
        let opening = |url: &str| [("list_pages", json!({})), ("new_page", json!({ "url": url })), ("list_pages", json!({}))];
        for (dir, mine, other) in [("Default", "home tab", "work tab"), ("Profile 2", "work tab", "home tab")] {
            let said = session(only(dir), &opening("https://example.com/"));
            assert!(said[0].contains(mine) && !said.iter().any(|s| s.contains(other)), "{dir}");
            assert!(said[2].contains("https://example.com/") && said[2].contains(mine), "{dir}");
        }
        // One that reaches both has its new tab in the profile they open in, whichever was used last.
        for (last, tabs, url) in [("Default", "Profile 2", "https://example.org/"), ("Profile 2", "Default", "https://example.net/")] {
            opener(last, &titled("used last")).unwrap();
            std::thread::sleep(Duration::from_secs(3));
            let said = session(Reach { profiles: vec![tabs.into(), last.into()], tabs: vec![tabs.into()], ..Reach::default() }, &opening(url));
            assert!(said[0].contains("home tab") && said[0].contains("work tab") && said[2].contains(url), "{tabs}");
            assert!(session(only(tabs), &[("list_pages", json!({}))])[0].contains(url), "{tabs}");
            assert!(!session(only(last), &[("list_pages", json!({}))])[0].contains(url), "{last}");
        }
    });
    let _ = std::process::Command::new("kill").arg(chrome.to_string()).status();
    std::thread::sleep(Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&data);
    outcome.unwrap();
}

/// What the real chrome-devtools-mcp, connected to `at`, answers `calls`.
fn drive(at: &str, calls: &[(&str, Value)]) -> Vec<String> {
    use std::io::{BufRead, Write};
    let mut child = std::process::Command::new("npx")
        .args(["-y", &format!("chrome-devtools-mcp@{}", crate::devtools::VERSION), "--no-usage-statistics", "--backgroundNewPages", &format!("--wsEndpoint={at}")])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let (mut to, mut from) = (child.stdin.take().unwrap(), std::io::BufReader::new(child.stdout.take().unwrap()).lines());
    let mut ask = |id: usize, method: &str, params: Value| {
        writeln!(to, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        loop {
            let v: Value = serde_json::from_str(&from.next().unwrap().unwrap()).unwrap();
            if v["id"] == id {
                return v;
            }
        }
    };
    ask(0, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
    let said = calls.iter().enumerate().map(|(i, (tool, arguments))| ask(i + 1, "tools/call", json!({ "name": tool, "arguments": arguments })).to_string()).collect();
    let _ = child.kill();
    let _ = child.wait();
    said
}
