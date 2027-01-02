//! What the schedules' looks leave when nothing came of them, in schedule-looks.json beside
//! schedule-runs.json: when a watch last looked and what it said, which of its times one on the
//! clock has come to, and how many of them in a row were skipped for the same reason. With a few dozen schedules looking every few minutes, that's nearly all that
//! changes, and noting it in the runs file wrote every schedule's runs again each time: about 1 MB,
//! 52 times in ten minutes on one Mac (2027-01-01).
//!
//! The runs are always read with the looks over them (`read`) and changed through `change`, which
//! works out by itself which file a change goes in: the looks, when the two read back as exactly
//! what was changed, else the runs, with the looks folded in and their file gone. Both are written
//! under the runs file's lock.
//!
//! A build that doesn't know the looks file writes the runs without it, so what it says counts only
//! where it's later than what the runs say. Losing it costs a look made again, so one that doesn't
//! read is passed over.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::store::Cached;

use super::{skipped_again, Check, RunRecord, Runs, Track, WHAT_RUNS};

/// What schedule-looks.json holds, by the schedule's id.
type Looks = BTreeMap<String, Look>;

/// The latest of what a schedule's looks say, each as its `Track` has it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct Look {
    /// When this was noted: it says nothing of a schedule resumed since.
    at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    check: Option<Check>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_ok: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_due: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    took: Option<i64>,
    /// The times in a row it was skipped for the same reason, the latest of its runs (`fold`).
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped: Option<RunRecord>,
}

impl Look {
    fn of(t: &Track, at: i64) -> Look {
        Look { at, check: t.check.clone(), last_ok: t.last_ok, last_due: t.last_due, took: t.took, skipped: t.runs.last().filter(|r| r.times.is_some()).cloned() }
    }

    fn over(&self, t: &mut Track) {
        if t.reset_at.is_some_and(|reset| self.at < reset) {
            return;
        }
        if let Some(check) = self.check.as_ref().filter(|c| t.check.as_ref().is_none_or(|had| c.at >= had.at)) {
            t.check = Some(check.clone());
        }
        t.last_ok = t.last_ok.max(self.last_ok);
        t.last_due = t.last_due.max(self.last_due);
        t.took = t.took.max(self.took);
        // In place of those it goes on from, which the runs still end with unless something has
        // happened since.
        if let (Some(run), Some(last)) = (&self.skipped, t.runs.last_mut()) {
            if skipped_again(last, run) && run.since == Some(last.since.unwrap_or(last.at)) && run.at > last.at {
                *last = run.clone();
            }
        }
    }
}

pub fn path(support: &Path) -> PathBuf {
    support.join("schedule-looks.json")
}

fn runs_path(support: &Path) -> PathBuf {
    support.join("schedule-runs.json")
}

/// The looks over the runs. One of a schedule the runs don't have is of one removed since.
fn over(runs: &mut Runs, looks: &Looks) {
    for (id, look) in looks {
        if let Some(t) = runs.of.get_mut(id) {
            look.over(t);
        }
    }
}

/// The looks that make `runs` of what the runs file holds, when looks alone can.
fn between(mut file: Runs, runs: &Runs, now: i64) -> Option<Looks> {
    let mut looks = Looks::new();
    for (id, t) in &runs.of {
        if file.of.get(id)? != t {
            looks.insert(id.clone(), Look::of(t, now));
        }
    }
    over(&mut file, &looks);
    (file == *runs).then_some(looks)
}

/// What `read` read last, kept while neither file changes: the engine, the scheduler and the
/// commands the server answers all read them after each look.
struct Kept {
    looks: Cached<Looks>,
    runs: Cached<Runs>,
    both: Mutex<Option<Both>>,
}

/// The looks and the runs as they were read, and the one over the other.
type Both = (Arc<Looks>, Arc<Runs>, Arc<Runs>);

static KEPT: Kept = Kept { looks: Cached::new(), runs: Cached::new(), both: Mutex::new(None) };

/// The runs with the looks over them, or why the runs file doesn't read. The looks are read first:
/// a change folding them into the runs writes the runs before it takes the looks away, so whichever
/// it's read between, what they said is in one or the other.
pub fn read(support: &Path) -> Result<Arc<Runs>> {
    let looks = KEPT.looks.read_or_default(&path(support));
    let runs = KEPT.runs.read(&runs_path(support), WHAT_RUNS)?;
    if looks.is_empty() {
        return Ok(runs);
    }
    let mut both = KEPT.both.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((l, r, read)) = both.as_ref() {
        if Arc::ptr_eq(l, &looks) && Arc::ptr_eq(r, &runs) {
            return Ok(Arc::clone(read));
        }
    }
    let mut read = (*runs).clone();
    over(&mut read, &looks);
    let read = Arc::new(read);
    *both = Some((looks, runs, Arc::clone(&read)));
    Ok(read)
}

/// Changes the runs under their file's lock, `f` saying whether to keep what it did, and returns
/// them as they are after. A change that leaves them as they were writes nothing.
pub fn change(support: &Path, f: impl FnOnce(&mut Runs) -> bool) -> Result<Runs> {
    let (path, runs_path) = (path(support), runs_path(support));
    let _lock = crate::store::lock(&runs_path)?;
    let file: Runs = crate::store::read(&runs_path, WHAT_RUNS)?.unwrap_or_default();
    let mut was = file.clone();
    over(&mut was, &crate::store::read_or_default(&path));
    let mut runs = was.clone();
    if !f(&mut runs) {
        return Ok(was);
    }
    if runs == was {
        return Ok(runs);
    }
    if let Some(looks) = between(file, &runs, crate::util::now_ms()) {
        crate::store::save(&path, &looks)?;
        return Ok(runs);
    }
    crate::store::save(&runs_path, &runs)?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("codealong: couldn't take away {}, which the schedules' runs hold now: {e}", path.display()),
        _ => {}
    }
    Ok(runs)
}

#[cfg(test)]
mod tests {
    use super::super::{resumed, note_run, Outcome, RunRecord};
    use super::*;

    fn looked(at: i64) -> Check {
        Check { at, ok: true, said: "Nothing new".into(), ..Check::default() }
    }

    /// A folder with two schedules' runs written in it.
    fn support(name: &str) -> PathBuf {
        let dir = crate::store::test_dir(name);
        change(&dir, |r| {
            for id in ["s-1", "s-2"] {
                let mut t = Track { armed_at: 1, seeded: true, check: Some(looked(10)), last_ok: Some(10), last_due: Some(10), ..Track::default() };
                note_run(&mut t, RunRecord { at: 10, outcome: Outcome::Sent, ..RunRecord::default() });
                r.of.insert(id.into(), t);
            }
            true
        })
        .unwrap();
        assert!(!path(&dir).exists(), "schedules that are new go in the runs");
        dir
    }

    fn of(dir: &Path, id: &str) -> Track {
        read(dir).unwrap().of[id].clone()
    }

    #[test]
    fn a_look_nothing_came_of_leaves_the_runs_file_alone() {
        let dir = support("looks-nothing-new");
        let before = std::fs::read(runs_path(&dir)).unwrap();
        // A watch's look, one that failed, and a time taken.
        change(&dir, |r| {
            let t = r.of.get_mut("s-1").unwrap();
            (t.check, t.last_ok) = (Some(looked(20)), Some(20));
            true
        })
        .unwrap();
        change(&dir, |r| {
            let t = r.of.get_mut("s-1").unwrap();
            t.check = Some(Check::failed(30, "No network.".into(), t.check.as_ref()));
            let t = r.of.get_mut("s-2").unwrap();
            (t.last_due, t.took) = (Some(25), Some(25));
            true
        })
        .unwrap();
        assert_eq!(std::fs::read(runs_path(&dir)).unwrap(), before, "every schedule's runs weren't written again");
        let one = of(&dir, "s-1");
        assert_eq!((one.check.as_ref().map(|c| (c.at, c.failures)), one.last_ok), (Some((30, 1)), Some(20)));
        let two = of(&dir, "s-2");
        assert_eq!((two.last_due, two.took, two.check.map(|c| c.at)), (Some(25), Some(25), Some(10)), "a time taken is taken, so it can't run twice");
    }

    #[test]
    fn a_time_skipped_again_leaves_the_runs_file_alone() {
        let dir = support("looks-skipped");
        let skip = |at: i64| RunRecord { at, due: Some(at), outcome: Outcome::Skipped, said: "Its check printed nothing.".into(), ..RunRecord::default() };
        let skipped = |at: i64| {
            change(&dir, |r| {
                let t = r.of.get_mut("s-1").unwrap();
                t.last_due = Some(at);
                note_run(t, skip(at));
                true
            })
            .unwrap();
        };
        // The first is a run as any other.
        skipped(20);
        assert!(!path(&dir).exists());
        let before = std::fs::read(runs_path(&dir)).unwrap();
        skipped(30);
        skipped(40);
        assert_eq!(std::fs::read(runs_path(&dir)).unwrap(), before);
        let t = of(&dir, "s-1");
        assert_eq!((t.last_due, &t.runs[1..]), (Some(40), &[RunRecord { times: Some(3), since: Some(20), ..skip(40) }][..]));
        // A run that goes comes after them, and the count that follows starts anew.
        change(&dir, |r| {
            note_run(r.of.get_mut("s-1").unwrap(), RunRecord { at: 50, outcome: Outcome::Sent, ..RunRecord::default() });
            true
        })
        .unwrap();
        skipped(60);
        assert_eq!(of(&dir, "s-1").runs.iter().map(|r| (r.at, r.times)).collect::<Vec<_>>(), [(10, None), (40, Some(3)), (50, None), (60, None)]);
    }

    #[test]
    fn a_run_takes_the_looks_into_the_runs() {
        let dir = support("looks-folded");
        change(&dir, |r| {
            r.of.get_mut("s-1").unwrap().check = Some(looked(20));
            true
        })
        .unwrap();
        assert!(path(&dir).exists());
        change(&dir, |r| {
            note_run(r.of.get_mut("s-2").unwrap(), RunRecord { at: 30, outcome: Outcome::Sent, ..RunRecord::default() });
            true
        })
        .unwrap();
        assert!(!path(&dir).exists());
        let file: Runs = crate::store::read(&runs_path(&dir), "").unwrap().unwrap();
        assert_eq!((file.of["s-1"].check.as_ref().map(|c| c.at), file.of["s-2"].runs.len()), (Some(20), 2));
        assert_eq!(file, *read(&dir).unwrap());
    }

    #[test]
    fn a_change_of_nothing_or_one_let_go_writes_nothing() {
        let dir = support("looks-no-change");
        let stamp = || (std::fs::metadata(runs_path(&dir)).unwrap().modified().unwrap(), path(&dir).exists());
        let before = stamp();
        change(&dir, |_| true).unwrap();
        let after = change(&dir, |r| {
            r.of.clear();
            false
        })
        .unwrap();
        assert_eq!((stamp(), after.of.len()), (before, 2));
    }

    /// A build that doesn't know the looks file writes the runs and leaves it there.
    #[test]
    fn looks_say_nothing_of_what_the_runs_had_later() {
        let dir = support("looks-older");
        change(&dir, |r| {
            for t in r.of.values_mut() {
                (t.check, t.last_ok, t.last_due) = (Some(looked(20)), Some(20), Some(20));
            }
            true
        })
        .unwrap();
        let mut theirs: Runs = crate::store::read(&runs_path(&dir), "").unwrap().unwrap();
        // One looked again, one was resumed, and then removed.
        let now = crate::util::now_ms() + 1_000;
        let t = theirs.of.get_mut("s-1").unwrap();
        (t.check, t.last_ok, t.last_due) = (Some(looked(40)), Some(40), Some(40));
        resumed(theirs.of.get_mut("s-2").unwrap(), now);
        crate::store::save(&runs_path(&dir), &theirs).unwrap();
        assert_eq!(*read(&dir).unwrap(), theirs);
        theirs.of.remove("s-2");
        crate::store::save(&runs_path(&dir), &theirs).unwrap();
        assert!(!read(&dir).unwrap().of.contains_key("s-2"), "a removed schedule's isn't brought back");
    }

    #[test]
    fn resuming_goes_in_the_runs_and_looks_that_dont_read_are_passed_over() {
        let dir = support("looks-resumed");
        change(&dir, |r| {
            r.of.get_mut("s-1").unwrap().check = Some(looked(20));
            true
        })
        .unwrap();
        change(&dir, |r| {
            resumed(r.of.get_mut("s-1").unwrap(), 50);
            true
        })
        .unwrap();
        assert!(!path(&dir).exists());
        assert_eq!((of(&dir, "s-1").check, of(&dir, "s-1").last_due), (None, Some(50)));
        std::fs::write(path(&dir), "{ not json").unwrap();
        assert_eq!(of(&dir, "s-2").last_due, Some(10));
        change(&dir, |r| {
            r.of.get_mut("s-2").unwrap().last_due = Some(60);
            true
        })
        .unwrap();
        assert_eq!(of(&dir, "s-2").last_due, Some(60));
        // The runs are yours: theirs not reading is an error, and nothing is written over them.
        std::fs::write(runs_path(&dir), "{ not json").unwrap();
        assert!(read(&dir).is_err() && change(&dir, |_| true).is_err());
    }
}
