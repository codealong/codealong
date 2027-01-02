//! Schedules your machines share (`RunsOn::One`, `RunsOn::Every`). Each machine keeps a copy of
//! every one of them in its own schedules.json, so a machine that's asleep or off when another runs
//! one misses nothing, and one that's up when the others aren't can run it:
//!
//! - Each machine tells the others of its copies in its feed (`outgoing`, codealong-peer's
//!   `schedules`): the schedule, whether it can run it there (`able`: its folder, account and the
//!   session it sends to are there), the latest of its times it took and the ones it's done with,
//!   its latest runs, what it ran for, what its watch saw, and its notes.
//! - Each takes in the others' copies (`merged`): one it hasn't got, and one changed since its own
//!   was, the newest change winning wherever it was made. One removed, or made one machine's
//!   again, is listed as gone with when, and every copy from before then goes.
//! - For one that runs on one of them, each works out by itself which one runs it (`line`): of the
//!   machines that are around (shared.rs), can run it and aren't set to Never, one that isn't
//!   strained before one that is, so a busy machine isn't handed more, then the one it prefers,
//!   then first choices before backups (`[devices] automations`), then the calmer, then by key. The first in line runs its times, looks
//!   with its watch and runs for what happens on its board; a time another machine took isn't run
//!   again, and one the first in line doesn't take within `TAKE_OVER_MS` goes to the next. A machine
//!   that was asleep waits `SETTLE_MS` for the others' feeds before it catches up on a time, so it
//!   doesn't run one another ran meanwhile.
//! - The one that runs it next goes on from the last: what its watch saw and what it ran for are
//!   every machine's together, and its notes are the latest any machine wrote.
//!
//! One that runs on each of them runs on each by itself, as one of this machine's does; only its
//! copy and its runs go around. Times are read on each machine's own clock, so machines in other
//! time zones run a time as their clocks have it.

use std::collections::HashSet;

use codealong_peer::schedules::{Day, Notes, Shared, SharedSchedule, Watch};

use super::*;
use crate::shared::Machines;

/// A time the first in line hasn't taken this long after a machine noticed it goes to the next.
pub const TAKE_OVER_MS: i64 = 10 * 60_000;
/// How long a machine that was asleep, or just opened, waits for the others' feeds before it runs
/// a time of a schedule they share.
pub const SETTLE_MS: i64 = 90_000;
/// How long a schedule that left the shared list is remembered as gone.
const KEEP_GONE_MS: i64 = 30 * crate::util::DAY_MS;
/// How many of its latest runs a machine tells the others of.
const SHARE_RUNS: usize = 10;
/// How many of the latest ids of what it ran for a machine tells the others of.
const SHARE_SEEN: usize = 300;
/// The most of a schedule's notes that go around.
pub const MOST_NOTES: usize = 64 * 1024;

/// Why this machine can't run a schedule now, past what `check` says of it: its folder or the
/// session it sends to isn't here, or its account is turned off here.
pub fn able(s: &Schedule, board: &Board, cfg: &Config, zone: &dyn Zone) -> std::result::Result<(), String> {
    able_in(s, board, &crate::archived::ArchivedIndex::default(), cfg, zone)
}

pub(super) fn able_in(s: &Schedule, board: &Board, archived: &crate::archived::ArchivedIndex, cfg: &Config, zone: &dyn Zone) -> std::result::Result<(), String> {
    able_at(s, board, archived, cfg, zone, place(s, board))
}

pub(super) fn able_at(s: &Schedule, board: &Board, archived: &crate::archived::ArchivedIndex, cfg: &Config, zone: &dyn Zone, lane: Option<&crate::model::Lane>) -> std::result::Result<(), String> {
    check(s, cfg, timed_at(s), zone)?;
    if let Some(why) = asks::held(s) {
        return Err(why);
    }
    if let Some(why) = board_problem_at(s, board, archived, || lane) {
        return Err(why);
    }
    if matches!(s.run.to, To::New | To::Thread) {
        let account = s.run.account.trim();
        let on = |name: &str| cfg.accounts.iter().any(|a| a.name == name && !a.disabled);
        if let Some(a) = cfg.accounts.iter().find(|a| a.name == account && a.disabled) {
            return Err(format!("{} is turned off here.", a.name));
        }
        // The routing group it starts from (`starts_from`): with members, one of them on here, and
        // else (Auto, a group of every account) any account.
        let StartsFrom { auto, named, group } = starts_from(cfg, account, lane.map(|l| l.project.as_str()));
        let none_on = match cfg.accounts.is_empty() {
            true => Some("No account is set up here."),
            false => cfg.accounts.iter().all(|a| a.disabled).then_some("Every account is turned off here."),
        };
        match group {
            None if auto && !named.is_empty() => return Err(format!("Auto's routing group, {named}, isn't one here.")),
            Some(g) if !g.members.is_empty() => {
                if !g.members.iter().any(|m| on(&m.account)) {
                    return Err(format!("Every account in {} is turned off here.", g.name.trim()));
                }
            }
            Some(_) | None if auto || group.is_some() => {
                if let Some(why) = none_on {
                    return Err(why.into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A schedule as another machine is told of it: its folder under home written `~/…`, which is the
/// same folder on a machine whose home is elsewhere. The repo it's a checkout of goes as it was
/// saved (`checkout_for`): a machine passing it on doesn't say its own, which may be a fork in the
/// same folder.
fn portable(s: &Schedule) -> Schedule {
    let mut s = s.clone();
    let folder = s.run.folder.trim();
    if !folder.is_empty() {
        s.run.folder = crate::util::tilde(&crate::util::expand(folder));
    }
    s
}


/// What this machine tells your others of the schedules they share.
pub fn outgoing(file: &File, runs: &Runs, board: &Board, cfg: &Config, zone: &dyn Zone) -> Shared {
    let list = file
        .schedules
        .iter()
        .filter(|s| s.runs_on.shared())
        .map(|s| {
            let t = runs.of.get(&s.id);
            let able = able(s, board, cfg, zone);
            // What the next machine goes on from: only for one that runs on one of them.
            let one = matches!(s.runs_on, RunsOn::One { .. });
            let runs_here = !one || board.machines.runs_locally();
            SharedSchedule {
                id: s.id.clone(),
                schedule: file.as_written(s, &portable(s)),
                able: runs_here && able.is_ok(),
                why_not: able.err(),
                took: t.and_then(|t| t.took),
                last_due: t.and_then(|t| t.last_due),
                runs: t.map(|t| t.runs.iter().rev().take(SHARE_RUNS).filter_map(|r| serde_json::to_value(r).ok()).collect()).unwrap_or_default(),
                today: t.and_then(|t| t.day).map(|d| Day { day: d.day, runs: d.runs }),
                seen: t.filter(|_| one).map(|t| t.seen[t.seen.len().saturating_sub(SHARE_SEEN)..].to_vec()).unwrap_or_default(),
                watch: t.filter(|t| one && t.seeded && matches!(s.when, When::Watch { .. })).map(|t| Watch { looked: t.looked.clone(), value: t.value.clone(), seeded: true, changed_at: t.changed_at.unwrap_or_default(), since: t.armed_at }),
                notes: t.filter(|_| one && s.notes).and_then(|t| t.notes.as_ref()).map(|n| Notes { text: n.text.clone(), at: n.at }),
                // The engine's to fill in, from what it keeps of emblems.
                emblem: None,
            }
        })
        .collect();
    Shared { list, gone: file.gone.clone() }
}

/// Your other machines' copies taken in: the schedules as they are now. None when nothing changed.
/// A copy resumed there carries when (`Schedule::resumed_at`), which the scheduler goes from
/// (runner.rs `Note::Resumed`). What's noted of one that went is kept while the word it went is
/// (`outlived`).
#[derive(Debug, Clone, PartialEq)]
pub struct Merged {
    pub file: File,
}

pub fn merged(file: &File, machines: &Machines, now: i64) -> Option<Merged> {
    let mut out = file.clone();
    // What went first, so a copy from before it went isn't taken in from a machine that hasn't
    // heard yet.
    for g in machines.others.iter().flat_map(|m| &m.schedules.gone) {
        if let Some(i) = out.schedules.iter().position(|s| s.id == g.id && s.runs_on.shared() && s.updated_at < g.at) {
            out.schedules.remove(i);
        }
        out.drop_unread_gone(g);
        // Kept here too, so it goes on to a machine that only hears from this one.
        let later = out.schedules.iter().any(|s| s.id == g.id && s.updated_at >= g.at) || out.unread_newer(&g.id, g.at, false);
        match out.gone.iter_mut().find(|x| x.id == g.id) {
            Some(x) if x.at < g.at && !later => x.at = g.at,
            None if !later => out.gone.push(g.clone()),
            _ => {}
        }
    }
    for x in machines.others.iter().flat_map(|m| &m.schedules.list) {
        let Ok(theirs) = serde_json::from_value::<Schedule>(x.schedule.clone()) else { continue };
        if theirs.id != x.id || !theirs.runs_on.shared() || out.gone.iter().any(|g| g.id == theirs.id && g.at >= theirs.updated_at) {
            continue;
        }
        match out.schedules.iter().position(|s| s.id == theirs.id) {
            None => {
                let new = out.in_place_of_unread(theirs);
                out.schedules.extend(new);
                // Unless one here this version can't read is newer, and stays.
                if !out.schedules.iter().any(|s| s.id == x.id) {
                    continue;
                }
            }
            Some(i) if theirs.updated_at > out.schedules[i].updated_at => out.schedules[i] = theirs,
            Some(_) => continue,
        }
        out.as_theirs(&x.id, &x.schedule);
    }
    // A schedule shared again since it went is back; and what went long ago is forgotten, once
    // every other machine has been heard from since without a copy from before it went (one that's
    // off keeps its copy, and it would come back from that).
    let back = |g: &codealong_peer::schedules::Gone| out.schedules.iter().any(|s| s.id == g.id && s.runs_on.shared() && s.updated_at > g.at) || out.unread_newer(&g.id, g.at + 1, true);
    let copy_before = |m: &crate::shared::Machine, g: &codealong_peer::schedules::Gone| m.schedules.list.iter().any(|x| x.id == g.id && x.schedule.get("updatedAt").and_then(serde_json::Value::as_i64).is_none_or(|u| u <= g.at));
    let heard = |g: &codealong_peer::schedules::Gone| machines.others.iter().all(|m| m.fed_at.is_some_and(|t| t > g.at) && !copy_before(m, g));
    let gone: Vec<_> = out.gone.iter().filter(|g| !back(g) && (now - g.at < KEEP_GONE_MS || !heard(g))).cloned().collect();
    out.gone = gone;
    (out != *file).then_some(Merged { file: out })
}

/// A machine's place in a schedule's line.
#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    /// Its device key, as hex; empty for this machine when it shares nothing.
    pub key: String,
    pub name: String,
    pub me: bool,
    /// The latest of the schedule's times it's done with, for another machine.
    pub last_due: Option<i64>,
}

/// The machines that would run a schedule now, in the order they'd take it: of those that are
/// around, may run shared automations locally and can run it (this one when `able_here`),
/// non-strained machines before strained ones, then the one it prefers, then first choices before
/// backups, then calm before busy, then by key, the same on every machine.
pub fn line(s: &Schedule, machines: &Machines, able_here: bool, now: i64) -> Vec<Seat> {
    let prefer = match &s.runs_on {
        RunsOn::One { prefer } => prefer.as_str(),
        _ => "",
    };
    let Some(me) = &machines.me else {
        // This machine shares nothing: it's the only one there is.
        return able_here.then(|| Seat { key: String::new(), name: "this machine".into(), me: true, last_due: None }).into_iter().collect();
    };
    let mut seats: Vec<(crate::config::AutomationsRank, Option<crate::model::LoadLevel>, Seat)> = Vec::new();
    if able_here && me.rank.runs_locally() {
        seats.push((me.rank, me.load, Seat { key: me.key.clone(), name: "this machine".into(), me: true, last_due: None }));
    }
    for m in &machines.others {
        let Some(x) = m.schedules.get(&s.id).filter(|x| x.able && m.around(now) && m.rank.runs_locally()) else { continue };
        seats.push((m.rank, m.load, Seat { key: m.key.clone(), name: m.name.clone(), me: false, last_due: x.last_due }));
    }
    seats.sort_by(|(ra, la, a), (rb, lb, b)| {
        (crate::shared::strained(*la), a.key != prefer || prefer.is_empty(), crate::shared::place(*ra, *la, &a.key))
            .cmp(&(crate::shared::strained(*lb), b.key != prefer || prefer.is_empty(), crate::shared::place(*rb, *lb, &b.key)))
    });
    seats.into_iter().map(|(_, _, seat)| seat).collect()
}

/// Whose turn it is for a time noticed at `noticed_at`: the first in line, then the next once each
/// has had `TAKE_OVER_MS` without taking it.
pub fn turn(line: &[Seat], noticed_at: i64, now: i64) -> Option<&Seat> {
    let k = ((now - noticed_at).max(0) / TAKE_OVER_MS) as usize;
    line.get(k.min(line.len().saturating_sub(1)))
}

/// The other machine that took a run of a schedule's time, or of one after it.
pub fn taken<'a>(machines: &'a Machines, id: &str, due: i64) -> Option<&'a str> {
    machines.others.iter().find(|m| m.schedules.get(id).and_then(|x| x.took).is_some_and(|t| t >= due)).map(|m| m.name.as_str())
}

/// Whether a machine that has a copy of a schedule hasn't been heard from since `since` (this one
/// woke), so what it did meanwhile isn't known here: a connection that outlived the sleep, or
/// one just made, brings its feed a moment later.
pub fn unheard(machines: &Machines, id: &str, since: i64) -> bool {
    machines.others.iter().any(|m| m.schedules.get(id).is_some() && m.fed_at.is_none_or(|t| t < since))
}

/// What the other machines ran a schedule for.
pub fn their_seen<'a>(machines: &'a Machines, id: &str) -> HashSet<&'a str> {
    machines.others.iter().filter_map(|m| m.schedules.get(id)).flat_map(|x| x.seen.iter().map(String::as_str)).collect()
}

/// What the other machines' watches saw of a schedule's.
pub fn their_watches<'a>(machines: &'a Machines, id: &str) -> Vec<&'a Watch> {
    machines.others.iter().filter_map(|m| m.schedules.get(id)?.watch.as_ref()).collect()
}

/// The latest notes another machine has of a schedule.
pub fn their_notes<'a>(machines: &'a Machines, id: &str) -> Option<&'a Notes> {
    machines.others.iter().filter_map(|m| m.schedules.get(id)?.notes.as_ref()).max_by_key(|n| n.at)
}

/// What your other machines that are around keep of each schedule's emblem, by the machine and the
/// schedule's id. A picture named as no kept image is reads as none. A machine that's gone says
/// nothing, so a picture it can't send isn't waited for.
pub fn their_emblems(machines: &Machines, now: i64) -> impl Iterator<Item = (&crate::shared::Machine, &str, crate::emblems::Kept)> {
    machines.others.iter().filter(move |m| m.around(now)).flat_map(|m| {
        m.schedules.list.iter().filter_map(move |x| {
            let mut kept: crate::emblems::Kept = serde_json::from_value(x.emblem.clone()?).ok()?;
            kept.picture = kept.picture.filter(|p| crate::attachments::valid_image(p));
            Some((m, x.id.as_str(), kept))
        })
    })
}

/// Whether a picture of a schedule's emblem is kept here.
pub fn picture_here(name: &str) -> bool {
    crate::attachments::locate(&format!("{}{name}", crate::attachments::IMAGES)).is_some_and(|f| f.is_file())
}

/// How many runs the other machines made of a schedule on `day`.
pub fn their_runs_on(machines: &Machines, id: &str, day: i64) -> usize {
    machines.others.iter().filter_map(|m| m.schedules.get(id)?.today).filter(|d| d.day == day).map(|d| d.runs as usize).sum()
}

/// The other machines' runs of a schedule, each saying where it ran, with the session it started
/// or sent to as a key from there.
pub fn their_runs(id: &str, machines: &Machines) -> Vec<RunRecord> {
    let mut out = Vec::new();
    for m in &machines.others {
        let Some(x) = m.schedules.get(id) else { continue };
        for v in &x.runs {
            let Ok(mut r) = serde_json::from_value::<RunRecord>(v.clone()) else { continue };
            r.machine = Some(m.name.clone());
            r.session = r.session.map(|k| codealong_peer::feed::remote_key(m.short(), &k));
            r.pending = None;
            out.push(r);
        }
    }
    out
}

/// Where a schedule runs next, in a few words, from its line.
pub fn words(s: &Schedule, line: &[Seat], machines: &Machines) -> String {
    let prefer = match &s.runs_on {
        RunsOn::One { prefer } => prefer.as_str(),
        RunsOn::Every => return "On every machine".into(),
        RunsOn::This => return "On this machine".into(),
    };
    let Some(first) = line.first() else { return "None of your machines can run it now".into() };
    let mine = machines.me.as_ref().is_some_and(|m| m.key == prefer);
    let preferred = (!prefer.is_empty()).then(|| match machines.others.iter().find(|m| m.key == prefer) {
        _ if mine => "this machine".to_string(),
        Some(m) => m.name.clone(),
        None => "the machine it prefers".to_string(),
    });
    match preferred {
        Some(p) if first.key != prefer => format!("Next on {}, in {p}'s place", first.name),
        _ => format!("Next on {}", first.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AutomationsRank as Rank;
    use crate::shared::{Machine, Me};
    use codealong_peer::schedules::Gone;

    const ME: &str = "aa";
    const MINI: &str = "bb";
    const STUDIO: &str = "cc";
    const NOW: i64 = 1_800_000_000_000;

    fn schedule(id: &str, runs_on: RunsOn, updated_at: i64) -> Schedule {
        Schedule { id: id.into(), name: format!("Schedule {id}"), when: When::Time { rule: "weekdays 9:00".into() }, run: Run { prompt: "Look".into(), ..Run::default() }, runs_on, created_at: 1, updated_at, ..Schedule::default() }
    }

    fn one(prefer: &str) -> RunsOn {
        RunsOn::One { prefer: prefer.into() }
    }

    fn copy(s: &Schedule, able: bool) -> SharedSchedule {
        SharedSchedule { id: s.id.clone(), schedule: serde_json::to_value(s).unwrap(), able, ..SharedSchedule::default() }
    }

    fn machine(key: &str, name: &str, rank: Rank, online: bool, list: Vec<SharedSchedule>) -> Machine {
        Machine { key: key.into(), name: name.into(), rank, load: None, online, last_seen: online.then_some(NOW), fed_at: online.then_some(NOW), prs: Vec::new(), schedules: Shared { list, gone: Vec::new() }, prs_loading: false }
    }

    fn machines(rank: Rank, others: Vec<Machine>) -> Machines {
        Machines { me: Some(Me { key: ME.into(), rank, load: None }), others }
    }

    #[test]
    fn the_machine_it_prefers_runs_it_while_its_around_and_can() {
        let s = schedule("s-1", one(MINI), 5);
        let mini = |online| machine(MINI, "Mini", Rank::Backup, online, vec![copy(&s, true)]);
        let studio = machine(STUDIO, "Studio", Rank::First, true, vec![copy(&s, true)]);
        let names = |l: Vec<Seat>| l.into_iter().map(|x| x.name).collect::<Vec<_>>();
        // Preferred, Mini goes first though it's a backup; then first choices, then keys.
        assert_eq!(names(line(&s, &machines(Rank::First, vec![mini(true), studio.clone()]), true, NOW)), ["Mini", "this machine", "Studio"]);
        // Away for longer than a moment, it's passed over.
        let away = Machine { last_seen: Some(NOW - 2 * crate::shared::AWAY_AFTER_MS), ..mini(false) };
        assert_eq!(names(line(&s, &machines(Rank::First, vec![away.clone(), studio.clone()]), true, NOW)), ["this machine", "Studio"]);
        // Up, but unable to run it there, it's passed over too; as is this machine when it can't.
        let unable = machine(MINI, "Mini", Rank::First, true, vec![copy(&s, false)]);
        assert_eq!(names(line(&s, &machines(Rank::Backup, vec![unable, studio.clone()]), false, NOW)), ["Studio"]);
        // Without a preference, first choices before backups, then keys.
        let free = schedule("s-1", one(""), 5);
        assert_eq!(names(line(&free, &machines(Rank::Backup, vec![mini(true), studio]), true, NOW)), ["Studio", "this machine", "Mini"]);
    }

    #[test]
    fn a_routing_group_or_auto_with_nothing_on_here_cant_run_it() {
        let z = rule::tests::Fake::utc();
        let account = |name: &str, disabled| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled, chrome_profile: None, effort: None };
        let member = |a: &str| crate::config::GroupMemberCfg { account: a.into(), ..crate::config::GroupMemberCfg::default() };
        let mut cfg = Config::default();
        cfg.accounts = vec![account("claude", true), account("codex", false)];
        cfg.routing.groups = vec![crate::config::RoutingGroupCfg { name: "reviewers".into(), members: vec![member("claude")], ..crate::config::RoutingGroupCfg::default() }];
        let mut s = schedule("s-1", one(""), 5);
        s.run.account = "reviewers".into();
        assert_eq!(able(&s, &Board::default(), &cfg, &z), Err("Every account in reviewers is turned off here.".into()));
        s.run.account = "claude".into();
        assert_eq!(able(&s, &Board::default(), &cfg, &z), Err("claude is turned off here.".into()));
        s.run.account = String::new();
        assert_eq!(able(&s, &Board::default(), &cfg, &z), Ok(()), "Auto has codex");
        // Auto that starts from a routing group goes by its members.
        cfg.routing.auto = "reviewers".into();
        assert_eq!(able(&s, &Board::default(), &cfg, &z), Err("Every account in reviewers is turned off here.".into()));
        cfg.routing.auto = "nobody".into();
        assert_eq!(able(&s, &Board::default(), &cfg, &z), Err("Auto's routing group, nobody, isn't one here.".into()));
        cfg.routing.auto = String::new();
        cfg.accounts[1].disabled = true;
        assert_eq!(able(&s, &Board::default(), &cfg, &z), Err("Every account is turned off here.".into()));
        cfg.accounts.clear();
        assert_eq!(able(&s, &Board::default(), &cfg, &z), Err("No account is set up here.".into()));
    }

    #[test]
    fn says_where_it_runs_next() {
        let s = schedule("s-1", one(MINI), 5);
        let mini = machine(MINI, "Mini", Rank::First, true, vec![copy(&s, true)]);
        let up = machines(Rank::First, vec![mini.clone()]);
        assert_eq!(words(&s, &line(&s, &up, true, NOW), &up), "Next on Mini");
        let down = machines(Rank::First, vec![Machine { online: false, last_seen: None, ..mini }]);
        assert_eq!(words(&s, &line(&s, &down, true, NOW), &down), "Next on this machine, in Mini's place");
        assert_eq!(words(&s, &line(&s, &down, false, NOW), &down), "None of your machines can run it now");
        let mine = schedule("s-1", one(ME), 5);
        assert_eq!(words(&mine, &line(&mine, &up, true, NOW), &up), "Next on this machine");
    }

    #[test]
    fn the_next_in_line_takes_a_time_the_first_hasnt() {
        let seats: Vec<Seat> = ["Mini", "this machine"].iter().map(|n| Seat { key: n.to_string(), name: n.to_string(), me: *n == "this machine", last_due: None }).collect();
        assert_eq!(turn(&seats, NOW, NOW + TAKE_OVER_MS - 1).map(|s| s.name.as_str()), Some("Mini"));
        assert_eq!(turn(&seats, NOW, NOW + TAKE_OVER_MS).map(|s| s.name.as_str()), Some("this machine"));
        // The last in line keeps it.
        assert_eq!(turn(&seats, NOW, NOW + 9 * TAKE_OVER_MS).map(|s| s.name.as_str()), Some("this machine"));
        assert_eq!(turn(&[], NOW, NOW), None);
    }

    #[test]
    fn takes_in_the_newest_copy_from_wherever_it_changed() {
        let mine = schedule("s-1", one(""), 10);
        let file = File { schedules: vec![mine.clone(), schedule("s-local", RunsOn::This, 1)], ..File::default() };
        // An older copy changes nothing; a newer one replaces this one's; a new one is added.
        let older = Schedule { name: "Old".into(), ..schedule("s-1", one(""), 5) };
        assert_eq!(merged(&file, &machines(Rank::First, vec![machine(MINI, "Mini", Rank::First, true, vec![copy(&older, true)])]), NOW), None);
        let newer = Schedule { paused: false, name: "New".into(), ..schedule("s-1", one(MINI), 20) };
        let added = schedule("s-2", RunsOn::Every, 3);
        let m = merged(&file, &machines(Rank::First, vec![machine(MINI, "Mini", Rank::First, true, vec![copy(&newer, true), copy(&added, true)])]), NOW).unwrap();
        assert_eq!(m.file.schedules.iter().map(|s| (s.id.as_str(), s.name.as_str())).collect::<Vec<_>>(), [("s-1", "New"), ("s-local", "Schedule s-local"), ("s-2", "Schedule s-2")]);
        // Resumed there, then renamed: the copy says when it was resumed, which the scheduler
        // goes from.
        let resumed_there = Schedule { resumed_at: Some(15), ..newer.clone() };
        let paused = File { schedules: vec![Schedule { paused: true, ..mine }], ..File::default() };
        let m = merged(&paused, &machines(Rank::First, vec![machine(MINI, "Mini", Rank::First, true, vec![copy(&resumed_there, true)])]), NOW).unwrap();
        assert_eq!(m.file.schedules[0].resumed_at, Some(15));
        // A copy made one machine's there isn't a shared one to take in.
        let theirs = schedule("s-3", RunsOn::This, 30);
        assert_eq!(merged(&file, &machines(Rank::First, vec![machine(MINI, "Mini", Rank::First, true, vec![copy(&theirs, true)])]), NOW), None);
    }

    /// A copy here this version can't read (unread.rs) isn't in this machine's feed, so it's never in
    /// line for it; it goes when another machine says it went after it last changed, as one it reads
    /// would; and another machine's newer copy that it can read takes its place.
    #[test]
    fn a_copy_this_version_cant_read_goes_and_is_replaced_as_one_it_reads_would_be() {
        let at = |x: i64| NOW - 1000 + x;
        let unread = |updated: i64| -> File {
            let read = serde_json::to_string(&schedule("s-1", one(""), at(10))).unwrap();
            serde_json::from_str(&format!(r#"{{"schedules": [{read}, {{"id": "s-2", "name": "Later", "updatedAt": {updated}, "runsOn": {{"kind": "one"}}, "when": {{"kind": "someday"}}}}]}}"#)).unwrap()
        };
        let file = unread(at(10));
        assert_eq!((file.schedules.len(), file.unread.len()), (1, 1));
        let out = outgoing(&file, &Runs::default(), &Board::default(), &Config::default(), &rule::tests::Fake::utc());
        assert_eq!(out.list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["s-1"]);
        // A word it went, from after its last change: it goes, and the word goes on.
        let mut mini = machine(MINI, "Mini", Rank::First, false, Vec::new());
        mini.schedules.gone = vec![Gone { id: "s-2".into(), at: at(20) }];
        let m = merged(&file, &machines(Rank::First, vec![mini.clone()]), NOW).unwrap();
        assert!(m.file.unread.is_empty() && m.file.gone == [Gone { id: "s-2".into(), at: at(20) }]);
        // From before it: it stays, and the word isn't kept.
        assert_eq!(merged(&unread(at(30)), &machines(Rank::First, vec![mini]), NOW), None);
        // Another machine's newer copy that reads here takes its place; an older one doesn't.
        let theirs = |updated| machine(STUDIO, "Studio", Rank::First, true, vec![copy(&schedule("s-2", one(""), updated), true)]);
        let m = merged(&file, &machines(Rank::First, vec![theirs(at(15))]), NOW).unwrap();
        assert_eq!((m.file.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), m.file.unread.len()), (vec!["s-1", "s-2"], 0));
        assert_eq!(merged(&file, &machines(Rank::First, vec![theirs(at(5))]), NOW), None);
    }

    /// A field this version doesn't know goes around with the schedule (kept.rs): a change made here
    /// doesn't take it off the machine that knows it, and that machine's newer copy brings its own,
    /// those it cleared gone.
    #[test]
    fn a_field_this_version_doesnt_know_goes_around_with_its_schedule() {
        let at = |x: i64| NOW - 1000 + x;
        let mut newer = serde_json::to_value(schedule("s-1", one(""), at(10))).unwrap();
        newer["stars"] = "right".into();
        newer["when"]["skip"] = "sat".into();
        let mut file: File = serde_json::from_value(serde_json::json!({ "schedules": [newer] })).unwrap();
        let told = |file: &File| outgoing(file, &Runs::default(), &Board::default(), &Config::default(), &rule::tests::Fake::utc()).list[0].schedule.clone();
        assert_eq!(told(&file), newer);
        (file.schedules[0].paused, file.schedules[0].updated_at) = (true, at(20));
        (newer["paused"], newer["updatedAt"]) = (true.into(), at(20).into());
        assert_eq!(told(&file), newer);

        // There, one was cleared, one changed and one added.
        newer.as_object_mut().unwrap().remove("stars");
        (newer["when"]["skip"], newer["run"]["budget"], newer["updatedAt"]) = ("sun".into(), 5.into(), at(30).into());
        let theirs = SharedSchedule { id: "s-1".into(), schedule: newer.clone(), able: true, ..SharedSchedule::default() };
        let mini = || machines(Rank::First, vec![machine(MINI, "Mini", Rank::First, true, vec![theirs.clone()])]);
        let m = merged(&file, &mini(), NOW).unwrap();
        // Written laid out as the rest of the file is, and read again there's nothing more to take.
        let text = serde_json::to_string_pretty(&m.file).unwrap();
        assert!(text.contains("\n      \"id\": \"s-1\",\n      \"name\"") && text.contains("\n        \"skip\": \"sun\"") && text.contains("\n        \"budget\": 5") && !text.contains("stars"), "{text}");
        let back: File = serde_json::from_str(&text).unwrap();
        assert_eq!((told(&back), merged(&back, &mini(), NOW)), (newer, None));
    }

    #[test]
    fn a_schedule_removed_anywhere_goes_everywhere_but_comes_back_when_shared_again() {
        let at = |x: i64| NOW - 1000 + x;
        let file = File { schedules: vec![schedule("s-1", one(""), at(10)), schedule("s-2", one(""), at(10))], ..File::default() };
        let mut mini = machine(MINI, "Mini", Rank::First, false, Vec::new());
        mini.schedules.gone = vec![Gone { id: "s-1".into(), at: at(20) }];
        let m = merged(&file, &machines(Rank::First, vec![mini.clone()]), NOW).unwrap();
        assert_eq!(m.file.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["s-2"]);
        assert_eq!(m.file.gone, [Gone { id: "s-1".into(), at: at(20) }], "kept, to go on to the others");
        // A copy from before it went, from a machine that hasn't heard, isn't taken in again.
        let studio = machine(STUDIO, "Studio", Rank::First, true, vec![copy(&schedule("s-1", one(""), at(15)), true)]);
        assert_eq!(merged(&m.file, &machines(Rank::First, vec![mini.clone(), studio]), NOW), None);
        // Shared again after, it's back, and what said it went is forgotten.
        let again = machine(STUDIO, "Studio", Rank::First, true, vec![copy(&schedule("s-1", one(""), at(30)), true)]);
        let back = merged(&m.file, &machines(Rank::First, vec![mini, again]), NOW).unwrap();
        assert!(back.file.schedules.iter().any(|s| s.id == "s-1") && back.file.gone.is_empty());
        // Made this machine's own here after it went there, it stays.
        let made_mine = File { schedules: vec![schedule("s-1", RunsOn::This, at(25))], ..File::default() };
        let mut went = machine(MINI, "Mini", Rank::First, true, Vec::new());
        went.schedules.gone = vec![Gone { id: "s-1".into(), at: at(20) }];
        assert_eq!(merged(&made_mine, &machines(Rank::First, vec![went.clone()]), NOW), None);
        // What went a month ago is forgotten, but not while a machine still has a copy from before.
        let old = File { schedules: Vec::new(), gone: vec![Gone { id: "s-7".into(), at: NOW - KEEP_GONE_MS }], ..File::default() };
        assert!(merged(&old, &machines(Rank::First, vec![went]), NOW).unwrap().file.gone.iter().all(|g| g.id != "s-7"));
        let off = machine(STUDIO, "Studio", Rank::First, false, vec![copy(&schedule("s-7", one(""), NOW - 2 * KEEP_GONE_MS), true)]);
        assert_eq!(merged(&old, &machines(Rank::First, vec![off]), NOW), None, "kept, and the copy not taken in");
        // Nor while a machine hasn't been heard from since it went, whose copy may not be in its
        // feed yet.
        let quiet = Machine { last_seen: Some(NOW), fed_at: Some(NOW - 2 * KEEP_GONE_MS), ..machine(STUDIO, "Studio", Rank::First, false, Vec::new()) };
        assert_eq!(merged(&old, &machines(Rank::First, vec![quiet]), NOW), None);
    }

    #[test]
    fn tells_the_others_what_the_next_machine_goes_on_from() {
        let mut s = schedule("s-1", one(""), 10);
        s.run.folder = crate::util::home().join("projects/northwind").to_string_lossy().into_owned();
        s.notes = true;
        let track = Track { took: Some(900), last_due: Some(900), seen: (0..400).map(|i| i.to_string()).collect(), notes: Some(KeptNotes { text: "Known noise: none".into(), at: 50, mtime: 50 }), ..Track::default() };
        let runs = Runs { of: [("s-1".to_string(), track)].into(), ..Runs::default() };
        let file = File { schedules: vec![s, schedule("s-local", RunsOn::This, 1)], gone: vec![Gone { id: "s-9".into(), at: 7 }], ..File::default() };
        let out = outgoing(&file, &runs, &Board::default(), &Config::default(), &rule::tests::Fake::utc());
        assert_eq!(out.list.len(), 1, "only the shared ones");
        let x = &out.list[0];
        assert_eq!(x.schedule["run"]["folder"], "~/projects/northwind");
        // The repo goes as it was saved, though this machine has a fork in the same folder.
        let here = crate::util::home().join("projects/northwind").to_string_lossy().into_owned();
        let fork = crate::model::Lane { id: here.clone(), path: here, repo_slug: Some("me/northwind".into()), ..crate::fixtures::lane("/w", Vec::new()) };
        let mut saved = file.clone();
        saved.schedules[0].checkout = Some(Checkout { repo: "acme/northwind".into(), branch: None });
        let board = Board { lanes: vec![fork], ..Board::default() };
        let with = outgoing(&saved, &runs, &board, &Config::default(), &rule::tests::Fake::utc());
        assert_eq!(with.list[0].schedule["checkout"], serde_json::json!({ "repo": "acme/northwind" }));
        assert_eq!((x.took, x.seen.len(), x.seen.last().map(String::as_str)), (Some(900), SHARE_SEEN, Some("399")));
        assert_eq!(x.notes.as_ref().map(|n| n.text.as_str()), Some("Known noise: none"));
        // Its folder isn't a worktree this board knows: it can't run here.
        assert!(!x.able && x.why_not.as_deref().is_some_and(|w| w.contains("isn't a worktree")));
        assert_eq!(out.gone, file.gone);
    }

    #[test]
    fn the_view_lists_the_others_runs_among_its_own() {
        let s = schedule("s-1", one(""), 10);
        let run = RunRecord { at: 5, why: "9:00".into(), session: Some("claude:claude:9f".into()), ..RunRecord::default() };
        let mut x = copy(&s, true);
        x.runs = vec![serde_json::to_value(&run).unwrap()];
        let board = Board { machines: std::sync::Arc::new(machines(Rank::First, vec![machine("bbbbbbbbbbbb", "Mini", Rank::First, true, vec![x])])), ..Board::default() };
        let mine = Track { runs: vec![RunRecord { at: 9, why: "Run now".into(), ..RunRecord::default() }], ..Track::default() };
        let runs = Runs { of: [("s-1".to_string(), mine)].into(), ..Runs::default() };
        let items = items(&File { schedules: vec![s], ..File::default() }, &runs, &board, &Config::default(), NOW, &rule::tests::Fake::utc());
        let listed: Vec<(i64, Option<&str>, Option<&str>)> = items[0].runs.iter().map(|r| (r.at, r.machine.as_deref(), r.session.as_deref())).collect();
        assert_eq!(listed, [(9, None, None), (5, Some("Mini"), Some("@bbbbbbbbbb:claude:claude:9f"))]);
    }

    /// A watch that another machine looks with now says nothing of the last look from here, which
    /// may have failed, nor when one would come next here: it isn't what the schedule stands at.
    #[test]
    fn a_watch_another_machine_looks_with_keeps_no_failed_look_from_here() {
        let watch = |prefer: &str| Schedule { when: When::Watch { command: "./mail".into(), every: "1m".into(), mode: WatchMode::Lines }, run: Run { to: To::Command, command: "./read".into(), ..Run::default() }, ..schedule("s-1", one(prefer), 10) };
        let failed = Track { armed_at: 1, check: Some(Check { failures: 9, ..Check::failed(5, "Signed out.".into(), None) }), ..Track::default() };
        let runs = Runs { of: [("s-1".to_string(), failed)].into(), ..Runs::default() };
        let looked = |s: Schedule| {
            let board = Board { machines: std::sync::Arc::new(machines(Rank::First, vec![machine(MINI, "Mini", Rank::First, true, vec![copy(&s, true)])])), ..Board::default() };
            items(&File { schedules: vec![s], ..File::default() }, &runs, &board, &Config::default(), NOW, &rule::tests::Fake::utc()).remove(0)
        };
        let there = looked(watch(MINI));
        assert_eq!((there.check, there.next_at), (None, None));
        let here = looked(watch(ME));
        assert!(here.check.is_some_and(|c| !c.ok) && here.next_at.is_some());
    }

    #[test]
    fn shows_the_others_runs_with_where_they_ran() {
        let s = schedule("s-1", one(""), 10);
        let run = RunRecord { at: 5, why: "9:00".into(), session: Some("claude:claude:9f".into()), ..RunRecord::default() };
        let mut x = copy(&s, true);
        x.runs = vec![serde_json::to_value(&run).unwrap()];
        let ms = machines(Rank::First, vec![machine("bbbbbbbbbbbb", "Mini", Rank::First, true, vec![x])]);
        let theirs = their_runs("s-1", &ms);
        assert_eq!((theirs[0].machine.as_deref(), theirs[0].session.as_deref()), (Some("Mini"), Some("@bbbbbbbbbb:claude:claude:9f")));
    }

    /// A machine from before schedules ran once is told one that does went (`schedules::for_older`):
    /// it drops its copy, and says so on to the others, which mustn't drop theirs.
    #[test]
    fn a_schedule_that_runs_once_goes_from_older_machines_alone() {
        // Made to run once a moment ago; the copies from before are older.
        let made_once = Schedule { once: true, ..schedule("s-1", one(""), NOW - 100) };
        let told = codealong_peer::schedules::for_older(&Shared { list: vec![copy(&made_once, true)], gone: Vec::new() });
        // The older machine's copy, from before it ran once, goes.
        let older = File { schedules: vec![schedule("s-1", one(""), NOW - 500)], ..File::default() };
        let mini = Machine { schedules: told.clone(), ..machine(MINI, "Mini", Rank::First, true, Vec::new()) };
        let m = merged(&older, &machines(Rank::Backup, vec![mini]), NOW).unwrap();
        assert!(m.file.schedules.is_empty());
        // It says so on: this machine keeps its own, and a third that hadn't the change yet takes it in.
        let echoed = Machine { schedules: Shared { list: Vec::new(), gone: told.gone.clone() }, ..machine(STUDIO, "Studio", Rank::Backup, true, Vec::new()) };
        let mine = File { schedules: vec![made_once.clone()], ..File::default() };
        assert!(merged(&mine, &machines(Rank::First, vec![echoed.clone()]), NOW).is_none_or(|m| m.file.schedules == vec![made_once.clone()]));
        let third = File { schedules: vec![schedule("s-1", one(""), NOW - 500)], ..File::default() };
        let from_me = machine(ME, "MacBook", Rank::First, true, vec![copy(&made_once, true)]);
        let m = merged(&third, &machines(Rank::Backup, vec![echoed.clone(), from_me.clone()]), NOW).unwrap();
        assert_eq!(m.file.schedules, vec![made_once.clone()]);
        assert!(m.file.gone.is_empty(), "{:?}", m.file.gone);
        // The word heard first, in a read of its own, from a machine it hasn't heard from since: it
        // goes there until the change comes, and comes back with it, what's noted of it kept
        // throughout (a run waiting for its session, the session it keeps going, what it ran for).
        let noted = Track { armed_at: 1, thread: Some("claude:claude:t".into()), queued: Some(Queued { at: 5, why: vec!["its 9:00 run".into()], ..Queued::default() }), seen: vec!["deploy-41".into()], ..Track::default() };
        let mut runs = Runs { of: [("s-1".to_string(), noted.clone())].into(), fired: vec![Fired { id: "f-1".into(), schedule: "s-1".into(), ..Fired::default() }], ..Runs::default() };
        let first = merged(&third, &machines(Rank::Backup, vec![echoed.clone()]), NOW).unwrap();
        assert!(first.file.schedules.is_empty() && first.file.gone.iter().any(|g| g.id == "s-1"));
        assert!(outlived(&runs, &first.file).is_empty());
        let back = merged(&first.file, &machines(Rank::Backup, vec![echoed, from_me]), NOW).unwrap();
        assert_eq!(back.file.schedules, vec![made_once]);
        assert!(back.file.gone.is_empty(), "{:?}", back.file.gone);
        assert!(outlived(&runs, &back.file).is_empty());
        assert_eq!((runs.of.get("s-1"), runs.fired.len()), (Some(&noted), 1));
        // Gone for good, the word forgotten too: what was noted of it goes, and only that. A
        // schedule saved after it was found, and a run asked of it, stay.
        let found = outlived(&runs, &File::default());
        assert_eq!(found.iter().map(String::as_str).collect::<Vec<_>>(), ["s-1"]);
        runs.of.insert("s-new".into(), Track { armed_at: 2, ..Track::default() });
        runs.fired.push(Fired { id: "f-2".into(), schedule: "s-new".into(), by_hand: true, ..Fired::default() });
        drop_runs(&mut runs, &found);
        assert_eq!(runs.of.keys().map(String::as_str).collect::<Vec<_>>(), ["s-new"]);
        assert_eq!(runs.fired.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["f-2"]);
    }

    #[test]
    fn a_command_schedule_runs_without_any_agent_account() {
        let s = Schedule {
            id: "s-cmd".into(),
            name: "Cleanup".into(),
            when: When::Time { rule: "daily 9:00".into() },
            run: Run { to: To::Command, command: "echo ok".into(), ..Run::default() },
            runs_on: RunsOn::Every,
            ..Schedule::default()
        };
        // Even with zero accounts configured, a machine can run a command-only schedule.
        assert!(able(&s, &Board::default(), &Config::default(), &rule::Local).is_ok());
    }

    #[test]
    fn load_and_never_rank_shape_the_schedule_line() {
        use crate::model::LoadLevel::{Busy, Calm, Strained};

        let s = schedule("s-1", one(MINI), 5);
        let names = |l: Vec<Seat>| l.into_iter().map(|x| x.name).collect::<Vec<_>>();
        let with_load = |m: Machine, load| Machine { load: Some(load), ..m };

        // A strained preferred machine yields to non-strained peers; within non-strained, First+Busy beats Backup+Calm.
        let mini_strained = with_load(machine(MINI, "Mini", Rank::First, true, vec![copy(&s, true)]), Strained);
        let studio_busy = with_load(machine(STUDIO, "Studio", Rank::First, true, vec![copy(&s, true)]), Busy);
        let m = Machines { me: Some(Me { key: ME.into(), rank: Rank::Backup, load: Some(Calm) }), others: vec![mini_strained, studio_busy] };
        let l = line(&s, &m, true, NOW);
        assert_eq!(names(l.clone()), ["Studio", "this machine", "Mini"]);
        assert_eq!(words(&s, &l, &m), "Next on Studio, in Mini's place");

        // Within the same rank, Calm beats Busy even if Busy has the smaller key.
        let free = schedule("s-1", one(""), 5);
        let mini_calm = with_load(machine(MINI, "Mini", Rank::First, true, vec![copy(&free, true)]), Calm);
        let m_calm = Machines { me: Some(Me { key: ME.into(), rank: Rank::First, load: Some(Busy) }), others: vec![mini_calm] };
        assert_eq!(names(line(&free, &m_calm, true, NOW)), ["Mini", "this machine"]);

        // Never excludes this machine from a RunsOn::One line and outgoing able, while RunsOn::Every still runs.
        let never_m = Machines { me: Some(Me { key: ME.into(), rank: Rank::Never, load: Some(Calm) }), others: vec![machine(MINI, "Mini", Rank::Backup, true, vec![copy(&free, true)])] };
        assert_eq!(names(line(&free, &never_m, true, NOW)), ["Mini"]);
        assert!(line(&free, &Machines { others: vec![], ..never_m.clone() }, true, NOW).is_empty());

        let cmd_one = Schedule { id: "s-one".into(), name: "One".into(), when: When::Time { rule: "daily 9:00".into() }, run: Run { to: To::Command, command: "echo ok".into(), ..Run::default() }, runs_on: one(""), ..Schedule::default() };
        let cmd_every = Schedule { id: "s-every".into(), runs_on: RunsOn::Every, ..cmd_one.clone() };
        let board = Board { machines: std::sync::Arc::new(never_m), ..Board::default() };
        let out = outgoing(&File { schedules: vec![cmd_one, cmd_every], ..File::default() }, &Runs::default(), &board, &Config::default(), &rule::Local);
        assert!(!out.get("s-one").unwrap().able, "Never does not advertise able for RunsOn::One");
        assert!(out.get("s-every").unwrap().able, "Never still runs RunsOn::Every schedules");
    }
}
