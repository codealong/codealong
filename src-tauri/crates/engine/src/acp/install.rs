//! Managed npm adapter packages for ACP (`codealong install` and launch-time refresh):
//! `claude-agent-acp` and `codex-acp` live under `<support dir>/acp` at versions pinned to this
//! build, with npm `overrides` where an adapter's own dependency lags what the provider accepts.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::config::{self, AccountCfg};
use crate::model::Harness;
use crate::store;
use crate::util::sh_quote;

/// The adapter packages `codealong install` puts in `<support dir>/acp`, at versions checked
/// against Codealong.
pub const PACKAGES: [(&str, &str); 2] = [("@agentclientprotocol/claude-agent-acp", "0.114.0"), ("@agentclientprotocol/codex-acp", "1.13.1")];

/// Packages the adapters run, at versions Codealong picks over the ones the adapters ask for:
/// npm's `overrides` in the folder's package.json, so the folder holds one copy of each. codex-acp
/// 1.13.1 asks for Codex 0.156.1, which OpenAI's server doesn't offer its newer models to: the
/// list it fetches leaves out GPT-6.2-Astra and GPT-6.2-Sol, and a turn asking for one is refused
/// as "not supported when using Codex with a ChatGPT account" (2026-11-17). 1.13.1 runs 0.169.0's
/// app-server, a turn on `gpt-6.2-astra` with a command in it included (checked 2026-11-17).
pub const OVERRIDES: [(&str, &str); 1] = [("@openai/codex", "0.169.0")];

/// How long npm may take to install the adapters: under a minute on a good connection, and
/// it's stopped rather than left to hold `codealong install` for good on a bad one.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// How long `agent()` waits before retrying a failed inline `install_adapters()` attempt, so a
/// transient network outage or npm timeout doesn't stall every subsequent turn for 5 minutes.
const INSTALL_FAIL_BACKOFF: Duration = Duration::from_secs(10 * 60);

/// Written while npm installs the adapters, and read while an account's process starts from
/// them (`super::agent`) until it has answered, so neither happens in a folder npm is writing.
pub(super) static INSTALLING: RwLock<()> = RwLock::new(());

/// Timestamp of the last failed `install_adapters()` call, cleared once an install succeeds.
static LAST_INSTALL_FAIL: Mutex<Option<Instant>> = Mutex::new(None);

/// Where `codealong install` puts the adapter packages.
pub fn install_dir() -> PathBuf {
    config::support_dir().join("acp")
}

#[cfg(test)]
thread_local! {
    /// Whether a test's adapters are installed: they are, so what's offered doesn't hang on what
    /// this machine has, unless a test says they aren't.
    pub(crate) static TEST_INSTALLED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

fn installed_bin(name: &str) -> Option<PathBuf> {
    let p = install_dir().join("node_modules/.bin").join(name);
    #[cfg(test)]
    return TEST_INSTALLED.with(|i| i.get()).then_some(p);
    #[cfg(not(test))]
    p.exists().then_some(p)
}

/// How an account's adapter starts: a program and its arguments, and what goes in its
/// environment. None when there's no adapter for it, with why.
pub fn adapter_command(a: &AccountCfg) -> std::result::Result<(String, Vec<(String, String)>), String> {
    if let Some(cmd) = a.acp.as_deref().filter(|c| !c.trim().is_empty()) {
        return Ok((cmd.to_string(), Vec::new()));
    }
    crate::harness::of(a).ok_or_else(|| format!("{} has no Agent Client Protocol adapter.", a.harness))?.acp_command(a)
}

/// An adapter package's program, quoted for the shell, or what to run to install it.
pub(crate) fn package_program(bin: &str, h: Harness) -> std::result::Result<String, String> {
    installed_bin(bin).map(|p| sh_quote(&p.to_string_lossy())).ok_or_else(|| format!("Run `codealong install` to add the adapter that lets Codealong run {} sessions itself.", h.word()))
}

/// Whether the target managed packages are actually installed on disk, so retiring a
/// `packages`-stale adapter will launch the new version rather than looping on the old one.
pub(super) fn packages_ready() -> bool {
    crate::os::in_tests() || packages_current(&install_dir())
}

/// Whether enough time has passed since the last failed install for `agent()` to attempt an
/// inline upgrade before launching a managed adapter.
pub(super) fn install_retry_due() -> bool {
    LAST_INSTALL_FAIL.lock().unwrap_or_else(|e| e.into_inner()).is_none_or(|at| at.elapsed() >= INSTALL_FAIL_BACKOFF)
}

pub(super) fn note_install_result(ok: bool) {
    *LAST_INSTALL_FAIL.lock().unwrap_or_else(|e| e.into_inner()) = (!ok).then(Instant::now);
}
/// Whether the adapter packages in `dir`, and the ones they run that Codealong overrides, are
/// the versions Codealong expects.
pub(super) fn packages_current(dir: &Path) -> bool {
    PACKAGES.iter().chain(&OVERRIDES).all(|(name, version)| installed_version(dir, name).as_deref() == Some(*version))
}

fn installed_version(dir: &Path, name: &str) -> Option<String> {
    std::fs::read(dir.join("node_modules").join(name).join("package.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("version").and_then(Value::as_str).map(String::from))
}

/// Version stamp of the managed npm adapter packages and overrides expected by this build.
pub(super) fn package_stamp() -> String {
    PACKAGES.iter().chain(&OVERRIDES).map(|(n, v)| format!("{n}@{v}")).collect::<Vec<_>>().join(",")
}

/// Version stamp of the managed npm adapter packages and overrides actually installed in `dir`, so
/// an adapter started when an upgrade couldn't install yet stays marked stale against `package_stamp`.
pub(super) fn installed_package_stamp(dir: &Path) -> String {
    PACKAGES
        .iter()
        .chain(&OVERRIDES)
        .map(|(n, _)| format!("{n}@{}", installed_version(dir, n).unwrap_or_else(|| "missing".into())))
        .collect::<Vec<_>>()
        .join(",")
}

/// Whether `a`'s sessions in Codealong would run on one of the adapter packages, installed or
/// not: it has no `acp` of its own, its harness offers Codealong as a place, and the command
/// it would run is one `install_dir` holds, or can't be made until it does.
pub(super) fn runs_a_package(a: &AccountCfg) -> bool {
    let offers = crate::harness::of(a).and_then(|h| h.places(a, &crate::util::home()).ok()).is_some_and(|ps| ps.contains(&crate::start::Place::Codealong));
    let dir = install_dir().to_string_lossy().into_owned();
    a.acp.is_none() && offers && adapter_command(a).map_or(true, |(command, _)| command.contains(&dir))
}

/// At launch: the adapter packages are installed, or brought to the versions this build
/// expects, when an account runs its sessions in Codealong on one of them. Without that, In
/// Codealong isn't offered (`start::places_of`), and a phone's starts, which go there first,
/// would go elsewhere until someone ran `codealong install` at the Mac. Without npm, nothing
/// is installed and that's only logged: In Codealong stays off for accounts that need it.
pub fn refresh_adapters() {
    // A first run's accounts are found after launch: until then there are none.
    let start = std::time::Instant::now();
    while !config::read_by_the_app() && start.elapsed() < crate::setup::FIRST_RUN_WAIT {
        std::thread::sleep(Duration::from_millis(100));
    }
    let Ok(cfg) = config::current() else { return };
    if packages_current(&install_dir()) || !cfg.accounts.iter().any(|a| !a.disabled && runs_a_package(a)) {
        return;
    }
    match install_adapters() {
        Ok(done) => eprintln!("{done}"),
        Err(e) => eprintln!("Couldn't install the ACP adapters: {e:#}"),
    }
}

/// Installs the adapter packages with npm, or brings them to the versions Codealong expects.
/// Says what it did.
pub fn install_adapters() -> Result<String> {
    let result = {
        let _installing = INSTALLING.write().unwrap_or_else(|e| e.into_inner());
        let dir = install_dir();
        // `codealong install` may be running npm here too, in its own process.
        let _one = store::lock(&dir.join("install"))?;
        let manifest_path = dir.join("package.json");
        let was = store::text(&manifest_path)?;
        let wanted = manifest(&manifest_path, was.as_deref())?;
        if was.as_deref() != Some(wanted.as_str()) {
            store::write(&manifest_path, wanted)?;
        }
        if packages_current(&dir) {
            Ok(format!("ACP adapters: up to date in {}", crate::util::tilde(&dir)))
        } else {
            let specs: Vec<String> = PACKAGES.iter().map(|(n, v)| format!("{n}@{v}")).collect();
            let mut args = vec!["install", "--no-fund", "--no-audit", "--save-exact"];
            args.extend(specs.iter().map(String::as_str));
            run_npm("npm", &args, &dir, INSTALL_TIMEOUT).and_then(|out| {
                if !out.ok {
                    bail!("npm couldn't install the adapters: {}", out.err.lines().last().unwrap_or(""));
                }
                Ok(format!("ACP adapters: {} in {}", specs.join(", "), crate::util::tilde(&dir)))
            })
        }
    };
    note_install_result(result.is_ok());
    if result.is_ok() {
        super::retire_all_stale();
    }
    result
}

/// The adapters' package.json with `OVERRIDES` in it: `text` with them, or a new one where
/// there's none. npm keeps what it adds (the dependencies) and leaves `overrides` as written. One
/// that doesn't read as JSON is an error, and isn't written over.
fn manifest(path: &Path, text: Option<&str>) -> Result<String> {
    let mut m: serde_json::Map<String, Value> = match text {
        Some(t) => store::parse(path, "a package manifest", t)?,
        None => serde_json::Map::from_iter([("name".to_string(), json!("codealong-acp")), ("private".to_string(), json!(true))]),
    };
    let Some(overrides) = m.entry("overrides").or_insert_with(|| json!({})).as_object_mut() else {
        bail!("{}'s overrides isn't an object. Codealong won't change it until it is.", path.display());
    };
    for (name, version) in OVERRIDES {
        overrides.insert(name.to_string(), json!(version));
    }
    Ok(serde_json::to_string_pretty(&m)? + "\n")
}

/// Runs npm in the adapters' folder for at most `timeout`, like every other program the engine
/// runs and waits for.
fn run_npm(npm: &str, args: &[&str], dir: &Path, timeout: Duration) -> Result<crate::procs::Output> {
    let started = std::time::Instant::now();
    match crate::procs::run_output(npm, args, Some(dir), timeout) {
        Ok(out) => Ok(out),
        // `run_output` fails when the program doesn't start and when its time runs out, and
        // only the second takes this long.
        Err(_) if started.elapsed() >= timeout => bail!("npm timed out after {} minutes installing the adapters. Check the connection and try again.", timeout.as_secs() / 60),
        Err(e) => Err(e.context("npm isn't installed: the adapters are Node packages. Install Node (brew install node) and try again.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_install_that_hangs_is_stopped_and_says_so() {
        let dir = store::test_dir("acp-npm");
        let failed = |npm: &str, args: &[&str], timeout: Duration| run_npm(npm, args, &dir, timeout).err().expect("it fails").to_string();
        let e = failed(&crate::procs::posix_tool("sleep"), &["30"], Duration::from_millis(300));
        assert!(e.starts_with("npm timed out after "), "{e}");
        // No npm at all still says what to install.
        let e = failed("/nowhere/npm", &["install"], Duration::from_secs(5));
        assert!(e.starts_with("npm isn't installed: the adapters are Node packages."), "{e}");
        // And one that ran is read as before, whatever it exited with.
        let Ok(out) = run_npm(&crate::procs::posix_tool("sh"), &["-c", "echo 'npm ERR! 404' >&2; exit 1"], &dir, Duration::from_secs(5)) else { panic!("it ran") };
        assert_eq!((out.ok, out.err.lines().last()), (false, Some("npm ERR! 404")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_manifest_overrides_what_the_adapters_run() {
        let path = Path::new("/support/acp/package.json");
        let read = |text: Option<&str>| serde_json::from_str::<Value>(&manifest(path, text).unwrap()).unwrap();
        // A new folder's, before npm has added anything.
        assert_eq!(read(None), json!({ "name": "codealong-acp", "private": true, "overrides": { "@openai/codex": OVERRIDES[0].1 } }));
        // One npm wrote before there were overrides keeps its dependencies; one with an older
        // override, or another's, gets this build's and keeps the other.
        let installed = r#"{"name":"codealong-acp","private":true,"dependencies":{"@agentclientprotocol/codex-acp":"1.13.1"},"overrides":{"@openai/codex":"0.156.1","left-pad":"1.3.0"}}"#;
        assert_eq!(read(Some(installed))["dependencies"], json!({ "@agentclientprotocol/codex-acp": "1.13.1" }));
        assert_eq!(read(Some(installed))["overrides"], json!({ "@openai/codex": OVERRIDES[0].1, "left-pad": "1.3.0" }));
        // Written once, it's left alone: install_adapters writes only what changed.
        let once = manifest(path, None).unwrap();
        assert_eq!(manifest(path, Some(&once)).unwrap(), once);
        // One that doesn't read, or whose overrides isn't a map, is an error and stays as it is.
        assert!(manifest(path, Some("{not json")).unwrap_err().to_string().contains("doesn't read as a package manifest"));
        assert!(manifest(path, Some(r#"{"overrides":[]}"#)).unwrap_err().to_string().contains("overrides isn't an object"));
    }

    #[test]
    fn an_adapter_running_an_older_codex_is_out_of_date() {
        let dir = store::test_dir("acp-current");
        let put = |name: &str, version: &str| {
            let at = dir.join("node_modules").join(name);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("package.json"), json!({ "name": name, "version": version }).to_string()).unwrap();
        };
        for (name, version) in PACKAGES {
            put(name, version);
        }
        // The adapters at their versions, running the Codex codex-acp asks for.
        put("@openai/codex", "0.156.1");
        assert!(!packages_current(&dir));
        assert_ne!(installed_package_stamp(&dir), package_stamp());
        assert!(installed_package_stamp(&dir).contains("@openai/codex@0.156.1"));
        put("@openai/codex", OVERRIDES[0].1);
        assert!(packages_current(&dir));
        assert_eq!(installed_package_stamp(&dir), package_stamp());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_install_backs_off_inline_retries_until_success() {
        note_install_result(true);
        assert!(install_retry_due());
        note_install_result(false);
        assert!(!install_retry_due(), "a recent failure must back off inline install retries");
        note_install_result(true);
        assert!(install_retry_due());
    }
}
