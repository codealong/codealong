use super::*;

const WORK: &str = "AAAA";
const HOME: &str = "BBBB";

fn info(id: &str, context: &str, kind: &str, url: &str) -> Value {
    json!({ "targetId": id, "type": kind, "title": "", "url": url, "attached": false, "browserContextId": context })
}

fn event(method: &str, params: Value) -> String {
    json!({ "method": method, "params": params }).to_string()
}

/// A gate whose session reaches `Default` alone, with a window of `Profile 2` in the context WORK
/// and of `Default` in HOME.
fn gate() -> Gate {
    let known = BTreeMap::from([(WORK.to_string(), "Profile 2".to_string()), (HOME.to_string(), "Default".to_string())]);
    Gate::new(Reach { profiles: vec!["Default".into()], why: "Only Personal.".into(), ..Reach::default() }, known)
}

fn client(out: &[Out]) -> Vec<Value> {
    out.iter().filter_map(|o| if let Out::Client(t) = o { serde_json::from_str(t).ok() } else { None }).collect()
}

fn chrome(out: &[Out]) -> Vec<Value> {
    out.iter().filter_map(|o| if let Out::Chrome(t) = o { serde_json::from_str(t).ok() } else { None }).collect()
}

fn asks(g: &mut Gate, method: &str, params: Value) -> Vec<Out> {
    g.from_client(&json!({ "id": 7, "method": method, "params": params }).to_string())
}

fn refused(out: &[Out]) -> String {
    assert!(chrome(out).is_empty(), "it went to Chrome: {out:?}");
    client(out)[0]["error"]["message"].as_str().expect("a refusal").to_string()
}

fn says(g: &mut Gate, text: String) -> Vec<Out> {
    g.from_chrome(&text, Instant::now())
}

/// Chrome tells of a tab `id` in `context`, as it does of each one there.
fn tab(g: &mut Gate, id: &str, context: &str, url: &str) -> Vec<Out> {
    says(g, event("Target.targetCreated", json!({ "targetInfo": info(id, context, "page", url) })))
}

#[test]
fn a_tab_of_another_profile_is_never_told_of() {
    let mut g = gate();
    assert_eq!(tab(&mut g, "t1", WORK, "https://mail.example.com/"), []);
    assert_eq!(client(&tab(&mut g, "t2", HOME, "https://news.example.com/")).len(), 1);
    // Nor is a change of it, its closing, or one in a context nothing told of (an incognito window's).
    assert_eq!(says(&mut g, event("Target.targetInfoChanged", json!({ "targetInfo": info("t1", WORK, "page", "https://bank.example.com/") }))), []);
    assert_eq!(tab(&mut g, "t3", "CCCC", "https://secret.example.com/"), []);
    assert_eq!(says(&mut g, event("Target.targetDestroyed", json!({ "targetId": "t1" }))), []);
    assert_eq!(client(&says(&mut g, event("Target.targetDestroyed", json!({ "targetId": "t2" })))).len(), 1);
    // A list asked for has only its own.
    asks(&mut g, "Target.getTargets", json!({}));
    let all = json!({ "id": 7, "result": { "targetInfos": [info("t1", WORK, "page", "a"), info("t2", HOME, "page", "b"), info("t3", "CCCC", "page", "c")] } });
    let listed = client(&says(&mut g, all.to_string()));
    assert_eq!(listed[0]["result"]["targetInfos"].as_array().unwrap().iter().map(|t| &t["targetId"]).collect::<Vec<_>>(), ["t2"]);
}

#[test]
fn a_tab_of_another_profile_cant_be_acted_on() {
    let mut g = gate();
    tab(&mut g, "t1", WORK, "https://mail.example.com/");
    tab(&mut g, "t2", HOME, "https://news.example.com/");
    for method in ["Target.attachToTarget", "Target.closeTarget", "Target.activateTarget", "Target.getTargetInfo", "Browser.getWindowForTarget"] {
        assert!(refused(&asks(&mut g, method, json!({ "targetId": "t1" }))).contains("No target"), "{method}");
        // One it was never told of is turned down in the same words.
        assert!(refused(&asks(&mut g, method, json!({ "targetId": "gone" }))).contains("No target"), "{method}");
        assert_eq!(chrome(&asks(&mut g, method, json!({ "targetId": "t2" }))).len(), 1, "{method}");
    }
    assert!(refused(&asks(&mut g, "Storage.getCookies", json!({ "browserContextId": WORK }))).contains("Failed to find browser context"));
    assert_eq!(chrome(&asks(&mut g, "Storage.getCookies", json!({ "browserContextId": HOME }))).len(), 1);
    // The same in a tab's session.
    let in_page = json!({ "id": 8, "sessionId": "s2", "method": "Storage.getCookies", "params": { "browserContextId": WORK } });
    assert!(refused(&g.from_client(&in_page.to_string())).contains("Failed to find browser context"));
}

/// What says no profile acts on the one used last, whichever that is, or on Chrome whole.
#[test]
fn what_is_for_all_of_chrome_isnt_passed_on() {
    let mut g = gate();
    for method in ["Browser.close", "Storage.getCookies", "Browser.setDownloadBehavior", "Browser.grantPermissions", "Tracing.start", "SystemInfo.getProcessInfo", "Extensions.loadUnpacked", "Target.attachToBrowserTarget", "Target.sendMessageToTarget", "Target.exposeDevToolsProtocol"] {
        let why = refused(&asks(&mut g, method, json!({})));
        assert!(why.contains(method) && why.contains("Only Personal."), "{why}");
    }
    for method in ["Browser.getVersion", "Target.setDiscoverTargets", "Target.setAutoAttach"] {
        assert_eq!(chrome(&asks(&mut g, method, json!({}))).len(), 1, "{method}");
    }
    let in_page = json!({ "id": 8, "sessionId": "s2", "method": "Page.navigate", "params": { "url": "https://example.com/" } }).to_string();
    assert_eq!(g.from_client(&in_page), [Out::Chrome(in_page)]);
    // Closing Chrome isn't a page's to do either.
    refused(&g.from_client(&json!({ "id": 9, "sessionId": "s2", "method": "Browser.close" }).to_string()));
}

/// Chrome attaches to every new tab, which waits for the debugger to let it go on: one of yours in
/// another profile mustn't be left waiting.
#[test]
fn a_tab_attached_to_in_another_profile_is_let_go_on() {
    let mut g = gate();
    let attach = |id: &str, context: &str, session: &str| event("Target.attachedToTarget", json!({ "sessionId": session, "targetInfo": info(id, context, "tab", ""), "waitingForDebugger": true }));
    let out = says(&mut g, attach("t1", WORK, "s1"));
    assert!(client(&out).is_empty());
    let sent = chrome(&out);
    assert_eq!((&sent[0]["method"], &sent[0]["sessionId"]), (&json!("Runtime.runIfWaitingForDebugger"), &json!("s1")));
    assert_eq!((&sent[1]["method"], &sent[1]["params"]["sessionId"]), (&json!("Target.detachFromTarget"), &json!("s1")));
    // What it says meanwhile, the answers to those, and its going, are nobody's.
    assert_eq!(says(&mut g, json!({ "method": "Page.loadEventFired", "sessionId": "s1", "params": {} }).to_string()), []);
    assert_eq!(says(&mut g, json!({ "id": sent[0]["id"], "sessionId": "s1", "result": {} }).to_string()), []);
    refused(&g.from_client(&json!({ "id": 9, "sessionId": "s1", "method": "Runtime.evaluate", "params": {} }).to_string()));
    assert_eq!(says(&mut g, event("Target.detachedFromTarget", json!({ "sessionId": "s1", "targetId": "t1" }))), []);
    // One of the session's own is its.
    assert_eq!(client(&says(&mut g, attach("t2", HOME, "s2"))).len(), 1);
}

/// The answer to the gate's question of which context is the default.
fn default_is(g: &mut Gate, out: &[Out], context: &str) -> Vec<Out> {
    let asked = chrome(out);
    assert_eq!(asked[0]["method"], "Target.getBrowserContexts");
    says(g, json!({ "id": asked[0]["id"], "result": { "browserContextIds": [], "defaultBrowserContextId": context } }).to_string())
}

#[test]
fn a_new_tab_opens_in_the_sessions_profile_while_its_the_one_used_last() {
    let mut g = gate();
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank", "background": true }));
    let sent = chrome(&default_is(&mut g, &out, HOME));
    // Named, so Chrome turns it down should you go to another profile's window meanwhile.
    assert_eq!((&sent[0]["id"], &sent[0]["params"]["browserContextId"], &sent[0]["params"]["background"]), (&json!(7), &json!(HOME), &json!(true)));
}

#[test]
fn a_new_tab_opens_by_the_command_line_while_another_profile_was_used_last() {
    let mut g = gate();
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank" }));
    let out = default_is(&mut g, &out, WORK);
    let [Out::Open { dir, url }] = &out[..] else { panic!("{out:?}") };
    assert_eq!(dir, "Default");
    // The tab shows: the client is told of it, then that it's the one it asked for.
    let out = client(&tab(&mut g, "t9", HOME, url));
    assert_eq!((&out[0]["method"], &out[1]), (&json!("Target.targetCreated"), &json!({ "id": 7, "result": { "targetId": "t9" } })));
    // Another that never shows is said after a while.
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank" }));
    default_is(&mut g, &out, WORK);
    assert_eq!(g.on_tick(Instant::now()), []);
    assert!(refused(&g.on_tick(Instant::now() + OPEN_WAIT)).contains("opened no tab"));
}

/// A session that reaches the profile you used last can still have its new tabs in another.
#[test]
fn a_new_tab_keeps_to_the_profiles_the_sessions_tabs_open_in() {
    let known = BTreeMap::from([(WORK.to_string(), "Profile 2".to_string()), (HOME.to_string(), "Default".to_string())]);
    let mut g = Gate::new(Reach { profiles: vec!["Profile 2".into(), "Default".into()], tabs: vec!["Profile 2".into()], ..Reach::default() }, known);
    assert_eq!(client(&tab(&mut g, "t1", HOME, "https://news.example.com/")).len(), 1, "it sees both");
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank" }));
    assert!(matches!(&default_is(&mut g, &out, HOME)[..], [Out::Open { dir, .. }] if dir == "Profile 2"));
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank" }));
    assert_eq!(chrome(&default_is(&mut g, &out, WORK))[0]["params"]["browserContextId"], WORK);
    // One it asks for in the other by name opens there.
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank", "browserContextId": HOME }));
    assert_eq!(chrome(&default_is(&mut g, &out, HOME))[0]["params"]["browserContextId"], HOME);
}

/// A profile whose window is opened once the session is connected: its context is learned from the
/// session's own new tab, and what's in it is the session's from then on.
#[test]
fn a_profile_learned_later_shows_the_tabs_it_had() {
    let mut g = Gate::new(Reach { profiles: vec!["Default".into()], ..Reach::default() }, BTreeMap::from([(WORK.to_string(), "Profile 2".to_string())]));
    assert_eq!(tab(&mut g, "t1", HOME, "https://news.example.com/"), []);
    says(&mut g, event("Target.attachedToTarget", json!({ "sessionId": "s0", "targetInfo": info("tab1", HOME, "tab", "https://news.example.com/") })));
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank" }));
    let out = default_is(&mut g, &out, WORK);
    let [Out::Open { url, .. }] = &out[..] else { panic!("{out:?}") };
    let url = url.clone();
    let out = tab(&mut g, "t9", HOME, &url);
    assert_eq!(out[0], Out::Learned { context: HOME.into(), dir: "Default".into() });
    let told: Vec<Value> = client(&out).iter().filter(|v| v["method"] == "Target.targetCreated").map(|v| v["params"]["targetInfo"]["targetId"].clone()).collect();
    assert_eq!(told, ["t1", "t9", "tab1"]);
    let sent = chrome(&out);
    assert_eq!((sent.len(), &sent[0]["method"], &sent[0]["params"]["targetId"]), (1, &json!("Target.attachToTarget"), &json!("tab1")));
    assert_eq!(client(&out).last().unwrap()["result"]["targetId"], "t9");
}

/// A page can't pass for the tab Codealong opened: only the one with the token says a profile.
#[test]
fn a_page_with_the_markers_title_says_nothing_of_its_profile() {
    let mut g = Gate::new(Reach { profiles: vec!["Default".into()], ..Reach::default() }, BTreeMap::new());
    let out = asks(&mut g, "Target.createTarget", json!({ "url": "about:blank" }));
    default_is(&mut g, &out, WORK);
    assert_eq!(tab(&mut g, "t1", WORK, &marker("made-up")), []);
    assert!(!g.sees(WORK));
}

#[test]
fn a_context_the_client_makes_is_its_own() {
    let mut g = gate();
    asks(&mut g, "Target.createBrowserContext", json!({}));
    says(&mut g, json!({ "id": 7, "result": { "browserContextId": "DDDD" } }).to_string());
    assert_eq!(chrome(&asks(&mut g, "Target.createTarget", json!({ "url": "about:blank", "browserContextId": "DDDD" })))[0]["method"], "Target.createTarget");
    assert_eq!(client(&tab(&mut g, "t1", "DDDD", "about:blank")).len(), 1);
    // The profile used last isn't said when it's another's.
    asks(&mut g, "Target.getBrowserContexts", json!({}));
    let said = client(&says(&mut g, json!({ "id": 7, "result": { "browserContextIds": ["DDDD", "EEEE"], "defaultBrowserContextId": WORK } }).to_string()));
    assert_eq!(said[0]["result"], json!({ "browserContextIds": ["DDDD"] }));
}

#[test]
fn a_session_no_profile_is_open_to_is_told_why() {
    let mut g = Gate::new(Reach { why: "No profile.".into(), ..Reach::default() }, BTreeMap::new());
    assert_eq!(refused(&asks(&mut g, "Target.createTarget", json!({ "url": "about:blank" }))), "No profile.");
}

#[test]
fn with_no_rule_everything_goes_through_as_it_is() {
    let mut g = Gate::new(Reach { all: true, ..Reach::default() }, BTreeMap::new());
    let text = r#"{"id":1,"method":"Browser.close"}"#;
    assert_eq!(g.from_client(text), [Out::Chrome(text.into())]);
    assert_eq!(g.from_chrome(text, Instant::now()), [Out::Client(text.into())]);
}
