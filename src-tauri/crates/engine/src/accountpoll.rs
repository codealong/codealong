//! A reading the engine takes of every account now and then, off its thread: whether its provider
//! may train on it (training.rs), the limit resets it holds (resets.rs), the MCP servers its
//! agents have (mcp.rs) and whether its command line is the newest (cliversion.rs). Each changes
//! seldom, so every account is read at launch and every hour, again when the
//! usage bar's refresh is clicked, when an account signs in, and an account just added at once. A
//! read that couldn't tell keeps the last one that could.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use crate::config::AccountCfg;

/// How often every account is read again.
pub const EVERY: Duration = Duration::from_secs(60 * 60);
/// How soon a refresh may read them all again.
pub const AGAIN_AFTER: Duration = Duration::from_secs(60);

/// One account's reading.
pub trait Reading: Clone + PartialEq {
    fn account(&self) -> &str;

    /// `prev`, kept and marked as not fresh, when this reading couldn't tell and `prev` could;
    /// none when this one stands.
    fn keeping(&self, prev: &Self) -> Option<Self>;
}

/// Which account a name stands for: its harness and folder.
pub fn identity(a: &AccountCfg) -> String {
    format!("{}\n{}", a.harness, a.home)
}

/// Every account's last reading, and when to read them again: the engine's.
pub struct AccountPoll<T> {
    by_account: BTreeMap<String, T>,
    running: bool,
    last: Option<Instant>,
    /// A refresh asked for a read sooner than `EVERY`.
    asked: bool,
    /// What each account was last asked as (`identity`), by name: one that changes under the
    /// same name is another account, read afresh.
    asked_as: BTreeMap<String, String>,
    /// Accounts whose answer from the read that's out is from before: read again after Codealong
    /// changed it, or another account under the name since. It's passed over.
    pass_over: BTreeSet<String>,
    /// Accounts marked due ahead of `EVERY` (`reread`), while keeping their last reading in
    /// `by_account` so `list` stays populated and a failed reread still goes through `keeping`.
    rereads: BTreeSet<String>,
}

impl<T> Default for AccountPoll<T> {
    fn default() -> Self {
        AccountPoll { by_account: BTreeMap::new(), running: false, last: None, asked: false, asked_as: BTreeMap::new(), pass_over: BTreeSet::new(), rereads: BTreeSet::new() }
    }
}

impl<T: Reading> AccountPoll<T> {
    /// The accounts to read now, at `now`: every one at first, once `EVERY` has passed or a
    /// refresh asked (at most every `AGAIN_AFTER`), an account marked due (`reread`), and an
    /// account not read yet (one just added); none while a read is under way, nor one turned off.
    /// Marks a read under way when it hands one out; `on_read` takes the mark off.
    pub fn due(&mut self, accounts: &[AccountCfg], now: Instant) -> Vec<AccountCfg> {
        if self.running {
            return Vec::new();
        }
        let since = self.last.map(|t| now.duration_since(t));
        let all = since.is_none_or(|s| s >= EVERY || (self.asked && s >= AGAIN_AFTER));
        let asks: Vec<AccountCfg> = accounts.iter().filter(|a| !a.disabled && (all || !self.by_account.contains_key(&a.name) || self.rereads.contains(&a.name))).cloned().collect();
        if asks.is_empty() {
            return asks;
        }
        if all {
            self.last = Some(now);
            self.asked = false;
            self.rereads.clear();
        } else {
            for a in &asks {
                self.rereads.remove(&a.name);
            }
        }
        for a in &asks {
            self.asked_as.insert(a.name.clone(), identity(a));
        }
        self.running = true;
        asks
    }

    /// Whether a read is out: a `reread` now would pass its answer over.
    pub fn reading(&self) -> bool {
        self.running
    }

    /// A refresh: read them all again at the next `due`, unless they were just read.
    pub fn on_refresh(&mut self) {
        self.asked = true;
    }

    /// The background read is over, however it ended. A reading that couldn't tell keeps the
    /// last one that could. Says whether anything changed.
    pub fn on_read(&mut self, list: Option<Vec<T>>) -> bool {
        self.running = false;
        let before = std::mem::take(&mut self.pass_over);
        list.into_iter().flatten().filter(|t| !before.contains(t.account())).fold(false, |changed, t| self.take(t) || changed)
    }

    /// An account's reading right after Codealong changed it, for the account `asked_as`
    /// (`identity`) when the change began. One whose name stands for another account by now,
    /// or for none, is dropped. Says whether it changed.
    pub fn on_changed(&mut self, asked_as: &str, fresh: T) -> bool {
        if self.asked_as.get(fresh.account()).map(String::as_str) != Some(asked_as) {
            return false;
        }
        if self.running {
            self.pass_over.insert(fresh.account().to_string());
        }
        self.take(fresh)
    }

    /// A reading that couldn't tell keeps the last one that could, saying why it's not fresh.
    pub(crate) fn take(&mut self, fresh: T) -> bool {
        let prev = self.by_account.get(fresh.account());
        let fresh = prev.and_then(|p| fresh.keeping(p)).unwrap_or(fresh);
        if prev == Some(&fresh) {
            return false;
        }
        self.by_account.insert(fresh.account().to_string(), fresh);
        true
    }

    /// Marks one account due so the next `due` reads it again without waiting for `EVERY`, keeping
    /// its last reading in place meanwhile and passing over any read already out for it (for
    /// example, once it signs in after a read while signed out).
    pub fn reread(&mut self, account: &str) {
        self.rereads.insert(account.to_string());
        if self.running {
            self.pass_over.insert(account.to_string());
        }
    }

    /// Accounts config.toml no longer lists are forgotten, and so is a name that now stands for
    /// another harness or folder, which is read afresh at the next `due`.
    pub fn keep_only(&mut self, accounts: &[AccountCfg]) {
        let same = |name: &str, asked: &str| accounts.iter().any(|a| a.name == name && identity(a) == asked);
        let gone: Vec<String> = self.asked_as.iter().filter(|(name, asked)| !same(name, asked)).map(|(name, _)| name.clone()).collect();
        for name in gone {
            self.asked_as.remove(&name);
            self.by_account.remove(&name);
            self.rereads.remove(&name);
            if self.running {
                self.pass_over.insert(name);
            }
        }
        self.by_account.retain(|name, _| accounts.iter().any(|a| &a.name == name));
        self.rereads.retain(|name| accounts.iter().any(|a| &a.name == name));
    }

    /// The last reading for `account`, if any.
    pub fn get(&self, account: &str) -> Option<&T> {
        self.by_account.get(account)
    }

    /// The readings, in config order; an account not read yet, or turned off, has none.
    pub fn list(&self, accounts: &[AccountCfg]) -> Vec<T> {
        accounts.iter().filter(|a| !a.disabled).filter_map(|a| self.by_account.get(&a.name).cloned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, PartialEq, Debug)]
    struct Fake {
        account: String,
        value: Option<&'static str>,
        stale: Option<&'static str>,
    }

    impl Fake {
        fn ok(account: &str, value: &'static str) -> Self {
            Fake { account: account.into(), value: Some(value), stale: None }
        }

        fn failed(account: &str, why: &'static str) -> Self {
            Fake { account: account.into(), value: None, stale: Some(why) }
        }
    }

    impl Reading for Fake {
        fn account(&self) -> &str {
            &self.account
        }

        fn keeping(&self, prev: &Self) -> Option<Self> {
            (self.value.is_none() && prev.value.is_some()).then(|| Fake { stale: self.stale, ..prev.clone() })
        }
    }

    fn account(name: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: "codex".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    #[test]
    fn reread_asks_only_that_account_and_passes_over_an_in_flight_answer() {
        let accounts = vec![account("codex"), account("codex2")];
        let now = Instant::now();
        let mut poll: AccountPoll<Fake> = AccountPoll::default();
        assert_eq!(poll.due(&accounts, now).len(), 2);
        assert!(poll.on_read(Some(vec![Fake::ok("codex", "ok"), Fake::ok("codex2", "signed-out")])));
        assert!(poll.due(&accounts, now + Duration::from_secs(10)).is_empty(), "neither is due for an hour");

        poll.reread("codex2");
        let again = poll.due(&accounts, now + Duration::from_secs(10));
        assert_eq!(again.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["codex2"]);
        // The cached reading stays visible while the reread is in flight.
        assert_eq!(poll.list(&accounts).into_iter().map(|f| (f.account, f.value)).collect::<Vec<_>>(), [("codex".into(), Some("ok")), ("codex2".into(), Some("signed-out"))]);

        // A reread while that read is still out passes over its stale answer so the next due asks again.
        poll.reread("codex2");
        assert!(!poll.on_read(Some(vec![Fake::ok("codex2", "stale")])));
        let after = poll.due(&accounts, now + Duration::from_secs(11));
        assert_eq!(after.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["codex2"]);
        assert!(poll.on_read(Some(vec![Fake::ok("codex2", "fresh")])));
        assert_eq!(poll.list(&accounts).into_iter().map(|f| (f.account, f.value)).collect::<Vec<_>>(), [("codex".into(), Some("ok")), ("codex2".into(), Some("fresh"))]);
    }

    #[test]
    fn reread_keeps_last_good_reading_when_the_new_read_fails() {
        let accounts = vec![account("claude")];
        let now = Instant::now();
        let mut poll: AccountPoll<Fake> = AccountPoll::default();
        assert_eq!(poll.due(&accounts, now).len(), 1);
        assert!(poll.on_read(Some(vec![Fake::ok("claude", "not-trained")])));

        poll.reread("claude");
        assert_eq!(poll.list(&accounts), [Fake::ok("claude", "not-trained")]);
        assert_eq!(poll.due(&accounts, now + Duration::from_secs(5)).len(), 1);
        assert!(poll.on_read(Some(vec![Fake::failed("claude", "rate limited")])));
        assert_eq!(poll.list(&accounts), [Fake { account: "claude".into(), value: Some("not-trained"), stale: Some("rate limited") }]);
    }
}
