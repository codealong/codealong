//! Which of Chrome's profiles a session reaches through `codealong browser mcp`, as folders in
//! Chrome's data folder: boundary.rs `chrome_rule`'s names, looked up in the profiles Chrome has.
//! The server says (`reach_on`), as it knows whose session asks and whether that account's sign-in
//! qualifies for its boundary; the relay asks as each connection to Chrome is made and once in a
//! while after (devtools/gate/link.rs), and where no server answers goes by the rule for a session
//! outside every boundary.
//!
//! What can't be told is kept shut: a session its process doesn't tell of is outside (`reader_on`),
//! one of an app's threads, say, or of a harness whose service runs its tools; and where a boundary names a profile
//! Chrome doesn't have (it was renamed, say), a session outside gets none at all, since any of them
//! could be the one meant.

use serde::{Deserialize, Serialize};

use crate::boundary::{self, ChromeRule, Reader};
use crate::chrome::{self, Browser, Profile};
use crate::config::Config;
use crate::engine;

/// The profiles a session reaches.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Reach {
    /// No rule holds: every profile, one made later too.
    #[serde(default)]
    pub all: bool,
    /// Their folders (`Default`, `Profile 12`), the one a new tab opens in first.
    #[serde(default)]
    pub profiles: Vec<String>,
    /// The ones its new tabs open in, where not every one it reaches will do: its boundary's own,
    /// with the sign-ins its work needs, however lately you used another. Empty, any.
    #[serde(default)]
    pub tabs: Vec<String>,
    /// Why there are no others, for the session.
    #[serde(default)]
    pub why: String,
}

impl Reach {
    pub fn has(&self, dir: &str) -> bool {
        self.all || self.profiles.iter().any(|p| p == dir)
    }

    /// Whether a new tab may open in the profile whose folder is `dir`.
    pub fn opens_in(&self, dir: &str) -> bool {
        self.has(dir) && (self.tabs.is_empty() || self.tabs.iter().any(|p| p == dir))
    }

    /// Whether it's what `other` is, in whichever order: a window of yours opened or closed
    /// changes that alone.
    pub fn same_as(&self, other: &Reach) -> bool {
        let sorted = |dirs: &[String]| {
            let mut dirs = dirs.to_vec();
            dirs.sort();
            dirs
        };
        self.all == other.all && sorted(&self.profiles) == sorted(&other.profiles) && sorted(&self.tabs) == sorted(&other.tabs)
    }
}

/// What `reader` reaches of `profiles` by `cfg`. `open` are the folders Chrome has a window of,
/// which a new tab goes to before one it would open a window for.
pub fn reach_of(cfg: &Config, reader: Option<&Reader>, profiles: &[Profile], open: &[String]) -> Reach {
    let (names, of, rest) = match boundary::chrome_rule(cfg, reader) {
        ChromeRule::Any => return Reach { all: true, ..Reach::default() },
        ChromeRule::Only { names, of } => (names, of, false),
        ChromeRule::OwnAndRest { names, of } => (names, Some(of), true),
        ChromeRule::Rest => (&[][..], None, true),
    };
    let find = |name: &str| chrome::find(profiles, name).filter(|p| p.browser == Browser::Chrome);
    let kept = boundary::chrome_kept(cfg, of);
    let gone = kept.iter().find(|(name, _)| find(name).is_none());
    if let (None, Some((name, by))) = (of, gone) {
        return Reach { why: format!("Boundary {by} keeps Chrome's {name} profile to itself, and Chrome has none of that name, so none is open to a session outside it until config.toml names it as Chrome does."), ..Reach::default() };
    }
    let theirs: Vec<&str> = kept.iter().filter_map(|(name, _)| find(name)).map(|p| p.dir.as_str()).collect();
    let named: Vec<&str> = names.iter().filter_map(|n| find(n)).map(|p| p.dir.as_str()).collect();
    // Any of the rest could be the one another boundary means by a name Chrome doesn't have; and
    // with none of its own there, a boundary's new tabs would open among the rest.
    let rest = rest && gone.is_none() && (names.is_empty() || !named.is_empty());
    let others = profiles.iter().filter(|p| rest && p.browser == Browser::Chrome && !named.contains(&p.dir.as_str()));
    let mut mine: Vec<&Profile> = names.iter().filter_map(|n| find(n)).chain(others).collect();
    mine.retain(|p| !theirs.contains(&p.dir.as_str()));
    let own = reader.and_then(|r| cfg.accounts.iter().find(|a| a.name == r.account)).and_then(|a| a.chrome_profile.as_deref()).and_then(find).map(|p| p.dir.as_str());
    mine.sort_by_key(|p| (!named.contains(&p.dir.as_str()), Some(p.dir.as_str()) != own, !open.contains(&p.dir)));
    let said = mine.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
    let why = match (of, mine.is_empty()) {
        (Some(b), false) => format!("Sessions in boundary {} reach only these Chrome profiles: {said}.", b.name.trim()),
        (Some(b), true) => format!("Chrome has none of the profiles boundary {} names for its sessions.", b.name.trim()),
        (None, false) => format!("This session reaches only these Chrome profiles: {said}."),
        (None, true) => "No Chrome profile is open to a session outside the boundaries that have them.".into(),
    };
    let dirs: Vec<String> = mine.iter().map(|p| p.dir.clone()).collect();
    let tabs = if rest { dirs.iter().filter(|d| named.contains(&d.as_str())).cloned().collect() } else { Vec::new() };
    Reach { all: false, profiles: dirs, tabs, why }
}

/// What `config check` says of the profiles settings name that Chrome doesn't have, the ones a
/// boundary has first: those close every profile to the sessions outside it (`reach_of`).
pub fn warnings(cfg: &Config, profiles: &[Profile]) -> Vec<String> {
    let has = |name: &str| chrome::find(profiles, name).is_some_and(|p| p.browser == Browser::Chrome);
    let kept = boundary::chrome_kept(cfg, None).into_iter().filter(|(name, _)| !has(name));
    let kept = kept.map(|(name, by)| format!("boundary {by}'s chrome_profiles names {name}, and Chrome has no profile of that name: until it does, sessions outside {by} reach none of Chrome's profiles."));
    let open = cfg.browser.chrome_profiles.iter().filter(|name| !has(name)).map(|name| format!("[browser] chrome_profiles names {}, and Chrome has no profile of that name.", name.trim()));
    kept.chain(open).collect()
}

/// `reach_of` with Chrome's profiles as they are now.
pub fn reach_now(cfg: &Config, reader: Option<&Reader>) -> Reach {
    reach_of(cfg, reader, &chrome::profiles(), &chrome::active_profiles_in(&chrome::data_dir()).unwrap_or_default())
}

/// The server's side: what the session `codealong browser mcp` (`pid`) runs in reaches.
pub(crate) fn reach_on(engine: &engine::Handle, pid: u32) -> Result<Reach, String> {
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    Ok(reach_now(&cfg, reader_on(engine, &cfg, pid)?.as_ref()))
}

/// Whose session process `pid` runs in, as `account check` finds one by its process alone: the
/// session above it, or the account whose adapter it runs under. Never by the call it's making, as
/// the pages it drives find theirs (`browser_pages_on`): that takes the one session whose turn has
/// such a call, and `list_pages` is the same call in all of them, so a session nothing else tells
/// of would pass for a boundary's that listed its pages (found by #1363's review, 2026-12-30).
fn reader_on(engine: &engine::Handle, cfg: &Config, pid: u32) -> Result<Option<Reader>, String> {
    if !boundary::chrome_ruled(cfg) {
        return Ok(None);
    }
    let check = crate::caller::account_check_on_with(engine, cfg, pid, &[], None, None, None)?;
    let account = check.account.filter(|_| check.how.as_deref() == Some("process"));
    Ok(account.map(|account| Reader { account, qualifies: check.sign_in.is_some_and(|s| s.qualifies()) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{AccountCfg, BoundaryCfg};

    fn profile(name: &str, dir: &str, email: Option<&str>) -> Profile {
        Profile { id: name.into(), name: name.into(), dir: dir.into(), email: email.map(str::to_string), browser: Browser::Chrome }
    }

    fn profiles() -> Vec<Profile> {
        let aside = Profile { browser: Browser::Aside, ..profile("Northwind", "Default", None) };
        vec![profile("Personal", "Default", None), profile("Northwind", "Profile 2", Some("sam@northwind.example")), profile("Banking", "Profile 3", None), aside]
    }

    fn cfg() -> Config {
        let account = |name: &str| AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        Config {
            accounts: vec![account("kestrel"), account("kestrel-team")],
            boundaries: vec![BoundaryCfg { name: "northwind".into(), accounts: vec!["kestrel-team".into()], chrome_profiles: vec!["Northwind".into()], ..BoundaryCfg::default() }],
            ..Config::default()
        }
    }

    fn reads(account: &str, qualifies: bool) -> Option<Reader> {
        Some(Reader { account: account.into(), qualifies })
    }

    fn dirs(cfg: &Config, reader: Option<Reader>, open: &[&str]) -> Vec<String> {
        reach_of(cfg, reader.as_ref(), &profiles(), &open.iter().map(|o| o.to_string()).collect::<Vec<_>>()).profiles
    }

    #[test]
    fn a_boundarys_profiles_are_its_own_sessions_and_nobody_elses() {
        let c = cfg();
        assert_eq!(dirs(&c, reads("kestrel-team", true), &[]), ["Profile 2"]);
        // Outside it: another account, a member whose sign-in doesn't qualify, nobody known.
        for outside in [reads("kestrel", true), reads("kestrel-team", false), None] {
            assert_eq!(dirs(&c, outside, &[]), ["Default", "Profile 3"]);
        }
        let none = Config { boundaries: vec![], ..cfg() };
        assert!(reach_of(&none, None, &profiles(), &[]).all, "with no rule, every profile");
    }

    /// A boundary can hold its profiles without holding its sessions to them.
    #[test]
    fn a_boundarys_sessions_can_reach_the_rest_too() {
        let mut c = cfg();
        c.boundaries[0].other_chrome_profiles = true;
        c.accounts[1].chrome_profile = Some("Banking".into());
        let inside = |c: &Config| reach_of(c, reads("kestrel-team", true).as_ref(), &profiles(), &["Default".into()]);
        // Its own first, and alone for new tabs, whatever window is open or the account is set to.
        assert_eq!((inside(&c).profiles, inside(&c).tabs), (vec!["Profile 2".to_string(), "Profile 3".into(), "Default".into()], vec!["Profile 2".to_string()]));
        assert!(inside(&c).opens_in("Profile 2") && !inside(&c).opens_in("Default"));
        // Nobody outside gets the boundary's for it, and their new tabs open anywhere they reach.
        for outside in [reads("kestrel", true), reads("kestrel-team", false), None] {
            let reach = reach_of(&c, outside.as_ref(), &profiles(), &[]);
            assert_eq!(reach.profiles.iter().filter(|p| *p == "Profile 2").count(), 0);
            assert!(reach.opens_in("Default") && !reach.opens_in("Profile 2"));
        }
        // Everyone else's list isn't its, but another boundary's profiles stay that one's.
        c.browser.chrome_profiles = vec!["Personal".into()];
        c.boundaries.push(BoundaryCfg { name: "atlas".into(), accounts: vec!["kestrel".into()], chrome_profiles: vec!["Banking".into()], require_commercial: false, ..BoundaryCfg::default() });
        assert_eq!(inside(&c).profiles, ["Profile 2", "Default"]);
        // One Chrome doesn't have could be any of the rest.
        c.boundaries[1].chrome_profiles = vec!["Savings".into()];
        assert_eq!(inside(&c).profiles, ["Profile 2"]);
        // With none of its own there (its one was renamed, say), its new tabs would open in the rest.
        c.boundaries.pop();
        c.boundaries[0].chrome_profiles = vec!["Northwind Team".into()];
        assert!(!inside(&c).all && inside(&c).profiles.is_empty());
        assert!(inside(&c).why.contains("none of the profiles boundary northwind names"), "{}", inside(&c).why);
    }

    #[test]
    fn a_reach_is_the_same_in_another_order_and_not_with_other_new_tabs() {
        let reach = |profiles: &[&str], tabs: &[&str]| Reach { profiles: profiles.iter().map(|p| p.to_string()).collect(), tabs: tabs.iter().map(|p| p.to_string()).collect(), ..Reach::default() };
        assert!(reach(&["Default", "Profile 2"], &[]).same_as(&reach(&["Profile 2", "Default"], &[])));
        assert!(!reach(&["Default", "Profile 2"], &[]).same_as(&reach(&["Default"], &[])));
        assert!(!reach(&["Default", "Profile 2"], &["Default"]).same_as(&reach(&["Default", "Profile 2"], &["Profile 2"])));
        assert!(!reach(&[], &[]).same_as(&Reach { all: true, ..Reach::default() }));
    }

    #[test]
    fn everyone_elses_list_narrows_it_further() {
        let mut c = cfg();
        c.browser.chrome_profiles = vec!["Personal".into()];
        assert_eq!(dirs(&c, reads("kestrel", true), &[]), ["Default"]);
        assert_eq!(dirs(&c, reads("kestrel-team", true), &[]), ["Profile 2"], "a boundary's own stand");
        // One it names another way than the boundary does is still the boundary's.
        c.browser.chrome_profiles = vec!["Personal".into(), "Profile 2".into()];
        c.boundaries[0].chrome_profiles = vec!["sam@northwind.example".into()];
        assert_eq!(dirs(&c, reads("kestrel", true), &[]), ["Default"]);
    }

    #[test]
    fn a_profile_that_was_renamed_opens_none_to_the_sessions_outside() {
        let mut c = cfg();
        c.boundaries[0].chrome_profiles = vec!["Northwind Team".into()];
        let outside = reach_of(&c, reads("kestrel", true).as_ref(), &profiles(), &[]);
        assert!(!outside.all && outside.profiles.is_empty());
        assert!(outside.why.contains("Northwind Team"), "{}", outside.why);
        assert_eq!(dirs(&c, reads("kestrel-team", true), &[]), Vec::<String>::new());
    }

    #[test]
    fn new_tabs_go_to_the_accounts_own_profile_then_one_with_a_window() {
        let mut c = cfg();
        assert_eq!(dirs(&c, reads("kestrel", true), &["Profile 3"]), ["Profile 3", "Default"]);
        c.accounts[0].chrome_profile = Some("Personal".into());
        assert_eq!(dirs(&c, reads("kestrel", true), &["Profile 3"]), ["Default", "Profile 3"]);
    }

    #[test]
    fn config_check_names_the_profiles_chrome_doesnt_have() {
        let mut c = cfg();
        c.browser.chrome_profiles = vec!["Personal".into()];
        assert_eq!(warnings(&c, &profiles()), Vec::<String>::new());
        c.browser.chrome_profiles.push("Travel".into());
        c.boundaries[0].chrome_profiles.push("Northwind Team".into());
        let said = warnings(&c, &profiles());
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].starts_with("boundary northwind's chrome_profiles names Northwind Team") && said[1].starts_with("[browser] chrome_profiles names Travel"), "{said:?}");
    }

    /// A session whose process says it's the boundary's is; one nothing tells of isn't, whatever
    /// the boundary's sessions are calling.
    #[test]
    fn only_its_process_says_a_session_is_a_boundarys() {
        use crate::model::{Board, Harness, Session, Status};
        let home = crate::fixtures::scratch("reach-reader");
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let listing = serde_json::json!({ "type": "response_item", "payload": { "type": "custom_tool_call", "call_id": "c", "name": "exec", "input": "await tools.mcp__chrome_devtools__list_pages({})" } });
        let turn = [r#"{"type":"event_msg","payload":{"type":"task_started"}}"#.to_string(), listing.to_string()];
        std::fs::write(home.join("sessions/rollout-2026-12-30-inside.jsonl"), turn.join("\n") + "\n").unwrap();
        let mut c = cfg();
        c.accounts[1].harness = "codex".into();
        c.accounts[1].home = home.to_string_lossy().into_owned();
        c.boundaries[0].require_commercial = false;
        let inside = |pid: Option<u32>| Session { pid, live: pid.is_some(), status: Status::Working, last_activity: crate::util::now_ms(), ..Session::new(Harness::Codex, "kestrel-team", "inside") };
        let on = |s: Session| engine::Handle::for_tests_extracted(Board { lanes: vec![crate::fixtures::lane("/p/north", vec![s])], ..Board::default() });
        // The boundary's thread lists its pages, and so does a session nobody can say the process of.
        let engine = on(inside(None));
        let call = crate::devtools::Call { tool: "list_pages".into(), arguments: serde_json::json!({}) };
        assert!(crate::devtools::driving_session(&engine, &c, u32::MAX, None, None, Some(&call), crate::util::now_ms()).is_some(), "the call alone would find it");
        assert_eq!(reader_on(&engine, &c, u32::MAX), Ok(None));
        // One under the boundary's session is that session's.
        let me = std::process::id();
        let above = crate::procs::ancestors(me)[1];
        let found = reader_on(&on(inside(Some(above))), &c, me).unwrap().expect("the session above it");
        assert_eq!(found.account, "kestrel-team");
        assert_eq!(dirs(&c, Some(found), &[]), ["Profile 2"]);
    }
}
