//! Whether each account's provider may train its models on what the account sends, and its local
//! privacy settings (error reporting, feedback, telemetry, sharing, update checks), and fixing
//! them. Where each setting is kept and how it's changed is each harness's own
//! (`Adapter::training`, `Adapter::stop_training`, `Adapter::local_privacy`,
//! `Adapter::fix_local_privacy`). The engine polls every account's cloud training setting as
//! accountpoll.rs says (`TrainingPoll`), composes fast offline local checks on publish, and
//! re-reads after Codealong fixes an account. The usage bar flags any account whose settings fall
//! short of its effective privacy level (`[privacy] level`, or its boundary's `privacy` override),
//! and Settings › Accounts shows every check and offers 1-click fixes.

use std::path::PathBuf;
use std::time::SystemTime;

use anyhow::{anyhow, Result};
use crate::config::{AccountCfg, Config, PrivacyLevel};
pub use codealong_model::training::{PrivacyCheck, State, Training};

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

/// Composes `cloud` (the account's provider training reading) with its fast offline local privacy
/// checks and effective privacy level from `cfg`.
pub fn compose(mut cloud: Training, account: &AccountCfg, cfg: &Config) -> Training {
    let level = crate::boundary::privacy_of(cfg, &account.name);
    let boundary = crate::boundary::privacy_from(cfg, &account.name);
    let (label, local) = match crate::harness::of(account) {
        Some(h) => (h.training_label(), h.local_privacy(account)),
        None => ("Model training", Vec::new()),
    };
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

/// Composes every enabled account's cloud reading (or an `Unknown` placeholder until the first
/// cloud poll finishes) with its fast offline local checks and effective privacy level.
pub fn compose_all(cloud_readings: &[Training], cfg: &Config) -> Vec<Training> {
    cfg.accounts
        .iter()
        .filter(|a| !a.disabled)
        .map(|a| {
            let cloud = cloud_readings
                .iter()
                .find(|t| t.account == a.name)
                .cloned()
                .unwrap_or_else(|| Training::unknown(a, "Checking provider settings…"));
            compose(cloud, a, cfg)
        })
        .collect()
}

/// Reads every enabled account's cloud setting and composes its local checks (for snapshots).
pub fn read_all_composed(cfg: &Config) -> Vec<Training> {
    let cloud = read_all(&cfg.accounts);
    compose_all(&cloud, cfg)
}

/// Turns training off for an account, then reads it again to see that it took.
pub fn stop(account: &AccountCfg) -> Result<Training> {
    let h = crate::harness::of(account).ok_or_else(|| anyhow!("Codealong doesn't know {}'s harness.", account.name))?;
    h.stop_training(account)?;
    Ok(h.training(account))
}

/// Fixes every fixable privacy setting required by `account`'s effective privacy level in `cfg`:
/// turns cloud training off when it is on/unset and fixable (reusing `cached_cloud` when it is
/// already freshly known `Off` so purely local fixes need no network call), then applies local
/// harness settings. Returns `(updated_cloud, composed_after)`.
pub fn fix(account: &AccountCfg, cfg: &Config, cached_cloud: Option<&Training>) -> Result<(Option<Training>, Training)> {
    let h = crate::harness::of(account).ok_or_else(|| anyhow!("Codealong doesn't know {}'s harness.", account.name))?;
    let level = crate::boundary::privacy_of(cfg, &account.name);
    let mut updated_cloud: Option<Training> = None;
    let mut cloud = match cached_cloud {
        Some(c) if c.state == State::Off && c.stale.is_none() => c.clone(),
        Some(c) if matches!(c.state, State::On | State::Unset) => c.clone(),
        _ if level != PrivacyLevel::Off => {
            let fresh = h.training(account);
            updated_cloud = Some(fresh.clone());
            fresh
        }
        Some(c) => c.clone(),
        None => Training::unknown(account, "Checking provider settings…"),
    };
    if level != PrivacyLevel::Off && cloud.can_stop && matches!(cloud.state, State::On | State::Unset) {
        h.stop_training(account)?;
        cloud = h.training(account);
        updated_cloud = Some(cloud.clone());
    }
    if level != PrivacyLevel::Off {
        h.fix_local_privacy(account, level)?;
    }
    Ok((updated_cloud, compose(cloud, account, cfg)))
}

/// Lightweight metadata stamp over every enabled account's local privacy config files so the
/// engine notices hand-edits on disk without re-reading file contents on every tick.
pub type LocalStamp = Vec<(PathBuf, Option<(SystemTime, u64)>)>;

pub fn local_stamp(accounts: &[AccountCfg]) -> LocalStamp {
    let mut out = Vec::new();
    for a in accounts.iter().filter(|a| !a.disabled) {
        let Some(h) = crate::harness::of(a) else { continue };
        for path in h.privacy_paths(a) {
            let meta = std::fs::metadata(&path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
            out.push((path, meta));
        }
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

/// Every account's last reading, and when to read them again: the engine's.
pub type TrainingPoll = crate::accountpoll::AccountPoll<Training>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accountpoll::{identity, AGAIN_AFTER, EVERY};
    use std::time::{Duration, Instant};

    fn account(name: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn reading(name: &str, state: State) -> Training {
        Training { account: name.into(), state, note: String::new(), can_stop: false, url: None, as_of: Some(1), stale: None, level: PrivacyLevel::default(), boundary: None, checks: Vec::new() }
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
        let before = compose(cached_off.clone(), &acc, &cfg);
        assert_eq!(before.level, PrivacyLevel::Private);
        assert_eq!(before.boundary.as_deref(), Some("work"));
        assert_eq!(before.checks.iter().filter(|c| c.fails_at(before.level)).count(), 3);

        let (cloud_updated, after) = fix(&acc, &cfg, Some(&cached_off)).unwrap();
        assert!(cloud_updated.is_none(), "already-off cloud training should not trigger a network call");
        assert_eq!(after.checks.iter().filter(|c| c.fails_at(after.level)).count(), 0);
        // Telemetry check stays informational (not required at Private).
        let tel = after.checks.iter().find(|c| c.id == "telemetry").unwrap();
        assert_eq!(tel.state, State::On);
        assert!(tel.side_effect.is_some());
        assert!(!tel.fails_at(after.level));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
