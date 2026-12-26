//! A limit reset an account holds that's about to expire (resets.rs) is used rather than lost
//! (`[limits] use_expiring_resets`, on unless config.toml says otherwise): an hour before it
//! expires, Codealong uses the first to expire by itself. A day before, the usage bar opens that
//! account's card, which says so and offers to use it now or to let it expire
//! (src/ui/AccountResets.tsx), and once one was used its card says that for a day.
//!
//! An hour is late enough that little of what's used after it could have been put back too, and
//! early enough for a use that fails to be tried again, or for a machine that wakes within it. One
//! asleep through that hour loses the reset, as does one with the server not running.
//!
//! A use names its credit, as every use does (codex/resets.rs), so a try repeated after one that
//! went through unanswered, or another of your machines signed in to the same account, finds it
//! spent and spends nothing else. It isn't used while nothing of the account's limits is: there'd
//! be nothing to put back.
//!
//! What you said to let go, and what was used, are in expiring-resets.json, this machine's own:
//! another signed in to the same account asks and uses by itself.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::automate::{self, RetryBackoff, WakeTimer};
use crate::engine::{Handle, Trouble};
use crate::model::Board;
use crate::resets::Resets;
use crate::util::{now_ms, DAY_MS};
use codealong_model::resets::UsedByItself;

/// How long before it expires a reset is used.
const LEAD_MS: i64 = 60 * 60_000;
/// How soon a use that failed is tried again, twice as long each time up to the most.
const AGAIN_MS: i64 = 2 * 60_000;
const AGAIN_AT_MOST_MS: i64 = 10 * 60_000;

const WHAT: &str = "what's to become of limit resets about to expire";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Store {
    /// The credits you said to let expire, with when they do.
    #[serde(default)]
    let_go: BTreeMap<String, Option<i64>>,
    /// The last one used by itself, by account.
    #[serde(default)]
    used: BTreeMap<String, UsedByItself>,
}

impl Store {
    /// Drops what no card shows any more.
    fn prune(&mut self, now: i64) {
        self.let_go.retain(|_, expires| expires.is_none_or(|at| now < at + DAY_MS));
        self.used.retain(|_, u| now < u.at + DAY_MS);
    }
}

fn path() -> PathBuf {
    crate::config::support_dir().join("expiring-resets.json")
}

/// The file as it was last read or written: every board asks.
static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// What the file says, or none while it's there and doesn't read: then nothing is used, as it may
/// hold a reset you said to let go.
fn stored() -> Option<Store> {
    if crate::os::in_tests() {
        return Some(Store::default());
    }
    let mut kept = STORE.lock().unwrap_or_else(|e| e.into_inner());
    let store = kept.get_or_insert_with(|| crate::store::load_whole(&path(), WHAT)).clone();
    (!crate::store::unread(&path())).then_some(store)
}

fn change(f: impl FnOnce(&mut Store)) -> Result<()> {
    let store = change_at(&path(), now_ms(), f)?;
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(store);
    Ok(())
}

fn change_at(path: &Path, now: i64, f: impl FnOnce(&mut Store)) -> Result<Store> {
    crate::store::change(path, WHAT, |s: &mut Store| {
        f(s);
        s.prune(now);
        true
    })
}

/// Lets `credit`, which expires at `expires`, go unused, or with `on` false takes that back.
pub fn let_go(credit: &str, expires: Option<i64>, on: bool) -> Result<()> {
    change(|s| {
        if on {
            s.let_go.insert(credit.to_string(), expires);
        } else {
            s.let_go.remove(credit);
        }
    })
}

/// The accounts' resets for the board, each with what's to become of the first to expire. `on` is
/// `[limits] use_expiring_resets`.
pub fn said(list: Vec<Resets>, on: bool) -> Vec<Resets> {
    said_by(list, on, stored().as_ref())
}

fn said_by(list: Vec<Resets>, on: bool, store: Option<&Store>) -> Vec<Resets> {
    list.into_iter()
        .map(|r| {
            let first = r.credits.first().filter(|_| r.can_use);
            let let_expire = first.is_some_and(|c| store.is_some_and(|s| s.let_go.contains_key(&c.id)));
            let uses_at = first.and_then(|c| c.expires_at).filter(|_| on && store.is_some() && !let_expire).map(|at| at - LEAD_MS);
            let used = store.and_then(|s| s.used.get(&r.account)).cloned();
            Resets { uses_at, let_expire, used, ..r }
        })
        .collect()
}

/// A reset to use now.
#[derive(Clone, Debug, PartialEq)]
struct Due {
    account: String,
    credit: String,
    title: Option<String>,
}

/// Which resets are being used or were, and when to try one again.
#[derive(Default)]
struct User {
    on_way: HashSet<String>,
    /// Spent, which a board published before the read after it may still list.
    done: HashSet<String>,
    tries: HashMap<String, RetryBackoff>,
    wake: WakeTimer,
}

impl User {
    /// The resets to use at `now`, marked as on their way: each one whose time has come and that
    /// hasn't expired, of an account that has used some of its limits.
    fn due(&mut self, board: &Board, now: i64) -> Vec<Due> {
        self.wake.observe(board.rev);
        let listed = |id: &String| board.resets.iter().any(|r| r.credits.iter().any(|c| c.id == *id));
        self.done.retain(listed);
        self.tries.retain(|id, _| listed(id));
        let mut next: Option<i64> = None;
        let mut due = Vec::new();
        for r in &board.resets {
            let (Some(at), Some(c)) = (r.uses_at, r.credits.first()) else { continue };
            if c.expires_at.is_none_or(|e| now >= e) || self.done.contains(&c.id) || self.on_way.contains(&c.id) {
                continue;
            }
            let at = at.max(self.tries.get(&c.id).map_or(0, |t| t.next_at));
            if now < at {
                next = Some(next.map_or(at, |n| n.min(at)));
                continue;
            }
            // A board comes as the account is used.
            if !frees_some(board, &r.account) {
                continue;
            }
            self.on_way.insert(c.id.clone());
            due.push(Due { account: r.account.clone(), credit: c.id.clone(), title: c.title.clone() });
        }
        self.wake.schedule(next);
        due
    }

    /// How a use went: `spent`, or to be tried again while the account still holds it.
    fn went(&mut self, credit: &str, spent: bool, now: i64) {
        self.on_way.remove(credit);
        if spent {
            self.done.insert(credit.to_string());
        } else {
            self.tries.entry(credit.to_string()).or_default().fail(now, AGAIN_MS, Some(AGAIN_AT_MOST_MS), u32::MAX);
        }
    }

    /// The look asked for at `at` came: what's due, unless a later board was looked at meanwhile,
    /// and when to look next.
    fn woke(&mut self, at: i64, board: &Board, now: i64) -> (Vec<Due>, Option<i64>) {
        let due = if self.wake.on_woke(at, board.rev) { self.due(board, now) } else { Vec::new() };
        (due, self.wake.take_wake())
    }
}

/// Whether a reset would put anything back: some limit of the account's is used, or none has been
/// read, when its provider spends nothing if there's nothing to reset.
fn frees_some(board: &Board, account: &str) -> bool {
    board.usage.iter().find(|u| u.account == account).is_none_or(|u| u.meters.is_empty() || u.meters.iter().any(|m| m.percent >= 1.0))
}

/// Uses each of `due` on a thread of its own, as the usage bar's card does.
fn use_all(engine: &Handle, user: &Arc<Mutex<User>>, due: Vec<Due>) {
    for d in due {
        let (engine, user) = (engine.clone(), user.clone());
        automate::spawn_worker("codealong-expiring-reset", move || {
            let spent = use_now(&engine, &d);
            if let Ok(mut u) = user.lock() {
                u.went(&d.credit, spent, now_ms());
            }
            // The board that comes of it says what was used, and has the next try looked for.
            engine.expiring_changed();
        });
    }
}

/// Uses one, and whether that spent it. One you let go since the board that listed it stays.
fn use_now(engine: &Handle, d: &Due) -> bool {
    let wanted = crate::config::current().is_ok_and(|c| c.limits.use_expiring_resets) && stored().is_some_and(|s| !s.let_go.contains_key(&d.credit));
    if !wanted {
        return false;
    }
    let went = engine.use_reset(&d.account, Some(&d.credit));
    let spent = went.as_ref().is_ok_and(|u| u.reset);
    let noted = if spent {
        change(|s| {
            s.used.insert(d.account.clone(), UsedByItself { credit: d.credit.clone(), title: d.title.clone(), at: now_ms() });
        })
    } else {
        Ok(())
    };
    let said = match went {
        // Another use of the account's is under way: yours, from its card.
        Err(e) if e.downcast_ref::<crate::resets::Busy>().is_some() => return false,
        Err(e) => Err(format!("{} held a limit reset that was about to expire, and using it didn't work: {e:#}", d.account)),
        Ok(_) => noted.map_err(|e| format!("Codealong used {}'s limit reset before it expired, and couldn't note that it did: {e:#}", d.account)),
    };
    engine.went(Trouble::Resets, said);
    spent
}

/// Uses the resets about to expire, on each board and at the time the next is due (serve.rs).
#[derive(Default)]
pub struct ExpiringAutomation(Arc<Mutex<User>>);

impl automate::Automation for ExpiringAutomation {
    fn name(&self) -> &'static str {
        "expiring-resets"
    }

    fn on_board(&mut self, engine: &Handle, board: &Board) -> std::result::Result<(), String> {
        let (due, wake) = {
            let mut u = self.0.lock().map_err(|_| "Limit resets about to expire aren't used after an internal error. Quitting Codealong and its server starts it afresh.".to_string())?;
            (u.due(board, now_ms()), u.wake.take_wake())
        };
        use_all(engine, &self.0, due);
        if let Some(at) = wake {
            let (engine, user) = (engine.clone(), self.0.clone());
            automate::spawn_wake_loop("codealong-expiring-resets", at, move |at| {
                let board = engine.board();
                let (due, next) = user.lock().ok()?.woke(at, &board, now_ms());
                use_all(&engine, &user, due);
                next
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AccountCfg;
    use crate::model::{Harness, Meter, Severity, Usage};
    use crate::resets::ResetCredit;

    const HOUR: i64 = 60 * 60_000;
    const NOW: i64 = 1_800_000_000_000;

    fn credit(id: &str, expires_at: Option<i64>) -> ResetCredit {
        ResetCredit { id: id.into(), title: Some("Full reset".into()), description: None, granted_at: Some(1), expires_at }
    }

    fn holding(credits: Vec<ResetCredit>) -> Resets {
        let account = AccountCfg { name: "northwind".into(), harness: "codex".into(), home: "~/.northwind".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        Resets::held(&account, credits, 0, NOW)
    }

    fn usage(percent: f64) -> Usage {
        let meter = Meter { key: "week".into(), label: "Week".into(), window: "Weekly".into(), percent, resets_at: None, severity: Severity::Normal, model: None };
        Usage { account: "northwind".into(), harness: Harness::Codex, plan: None, meters: vec![meter], as_of: Some(NOW), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }
    }

    /// A board where `northwind` has used `percent` and holds one reset expiring at `expires`.
    fn board(rev: u64, percent: f64, expires: i64) -> Board {
        let resets = said_by(vec![holding(vec![credit("a", Some(expires))])], true, Some(&Store::default()));
        Board { rev, usage: vec![usage(percent)], resets, ..Board::default() }
    }

    fn ids(due: Vec<Due>) -> Vec<String> {
        due.into_iter().map(|d| d.credit).collect()
    }

    #[test]
    fn the_first_to_expire_is_used_an_hour_before_unless_you_say_not_to() {
        let two = || vec![holding(vec![credit("b", Some(NOW + 9 * HOUR)), credit("a", Some(NOW + 5 * HOUR))])];
        let store = Store::default();
        let r = &said_by(two(), true, Some(&store))[0];
        assert_eq!((r.uses_at, r.let_expire), (Some(NOW + 4 * HOUR), false), "the one expiring in 5h");
        assert_eq!(said_by(two(), false, Some(&store))[0].uses_at, None, "with the setting off");
        assert_eq!(said_by(two(), true, None)[0].uses_at, None, "while the file of what you let go doesn't read");
        let let_go = Store { let_go: BTreeMap::from([("a".to_string(), Some(NOW + 5 * HOUR))]), ..Store::default() };
        let r = &said_by(two(), true, Some(&let_go))[0];
        assert_eq!((r.uses_at, r.let_expire), (None, true));
        assert_eq!(said_by(vec![holding(vec![credit("a", None)])], true, Some(&store))[0].uses_at, None, "one that never expires");
        let counted = Resets { can_use: false, ..two().remove(0) };
        assert_eq!(said_by(vec![counted], true, Some(&store))[0].uses_at, None, "one Codealong can't use");
    }

    #[test]
    fn its_used_once_when_its_time_comes_and_never_after_it_expired() {
        let mut u = User::default();
        let expires = NOW + 5 * HOUR;
        assert!(u.due(&board(1, 40.0, expires), NOW).is_empty());
        assert_eq!(u.wake.take_wake(), Some(NOW + 4 * HOUR), "looked at then though no board comes");
        let (due, _) = u.woke(NOW + 4 * HOUR, &board(1, 40.0, expires), NOW + 4 * HOUR);
        assert_eq!(ids(due), ["a"]);
        assert!(u.due(&board(2, 40.0, expires), NOW + 4 * HOUR + 1).is_empty(), "it's on its way");
        u.went("a", true, NOW + 4 * HOUR + 2);
        assert!(u.due(&board(3, 40.0, expires), NOW + 4 * HOUR + 3).is_empty(), "a board from before the read after it");
        assert!(User::default().due(&board(1, 40.0, expires), expires).is_empty(), "expired");
    }

    #[test]
    fn it_waits_while_nothing_of_the_limits_is_used() {
        let expires = NOW + HOUR / 2;
        let mut u = User::default();
        assert!(u.due(&board(1, 0.0, expires), NOW).is_empty());
        assert_eq!(ids(u.due(&board(2, 3.0, expires), NOW + 1)), ["a"], "once some is");
        let unread = Board { usage: Vec::new(), ..board(1, 0.0, expires) };
        assert_eq!(ids(User::default().due(&unread, NOW)), ["a"], "unread: its provider spends nothing for nothing");
    }

    #[test]
    fn a_use_that_failed_is_tried_again_until_it_expires() {
        let expires = NOW + HOUR;
        let mut u = User::default();
        assert_eq!(ids(u.due(&board(1, 40.0, expires), NOW)), ["a"]);
        u.went("a", false, NOW);
        assert!(u.due(&board(2, 40.0, expires), NOW + AGAIN_MS - 1).is_empty());
        assert_eq!(u.wake.take_wake(), Some(NOW + AGAIN_MS));
        assert_eq!(ids(u.woke(NOW + AGAIN_MS, &board(2, 40.0, expires), NOW + AGAIN_MS).0), ["a"]);
        u.went("a", false, NOW + AGAIN_MS);
        assert!(u.due(&board(3, 40.0, expires), NOW + 2 * AGAIN_MS).is_empty(), "twice as long the next time");
        assert!(u.due(&board(4, 40.0, expires), expires).is_empty(), "not once it's gone");
    }

    #[test]
    fn what_you_let_go_is_kept_until_its_long_expired_and_can_be_taken_back() {
        let dir = crate::fixtures::scratch("expiring-resets");
        let file = dir.join("expiring-resets.json");
        change_at(&file, NOW, |s| {
            s.let_go.insert("a".into(), Some(NOW + HOUR));
            s.let_go.insert("never".into(), None);
            s.used.insert("northwind".into(), UsedByItself { credit: "z".into(), title: None, at: NOW });
        })
        .unwrap();
        let read = |now| change_at(&file, now, |_| {}).unwrap();
        assert_eq!(read(NOW + 2 * HOUR).let_go.len(), 2);
        let later = read(NOW + 3 * DAY_MS);
        assert_eq!(later.let_go.keys().collect::<Vec<_>>(), ["never"]);
        assert!(later.used.is_empty(), "its card said so for a day");
        assert!(change_at(&file, NOW, |s| { s.let_go.remove("never"); }).unwrap().let_go.is_empty());
    }
}
