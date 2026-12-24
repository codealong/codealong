//! Schedules on spare usage (`When::Spare`): once an account a schedule's sessions start on has
//! much of its weekly limit left (its monthly one where that's all it has, never the 5-hour one) as
//! that limit is about to reset, a new session goes on that account to spend it before it's lost.
//! Pure, over the board's usage and sessions: which accounts a schedule watches (`watched`), what
//! each one's numbers say (`read`), whether that's in time now (`in_time`), and the run due
//! (`due`), once for each account each time its limit comes round (`Found::id`).

use std::collections::HashSet;

use crate::config::{AccountCfg, Config};
use crate::model::{Board, Meter, Usage};

use super::rule::Zone;
use super::runner::{Cause, Job};
use super::{busy, clock_text, duration_ms, machines, place, starts_from, Found, Overlap, Schedule, Track, When};

const HOUR_MS: i64 = 3_600_000;
/// Numbers read longer ago than this say nothing of the room left: Claude's, Cursor's and
/// Antigravity's are read every 5 minutes (10 while the endpoint asks us to slow down), and
/// Codex's come with its turns and its hourly read of its limits (accountpoll.rs), so a while past
/// an hour is the most a working read is behind.
pub const FRESH_MS: i64 = 2 * HOUR_MS;
/// It's too late to start once the reset is this close: a run started later would spend mostly
/// the next week's limit, which is what this kind of schedule leaves alone.
pub const FLOOR_MS: i64 = HOUR_MS;
/// How long before a reset it may look from: no sooner than an hour past `FLOOR_MS`, and no more
/// than three days, past which "about to reset" stops meaning it.
pub const LEAST_BEFORE_MS: i64 = 2 * HOUR_MS;
pub const MOST_BEFORE_MS: i64 = 3 * 24 * HOUR_MS;
/// The least room left it may ask for, in percent.
pub const LEAST_LEFT: u8 = 5;

/// The account a run on spare usage goes on, as the routing group says it (a member's model and
/// effort) under what the schedule says (its own model and effort, which win, as a start's do).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct On {
    pub account: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// The schedule a run `on` an account starts as: on that account, by name, with its model and
/// effort, which the usage was read for (runner.rs `fire_in`). A start picks it as it is then,
/// with no routing group to pick another.
pub fn on(s: &Schedule, on: &On) -> Schedule {
    let mut s = s.clone();
    s.run.account = on.account.clone();
    s.run.model = on.model.clone();
    s.run.effort = on.effort.clone();
    s
}

/// An account a schedule watches, with the model and effort its run would go on.
#[derive(Debug, Clone, PartialEq)]
pub struct Watched<'a> {
    pub account: &'a AccountCfg,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// The accounts a schedule on `account` watches, of those turned on: the one it names; the members of the routing group it names
/// (with theirs, a member's model and effort), or every account for a group with none; or Auto's:
/// its project's group or `[routing] auto`'s, else every account, of every harness, since an
/// account left alone is the one most likely to have its week go to waste. A boundary group's only
/// while their sign-in qualifies (`qualifies`), as a start's.
pub fn watched<'a>(cfg: &'a Config, account: &'a str, project: Option<&str>, qualifies: impl Fn(&AccountCfg) -> bool) -> Vec<Watched<'a>> {
    let from = starts_from(cfg, account, project);
    let named = |s: &str| Some(s.trim()).filter(|s| !s.is_empty()).map(str::to_string);
    let plain = |a: &'a AccountCfg| Watched { account: a, model: None, effort: None };
    let on = cfg.accounts.iter().filter(|a| !a.disabled);
    let ok = |a: &AccountCfg| crate::boundary::group_of(cfg, &a.name).is_none_or(|b| !b.require_commercial) || qualifies(a);
    match from.group {
        Some(g) if g.members.is_empty() => on.filter(|a| ok(a)).map(plain).collect(),
        Some(g) => g
            .members
            .iter()
            .filter_map(|m| {
                let a = cfg.accounts.iter().find(|a| a.name == m.account.trim() && !a.disabled)?;
                ok(a).then(|| Watched { account: a, model: named(&m.model), effort: named(&m.effort) })
            })
            .collect(),
        None if from.auto && from.named.is_empty() => on.filter(|a| ok(a)).map(plain).collect(),
        // Auto's group, named and not there, which the Schedules view says (machines.rs `able_at`).
        None if from.auto => Vec::new(),
        None => match crate::boundary::named(cfg, from.named) {
            Some(b) => b
                .accounts
                .iter()
                .filter_map(|name| cfg.accounts.iter().find(|a| a.name == name.trim() && !a.disabled))
                .filter(|a| !b.require_commercial || qualifies(a))
                .map(plain)
                .collect(),
            None => on.filter(|a| a.name == from.named).map(plain).collect(),
        },
    }
}

/// What an account's numbers say of the room a run on `model` would have.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// The least of its budget left, in percent, among the limits the run spends.
    pub left: f64,
    /// The reset that's coming, and the limit's key and window.
    pub reset: i64,
    pub meter: String,
    /// Its budget is weekly, not monthly.
    pub weekly: bool,
    /// Each budget limit the run spends: its window, how much is used and when it resets.
    pub limits: Vec<(String, f64, Option<i64>)>,
}

impl Reading {
    pub fn span(&self) -> &'static str {
        if self.weekly { "week" } else { "month" }
    }
}

/// What `u`, an account's usage, says of the room a run on `model` would have, or why it says
/// nothing: no numbers, or numbers too old (`FRESH_MS`); signed out, or with no limits to read; a
/// session of it turned away at a limit that hasn't lifted (`refused`); a limit it spends at its
/// cap (`cap`, the 5-hour one too, which it waits out); or no budget that resets.
///
/// Its budget is its weekly limits, else its monthly ones (`start::budget`), each it spends
/// (`start::spends`); the room is the least left among them. With no model named every limit is
/// spent, so the room is the least of all; and the reset that's coming is an all-models limit's
/// where it has one, so a per-model limit about to reset doesn't set off a run that could start on
/// another model.
pub fn read(u: Option<&Usage>, model: Option<&str>, cap: Option<u8>, refused: bool, now: i64) -> Result<Reading, String> {
    let u = u.ok_or("It has no numbers.")?;
    if u.needs_sign_in {
        return Err("It isn't signed in.".into());
    }
    if u.no_limits {
        return Err("It keeps no limits Codealong can read.".into());
    }
    if u.loading {
        return Err("Its numbers aren't read yet.".into());
    }
    if let Some(e) = &u.error {
        return Err(format!("It has no numbers: {e}"));
    }
    match u.as_of {
        _ if u.meters.is_empty() => return Err("It has no numbers.".into()),
        None => return Err("Its numbers don't say when they were read.".into()),
        Some(at) if now - at > FRESH_MS => return Err(format!("Its numbers are {} old.", crate::exhausted::in_words(now - at))),
        Some(_) => {}
    }
    if refused {
        return Err("A session of it was turned away at a limit that hasn't lifted.".into());
    }
    if crate::start::near_limit(u, model, cap) {
        return Err("A limit it spends is at its cap.".into());
    }
    let spent: Vec<&Meter> = u.meters.iter().filter(|m| crate::start::spends(model, m.model.as_deref(), &u.meters)).collect();
    let (budget, weekly) = crate::start::budget(&spent);
    if budget.is_empty() {
        return Err("It has no weekly or monthly limit.".into());
    }
    let left = budget.iter().map(|m| (100.0 - m.percent).max(0.0)).fold(100.0, f64::min);
    let all_models = model.is_none() && budget.iter().any(|m| m.model.is_none());
    let coming = budget.iter().filter(|m| !all_models || m.model.is_none()).filter_map(|m| Some((m.resets_at.filter(|&r| r > now)?, m))).min_by_key(|(r, _)| *r);
    let span = if weekly { "week" } else { "month" };
    let Some((reset, meter)) = coming else { return Err(format!("Its {span} hasn't started: nothing resets.")) };
    let limits = budget.iter().map(|m| (m.window.clone(), m.percent, m.resets_at)).collect();
    Ok(Reading { left, reset, meter: meter.key.clone(), weekly, limits })
}

/// Whether a reading is in time now for a schedule that wants `left` percent, up to `before` ms
/// ahead of the reset: room enough, the reset no further off than `before`, and no nearer than
/// `FLOOR_MS`. Why not, when it isn't.
pub fn in_time(r: &Reading, left: u8, before: i64, now: i64, zone: &dyn Zone) -> Result<(), String> {
    let has = r.left.floor();
    if has < f64::from(left) {
        return Err(format!("{has}% of its {} is left, under {left}%.", r.span()));
    }
    let to = r.reset - now;
    if to < FLOOR_MS {
        return Err(format!("It resets in {}: too late to start.", crate::exhausted::in_words(to)));
    }
    if to > before {
        return Err(format!("{has}% of its {} is left; it's in time from {}.", r.span(), clock_text(r.reset - before, zone)));
    }
    Ok(())
}

/// One account's window that's in time now.
#[derive(Debug, Clone, PartialEq)]
pub struct Spare {
    pub on: On,
    pub reading: Reading,
    pub found: Found,
}

/// Each account `s` watches on this board, with what its numbers say of the room a run on it would
/// have, in time now or not, and the window that room is in. The limits its run spends are those of
/// the model it starts on: the one named, else the account's own (`default`), as a start reads them
/// (start.rs `check_model`); with none known, every limit.
fn looks(s: &Schedule, cfg: &Config, board: &Board, now: i64, zone: &dyn Zone, default: &dyn Fn(&AccountCfg) -> Option<String>) -> Vec<(On, Result<(Reading, Found), String>)> {
    let project = place(s, board).map(|l| l.project.as_str());
    let refused = crate::start::refused_accounts(&crate::start::all_sessions(&board.lanes), now);
    let watched = watched(cfg, &s.run.account, project, |a| crate::start::qualifies_on(Some(board), a, now));
    watched
        .into_iter()
        .map(|w| {
            let on = On { account: w.account.name.clone(), model: s.run.model.clone().or(w.model), effort: s.run.effort.clone().or(w.effort) };
            let u = board.usage.iter().find(|u| u.account == on.account);
            let model = on.model.clone().or_else(|| default(w.account));
            let reading = known(board, &on.account, u).and_then(|_| read(u, model.as_deref(), w.account.usage_cap, refused.contains(&on.account), now)).map(|r| (found(&on.account, u, &r, zone), r));
            (on, reading.map(|(found, r)| (r, found)))
        })
        .collect()
}

/// The model an account starts on when none is named: what its harness's own settings say.
fn own_model(a: &AccountCfg) -> Option<String> {
    crate::harness::of(a).and_then(|h| h.default_model(a))
}

/// Whether who an account is signed in as is known, which its window's id goes by (`who`): its usage
/// says, or the sign-in poll has read it and found no one, when the id goes by its name. Not in the
/// moments after a start before the poll's first read (signin.rs `SignInPoll`, put on usage as the
/// board is made), when an id by its name would be another than the one its last run went by, and
/// the same window would run again.
fn known(board: &Board, account: &str, u: Option<&Usage>) -> Result<(), String> {
    match u {
        Some(u) if u.signed_in_as.is_none() && !board.sign_ins.iter().any(|s| s.account == account) => Err("Who it's signed in as isn't read yet.".into()),
        _ => Ok(()),
    }
}

/// Each account `s` watches on this board, with what its numbers say: in time now, or why not.
pub fn readings(s: &Schedule, cfg: &Config, board: &Board, now: i64, zone: &dyn Zone) -> Vec<(String, Result<Spare, String>)> {
    readings_with(s, cfg, board, now, zone, &own_model)
}

/// `readings`, with the model an account starts on when none is named given (`default`).
fn readings_with(s: &Schedule, cfg: &Config, board: &Board, now: i64, zone: &dyn Zone, default: &dyn Fn(&AccountCfg) -> Option<String>) -> Vec<(String, Result<Spare, String>)> {
    let When::Spare { left, before } = &s.when else { return Vec::new() };
    let Some(before) = duration_ms(before) else { return Vec::new() };
    looks(s, cfg, board, now, zone, default)
        .into_iter()
        .map(|(on, r)| {
            let account = on.account.clone();
            let spare = r.and_then(|(reading, found)| in_time(&reading, *left, before, now, zone).map(|_| Spare { on, reading, found }));
            (account, spare)
        })
        .collect()
}

/// When a schedule on spare usage next has a chance to run, for its row: now, for an account in
/// time it hasn't run for, else the soonest an account with room enough now comes within `before`
/// of its reset. None while no account has the room. A chance, not a time: the room may go to
/// other work before then.
pub fn next_chance(s: &Schedule, track: Option<&Track>, cfg: &Config, board: &Board, now: i64, zone: &dyn Zone) -> Option<i64> {
    let When::Spare { left, before } = &s.when else { return None };
    let before = duration_ms(before)?;
    let theirs: HashSet<&str> = if s.runs_on.shared() { machines::their_seen(&board.machines, &s.id) } else { HashSet::new() };
    let ran = |id: &str| track.is_some_and(|t| t.seen.iter().any(|x| x == id)) || theirs.contains(id);
    looks(s, cfg, board, now, zone, &own_model)
        .into_iter()
        .filter_map(|(_, r)| {
            let (reading, found) = r.ok()?;
            let room = reading.left.floor() >= f64::from(*left) && reading.reset - now >= FLOOR_MS;
            (room && !ran(&found.id)).then(|| (reading.reset - before).max(now))
        })
        .min()
}

/// The accounts in time now, the soonest reset first, then the most room.
pub fn in_time_now(s: &Schedule, cfg: &Config, board: &Board, now: i64, zone: &dyn Zone) -> Vec<Spare> {
    let mut out: Vec<Spare> = readings(s, cfg, board, now, zone).into_iter().filter_map(|(_, r)| r.ok()).collect();
    out.sort_by(|a, b| a.reading.reset.cmp(&b.reading.reset).then(b.reading.left.total_cmp(&a.reading.left)));
    out
}

/// What a window is, for its run: by an id that's one for each account each time its limit comes
/// round, whatever the account is called (`who`), its reset to the hour (Claude's carries a
/// fraction of a second that a later read may not); and in words.
fn found(account: &str, u: Option<&Usage>, r: &Reading, zone: &dyn Zone) -> Found {
    let hour = (r.reset + HOUR_MS / 2).div_euclid(HOUR_MS);
    let has = r.left.floor();
    let text = r
        .limits
        .iter()
        .map(|(window, used, reset)| match reset {
            Some(at) => format!("{window}: {used:.0}% used, resets {}", clock_text(*at, zone)),
            None => format!("{window}: {used:.0}% used"),
        })
        .collect::<Vec<_>>()
        .join("\n");
    Found { id: format!("spare:{}:{}:{hour}", who(account, u), r.meter), title: format!("{account} has {has}% of its {} left", r.span()), text, ..Found::default() }
}

/// Which subscription an account is, for a window's id: who it's signed in as where its usage says
/// (one subscription under two names, or on two of your machines, is one), hashed so no address
/// goes into a run's record or to your other machines; else its name.
fn who(account: &str, u: Option<&Usage>) -> String {
    let Some(w) = u.and_then(|u| u.signed_in_as.as_ref()).filter(|w| w.email.is_some() || w.organization.is_some()) else { return account.to_string() };
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{}\n{}", w.email.as_deref().unwrap_or_default(), w.organization.as_deref().unwrap_or_default()).as_bytes());
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// The run due for a schedule on spare usage (runner.rs `plan_in`), on this machine's turn: for
/// the first account in time now that it hasn't run for, here or on another of your machines
/// (`shared`, one that runs on one of them). None while its last run is still starting (a start
/// whose session hasn't shown yet), works or waits on you, and it doesn't start another beside it:
/// an account in time stays so for its run, rather than a skip using its window up, and the next
/// account's run goes once the last is done.
pub(super) fn due(s: &Schedule, track: &Track, board: &Board, cfg: &Config, shared: bool, now: i64, zone: &dyn Zone) -> Option<Job> {
    let last_on = track.runs.iter().any(|r| r.pending.is_some()) || track.started.as_deref().is_some_and(|k| busy(board, k));
    if s.overlap == Overlap::Skip && last_on {
        return None;
    }
    let theirs: HashSet<&str> = if shared { machines::their_seen(&board.machines, &s.id) } else { HashSet::new() };
    let spare = in_time_now(s, cfg, board, now, zone).into_iter().find(|x| !track.seen.contains(&x.found.id) && !theirs.contains(x.found.id.as_str()))?;
    let r = &spare.reading;
    let (has, account, span) = (r.left.floor(), &spare.on.account, r.span());
    let why = format!("{account}: {has}% of its {span} left, {} before it resets", crate::exhausted::in_words(r.reset - now));
    let said = format!("run on {account}, which has {has}% of its {span} left until it resets {} (in {})", clock_text(r.reset, zone), crate::exhausted::in_words(r.reset - now));
    Some(Job::Fire { id: s.id.clone(), cause: Cause { why, said, found: vec![spare.found], on: Some(spare.on), ..Cause::default() } })
}

/// What a schedule on spare usage would do now (`--snapshot --spare-plan`, `--schedule-plan`): each
/// account it watches, in time now or why not, and the run that would go, as the planner would ask
/// for it, nothing started.
pub fn plan(s: &Schedule, track: &Track, cfg: &Config, board: &Board, now: i64, zone: &dyn Zone) -> serde_json::Value {
    let accounts: Vec<serde_json::Value> = readings(s, cfg, board, now, zone)
        .into_iter()
        .map(|(account, r)| match r {
            Ok(x) => serde_json::json!({ "account": account, "inTime": true, "left": x.reading.left.floor(), "resetsAt": x.reading.reset, "window": x.found.id, "ran": track.seen.contains(&x.found.id) }),
            Err(why) => serde_json::json!({ "account": account, "inTime": false, "why": why }),
        })
        .collect();
    let run = match due(s, track, board, cfg, false, now, zone) {
        Some(Job::Fire { cause, .. }) => {
            let on = cause.on.unwrap_or_default();
            serde_json::json!({ "account": on.account, "model": on.model, "effort": on.effort, "why": cause.why, "said": cause.said })
        }
        _ => serde_json::Value::Null,
    };
    serde_json::json!({ "when": super::when_words(&s.when), "accounts": accounts, "run": run })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, RoutingGroupCfg};
    use crate::model::{Severity, SignedInAs};
    use crate::schedules::rule::Local;
    use crate::schedules::Run;

    const NOW: i64 = 1_800_000_000_000;

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("/Users/me/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn meter(key: &str, window: &str, percent: f64, resets_in: Option<i64>, model: Option<&str>) -> Meter {
        Meter { key: key.into(), label: key.into(), window: window.into(), percent, resets_at: resets_in.map(|h| NOW + h), severity: Severity::Normal, model: model.map(String::from) }
    }

    fn usage(name: &str, meters: Vec<Meter>) -> Usage {
        Usage { account: name.into(), harness: crate::model::Harness::Claude, plan: None, meters, as_of: Some(NOW - 60_000), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }
    }

    /// A Claude account's numbers: the 5-hour window, the week, and Fable's week.
    fn claude(name: &str, week: f64, week_resets_in: i64, fable: f64) -> Usage {
        usage(name, vec![meter("session", "5-hour session", 10.0, Some(3 * HOUR_MS), None), meter("week", "Weekly, all models", week, Some(week_resets_in), None), meter("model:Fable", "Weekly, Fable only", fable, Some(week_resets_in + 30 * HOUR_MS), Some("Fable"))])
    }

    fn spare(account: &str) -> Schedule {
        Schedule { id: "s-1".into(), name: "Backlog".into(), when: When::spare(), run: Run { account: account.into(), prompt: "Work the backlog".into(), ..Run::default() }, ..Schedule::default() }
    }

    fn cfg(accounts: Vec<AccountCfg>) -> Config {
        Config { accounts, ..Config::default() }
    }

    /// A board with these numbers, each account's sign-in read and saying no one.
    fn board(usage: Vec<Usage>) -> Board {
        let sign_ins = usage.iter().map(|u| crate::signin::SignIn { account: u.account.clone(), ..Default::default() }).collect();
        Board { usage, sign_ins, ..Board::default() }
    }

    #[test]
    fn reads_the_week_and_never_the_five_hour_window() {
        let u = usage("atlas", vec![meter("session", "5-hour session", 85.0, Some(HOUR_MS), None), meter("week", "Weekly, all models", 60.0, Some(5 * HOUR_MS), None)]);
        let r = read(Some(&u), None, None, false, NOW).unwrap();
        assert_eq!((r.left, r.reset, r.meter.as_str(), r.weekly), (40.0, NOW + 5 * HOUR_MS, "week", true));
    }

    #[test]
    fn reads_the_month_where_there_is_no_week() {
        let u = usage("cursor", vec![meter("model:Cursor", "Monthly, Cursor models", 10.0, Some(6 * HOUR_MS), Some("Cursor")), meter("model:Other", "Monthly, other models", 55.0, Some(6 * HOUR_MS), Some("Other"))]);
        let r = read(Some(&u), None, None, false, NOW).unwrap();
        assert_eq!((r.left, r.weekly, r.span()), (45.0, false, "month"));
    }

    #[test]
    fn the_room_is_the_least_left_among_the_limits_its_model_spends() {
        let u = claude("atlas", 40.0, 6 * HOUR_MS, 90.0);
        // Fable spends the week and Fable's own, which is nearly used up.
        assert_eq!(read(Some(&u), Some("fable"), Some(95), false, NOW).unwrap().left, 10.0);
        // Opus doesn't spend Fable's.
        assert_eq!(read(Some(&u), Some("opus"), None, false, NOW).unwrap().left, 60.0);
        // Nor does a run with no model named start on Fable's reset when an all-models one is there.
        let fable_first = Usage { meters: vec![meter("week", "Weekly, all models", 40.0, Some(50 * HOUR_MS), None), meter("model:Fable", "Weekly, Fable only", 10.0, Some(5 * HOUR_MS), Some("Fable"))], ..usage("atlas", Vec::new()) };
        let r = read(Some(&fable_first), None, None, false, NOW).unwrap();
        assert_eq!((r.meter.as_str(), r.reset), ("week", NOW + 50 * HOUR_MS));
        // Named, Fable's reset is the one that's coming.
        assert_eq!(read(Some(&fable_first), Some("fable"), None, false, NOW).unwrap().meter, "model:Fable");
    }

    #[test]
    fn numbers_that_say_nothing_never_set_it_off() {
        let ok = claude("atlas", 40.0, 6 * HOUR_MS, 0.0);
        assert!(read(Some(&ok), None, None, false, NOW).is_ok());
        let says = |u: Usage| read(Some(&u), None, None, false, NOW).unwrap_err();
        assert_eq!(read(None, None, None, false, NOW).unwrap_err(), "It has no numbers.");
        assert_eq!(says(Usage { as_of: Some(NOW - 3 * HOUR_MS), ..ok.clone() }), "Its numbers are 3h old.");
        assert_eq!(says(Usage { needs_sign_in: true, ..ok.clone() }), "It isn't signed in.");
        assert_eq!(says(Usage { no_limits: true, meters: Vec::new(), ..ok.clone() }), "It keeps no limits Codealong can read.");
        assert_eq!(says(Usage { loading: true, ..ok.clone() }), "Its numbers aren't read yet.");
        assert_eq!(says(Usage { error: Some("The usage endpoint said 500.".into()), meters: Vec::new(), ..ok.clone() }), "It has no numbers: The usage endpoint said 500.");
        assert_eq!(read(Some(&ok), None, None, true, NOW).unwrap_err(), "A session of it was turned away at a limit that hasn't lifted.");
        // An unstarted week (Claude's rolls from first use) has nothing to lose.
        assert_eq!(says(usage("atlas", vec![meter("week", "Weekly, all models", 0.0, None, None)])), "Its week hasn't started: nothing resets.");
        // Numbers from before a reset that has passed.
        assert_eq!(says(usage("atlas", vec![meter("week", "Weekly, all models", 20.0, Some(-HOUR_MS), None)])), "Its week hasn't started: nothing resets.");
    }

    #[test]
    fn a_limit_at_its_cap_waits_until_it_eases() {
        let full = Usage { meters: vec![meter("session", "5-hour session", 95.0, Some(2 * HOUR_MS), None), meter("week", "Weekly, all models", 50.0, Some(6 * HOUR_MS), None)], ..usage("atlas", Vec::new()) };
        assert_eq!(read(Some(&full), None, None, false, NOW).unwrap_err(), "A limit it spends is at its cap.");
        let eased = Usage { meters: vec![meter("session", "5-hour session", 0.0, None, None), meter("week", "Weekly, all models", 50.0, Some(6 * HOUR_MS), None)], ..full };
        assert!(read(Some(&eased), None, None, false, NOW).is_ok());
    }

    #[test]
    fn its_in_time_from_before_the_reset_until_an_hour_before() {
        let r = |left: f64, reset_in: i64| Reading { left, reset: NOW + reset_in, meter: "week".into(), weekly: true, limits: Vec::new() };
        let before = 8 * HOUR_MS;
        assert!(in_time(&r(40.0, 8 * HOUR_MS), 30, before, NOW, &Local).is_ok());
        assert!(in_time(&r(30.4, 2 * HOUR_MS), 30, before, NOW, &Local).is_ok());
        assert!(in_time(&r(40.0, HOUR_MS), 30, before, NOW, &Local).is_ok());
        assert!(in_time(&r(40.0, 8 * HOUR_MS + 60_000), 30, before, NOW, &Local).unwrap_err().starts_with("40% of its week is left; it's in time from "));
        assert_eq!(in_time(&r(40.0, HOUR_MS - 60_000), 30, before, NOW, &Local).unwrap_err(), "It resets in 59m: too late to start.");
        assert_eq!(in_time(&r(29.9, 4 * HOUR_MS), 30, before, NOW, &Local).unwrap_err(), "29% of its week is left, under 30%.");
    }

    #[test]
    fn watches_the_account_its_group_or_autos() {
        let (mut off, boundary_out) = (account("off", "claude"), account("work", "claude"));
        off.disabled = true;
        let mut c = cfg(vec![account("atlas", "claude"), account("codex", "codex"), off, boundary_out]);
        let names = |w: Vec<Watched>| w.into_iter().map(|w| (w.account.name.clone(), w.model)).collect::<Vec<_>>();
        let all = |_: &AccountCfg| true;
        assert_eq!(names(watched(&c, "atlas", None, all)), [("atlas".to_string(), None)]);
        assert_eq!(names(watched(&c, "off", None, all)), []);
        // Auto with no group: every account turned on, of every harness.
        assert_eq!(names(watched(&c, "auto", None, all)).len(), 3);
        assert_eq!(names(watched(&c, "", None, all)).len(), 3);
        let member = |a: &str, model: &str| GroupMemberCfg { account: a.into(), model: model.into(), effort: String::new() };
        c.boundaries = vec![crate::config::BoundaryCfg { name: "safe".into(), accounts: vec!["atlas".into(), "work".into()], ..Default::default() }];
        c.routing.groups = vec![
            RoutingGroupCfg { name: "nightly".into(), members: vec![member("codex", "gpt-5.5"), member("off", ""), member("atlas", "")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "safe".into(), members: vec![member("atlas", ""), member("work", "")], ..RoutingGroupCfg::default() },
        ];
        assert_eq!(names(watched(&c, "nightly", None, all)), [("codex".to_string(), Some("gpt-5.5".to_string())), ("atlas".to_string(), None)]);
        // A boundary group's members only while their sign-in qualifies.
        assert_eq!(names(watched(&c, "safe", None, |a| a.name == "atlas")), [("atlas".to_string(), None)]);
        // Auto's group, named in [routing] auto.
        c.routing.auto = "nightly".into();
        assert_eq!(names(watched(&c, "auto", None, all)).len(), 2);
        c.routing.auto = "gone".into();
        assert_eq!(names(watched(&c, "auto", None, all)), []);
        // Outside commercial boundaries, `qualifies` isn't asked at all.
        c.routing.auto.clear();
        let asked = std::cell::RefCell::new(Vec::<String>::new());
        let _ = watched(&c, "auto", None, |a| {
            asked.borrow_mut().push(a.name.clone());
            true
        });
        assert_eq!(*asked.borrow(), vec!["atlas".to_string(), "work".to_string()]);
    }

    #[test]
    fn a_window_is_one_for_a_subscription_however_its_named_and_names_no_address() {
        let r = Reading { left: 40.0, reset: NOW + 5 * HOUR_MS + 400, meter: "week".into(), weekly: true, limits: Vec::new() };
        let signed = |name: &str, org: &str| Usage { signed_in_as: Some(SignedInAs { email: Some("sam@example.com".into()), organization: Some(org.into()), organization_name: None }), ..usage(name, Vec::new()) };
        let (a, b) = (found("atlas", Some(&signed("atlas", "org-1")), &r, &Local), found("claude-work", Some(&signed("claude-work", "org-1")), &r, &Local));
        assert_eq!(a.id, b.id);
        assert!(!a.id.contains("sam") && !a.id.contains("example"), "{}", a.id);
        // A read a moment later, its reset a fraction of a second off, is the same window.
        assert_eq!(found("atlas", Some(&signed("atlas", "org-1")), &Reading { reset: NOW + 5 * HOUR_MS - 300, ..r.clone() }, &Local).id, a.id);
        // Another organization under the same email is another subscription.
        assert_ne!(found("atlas", Some(&signed("atlas", "org-2")), &r, &Local).id, a.id);
        // Next week's is another window.
        assert_ne!(found("atlas", Some(&signed("atlas", "org-1")), &Reading { reset: r.reset + 7 * 24 * HOUR_MS, ..r.clone() }, &Local).id, a.id);
        // With no sign-in said, its name.
        assert!(found("atlas", None, &r, &Local).id.starts_with("spare:atlas:week:"));
        assert_eq!(a.title, "atlas has 40% of its week left");
    }

    #[test]
    fn the_soonest_reset_goes_first_and_the_run_goes_on_its_account() {
        let c = cfg(vec![account("atlas", "claude"), account("borealis", "claude"), account("cirrus", "claude")]);
        let board = board(vec![claude("atlas", 50.0, 7 * HOUR_MS, 0.0), claude("borealis", 40.0, 3 * HOUR_MS, 0.0), claude("cirrus", 80.0, 2 * HOUR_MS, 0.0)]);
        let s = Schedule { run: Run { model: Some("opus".into()), ..spare("auto").run }, ..spare("auto") };
        let found = in_time_now(&s, &c, &board, NOW, &Local);
        assert_eq!(found.iter().map(|x| x.on.account.as_str()).collect::<Vec<_>>(), ["borealis", "atlas"]);
        assert_eq!(found[0].on, On { account: "borealis".into(), model: Some("opus".into()), effort: None });
        let readings = readings(&s, &c, &board, NOW, &Local);
        assert_eq!(readings[2].1.as_ref().unwrap_err(), "20% of its week is left, under 30%.");
        let Some(Job::Fire { cause, .. }) = due(&s, &Track::default(), &board, &c, false, NOW, &Local) else { panic!("due") };
        assert_eq!(cause.on.as_ref().map(|o| o.account.as_str()), Some("borealis"));
        assert_eq!(cause.why, "borealis: 60% of its week left, 3h before it resets");
        assert!(cause.said.starts_with("run on borealis, which has 60% of its week left until it resets "), "{}", cause.said);
        // A run starts as that account, by name, on the model its numbers were read for.
        let ran = on(&s, &cause.on.unwrap());
        assert_eq!((ran.run.account.as_str(), ran.run.model.as_deref()), ("borealis", Some("opus")));
    }

    /// After a restart the numbers kept come back before the sign-in poll's first read: the window
    /// waits for it rather than go by the account's name, which isn't the id its run went by.
    #[test]
    fn a_window_run_before_a_restart_isnt_run_again_after_it() {
        let c = cfg(vec![account("atlas", "claude")]);
        let s = spare("atlas");
        let signed = crate::signin::SignIn { account: "atlas".into(), email: Some("sam@example.com".into()), organization: Some("org-1".into()), ..Default::default() };
        let kept = claude("atlas", 50.0, 5 * HOUR_MS, 0.0);
        let read_in = |sign_ins: Vec<crate::signin::SignIn>| {
            let mut b = Board { usage: vec![kept.clone()], sign_ins, ..Board::default() };
            crate::usage::with_sign_ins(&mut b.usage, &b.sign_ins);
            b
        };
        let due_on = |b: &Board, t: &Track| match due(&s, t, b, &c, false, NOW, &Local) {
            Some(Job::Fire { cause, .. }) => Some(cause.found[0].id.clone()),
            _ => None,
        };
        // Before the poll has read it: nothing yet.
        let before = read_in(Vec::new());
        assert_eq!(due_on(&before, &Track::default()), None);
        assert_eq!(readings(&s, &c, &before, NOW, &Local)[0].1.as_ref().unwrap_err(), "Who it's signed in as isn't read yet.");
        // Once it has, the window runs, by who it's signed in as.
        let ran = due_on(&read_in(vec![signed.clone()]), &Track::default()).unwrap();
        let t = Track { seen: vec![ran.clone()], ..Track::default() };
        // A restart: the same numbers, kept, and no sign-in read yet. Then read again.
        assert_eq!(due_on(&before, &t), None);
        assert_eq!(due_on(&read_in(vec![signed]), &t), None);
        // An account whose sign-in says no one goes by its name, the same each time.
        let nobody = read_in(vec![crate::signin::SignIn { account: "atlas".into(), ..Default::default() }]);
        assert!(due_on(&nobody, &Track::default()).unwrap().starts_with("spare:atlas:week:"));
    }

    /// With no model named, the limits read are the account's own model's, which its session
    /// starts on: Antigravity's pools each name theirs, and one resetting soon that its run wouldn't
    /// spend doesn't set it off.
    #[test]
    fn with_no_model_named_it_reads_the_limits_of_the_model_the_account_starts_on() {
        let c = cfg(vec![account("antigravity", "antigravity")]);
        let s = spare("antigravity");
        let pools = usage("antigravity", vec![meter("model:Gemini", "Weekly, Gemini models", 40.0, Some(6 * 24 * HOUR_MS), Some("Gemini")), meter("model:Claude & GPT", "Weekly, Claude & GPT models", 10.0, Some(3 * HOUR_MS), Some("Claude & GPT"))]);
        let b = board(vec![pools]);
        let gemini = readings_with(&s, &c, &b, NOW, &Local, &|_| Some("gemini-3-pro".into()));
        assert!(gemini[0].1.as_ref().unwrap_err().starts_with("60% of its week is left; it's in time from "), "{gemini:?}");
        let claude = readings_with(&s, &c, &b, NOW, &Local, &|_| Some("claude-sonnet-4-5".into()));
        assert_eq!(claude[0].1.as_ref().map(|x| (x.reading.meter.as_str(), x.on.model.clone())), Ok(("model:Claude & GPT", None)), "the session starts on the account's own model, named or not");
        // With no default known, every limit counts: the soonest reset, and the least room.
        let unknown = readings_with(&s, &c, &b, NOW, &Local, &|_| None);
        assert_eq!(unknown[0].1.as_ref().map(|x| (x.reading.meter.as_str(), x.reading.left)), Ok(("model:Claude & GPT", 60.0)));
    }

    #[test]
    fn its_next_chance_is_when_an_account_with_room_comes_in_time() {
        let c = cfg(vec![account("atlas", "claude"), account("borealis", "claude"), account("cirrus", "claude")]);
        let s = spare("auto");
        let chance = |usage: Vec<Usage>, track: Option<&Track>| next_chance(&s, track, &c, &board(usage), NOW, &Local);
        // Atlas comes in time in 4h, borealis in 12h; cirrus hasn't the room.
        let usage = vec![claude("atlas", 50.0, 12 * HOUR_MS, 0.0), claude("borealis", 40.0, 20 * HOUR_MS, 0.0), claude("cirrus", 80.0, 3 * HOUR_MS, 0.0)];
        assert_eq!(chance(usage.clone(), None), Some(NOW + 4 * HOUR_MS));
        // In time now, and not run for: now.
        assert_eq!(chance(vec![claude("atlas", 50.0, 5 * HOUR_MS, 0.0)], None), Some(NOW));
        // Run for already: the next account's.
        let atlas = &usage[0];
        let ran = Track { seen: vec![found("atlas", Some(atlas), &read(Some(atlas), None, None, false, NOW).unwrap(), &Local).id], ..Track::default() };
        assert_eq!(chance(usage, Some(&ran)), Some(NOW + 12 * HOUR_MS));
        // None has the room, or its reset is too near.
        assert_eq!(chance(vec![claude("cirrus", 80.0, 3 * HOUR_MS, 0.0), claude("atlas", 50.0, HOUR_MS / 2, 0.0)], None), None);
    }

    #[test]
    fn runs_once_for_each_window_and_waits_for_its_last_run() {
        let c = cfg(vec![account("atlas", "claude"), account("borealis", "claude")]);
        let busy = crate::model::Session { live: true, status: crate::model::Status::Working, ..crate::fixtures::session("claude:atlas:run-1") };
        let board = Board { lanes: vec![crate::fixtures::lane("/w", vec![busy])], ..board(vec![claude("atlas", 50.0, 3 * HOUR_MS, 0.0), claude("borealis", 40.0, 5 * HOUR_MS, 0.0)]) };
        let s = spare("auto");
        let first = |t: &Track| match due(&s, t, &board, &c, false, NOW, &Local) {
            Some(Job::Fire { cause, .. }) => Some(cause.found[0].id.clone()),
            _ => None,
        };
        let ran = first(&Track::default()).unwrap();
        assert!(ran.starts_with("spare:atlas:week:"));
        // Its last run still at work: the next account's window waits for it, unspent.
        let working = Track { seen: vec![ran.clone()], started: Some("claude:atlas:run-1".into()), ..Track::default() };
        assert_eq!(first(&working), None);
        // Once it's done, the next account's.
        let done = Track { started: Some("claude:atlas:gone".into()), ..working.clone() };
        assert!(first(&done).unwrap().starts_with("spare:borealis:week:"));
        // Or beside it, where it may overlap.
        let beside = Schedule { overlap: Overlap::Allow, ..s.clone() };
        assert!(matches!(due(&beside, &working, &board, &c, false, NOW, &Local), Some(Job::Fire { .. })));
        // A start whose session hasn't shown yet holds the next one back too, until it shows.
        let starting = Track { seen: vec![first(&Track::default()).unwrap()], runs: vec![crate::schedules::RunRecord { pending: Some(crate::schedules::Pending { lane: "/w".into(), account: "atlas".into(), at: NOW - 5000 }), ..Default::default() }], ..Track::default() };
        assert_eq!(first(&starting), None);
        // Both run: nothing until their limits come round again.
        let both = Track { seen: vec![ran, first(&done).unwrap()], ..Track::default() };
        assert_eq!(first(&both), None);
    }
}
