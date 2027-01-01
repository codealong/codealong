//! How long conversations stay on this machine: `[sessions] keep_conversations`, in days after a
//! session was last active, for every account whose harness can be told (`Archiving::retention`), or
//! one account's own (`keep_conversations_for`). Off (0), each harness keeps them as it does.
//!
//! A harness that deletes old conversations itself (Claude Code) is told the days, and what it had
//! before is noted, to put back once this is off. For one that's asked to delete each (Codex), the
//! server looks once an hour, with the sweeps of worktrees and jobs (`worktree_sweep::spawn`), and
//! a conversation stays (`stays`):
//! - while its session is on the board and not archived, is live, or is a bot's or a schedule's;
//! - while you've pinned or snoozed it;
//! - while transcript archiving still has it to copy (it failed, and will be tried again);
//! - while its harness holds it: pinned in the Codex app, or an automation writes to it;
//! - for a day after its harness refused, as Codex does for one a fork still reads from.
//!
//! What Claude Code deletes by itself it deletes by age alone: none of these hold it there.
//!
//! Nothing is deleted that you haven't been shown (`agreed`): deleting is for good, and config.toml
//! can be changed by an agent or by hand. Settings shows what would go (`plan`) and, on your click,
//! notes the days of the accounts it showed (`agree`), those and no others: days in config.toml
//! that you never agreed to, or shorter than you did, aren't agreed to by a click on another
//! account's. They delete nothing, and are a notice, until Settings has shown you them too; longer
//! ones need no asking.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};

use crate::archived::ArchivedIndex;
use crate::config::{support_dir, AccountCfg, Config, SessionsCfg};
use crate::engine::{Handle, Trouble};
use crate::harness::{self, Past, Way};
use crate::model::{Board, Harness, Session};
use crate::origins;
use crate::schedules;
use crate::state::SeenState;
use crate::store;
use crate::util::DAY_MS;
use crate::worktree_sweep::Kept;

/// The most conversations of one account gone through at one look, deleted or refused: turned on
/// where they've been kept for months, thousands are due, and a few hours over them leaves time to
/// turn it off again.
const MOST_AT_ONCE: usize = 500;

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "how long you agreed to keep conversations";

fn path_in(support: &Path) -> PathBuf {
    support.join("retention.json")
}

fn load_in(support: &Path) -> Result<Store> {
    Ok(store::read(&path_in(support), WHAT)?.unwrap_or_default())
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct Store {
    /// The days you agreed to in Settings, by account.
    #[serde(default)]
    agreed: BTreeMap<String, u32>,
    /// What a harness that deletes by itself was told, by account.
    #[serde(default)]
    told: BTreeMap<String, Told>,
    /// The conversations that were due and stayed as their harness refused, by session key.
    #[serde(default)]
    kept: BTreeMap<String, Kept>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Told {
    days: u32,
    /// What its own settings said before, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<u32>,
}

/// What an account's days come to, given what you agreed to.
#[derive(Debug, PartialEq)]
enum Say {
    /// Left to its harness.
    Off,
    Days(u32),
    /// config.toml says fewer days than you agreed to, or you never did.
    Unagreed(u32),
}

fn say(cfg: &SessionsCfg, store: &Store, account: &str) -> Say {
    match (cfg.keeps_for(account), store.agreed.get(account)) {
        (None, _) => Say::Off,
        (Some(days), Some(agreed)) if days >= *agreed => Say::Days(days),
        (Some(days), _) => Say::Unagreed(days),
    }
}

/// How an account's conversations would go, for Settings to show before you agree.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountPlan {
    pub account: String,
    /// The days asked about; None leaves it to its harness.
    pub days: Option<u32>,
    pub how: How,
    /// The conversations that would go, and what they take on disk.
    pub goes: u32,
    pub bytes: u64,
    /// The ones as old that would stay: pinned, snoozed, in use.
    pub stays: u32,
    /// Why they couldn't be counted.
    pub problem: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum How {
    /// Its harness deletes them itself, once it's told the days.
    Itself,
    /// Codealong has its harness delete each.
    Asked,
    /// Its harness has no way to: it keeps them whatever the days.
    Never,
}

/// What Codealong's files say of the sessions still in use. One that doesn't read is an error, so
/// nothing goes for want of knowing.
struct Uses {
    seen: SeenState,
    /// The sessions transcript archiving failed to copy, which it tries again.
    uncopied: HashSet<String>,
    /// The schedules, with the bots among them, and what happened to each.
    schedules: schedules::File,
    runs: schedules::Runs,
    origins: Arc<origins::Store>,
}

impl Uses {
    fn load_in(support: &Path) -> Result<Uses> {
        Ok(Uses {
            seen: SeenState::load_from(&support.join("state.json"))?,
            uncopied: crate::transcript_archive::failed_sessions(support)?,
            schedules: schedules::load_all_in(support)?,
            runs: schedules::load_runs_in(support)?,
            origins: origins::current_checked_at(&support.join("origins.json"))?,
        })
    }
}

/// Every session key something still needs (this file's header), whatever its age.
fn needed(board: &Board, archived: &ArchivedIndex, uses: &Uses, now: i64) -> HashSet<String> {
    let mut keys = uses.uncopied.clone();
    let here = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions);
    let put_away = archived.iter().map(|(_, s)| s);
    let used = |s: &&Session| !s.archived || s.live || crate::bots::archived_bot_keeps(&board.bots, s);
    keys.extend(here.chain(put_away).filter(used).map(|s| s.key.clone()));
    keys.extend(uses.seen.pinned.iter().cloned());
    keys.extend(uses.seen.snoozed.iter().filter(|z| z.until > now).map(|z| z.key.clone()));
    keys.extend(board.bots.iter().flat_map(|b| b.session.iter().chain(&b.kept)).cloned());
    keys.extend(schedules::runner::all_sent_to(board, archived, &uses.schedules, &uses.runs, &uses.origins));
    keys
}

/// Why the conversation of `key` stays, though it's old enough to go; None when it goes.
fn stays(key: &str, past: &Past, needed: &HashSet<String>, store: &Store, now: i64) -> Option<String> {
    if let Some(why) = &past.held {
        return Some(why.clone());
    }
    if needed.contains(key) {
        return Some("it's pinned, snoozed or in use".into());
    }
    store.kept.get(key).filter(|k| now < k.at + DAY_MS).map(|k| k.why.clone())
}

fn before(days: u32, now: i64) -> i64 {
    now - i64::from(days) * DAY_MS
}

/// What `sessions`' days would do to each account now, deleting nothing.
pub fn plan(sessions: &SessionsCfg, cfg: &Config, board: &Board, archived: &ArchivedIndex, now: i64) -> Result<Vec<AccountPlan>> {
    let store = load_in(&support_dir())?;
    let needed = needed(board, archived, &Uses::load_in(&support_dir())?, now);
    Ok(cfg.accounts.iter().map(|a| plan_of(a, sessions.keeps_for(&a.name), &needed, &store, now)).collect())
}

fn plan_of(account: &AccountCfg, days: Option<u32>, needed: &HashSet<String>, store: &Store, now: i64) -> AccountPlan {
    let mut plan = AccountPlan { account: account.name.clone(), days, how: How::Never, goes: 0, bytes: 0, stays: 0, problem: None };
    let Some(adapter) = harness::of(account) else { return plan };
    let Some(retention) = adapter.retention() else { return plan };
    // By itself, a harness goes by age alone.
    let by_age = matches!(retention.way(), Way::Itself(_));
    plan.how = if by_age { How::Itself } else { How::Asked };
    let Some(days) = days else { return plan };
    match retention.past(account, before(days, now)) {
        Ok(past) => {
            for p in past {
                let key = Session::key_for(adapter.harness(), &account.name, &p.id);
                if !by_age && stays(&key, &p, needed, store, now).is_some() {
                    plan.stays += 1;
                } else {
                    plan.goes += 1;
                    plan.bytes += p.bytes;
                }
            }
        }
        Err(e) => plan.problem = Some(format!("{e:#}")),
    }
    plan
}

/// The accounts whose conversations can go, by its harness or by being asked to.
fn that_go(accounts: &[AccountCfg]) -> impl Iterator<Item = &AccountCfg> {
    accounts.iter().filter(|a| harness::of(a).is_some_and(|h| h.retention().is_some()))
}

/// The days `sessions` says that you haven't agreed to, by account: what Settings has still to show
/// you. None of them deletes anything until then. `support` is Codealong's folder, here and below.
pub fn unagreed(support: &Path, sessions: &SessionsCfg, accounts: &[AccountCfg]) -> Result<BTreeMap<String, u32>> {
    let store = load_in(support)?;
    let days = |a: &AccountCfg| match say(sessions, &store, &a.name) {
        Say::Unagreed(days) => Some((a.name.clone(), days)),
        _ => None,
    };
    Ok(that_go(accounts).filter_map(days).collect())
}

/// Of a change from `current` to `next`, the days it would have an account go by that you neither
/// agreed to nor were `shown` what they delete: nothing of it is saved until you are. Days that were
/// there before are left out, as they go on deleting nothing: they don't hold up a change to
/// another account's, turning it off least of all.
pub fn to_show(support: &Path, current: &SessionsCfg, next: &SessionsCfg, accounts: &[AccountCfg], shown: &BTreeMap<String, u32>) -> Result<BTreeMap<String, u32>> {
    let mut days = unagreed(support, next, accounts)?;
    days.retain(|a, days| shown.get(a) != Some(days) && current.keeps_for(a) != Some(*days));
    Ok(days)
}

/// Notes what `sessions` says for each account as agreed to, by your click in Settings: the days it
/// has `shown` you what goes by, and those longer than you agreed to before. Any others stay as
/// they were, not agreed to. Saved before config.toml is: without it those days delete nothing.
pub fn agree(support: &Path, sessions: &SessionsCfg, accounts: &[AccountCfg], shown: &BTreeMap<String, u32>) -> Result<()> {
    store::change(&path_in(support), WHAT, |s: &mut Store| {
        s.agreed = agreed_once(sessions, accounts, shown, s);
        true
    })?;
    Ok(())
}

fn agreed_once(sessions: &SessionsCfg, accounts: &[AccountCfg], shown: &BTreeMap<String, u32>, store: &Store) -> BTreeMap<String, u32> {
    let days = |a: &AccountCfg| {
        let days = match say(sessions, store, &a.name) {
            Say::Off => None,
            Say::Days(days) => Some(days),
            Say::Unagreed(days) if shown.get(&a.name) == Some(&days) => Some(days),
            Say::Unagreed(_) => store.agreed.get(&a.name).copied(),
        };
        Some((a.name.clone(), days?))
    };
    that_go(accounts).filter_map(days).collect()
}

/// Tells a harness that deletes by itself the days, or puts back what it had once this is off.
/// Its own setting changed since by someone else is left as they have it.
fn tell(itself: &dyn harness::Itself, account: &AccountCfg, days: Option<u32>, told: Option<&Told>) -> Result<Option<Told>> {
    let set = itself.days_set(account)?;
    match (days, told) {
        (Some(days), Some(t)) if t.days == days => Ok(Some(t.clone())),
        (Some(days), _) => {
            let ours = told.filter(|t| set == Some(t.days));
            let before = ours.map_or(set, |t| t.before);
            itself.set_days(account, Some(days))?;
            Ok(Some(Told { days, before }))
        }
        (None, Some(t)) => {
            if set == Some(t.days) {
                itself.set_days(account, t.before)?;
            }
            Ok(None)
        }
        (None, None) => Ok(None),
    }
}

/// A look: each harness that deletes by itself is told its days, and the rest are asked to delete
/// what's due. What went is in the server's log; what's wrong is a notice.
pub fn look(engine: &Handle, cfg: &Config, now: i64) {
    let went = |harness: Harness, keys: &[String]| {
        for key in keys {
            if let Err(e) = origins::forget(key) {
                eprintln!("Deleted {key}, but couldn't forget where it came from: {e:#}");
            }
        }
        engine.deleted(harness);
    };
    let said = Look { snapshot: &|| engine.snapshot(), support: &support_dir(), now, went: &went }.at(cfg);
    if let Err(e) = &said {
        eprintln!("Old conversations: {e:#}");
    }
    engine.went(Trouble::Retention, said.map_err(|e| format!("{e:#}")));
}

/// What a look goes by.
struct Look<'a> {
    /// The board as it is now, and what's archived.
    snapshot: &'a dyn Fn() -> (Arc<Board>, Arc<ArchivedIndex>),
    /// Codealong's folder.
    support: &'a Path,
    now: i64,
    /// Told the sessions of an account that went, by key.
    went: &'a dyn Fn(Harness, &[String]),
}

impl Look<'_> {
    fn at(&self, cfg: &Config) -> Result<()> {
        let store = load_in(self.support)?;
        if store == Store::default() && cfg.accounts.iter().all(|a| cfg.sessions.keeps_for(&a.name).is_none()) {
            return Ok(());
        }
        let mut wrong = Vec::new();
        for account in &cfg.accounts {
            let Some(adapter) = harness::of(account) else { continue };
            let Some(retention) = adapter.retention() else { continue };
            let days = match say(&cfg.sessions, &store, &account.name) {
                Say::Off => None,
                Say::Days(days) => Some(days),
                Say::Unagreed(days) => {
                    wrong.push(format!("config.toml says to delete {}'s conversations after {days} days, which you haven't agreed to. Nothing is deleted until you choose it in Settings › Automation.", account.name));
                    continue;
                }
            };
            let went = match (retention.way(), days) {
                (Way::Itself(itself), _) => tell(itself, account, days, store.told.get(&account.name)).and_then(|told| self.note_told(&account.name, told, &store)),
                (Way::Asked(asked), Some(days)) => self.sweep(retention, asked, account, adapter.harness(), days),
                (Way::Asked(_), None) => Ok(()),
            };
            if let Err(e) = went {
                wrong.push(format!("{}: {e:#}", account.name));
            }
        }
        if wrong.is_empty() { Ok(()) } else { Err(anyhow!(wrong.join(" "))) }
    }

    fn note_told(&self, account: &str, told: Option<Told>, store: &Store) -> Result<()> {
        if store.told.get(account) == told.as_ref() {
            return Ok(());
        }
        store::change(&path_in(self.support), WHAT, |s: &mut Store| {
            match told {
                Some(t) => s.told.insert(account.to_string(), t),
                None => s.told.remove(account),
            };
            true
        })?;
        Ok(())
    }

    /// Has `account`'s harness delete what's due, some at a time. What went before one of them goes
    /// wrong is told all the same.
    fn sweep(&self, retention: &dyn harness::Retention, asked: &dyn harness::Asked, account: &AccountCfg, harness: Harness, days: u32) -> Result<()> {
        let mut gone = Vec::new();
        let done = self.delete_due(retention, asked, account, harness, before(days, self.now), &mut gone);
        if !gone.is_empty() {
            eprintln!("Deleted {} conversations of {} last active over {days} days ago.", gone.len(), account.name);
            (self.went)(harness, &gone);
        }
        done
    }

    /// Each lot is chosen on the board as it is by its turn: a session may have been pinned, or be
    /// at work again, since the last.
    fn delete_due(&self, retention: &dyn harness::Retention, asked: &dyn harness::Asked, account: &AccountCfg, harness: Harness, cutoff: i64, gone: &mut Vec<String>) -> Result<()> {
        let key = |id: &str| Session::key_for(harness, &account.name, id);
        let mut left = MOST_AT_ONCE;
        while left > 0 {
            let (board, archived) = (self.snapshot)();
            // Before the first scan has ended, nothing on the board would say what's in use.
            if board.loading {
                break;
            }
            let store = load_in(self.support)?;
            let needed = needed(&board, &archived, &Uses::load_in(self.support)?, self.now);
            let mut due: Vec<Past> = retention.past(account, cutoff)?.into_iter().filter(|p| stays(&key(&p.id), p, &needed, &store, self.now).is_none()).collect();
            due.sort_by_key(|p| p.at);
            let ids: Vec<String> = due.into_iter().take(left).map(|p| p.id).collect();
            if ids.is_empty() {
                break;
            }
            let came = asked.delete_past(account, &ids, cutoff)?;
            // None was got to: the next look tries again.
            if came.is_empty() {
                break;
            }
            left = left.saturating_sub(came.len());
            gone.extend(came.iter().filter(|(_, why)| why.is_none()).map(|(id, _)| key(id)));
            store::change(&path_in(self.support), WHAT, |s: &mut Store| {
                s.kept.retain(|_, k| self.now < k.at + DAY_MS);
                s.kept.extend(came.iter().filter_map(|(id, why)| Some((key(id), Kept { at: self.now, why: why.clone()? }))));
                true
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::fixtures::{lane, scratch, session};
    use crate::schedules::{Run, Schedule, To, Track};

    const NOW: i64 = 1_800_000_000_000;

    fn past(id: &str, days_ago: i64) -> Past {
        Past { id: id.into(), at: NOW - days_ago * DAY_MS, bytes: 10, held: None }
    }

    fn keeping(days: u32, own: &[(&str, u32)]) -> SessionsCfg {
        SessionsCfg { keep_conversations: days, keep_conversations_for: own.iter().map(|(a, d)| (a.to_string(), *d)).collect(), ..SessionsCfg::default() }
    }

    fn agreed(days: &[(&str, u32)]) -> Store {
        Store { agreed: days.iter().map(|(a, d)| (a.to_string(), *d)).collect(), ..Store::default() }
    }

    #[test]
    fn an_accounts_own_days_go_over_everyones_and_none_leave_it_to_its_harness() {
        let cfg = keeping(30, &[("claude-work", 14), ("codex", 0)]);
        assert_eq!((cfg.keeps_for("claude"), cfg.keeps_for("claude-work"), cfg.keeps_for("codex")), (Some(30), Some(14), None));
        assert_eq!(SessionsCfg::default().keeps_for("claude"), None, "off until it's turned on");
    }

    /// Settings offers days for the accounts Delete works on (src/harness.ts `DELETES`).
    #[test]
    fn a_harness_whose_sessions_can_be_deleted_is_one_whose_old_ones_go() {
        for name in crate::config::HARNESSES {
            let adapter = harness::adapter(Harness::from_config(name));
            assert_eq!(adapter.retention().is_some(), adapter.deletes(), "{name}");
        }
    }

    #[test]
    fn nothing_goes_by_days_you_havent_agreed_to() {
        let store = agreed(&[("codex", 30)]);
        assert_eq!(say(&keeping(30, &[]), &store, "codex"), Say::Days(30));
        assert_eq!(say(&keeping(90, &[]), &store, "codex"), Say::Days(90), "longer needs no asking");
        assert_eq!(say(&keeping(14, &[]), &store, "codex"), Say::Unagreed(14), "an agent's edit of config.toml");
        assert_eq!(say(&keeping(30, &[]), &store, "codex-work"), Say::Unagreed(30), "an account added or renamed since");
        assert_eq!(say(&keeping(0, &[]), &store, "codex"), Say::Off);
    }

    fn accounts(names: &[&str]) -> Vec<AccountCfg> {
        names.iter().map(|n| toml::from_str(&format!("name = {n:?}\nharness = {:?}\nhome = \"/tmp/ca-none/{n}\"", n.split('-').next().unwrap())).unwrap()).collect()
    }

    fn days(of: &[(&str, u32)]) -> BTreeMap<String, u32> {
        of.iter().map(|(a, d)| (a.to_string(), *d)).collect()
    }

    /// An agent's `codex = 14` in config.toml isn't agreed to by your click on anything else.
    #[test]
    fn a_click_agrees_only_to_the_days_it_showed_you() {
        let support = scratch("keep-agree");
        let accounts = accounts(&["claude", "codex", "cursor"]);
        let agree = |to: &SessionsCfg, shown: &[(&str, u32)]| agree(&support, to, &accounts, &days(shown)).unwrap();
        let to_show = |from: &SessionsCfg, to: &SessionsCfg, shown: &[(&str, u32)]| to_show(&support, from, to, &accounts, &days(shown)).unwrap();
        let is = |want: &[(&str, u32)]| assert_eq!(load_in(&support).unwrap().agreed, days(want));
        let (off, month) = (keeping(0, &[]), keeping(30, &[]));
        assert_eq!(to_show(&off, &month, &[]), days(&[("claude", 30), ("codex", 30)]), "not Cursor's, which none of this deletes");
        assert_eq!(to_show(&off, &month, &[("claude", 30), ("codex", 14)]), days(&[("codex", 30)]), "shown by other days");
        agree(&month, &[("claude", 30), ("codex", 30)]);
        is(&[("claude", 30), ("codex", 30)]);

        // config.toml comes to say 14 for codex. Off, or longer, for the rest is saved unasked, and
        // leaves that as it was: still not agreed to.
        let slipped = keeping(30, &[("codex", 14)]);
        assert_eq!(unagreed(&support, &slipped, &accounts).unwrap(), days(&[("codex", 14)]));
        for (next, agreed) in [(keeping(90, &[("codex", 14)]), &[("claude", 90), ("codex", 30)][..]), (keeping(0, &[("codex", 14)]), &[("codex", 30)])] {
            assert!(to_show(&slipped, &next, &[]).is_empty());
            agree(&next, &[]);
            assert_eq!(unagreed(&support, &next, &accounts).unwrap(), days(&[("codex", 14)]));
            is(agreed);
        }
        // Shown what goes by them, the days that are there already can be agreed to.
        agree(&slipped, &[("claude", 30), ("codex", 14)]);
        assert!(unagreed(&support, &slipped, &accounts).unwrap().is_empty());
        // Off forgets them: back on, they're shown again.
        agree(&off, &[]);
        is(&[]);
    }

    #[test]
    fn a_look_deletes_nothing_by_days_you_havent_agreed_to_and_says_so() {
        let support = scratch("keep-unagreed");
        let cfg = Config { accounts: accounts(&["codex"]), sessions: keeping(14, &[]), ..Config::default() };
        let look = Look { snapshot: &|| panic!("nothing to look for"), support: &support, now: NOW, went: &|_, _| panic!("nothing goes") };
        let said = look.at(&cfg).unwrap_err().to_string();
        assert!(said.contains("codex's conversations after 14 days") && said.contains("haven't agreed"), "{said}");
    }

    /// A harness asked to delete each: what it has, how each goes, and what it was asked.
    struct Theirs {
        past: Mutex<Vec<Past>>,
        /// The most it gets to at a time.
        at_once: usize,
        /// Why it won't delete one, None for one it does; an error stops it.
        does: fn(&str) -> Result<Option<String>>,
        asked: Mutex<Vec<String>>,
    }

    impl harness::Retention for Theirs {
        fn past(&self, _: &AccountCfg, _: i64) -> Result<Vec<Past>> {
            Ok(self.past.lock().unwrap().clone())
        }
        fn way(&self) -> Way<'_> {
            Way::Asked(self)
        }
    }

    impl harness::Asked for Theirs {
        fn delete_past(&self, _: &AccountCfg, ids: &[String], _: i64) -> Result<Vec<(String, Option<String>)>> {
            let mut came = Vec::new();
            for id in ids.iter().take(self.at_once) {
                self.asked.lock().unwrap().push(id.clone());
                let why = (self.does)(id)?;
                if why.is_none() {
                    self.past.lock().unwrap().retain(|p| p.id != *id);
                }
                came.push((id.clone(), why));
            }
            Ok(came)
        }
    }

    fn theirs(n: usize, does: fn(&str) -> Result<Option<String>>) -> Theirs {
        Theirs { past: Mutex::new((0..n).map(|i| past(&format!("t{i:04}"), 5000 - i as i64)).collect()), at_once: 100, does, asked: Mutex::default() }
    }

    /// A sweep of `theirs` in `support`: how it went, and the sessions it said went.
    fn swept(support: &Path, theirs: &Theirs, now: i64) -> (Result<()>, Vec<String>) {
        let went = Mutex::new(Vec::new());
        let snapshot = || (Arc::new(Board::default()), Arc::new(ArchivedIndex::default()));
        let look = Look { snapshot: &snapshot, support, now, went: &|_, keys| went.lock().unwrap().extend_from_slice(keys) };
        let done = look.sweep(theirs, theirs, &accounts(&["codex"])[0], Harness::Codex, 30);
        (done, went.into_inner().unwrap())
    }

    #[test]
    fn a_look_goes_through_so_many_the_oldest_first_and_the_next_goes_on() {
        let support = scratch("keep-sweep");
        let theirs = theirs(MOST_AT_ONCE + 20, |_| Ok(None));
        let (done, went) = swept(&support, &theirs, NOW);
        done.unwrap();
        assert_eq!((went.len(), went[0].as_str()), (MOST_AT_ONCE, "codex:codex:t0000"));
        assert_eq!(swept(&support, &theirs, NOW).1.len(), 20);
    }

    /// Refusals count as gone through: thousands of them aren't asked for one after another at
    /// every look, and the ones after them have their turn at the next.
    #[test]
    fn a_harness_that_refuses_them_all_is_asked_of_no_more_than_that() {
        let support = scratch("keep-refused");
        let theirs = theirs(MOST_AT_ONCE + 20, |_| Ok(Some("a fork needs it".into())));
        let (done, went) = swept(&support, &theirs, NOW);
        done.unwrap();
        assert!(went.is_empty());
        assert_eq!(theirs.asked.lock().unwrap().len(), MOST_AT_ONCE);
        swept(&support, &theirs, NOW).0.unwrap();
        assert_eq!(theirs.asked.lock().unwrap().len(), MOST_AT_ONCE + 20, "not the refused again, for a day");
    }

    #[test]
    fn what_went_before_a_harness_stopped_is_told_and_the_rest_stay_due() {
        let support = scratch("keep-stopped");
        let theirs = Theirs { at_once: 2, ..theirs(6, |id| if id == "t0004" { Err(anyhow!("Codex stopped before it answered.")) } else { Ok(None) }) };
        let (done, went) = swept(&support, &theirs, NOW);
        assert!(done.unwrap_err().to_string().contains("stopped"));
        assert_eq!(went.len(), 4);
        assert!(load_in(&support).unwrap().kept.is_empty(), "none of them refused");
    }

    #[test]
    fn what_you_use_or_put_by_stays_however_old() {
        let on = |id: &str, archived: bool, live: bool| {
            let mut s = session(id);
            (s.archived, s.live) = (archived, live);
            s
        };
        let (open, done, running) = (on("open", false, false), on("done", true, false), on("running", true, true));
        let keys = [&open, &done, &running].map(|s| s.key.clone());
        let bot = crate::bots::Item { session: Some("codex:codex:bots".into()), kept: Some("codex:codex:bots-last".into()), ..Default::default() };
        let board = Board { lanes: vec![lane("/r/app", vec![open, done, running])], bots: vec![bot], ..Board::default() };
        // A schedule that sends to a session, one whose session went on as a copy, and one that
        // keeps one of its own going, every one of them off the board.
        let sends = |id: &str, to: To, session: &str| Schedule { id: id.into(), run: Run { to, session: session.into(), ..Run::default() }, ..Schedule::default() };
        let schedules = schedules::File { schedules: vec![sends("a", To::Session, " codex:codex:sent-to "), sends("b", To::Session, "codex:codex:went-on"), sends("c", To::Thread, "")], ..Default::default() };
        let keeps = |thread: &str| Track { thread: Some(thread.into()), ..Track::default() };
        let runs = schedules::Runs { of: BTreeMap::from([("b".to_string(), keeps("codex:codex:copy")), ("c".to_string(), keeps("codex:codex:thread"))]), ..Default::default() };
        let mut seen = SeenState::fresh();
        seen.pinned.push("codex:codex:pinned".into());
        seen.snooze("codex:codex:later", NOW, NOW + DAY_MS);
        seen.snooze("codex:codex:back", NOW - 2 * DAY_MS, NOW - DAY_MS);
        let uses = Uses { seen, uncopied: HashSet::from(["codex:codex:uncopied".to_string()]), schedules, runs, origins: Arc::default() };
        let needed = needed(&board, &ArchivedIndex::default(), &uses, NOW);
        let stays = |key: &str| stays(key, &past("x", 40), &needed, &Store::default(), NOW).is_some();
        assert_eq!(keys.each_ref().map(|k| stays(k)), [true, false, true], "one marked done goes once it's old");
        assert_eq!(["pinned", "later", "back", "uncopied", "other"].map(|id| stays(&format!("codex:codex:{id}"))), [true, true, false, true, false]);
        for id in ["bots", "bots-last", "sent-to", "went-on", "copy", "thread"] {
            assert!(stays(&format!("codex:codex:{id}")), "{id}, a bot's or a schedule's");
        }
    }

    #[test]
    fn one_its_harness_holds_or_refused_stays_the_refused_for_a_day() {
        let held = Past { held: Some("it's pinned in the Codex app".into()), ..past("a", 40) };
        let store = Store { kept: BTreeMap::from([("codex:codex:b".to_string(), Kept { at: NOW - 1, why: "a fork needs it".into() })]), ..Store::default() };
        let why = |p: &Past, now: i64| stays(&format!("codex:codex:{}", p.id), p, &HashSet::new(), &store, now);
        assert_eq!(why(&held, NOW).as_deref(), Some("it's pinned in the Codex app"));
        assert_eq!(why(&past("b", 40), NOW).as_deref(), Some("a fork needs it"));
        assert_eq!(why(&past("b", 40), NOW + DAY_MS), None, "tried again");
    }

    /// A harness that deletes by itself, with what its settings say.
    struct Own(Mutex<Option<u32>>);

    impl harness::Itself for Own {
        fn days_set(&self, _: &AccountCfg) -> Result<Option<u32>> {
            Ok(*self.0.lock().unwrap())
        }
        fn default_days(&self) -> u32 {
            30
        }
        fn set_days(&self, _: &AccountCfg, days: Option<u32>) -> Result<()> {
            *self.0.lock().unwrap() = days;
            Ok(())
        }
    }

    #[test]
    fn a_harness_that_deletes_by_itself_gets_its_own_days_back_once_this_is_off() {
        let account: AccountCfg = toml::from_str("name = \"claude\"\nharness = \"claude\"\nhome = \"~/.claude\"").unwrap();
        let own = Own(Mutex::new(Some(365)));
        let is = |days: Option<u32>| assert_eq!(*own.0.lock().unwrap(), days);
        let told = tell(&own, &account, Some(30), None).unwrap();
        assert_eq!(told, Some(Told { days: 30, before: Some(365) }));
        is(Some(30));
        // Changed in Settings: what it had at first is still what it goes back to.
        let told = tell(&own, &account, Some(14), told.as_ref()).unwrap();
        assert_eq!(told, Some(Told { days: 14, before: Some(365) }));
        // Changed by hand since: left as it is, on or off.
        *own.0.lock().unwrap() = Some(400);
        assert_eq!(tell(&own, &account, Some(14), told.as_ref()).unwrap(), told);
        is(Some(400));
        assert_eq!(tell(&own, &account, None, told.as_ref()).unwrap(), None);
        is(Some(400));
        *own.0.lock().unwrap() = Some(14);
        tell(&own, &account, None, told.as_ref()).unwrap();
        is(Some(365));
    }
}
