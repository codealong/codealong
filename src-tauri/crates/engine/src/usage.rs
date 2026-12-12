//! Plan usage per account: what every harness's numbers are put into, and the asking. Where
//! the numbers come from is each harness's own (`Adapter::read_usage` for somewhere slow to
//! ask, `Reader::usage` for what comes with its sessions): Claude Code's sign-in and usage
//! endpoint are claude/usage.rs, Codex's rate-limit reports codex/usage.rs (its turns', and its
//! app-server's as its resets are read, codex/resets.rs), Antigravity's
//! quotas its command line's `/usage` (antigravity.rs `read_usage`), and Cursor's its servers,
//! asked with the app's sign-in (cursor.rs `read_usage`). OpenCode has nothing to read
//! (`Adapter::no_limits`), as it bills whichever provider you bring; nor has Antigravity without
//! its command line, nor Cursor without a sign-in Codealong reads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::accountpoll::identity;
use crate::config::AccountCfg;
use crate::model::{AccountInfo, Harness, Severity, Usage};
use crate::util::now_ms;

/// How old numbers can be for a launch to show them: older, and the app was closed rather than
/// relaunched, and they could say anything by now.
const KEPT_FOR_MS: i64 = 60 * 60 * 1000;

/// The last numbers read, beside the config, for the launch after this one: a relaunch would
/// otherwise have none to show until its first read, and when the usage endpoint turns that read
/// away (it did both accounts here at once, 2026-10-31) none for ten minutes more.
fn kept_file() -> PathBuf {
    crate::config::support_dir().join("usage.json")
}

/// Kept by what each account is, not by its name: a name config.toml gave to another folder
/// while the app was closed is another account, whose limits these aren't.
pub fn keep(accounts: &[AccountCfg], usage: &HashMap<String, Usage>) {
    keep_in(&kept_file(), accounts, usage);
}

fn keep_in(path: &Path, accounts: &[AccountCfg], usage: &HashMap<String, Usage>) {
    let numbers: HashMap<String, &Usage> = accounts.iter().filter_map(|a| Some((identity(a), usage.get(&a.name).filter(|u| !u.meters.is_empty())?))).collect();
    // All a failure costs is a launch that starts without numbers, as one always did.
    let _ = crate::store::save(path, &numbers);
}

/// The numbers `keep` left for these accounts that are recent enough to show, by account name.
pub fn kept(accounts: &[AccountCfg], now: i64) -> HashMap<String, Usage> {
    kept_in(&kept_file(), accounts, now)
}

fn kept_in(path: &Path, accounts: &[AccountCfg], now: i64) -> HashMap<String, Usage> {
    let mut numbers: HashMap<String, Usage> = crate::store::read_or_default(path);
    let recent = |u: &Usage| u.as_of.is_some_and(|at| now - at < KEPT_FOR_MS);
    accounts.iter().filter_map(|a| Some((a.name.clone(), Usage { account: a.name.clone(), ..numbers.remove(&identity(a)).filter(recent)? }))).collect()
}

pub fn loading(account: &AccountCfg) -> Usage {
    Usage {
        account: account.name.clone(),
        harness: Harness::from_config(&account.harness),
        plan: None,
        meters: Vec::new(),
        as_of: None,
        error: None,
        needs_sign_in: false,
        loading: true,
        no_limits: false,
        preferred: false,
        rate_limited: false,
        extra_usable: None,
        signed_in_as: None,
    }
}

/// An account whose harness reports no limits, with why in words.
pub fn none(account: &AccountCfg, note: &str) -> Usage {
    Usage { loading: false, error: Some(note.to_string()), no_limits: true, ..loading(account) }
}

pub(crate) fn severity(word: Option<&str>, percent: f64) -> Severity {
    match word {
        Some("critical") => Severity::Critical,
        Some("warning") => Severity::Warning,
        Some(_) => Severity::Normal,
        None if percent >= 90.0 => Severity::Critical,
        None if percent >= 75.0 => Severity::Warning,
        None => Severity::Normal,
    }
}

pub(crate) fn title(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// Where the account stands, for discovery and sign-in checks (`detect.rs`). Skips reading Chrome
/// preferences so discovery never repeatedly scans browser profiles just to check sign-in state;
/// callers that display Chrome readiness use [`describe_all`] or [`describe_with`].
pub fn describe(a: &AccountCfg) -> AccountInfo {
    describe_with(a, &crate::util::home(), None)
}

/// Describes every account in `accounts` sharing one local Chrome snapshot (`chrome::Env::read`),
/// for `codealong accounts`, snapshots, and Settings › Accounts.
pub fn describe_all(accounts: &[AccountCfg]) -> Vec<AccountInfo> {
    let home = crate::util::home();
    let env = crate::chrome::Env::read();
    accounts.iter().map(|a| describe_with(a, &home, Some(&env))).collect()
}

#[cfg(test)]
pub(crate) fn describe_in(a: &AccountCfg, home: &Path) -> AccountInfo {
    describe_with(a, home, None)
}

pub(crate) fn describe_with(a: &AccountCfg, home: &Path, chrome_env: Option<&crate::chrome::Env>) -> AccountInfo {
    let dir = crate::util::expand_in(&a.home, home);
    let harness = crate::harness::of(a);
    let (mut signed_in, email) = harness.map_or((false, None), |h| h.signed_in(&dir));
    let mut sign_in_note = harness.and_then(|h| h.sign_in_note(&dir));
    let missing_cli = harness.and_then(|h| h.missing_cli(a, home)).map(str::to_string);
    if missing_cli.is_none() {
        if let Some(why) = harness.and_then(|h| h.cli_unavailable(a, home)) {
            signed_in = false;
            sign_in_note = Some(why);
        }
    }
    let chrome_status = chrome_env.and_then(|env| harness.and_then(|h| h.chrome_status(a, home, env)));
    let native_effort = harness.and_then(|h| h.default_effort(a));
    let settings_path = harness.and_then(|h| h.settings_path(a)).map(|p| {
        let shown = if p.exists() {
            p
        } else if let Some(parent) = p.parent().filter(|d| d.is_dir()) {
            parent.to_path_buf()
        } else {
            p
        };
        crate::util::tilde_in(&shown, home)
    });
    AccountInfo {
        name: a.name.clone(),
        harness: a.harness.clone(),
        home: a.home.clone(),
        command: a.command.clone(),
        start: a.canonical_start(),
        start_places: harness.and_then(|h| h.places(a, home).ok()),
        acp: a.acp.clone(),
        monthly: a.monthly,
        per_token: a.per_token,
        usage_cap: a.usage_cap,
        disabled: a.disabled,
        chrome_profile: a.chrome_profile.clone(),
        effort: a.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(str::to_string),
        native_effort,
        settings_path,
        chrome_status,
        makes_pages: harness.is_some_and(|h| !h.artifact_needles().is_empty()),
        copies_settings: harness.is_some_and(|h| h.copies_settings()),
        folder_exists: dir.is_dir(),
        signed_in,
        email,
        sign_in_note,
        missing_cli,
    }
}

/// Puts who each account is signed in as, as the engine last read it (`signin::SignInPoll`), on
/// its usage, which goes to your other devices: there it tells the same subscription from another,
/// whatever each machine calls it. Preserves a `signed_in_as` that `Adapter::read_usage` already
/// tied to the accepted credential (Cursor, Antigravity) so a stale sign-in poll never replaces
/// the identity that produced a fresh usage reading.
pub fn with_sign_ins(usage: &mut [Usage], sign_ins: &[crate::signin::SignIn]) {
    for u in usage {
        if u.signed_in_as.is_some() {
            continue;
        }
        if let Some(who) = sign_ins.iter().find(|s| s.account == u.account).and_then(crate::signin::SignIn::signed_in_as) {
            u.signed_in_as = Some(who);
        }
    }
}

/// The command that signs an account in, typed into a new terminal window.
pub fn sign_in_command(a: &AccountCfg) -> String {
    crate::harness::of(a).map_or_else(|| a.command().to_string(), |h| h.sign_in_command(a))
}

/// Reads the usage of every account whose harness keeps it somewhere slow to ask
/// (`Adapter::polls_usage`), one after another, but those turned off. For the snapshot and the
/// engine's background fetch.
pub fn read_all(accounts: &[AccountCfg]) -> Vec<Usage> {
    let now = now_ms();
    accounts.iter().filter(|a| !a.disabled).filter_map(|a| crate::harness::of(a).filter(|h| h.polls_usage(a)).map(|h| h.read_usage(a, now))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Meter;

    const NOW: i64 = 1_800_000_000_000;

    fn read(account: &str, as_of: i64, percent: f64) -> Usage {
        let meter = Meter { key: "week".into(), label: "Week".into(), window: "Weekly, all models".into(), percent, resets_at: None, severity: Severity::Normal, model: None };
        Usage { account: account.into(), harness: Harness::Claude, plan: None, meters: vec![meter], as_of: Some(as_of), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }
    }

    fn account(name: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn each_account_says_who_it_is_signed_in_as_where_its_files_say() {
        let signed = |account: &str, email: Option<&str>| crate::signin::SignIn { account: account.into(), email: email.map(String::from), organization: email.map(|_| "org-1".into()), ..Default::default() };
        let from_usage = Usage {
            signed_in_as: Some(crate::model::SignedInAs { email: Some("cursor@example.com".into()), ..Default::default() }),
            ..read("cursor", NOW, 10.0)
        };
        let switched = Usage {
            signed_in_as: Some(crate::model::SignedInAs { email: Some("new@example.com".into()), ..Default::default() }),
            ..read("antigravity", NOW, 20.0)
        };
        let mut usage = vec![read("work", NOW, 10.0), read("unknown", NOW, 10.0), read("unread", NOW, 10.0), from_usage, switched];
        with_sign_ins(&mut usage, &[signed("work", Some("ada@example.com")), signed("unknown", None), signed("antigravity", Some("old@example.com"))]);
        let who = usage[0].signed_in_as.as_ref().expect("its files say");
        assert_eq!((who.email.as_deref(), who.organization.as_deref()), (Some("ada@example.com"), Some("org-1")));
        assert_eq!(usage[1].signed_in_as, None, "a sign-in that says no one is no one");
        assert_eq!(usage[2].signed_in_as, None, "one not read yet");
        assert_eq!(usage[3].signed_in_as.as_ref().and_then(|w| w.email.as_deref()), Some("cursor@example.com"), "keeps signed_in_as tied to the accepted usage credential");
        assert_eq!(
            usage[4].signed_in_as.as_ref().and_then(|w| w.email.as_deref()),
            Some("new@example.com"),
            "fresh usage identity wins over an older conflicting sign-in poll entry for the same account"
        );
    }

    #[test]
    fn a_relaunch_gets_the_numbers_of_the_last_hour_and_no_older() {
        let file = crate::store::test_dir("usage-kept").join("usage.json");
        let accounts = ["recent", "old", "unread", "signed-out"].map(account);
        assert!(kept_in(&file, &accounts, NOW).is_empty(), "a first launch has none");

        let mut usage = HashMap::new();
        usage.insert("recent".to_string(), read("recent", NOW - 5 * 60_000, 16.0));
        usage.insert("old".to_string(), read("old", NOW - KEPT_FOR_MS, 3.0));
        usage.insert("unread".to_string(), Usage { as_of: None, ..read("unread", 0, 1.0) });
        // One with no numbers has nothing to keep: signed out, say.
        usage.insert("signed-out".to_string(), Usage { meters: Vec::new(), needs_sign_in: true, ..read("signed-out", NOW, 0.0) });
        keep_in(&file, &accounts, &usage);

        let back = kept_in(&file, &accounts, NOW);
        assert_eq!(back.keys().collect::<Vec<_>>(), ["recent"]);
        assert_eq!(back["recent"], usage["recent"]);

        std::fs::write(&file, "not what this build wrote").unwrap();
        assert!(kept_in(&file, &accounts, NOW).is_empty(), "only a cache: it starts over");
    }

    #[test]
    fn numbers_stay_with_the_account_they_were_read_for() {
        let file = crate::store::test_dir("usage-kept-identity").join("usage.json");
        let usage = HashMap::from([("claude".to_string(), read("claude", NOW, 16.0)), ("gone".to_string(), read("gone", NOW, 3.0))]);
        keep_in(&file, &[account("claude")], &usage);

        let renamed = AccountCfg { name: "work".into(), ..account("claude") };
        let back = kept_in(&file, &[renamed], NOW);
        assert_eq!(back["work"].account, "work", "the same folder under another name is the same account");
        assert_eq!(back["work"].meters, usage["claude"].meters);

        let moved = AccountCfg { home: "~/.elsewhere".into(), ..account("claude") };
        assert!(kept_in(&file, &[moved], NOW).is_empty(), "the same name on another folder isn't");
        assert!(kept_in(&file, &[account("gone")], NOW).is_empty(), "one config.toml no longer lists isn't kept");
    }

    #[test]
    fn describe_normalizes_account_start_place() {
        // Use a temporary home and a non-discovered harness so `describe_in` never touches the
        // developer's `~/.claude`, PATH/login-shell probes, or macOS login keychain.
        let home = crate::store::test_dir("usage-describe-start");
        let base = AccountCfg {
            harness: "test".into(),
            home: home.join("acct").to_string_lossy().into_owned(),
            ..account("test")
        };
        let padded = AccountCfg { start: Some(" terminal ".into()), ..base.clone() };
        assert_eq!(describe_in(&padded, &home).start.as_deref(), Some("terminal"));
        let bogus = AccountCfg { start: Some("nowhere".into()), ..base };
        assert_eq!(describe_in(&bogus, &home).start.as_deref(), Some("nowhere"));

        // Non-macOS default home (e.g. `/home/me/.codex`) still receives `codex-app` in `start_places`.
        let linux_home = Path::new("/home/me");
        let linux_codex = AccountCfg {
            name: "codex".into(),
            harness: "codex".into(),
            home: "/home/me/.codex".into(),
            start: Some("codex-app".into()),
            ..account("codex")
        };
        let info = describe_in(&linux_codex, linux_home);
        assert_eq!(info.start.as_deref(), Some("codex-app"));
        assert!(
            info.start_places.as_deref().is_some_and(|p| p.contains(&codealong_peer::api::Place::CodexApp)),
            "linux default codex home must include CodexApp: {:?}",
            info.start_places
        );
    }

    #[test]
    fn describe_reports_effort_native_effort_and_settings_path() {
        let home = crate::store::test_dir("usage-describe-effort");
        let claude_dir = home.join(".claude-test");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(claude_dir.join("settings.json"), r#"{"effortLevel":"xhigh"}"#).unwrap();
        let a = AccountCfg {
            name: "claude-test".into(),
            harness: "claude".into(),
            home: claude_dir.to_string_lossy().into_owned(),
            effort: Some("max".into()),
            ..account("claude-test")
        };
        let info = describe_in(&a, &home);
        assert_eq!(info.effort.as_deref(), Some("max"));
        assert_eq!(info.native_effort.as_deref(), Some("xhigh"));
        assert_eq!(info.settings_path.as_deref(), Some("~/.claude-test/settings.json"));

        // When settings.json does not exist yet but the folder does, settings_path falls back to the folder.
        let empty_dir = home.join(".claude-empty");
        std::fs::create_dir_all(&empty_dir).unwrap();
        let b = AccountCfg {
            name: "claude-empty".into(),
            harness: "claude".into(),
            home: empty_dir.to_string_lossy().into_owned(),
            ..account("claude-empty")
        };
        let empty_info = describe_in(&b, &home);
        assert_eq!(empty_info.native_effort, None);
        assert_eq!(empty_info.settings_path.as_deref(), Some("~/.claude-empty"));
    }
}
