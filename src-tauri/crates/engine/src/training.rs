//! Whether each account's provider may train its models on what the account sends, and its local
//! privacy settings (error reporting, feedback, telemetry, sharing, update checks), and fixing
//! them. Where each setting is kept and how it's changed is each harness's own
//! (`Adapter::training`, `Adapter::stop_training`, `Adapter::local_privacy`,
//! `Adapter::fix_local_privacy`). The engine polls cloud settings (`TrainingPoll`) and local
//! config + login-shell settings (`LocalPrivacyPoll`) off its thread, composes them purely in
//! memory on publish, and updates both immediately when Codealong fixes an account.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::SystemTime;

use anyhow::{anyhow, Result};
use crate::config::{AccountCfg, Config, PrivacyLevel};
pub use codealong_model::training::{PrivacyCheck, State, Training};

/// Pre-fetched login-shell environment variables shared across one local-privacy read pass.
pub type ShellEnv = HashMap<String, String>;

/// Cached local privacy checks for one account (read off the engine thread via `LocalPrivacyPoll`).
#[derive(Clone, PartialEq, Debug)]
pub struct LocalPrivacy {
    pub account: String,
    pub checks: Vec<PrivacyCheck>,
}

impl crate::accountpoll::Reading for LocalPrivacy {
    fn account(&self) -> &str {
        &self.account
    }

    fn keeping(&self, _prev: &Self) -> Option<Self> {
        None
    }
}

/// Every account's last local-privacy reading, refreshed off the engine thread at launch, on the
/// hour, on refresh, on sign-in, and whenever a watched local config file changes on disk.
pub type LocalPrivacyPoll = crate::accountpoll::AccountPoll<LocalPrivacy>;

/// Reads one account's cloud training setting where its harness keeps it. It can take seconds.
pub fn read(account: &AccountCfg) -> Training {
    match crate::harness::of(account) {
        Some(h) => h.training(account),
        None => Training::unknown(account, "Codealong doesn't know this account's harness."),
    }
}

/// Reads every account's cloud training setting but those turned off, one after another: for the
/// engine's background read.
pub fn read_all(accounts: &[AccountCfg]) -> Vec<Training> {
    accounts.iter().filter(|a| !a.disabled).map(read).collect()
}

/// Collects every login-shell variable name inspected by `accounts`' harnesses and fetches them in
/// a single login-shell call.
pub fn read_shell_env(accounts: &[AccountCfg]) -> ShellEnv {
    let mut names: Vec<&'static str> = Vec::new();
    for a in accounts.iter().filter(|a| !a.disabled) {
        let Some(h) = crate::harness::of(a) else { continue };
        for &var in h.privacy_env_vars() {
            if !names.contains(&var) {
                names.push(var);
            }
        }
    }
    crate::procs::login_vars(&names)
}

/// Reads local privacy settings for all enabled `accounts`, sharing one batched login-shell read.
pub fn read_local_all(accounts: &[AccountCfg]) -> Vec<LocalPrivacy> {
    let shell = read_shell_env(accounts);
    accounts
        .iter()
        .filter(|a| !a.disabled)
        .map(|a| {
            let checks = crate::harness::of(a).map(|h| h.local_privacy(a, &shell)).unwrap_or_default();
            LocalPrivacy { account: a.name.clone(), checks }
        })
        .collect()
}

/// Reads local privacy settings for one account (used right after a fix or turn-off).
pub fn read_local_one(account: &AccountCfg) -> Vec<PrivacyCheck> {
    let shell = read_shell_env(std::slice::from_ref(account));
    crate::harness::of(account).map(|h| h.local_privacy(account, &shell)).unwrap_or_default()
}

/// Purely in-memory composition of `cloud` with pre-read `local` checks and the account's
/// effective privacy level from `cfg`. Never touches disk or spawns shells.
pub fn compose_with_local(mut cloud: Training, account: &AccountCfg, cfg: &Config, local: Vec<PrivacyCheck>) -> Training {
    let level = crate::boundary::privacy_of(cfg, &account.name);
    let boundary = crate::boundary::privacy_from(cfg, &account.name);
    let label = crate::harness::of(account).map(|h| h.training_label()).unwrap_or("Model training");
    let mut primary = PrivacyCheck::new("training", label, PrivacyLevel::NoTraining, cloud.state, cloud.note.clone());
    if cloud.can_stop {
        primary = primary.fixable();
    }
    if let Some(url) = &cloud.url {
        primary = primary.at(url.clone());
    }
    let mut checks = Vec::with_capacity(1 + local.len());
    checks.push(primary);
    checks.extend(local);
    cloud.level = level;
    cloud.boundary = boundary;
    cloud.checks = checks;
    cloud
}

/// Purely in-memory composition of every enabled account's cached cloud reading (or placeholder
/// until the first cloud poll finishes) with its cached local checks and effective privacy level.
pub fn compose_all(cloud_readings: &[Training], local_readings: &[LocalPrivacy], cfg: &Config) -> Vec<Training> {
    cfg.accounts
        .iter()
        .filter(|a| !a.disabled)
        .map(|a| {
            let cloud = cloud_readings
                .iter()
                .find(|t| t.account == a.name)
                .cloned()
                .unwrap_or_else(|| Training::unknown(a, "Checking provider settings…"));
            let local = local_readings.iter().find(|l| l.account == a.name).map(|l| l.checks.clone()).unwrap_or_default();
            compose_with_local(cloud, a, cfg, local)
        })
        .collect()
}

/// Reads every enabled account's cloud and local settings and composes them (for snapshots).
pub fn read_all_composed(cfg: &Config) -> Vec<Training> {
    let cloud = read_all(&cfg.accounts);
    let local = read_local_all(&cfg.accounts);
    compose_all(&cloud, &local, cfg)
}

/// Turns training off for an account, then reads it again to see that it took.
pub fn stop(account: &AccountCfg) -> Result<Training> {
    let h = crate::harness::of(account).ok_or_else(|| anyhow!("Codealong doesn't know {}'s harness.", account.name))?;
    h.stop_training(account)?;
    Ok(h.training(account))
}

/// Result of `fix`: always carries any fresh cloud reading and re-read local checks even when one
/// of the two steps failed, so callers can update the board immediately before reporting `errors`.
pub struct FixOutcome {
    pub updated_cloud: Option<Training>,
    pub local_checks: Vec<PrivacyCheck>,
    pub composed: Training,
    pub errors: Vec<String>,
}

/// Fixes every fixable privacy setting required by `account`'s effective privacy level in `cfg`:
/// runs cloud turn-off (when on/unset and fixable, reusing `cached_cloud` when freshly `Off`) and
/// local harness fixes independently so a failure in one step never skips or hides the other's
/// work.
pub fn fix(account: &AccountCfg, cfg: &Config, cached_cloud: Option<&Training>) -> Result<FixOutcome> {
    let h = crate::harness::of(account).ok_or_else(|| anyhow!("Codealong doesn't know {}'s harness.", account.name))?;
    Ok(fix_with(
        account,
        cfg,
        cached_cloud,
        || h.training(account),
        || h.stop_training(account),
        |lvl| h.fix_local_privacy(account, lvl),
        || read_local_one(account),
    ))
}

fn fix_with(
    account: &AccountCfg,
    cfg: &Config,
    cached_cloud: Option<&Training>,
    mut read_cloud: impl FnMut() -> Training,
    mut stop_cloud: impl FnMut() -> Result<()>,
    mut fix_local: impl FnMut(PrivacyLevel) -> Result<()>,
    mut read_local: impl FnMut() -> Vec<PrivacyCheck>,
) -> FixOutcome {
    let level = crate::boundary::privacy_of(cfg, &account.name);
    let mut updated_cloud: Option<Training> = None;
    let mut errors: Vec<String> = Vec::new();
    let mut stop_unverified = false;

    let mut cloud = match cached_cloud {
        Some(c) if c.state == State::Off && c.stale.is_none() => c.clone(),
        Some(c) if matches!(c.state, State::On | State::Unset) => c.clone(),
        _ if level != PrivacyLevel::Off => {
            let fresh = read_cloud();
            updated_cloud = Some(fresh.clone());
            fresh
        }
        Some(c) => c.clone(),
        None => Training::unknown(account, "Checking provider settings…"),
    };

    if level != PrivacyLevel::Off && cloud.can_stop && matches!(cloud.state, State::On | State::Unset) {
        match stop_cloud() {
            Ok(()) => {
                cloud = read_cloud();
                stop_unverified = cloud.state == State::Unknown;
                updated_cloud = Some(cloud.clone());
            }
            Err(e) => errors.push(format!("Cloud training: {e:#}")),
        }
    }

    if level != PrivacyLevel::Off {
        if let Err(e) = fix_local(level) {
            errors.push(format!("Local privacy settings: {e:#}"));
        }
    }

    let local_checks = read_local();
    let mut composed = compose_with_local(cloud, account, cfg, local_checks.clone());
    composed.stop_unverified = stop_unverified;
    FixOutcome { updated_cloud, local_checks, composed, errors }
}

/// Lightweight per-account metadata stamp over local privacy config files so the engine detects
/// hand-edits on disk without re-reading file contents on every tick.
pub type LocalStamp = BTreeMap<String, Vec<(PathBuf, Option<(SystemTime, u64)>)>>;

pub fn local_stamp(accounts: &[AccountCfg]) -> LocalStamp {
    let mut out = BTreeMap::new();
    for a in accounts.iter().filter(|a| !a.disabled) {
        let Some(h) = crate::harness::of(a) else { continue };
        let entries = h
            .privacy_paths(a)
            .into_iter()
            .map(|path| {
                let meta = std::fs::metadata(&path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
                (path, meta)
            })
            .collect();
        out.insert(a.name.clone(), entries);
    }
    out
}

impl crate::accountpoll::Reading for Training {
    fn account(&self) -> &str {
        &self.account
    }

    fn keeping(&self, prev: &Training) -> Option<Training> {
        (self.state == State::Unknown && prev.state != State::Unknown).then(|| Training { stale: Some(self.note.clone()), ..prev.clone() })
    }
}

/// Every account's last cloud-training reading, and when to read them again: the engine's.
pub type TrainingPoll = crate::accountpoll::AccountPoll<Training>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accountpoll::{identity, AGAIN_AFTER, EVERY};
    use anyhow::Context as _;
    use std::time::{Duration, Instant};

    fn account(name: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn reading(name: &str, state: State) -> Training {
        Training { account: name.into(), state, note: String::new(), can_stop: false, url: None, as_of: Some(1), stale: None, level: PrivacyLevel::default(), boundary: None, checks: Vec::new(), stop_unverified: false }
    }

    /// An account turned off isn't asked, by the engine's poll or by the snapshot.
    #[test]
    fn an_account_turned_off_is_never_asked() {
        let off = AccountCfg { disabled: true, ..account("claude") };
        assert!(read_all(std::slice::from_ref(&off)).is_empty());
        assert!(TrainingPoll::default().due(&[off], Instant::now()).is_empty());
    }

    #[test]
    fn every_account_is_read_at_first_then_hourly_and_a_new_one_at_once() {
        let mut poll = TrainingPoll::default();
        let accounts = vec![account("claude"), account("codex")];
        let t0 = Instant::now();
        let names = |asks: Vec<AccountCfg>| asks.into_iter().map(|a| a.name).collect::<Vec<_>>();
        assert_eq!(names(poll.due(&accounts, t0)), ["claude", "codex"]);
        assert!(poll.due(&accounts, t0).is_empty(), "nothing while a read is out");
        assert!(poll.on_read(Some(vec![reading("claude", State::On), reading("codex", State::Off)])));
        assert!(poll.due(&accounts, t0 + Duration::from_secs(60)).is_empty());
        let more = vec![account("claude"), account("codex"), account("claude2")];
        assert_eq!(names(poll.due(&more, t0 + Duration::from_secs(60))), ["claude2"], "an account just added");
        poll.on_read(None);
        assert_eq!(names(poll.due(&accounts, t0 + EVERY)), ["claude", "codex"]);
    }

    #[test]
    fn a_refresh_reads_again_but_not_twice_in_a_minute() {
        let mut poll = TrainingPoll::default();
        let accounts = vec![account("claude")];
        let t0 = Instant::now();
        poll.due(&accounts, t0);
        poll.on_read(Some(vec![reading("claude", State::On)]));
        poll.on_refresh();
        assert!(poll.due(&accounts, t0 + Duration::from_secs(10)).is_empty(), "just read");
        assert_eq!(poll.due(&accounts, t0 + AGAIN_AFTER).len(), 1);
        poll.on_read(None);
        assert!(poll.due(&accounts, t0 + AGAIN_AFTER * 2).is_empty(), "the refresh was used");
    }

    #[test]
    fn a_read_that_cant_tell_keeps_the_last_that_could_and_says_why() {
        let mut poll = TrainingPoll::default();
        let failed = Training { note: "Sign-in expired.".into(), as_of: None, ..reading("claude", State::Unknown) };
        poll.take(reading("claude", State::Off));
        assert!(poll.take(failed.clone()));
        let kept = &poll.list(&[account("claude")])[0];
        assert_eq!((kept.state, kept.as_of, kept.stale.as_deref()), (State::Off, Some(1), Some("Sign-in expired.")));
        assert!(!poll.take(failed), "the same failure again changes nothing");
        assert!(poll.take(reading("claude", State::On)));
        assert_eq!(poll.list(&[account("claude")])[0].stale, None, "a read that could tell is fresh");
        assert!(poll.take(reading("codex", State::Unknown)), "nothing to keep: it says it can't tell");
    }

    #[test]
    fn another_folder_or_harness_under_the_same_name_is_read_afresh() {
        let mut poll = TrainingPoll::default();
        let accounts = vec![account("claude"), account("codex")];
        let t0 = Instant::now();
        poll.due(&accounts, t0);
        poll.on_read(Some(vec![reading("claude", State::Off), reading("codex", State::Off)]));
        let moved = vec![AccountCfg { home: "~/.elsewhere".into(), ..account("claude") }, account("codex")];
        poll.keep_only(&moved);
        assert_eq!(poll.list(&moved).iter().map(|t| t.account.as_str()).collect::<Vec<_>>(), ["codex"], "its old answer goes");
        let asks: Vec<String> = poll.due(&moved, t0 + Duration::from_secs(60)).into_iter().map(|a| a.name).collect();
        assert_eq!(asks, ["claude"]);
        // A read out when it changed answers for the old folder, and is passed over.
        poll.keep_only(&[AccountCfg { harness: "codex".into(), ..moved[0].clone() }, account("codex")]);
        poll.on_read(Some(vec![reading("claude", State::Off)]));
        assert!(poll.list(&moved).iter().all(|t| t.account != "claude"));
    }

    #[test]
    fn a_read_out_during_a_turn_off_doesnt_undo_it() {
        let mut poll = TrainingPoll::default();
        let accounts = vec![account("claude"), account("codex")];
        poll.due(&accounts, Instant::now());
        assert!(poll.on_changed(&identity(&accounts[0]), reading("claude", State::Off)));
        poll.on_read(Some(vec![reading("claude", State::On), reading("codex", State::On)]));
        let states: Vec<State> = poll.list(&accounts).iter().map(|t| t.state).collect();
        assert_eq!(states, [State::Off, State::On], "the read began before the turn-off");
        poll.due(&accounts, Instant::now() + EVERY);
        poll.on_read(Some(vec![reading("claude", State::On)]));
        assert_eq!(poll.list(&accounts)[0].state, State::On, "a later read counts again");
    }

    #[test]
    fn a_turn_off_for_an_account_changed_meanwhile_is_dropped() {
        let mut poll = TrainingPoll::default();
        let accounts = vec![account("claude")];
        poll.due(&accounts, Instant::now());
        poll.on_read(Some(vec![reading("claude", State::On)]));
        let before = identity(&accounts[0]);
        let moved = vec![AccountCfg { home: "~/.elsewhere".into(), ..account("claude") }];
        poll.keep_only(&moved);
        poll.due(&moved, Instant::now());
        assert!(!poll.on_changed(&before, reading("claude", State::Off)), "it was for the folder before");
        poll.on_read(Some(vec![reading("claude", State::On)]));
        assert_eq!(poll.list(&moved)[0].state, State::On, "the new folder's read isn't passed over");
    }

    #[test]
    fn readings_follow_config_order_and_removed_accounts_go() {
        let mut poll = TrainingPoll::default();
        poll.take(reading("b", State::Off));
        poll.take(reading("a", State::On));
        let accounts = vec![account("b"), account("a"), account("c")];
        assert_eq!(poll.list(&accounts).iter().map(|t| t.account.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        poll.keep_only(&[account("a")]);
        assert_eq!(poll.list(&accounts).len(), 1);
    }

    #[test]
    fn compose_and_fix_apply_local_settings_without_cloud_calls_when_training_is_off() {
        let dir = crate::fixtures::scratch("training-compose-fix");
        std::fs::create_dir_all(&dir).unwrap();
        let acc = AccountCfg { home: dir.to_string_lossy().into_owned(), ..account("claude-work") };
        let mut cfg = Config { accounts: vec![acc.clone()], ..Config::default() };
        cfg.privacy.level = PrivacyLevel::NoTraining;
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "work".into(),
            accounts: vec!["claude-work".into()],
            privacy: Some(PrivacyLevel::Private),
            ..Default::default()
        });

        let cached_off = reading("claude-work", State::Off);
        let before = compose_with_local(cached_off.clone(), &acc, &cfg, read_local_one(&acc));
        assert_eq!(before.level, PrivacyLevel::Private);
        assert_eq!(before.boundary.as_deref(), Some("work"));
        assert_eq!(before.checks.iter().filter(|c| c.fails_at(before.level)).count(), 3);

        let outcome = fix(&acc, &cfg, Some(&cached_off)).unwrap();
        assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
        assert!(outcome.updated_cloud.is_none(), "already-off cloud training should not trigger a network call");
        assert!(!outcome.composed.stop_unverified);
        assert_eq!(outcome.composed.checks.iter().filter(|c| c.fails_at(outcome.composed.level)).count(), 0);
        // Telemetry check stays informational (not required at Private).
        let tel = outcome.composed.checks.iter().find(|c| c.id == "telemetry").unwrap();
        assert_eq!(tel.state, State::On);
        assert!(tel.side_effect.is_some());
        assert!(!tel.fails_at(outcome.composed.level));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fix_runs_both_cloud_and_local_steps_independently_and_flags_unverified_stop() {
        let acc = account("claude");
        let cfg = Config { accounts: vec![acc.clone()], ..Config::default() };
        let cached_on = Training { can_stop: true, ..reading("claude", State::On) };

        // 1. Cloud stop fails -> local fix still runs and error reports the cloud failure.
        let mut local_ran = false;
        let cloud_err = fix_with(
            &acc,
            &cfg,
            Some(&cached_on),
            || cached_on.clone(),
            || Err(anyhow!("Sign-in expired.")),
            |_| {
                local_ran = true;
                Ok(())
            },
            Vec::new,
        );
        assert!(local_ran, "local fix must still run when cloud stop fails");
        assert!(cloud_err.updated_cloud.is_none());
        assert_eq!(cloud_err.errors, vec!["Cloud training: Sign-in expired."]);

        // 2. Cloud stop succeeds, local fix fails -> updated_cloud is preserved and the full
        // anyhow context chain is reported (not just the outermost context).
        let local_err = fix_with(
            &acc,
            &cfg,
            Some(&cached_on),
            || reading("claude", State::Off),
            || Ok(()),
            |_| Err(anyhow!("invalid JSON")).context("updating settings.json"),
            Vec::new,
        );
        assert_eq!(local_err.updated_cloud.as_ref().map(|t| t.state), Some(State::Off));
        assert!(!local_err.composed.stop_unverified);
        assert_eq!(local_err.errors, vec!["Local privacy settings: updating settings.json: invalid JSON"]);

        // 3. Cloud stop succeeds, follow-up read returns Unknown -> stop_unverified is flagged.
        let unverified = fix_with(
            &acc,
            &cfg,
            Some(&cached_on),
            || Training { note: "Network error.".into(), as_of: None, ..reading("claude", State::Unknown) },
            || Ok(()),
            |_| Ok(()),
            Vec::new,
        );
        assert!(unverified.errors.is_empty());
        assert!(unverified.composed.stop_unverified);
        assert_eq!(unverified.updated_cloud.as_ref().map(|t| t.state), Some(State::Unknown));

        // 4. Harness whose cloud training is always Unknown with can_stop=false (like OpenCode)
        // never sets stop_unverified.
        let opencode_like = fix_with(
            &acc,
            &cfg,
            None,
            || Training { note: "Provider settings.".into(), as_of: None, ..reading("claude", State::Unknown) },
            || panic!("must not attempt stop_training when can_stop is false"),
            |_| Ok(()),
            Vec::new,
        );
        assert!(!opencode_like.composed.stop_unverified);
        assert!(opencode_like.errors.is_empty());
    }
}
