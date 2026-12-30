//! Which of Chrome's profiles a session reaches through `codealong browser mcp`, as folders in
//! Chrome's data folder: boundary.rs `chrome_rule`'s names, looked up in the profiles Chrome has.
//! The server says (`reach_on`), as it knows whose session asks and whether that account's sign-in
//! qualifies for its boundary; the relay asks as each connection to Chrome is made and once in a
//! while after (devtools/gate/link.rs), and where no server answers goes by the rule for a session
//! outside every boundary.
//!
//! What can't be told is kept shut: a session nobody could be found for is outside, as is one
//! found by `CODEALONG_SESSION` alone, which an agent can set; and where a boundary names a profile
//! Chrome doesn't have (it was renamed, say), a session outside gets none at all, since any of them
//! could be the one meant.

use serde::{Deserialize, Serialize};

use super::Call;
use crate::boundary::{self, ChromeRule, Reader};
use crate::chrome::{self, Browser, Profile};
use crate::config::Config;
use crate::engine;
use crate::util::now_ms;

/// The profiles a session reaches.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Reach {
    /// No rule holds: every profile, one made later too.
    #[serde(default)]
    pub all: bool,
    /// Their folders (`Default`, `Profile 12`), the one a new tab opens in first.
    #[serde(default)]
    pub profiles: Vec<String>,
    /// Why there are no others, for the session.
    #[serde(default)]
    pub why: String,
}

impl Reach {
    pub fn has(&self, dir: &str) -> bool {
        self.all || self.profiles.iter().any(|p| p == dir)
    }
}

/// The server's answer: what the session reaches, and whether one was found.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub reach: Reach,
    pub found: bool,
}

/// What `reader` reaches of `profiles` by `cfg`. `open` are the folders Chrome has a window of,
/// which a new tab goes to before one it would open a window for.
pub fn reach_of(cfg: &Config, reader: Option<&Reader>, profiles: &[Profile], open: &[String]) -> Reach {
    let chrome: Vec<&Profile> = profiles.iter().filter(|p| p.browser == Browser::Chrome).collect();
    let (names, of) = match boundary::chrome_rule(cfg, reader) {
        ChromeRule::Any => return Reach { all: true, ..Reach::default() },
        ChromeRule::Only { names, of } => (Some(names), of),
        ChromeRule::Rest => (None, None),
    };
    let find = |name: &str| chrome::find(profiles, name).filter(|p| p.browser == Browser::Chrome);
    let kept = boundary::chrome_kept(cfg, of);
    if let Some((name, by)) = kept.iter().find(|(name, _)| of.is_none() && find(name).is_none()) {
        return Reach { why: format!("Boundary {by} keeps Chrome's {name} profile to itself, and Chrome has none of that name, so none is open to a session outside it until config.toml names it as Chrome does."), ..Reach::default() };
    }
    let theirs: Vec<&str> = kept.iter().filter_map(|(name, _)| find(name)).map(|p| p.dir.as_str()).collect();
    let mut mine: Vec<&Profile> = match names {
        Some(names) => names.iter().filter_map(|n| find(n)).collect(),
        None => chrome,
    };
    mine.retain(|p| !theirs.contains(&p.dir.as_str()));
    let own = reader.and_then(|r| cfg.accounts.iter().find(|a| a.name == r.account)).and_then(|a| a.chrome_profile.as_deref()).and_then(find).map(|p| p.dir.as_str());
    mine.sort_by_key(|p| (Some(p.dir.as_str()) != own, !open.contains(&p.dir)));
    let said = mine.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
    let why = match (of, mine.is_empty()) {
        (Some(b), false) => format!("Sessions in boundary {b} reach only these Chrome profiles: {said}."),
        (Some(b), true) => format!("Chrome has none of the profiles boundary {b} names for its sessions."),
        (None, false) => format!("This session reaches only these Chrome profiles: {said}."),
        (None, true) => "No Chrome profile is open to a session outside the boundaries that have them.".into(),
    };
    Reach { all: false, profiles: mine.iter().map(|p| p.dir.clone()).collect(), why }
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

/// The server's side: what the session `codealong browser mcp` runs in (`pid`) reaches. It's found
/// as `account check` finds it, by its process, or by the ACP adapter it runs under; else as its
/// pages' is (`driving_session`), by the `session` found for it before or the `call` it's making.
pub(crate) fn reach_on(engine: &engine::Handle, pid: u32, session: Option<&str>, call: Option<&Call>) -> Result<Answer, String> {
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    if !boundary::chrome_ruled(&cfg) {
        return Ok(Answer { reach: reach_now(&cfg, None), found: true });
    }
    let check = crate::caller::account_check_on_with(engine, &cfg, pid, &[], None, None, None)?;
    let by_process = check.account.map(|account| Reader { account, qualifies: check.sign_in.is_some_and(|s| s.qualifies()) });
    let reader = by_process.or_else(|| {
        let key = super::driving_session(engine, &cfg, pid, None, session, call, now_ms())?;
        let account = cfg.accounts.iter().find(|a| Some(a.name.as_str()) == boundary::account_of_key(&key))?;
        let qualifies = crate::signin::current_within(account, now_ms(), crate::caller::PROVIDER_WAIT).qualifies();
        Some(Reader { account: account.name.clone(), qualifies })
    });
    Ok(Answer { reach: reach_now(&cfg, reader.as_ref()), found: reader.is_some() })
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
}
