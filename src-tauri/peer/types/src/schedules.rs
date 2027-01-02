//! The schedules your machines share, as each machine tells the others of them in its feed
//! (`FeedMsg::schedules`): a schedule that runs on one of your machines, or on every one, rather
//! than on the machine it was made on. Each machine sends its copy of each, whether it can run it
//! there, and what it has run and found, so that every machine keeps a copy of its own (one that's
//! asleep or off misses nothing), one machine runs each time, and the one that runs it next goes on
//! from where the last left off: what a watch saw, what an event ran for, the notes runs keep.
//! The schedules that left the list, removed or made one machine's again, are listed as gone, so
//! every machine drops its copy too.
//!
//! The Mac app's engine reads and writes them (schedules/machines.rs); a phone runs none, and only
//! carries them, so the schedule itself and its runs go as the engine writes them, not as types of
//! this crate's.

use serde::{Deserialize, Serialize};

/// What a machine says of the schedules it shares.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Shared {
    pub list: Vec<SharedSchedule>,
    /// Schedules it shared that it removed, or made its own again, and when: a copy older than that
    /// goes, wherever it is.
    pub gone: Vec<Gone>,
}

impl Shared {
    pub fn get(&self, id: &str) -> Option<&SharedSchedule> {
        self.list.iter().find(|s| s.id == id)
    }
}

/// What a machine that lacks newer schedule capabilities (`proto::SCHEDULES_ONCE`,
/// `proto::SCHEDULES_COMMAND`, `proto::SCHEDULES_SPARE`, `proto::SCHEDULES_ASK`) is sent of
/// `shared`: any schedule it can't read or hold (one whose commands wait for you) is left out
/// and said gone as of just before its latest change, so a copy it took before the switch goes (a
/// copy goes when it's older than that). Just before, so the change itself is newer than the word
/// it went: a machine that hears the word back from it still takes the change in, and drops the
/// word once it has (schedules/machines.rs `merged`).
pub fn for_peer(shared: &Shared, knows_once: bool, knows_command: bool, knows_spare: bool, knows_ask: bool) -> Shared {
    if knows_once && knows_command && knows_spare && knows_ask {
        return shared.clone();
    }
    let drop = |x: &SharedSchedule| {
        (!knows_once && x.schedule.get("once").and_then(serde_json::Value::as_bool) == Some(true))
            || (!knows_command && x.schedule.get("run").and_then(|r| r.get("to")).and_then(serde_json::Value::as_str) == Some("command"))
            || (!knows_spare && x.schedule.get("when").and_then(|w| w.get("kind")).and_then(serde_json::Value::as_str) == Some("spare"))
            || (!knows_ask && x.schedule.get("commandAsk").is_some_and(|a| !a.is_null()))
    };
    let mut out = Shared { list: shared.list.iter().filter(|x| !drop(x)).cloned().collect(), gone: shared.gone.clone() };
    for x in shared.list.iter().filter(|x| drop(x)) {
        let at = x.schedule.get("updatedAt").and_then(serde_json::Value::as_i64).unwrap_or_default() - 1;
        match out.gone.iter_mut().find(|g| g.id == x.id) {
            Some(g) => g.at = g.at.max(at),
            None => out.gone.push(Gone { id: x.id.clone(), at }),
        }
    }
    out
}

/// What a machine that doesn't keep `once` (`proto::SCHEDULES_ONCE`), command-only schedules
/// (`proto::SCHEDULES_COMMAND`), schedules on spare usage (`proto::SCHEDULES_SPARE`) or ones whose
/// commands wait for you (`proto::SCHEDULES_ASK`) is sent of `shared`.
pub fn for_older(shared: &Shared) -> Shared {
    for_peer(shared, false, false, false, false)
}

/// One schedule, as the machine that sends it has it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SharedSchedule {
    pub id: String,
    /// The schedule as schedules.json writes it (the engine's schedules/mod.rs `Schedule`), with a
    /// folder under home written `~/…`, so it's the same folder on a machine whose home is elsewhere.
    pub schedule: serde_json::Value,
    /// It can run it there: its folder, its account and the session it sends to are there.
    pub able: bool,
    /// Why it can't, when it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
    /// The latest of its times it took a run of: another machine doesn't run that time again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took: Option<i64>,
    /// The latest of its times it's done with, however: run, skipped, missed or paused through.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_due: Option<i64>,
    /// Its latest runs there, the newest first, as the engine writes them (`RunRecord`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<serde_json::Value>,
    /// How many runs it made on which day, for a limit a day that counts every machine's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<Day>,
    /// The ids of what it ran for: a watch's lines, PRs, todos, what a script fired it for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
    /// What its watch saw when it last looked there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch: Option<Watch>,
    /// The notes its runs keep, as they are there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<Notes>,
    /// What its sessions show beside their titles, as the engine keeps it (emblems.rs `Kept`), so
    /// your machines show one emblem for it. None until one of them picks it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emblem: Option<serde_json::Value>,
}

/// The runs a machine made on one day (days since 1970 on its clock).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Day {
    pub day: i64,
    pub runs: u32,
}

/// What a schedule's watch saw on a machine: the lines of its last good look, or its value, and
/// when that last changed, so the machine that looks next knows what's new.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Watch {
    pub looked: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub seeded: bool,
    pub changed_at: i64,
    /// When the schedule was armed there, which a look from before it was last resumed is older
    /// than: what passed while it was paused isn't run for.
    pub since: i64,
}

/// A schedule's notes, and when they were written.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Notes {
    pub text: String,
    pub at: i64,
}

/// A schedule that left a machine's shared list, and when.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Gone {
    pub id: String,
    pub at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_that_doesnt_keep_once_gets_none_that_runs_once() {
        let copy = |id: &str, schedule: serde_json::Value| SharedSchedule { id: id.into(), schedule, able: true, ..SharedSchedule::default() };
        let shared = Shared {
            list: vec![copy("s-1", serde_json::json!({ "id": "s-1", "updatedAt": 50 })), copy("s-2", serde_json::json!({ "id": "s-2", "once": true, "updatedAt": 90 }))],
            gone: vec![Gone { id: "s-3".into(), at: 10 }],
        };
        let sent = for_older(&shared);
        assert_eq!(sent.list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["s-1"]);
        // Its copy from before, older than the change that made it run once, goes.
        assert_eq!(sent.gone, vec![Gone { id: "s-3".into(), at: 10 }, Gone { id: "s-2".into(), at: 89 }]);
    }

    #[test]
    fn a_machine_that_doesnt_know_commands_gets_no_command_schedule() {
        let copy = |id: &str, schedule: serde_json::Value| SharedSchedule { id: id.into(), schedule, able: true, ..SharedSchedule::default() };
        let shared = Shared {
            list: vec![
                copy("s-1", serde_json::json!({ "id": "s-1", "once": true, "updatedAt": 50 })),
                copy("s-2", serde_json::json!({ "id": "s-2", "run": { "to": "command", "command": "echo hi" }, "updatedAt": 90 })),
            ],
            gone: Vec::new(),
        };
        let without_cmd = for_peer(&shared, true, false, true, true);
        assert_eq!(without_cmd.list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["s-1"]);
        assert_eq!(without_cmd.gone, vec![Gone { id: "s-2".into(), at: 89 }]);
        let with_both = for_peer(&shared, true, true, true, true);
        assert_eq!(with_both.list.len(), 2);
        assert!(with_both.gone.is_empty());
    }

    /// A machine from before schedules ran on spare usage can't read the kind: it would skip the
    /// copy and go on running the one it had before the switch, so it's told that one is gone.
    #[test]
    fn a_machine_that_doesnt_know_spare_usage_gets_no_schedule_that_runs_on_it() {
        let copy = |id: &str, schedule: serde_json::Value| SharedSchedule { id: id.into(), schedule, able: true, ..SharedSchedule::default() };
        let shared = Shared {
            list: vec![
                copy("s-1", serde_json::json!({ "id": "s-1", "when": { "kind": "time", "rule": "daily 9:00" }, "updatedAt": 50 })),
                copy("s-2", serde_json::json!({ "id": "s-2", "when": { "kind": "spare", "left": 30, "before": "8h" }, "updatedAt": 90 })),
            ],
            gone: Vec::new(),
        };
        let without = for_peer(&shared, true, true, false, true);
        assert_eq!(without.list.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["s-1"]);
        assert_eq!(without.gone, vec![Gone { id: "s-2".into(), at: 89 }]);
        assert_eq!(for_older(&shared).gone, vec![Gone { id: "s-2".into(), at: 89 }]);
        assert_eq!(for_peer(&shared, true, true, true, true), shared);
    }

    /// A machine from before schedules asked would pass over the mark and run the commands, so it's
    /// sent none that waits, or that you turned down, and drops the copy it had: it gets the
    /// schedule once it's allowed.
    #[test]
    fn a_machine_that_doesnt_hold_commands_back_gets_no_schedule_that_waits_for_you() {
        let copy = |id: &str, schedule: serde_json::Value| SharedSchedule { id: id.into(), schedule, able: true, ..SharedSchedule::default() };
        let of = |ask: serde_json::Value| Shared {
            list: vec![copy("s-1", serde_json::json!({ "id": "s-1", "updatedAt": 90, "run": { "to": "command", "command": "sh tidy.sh" }, "commandAsk": ask }))],
            gone: Vec::new(),
        };
        for ask in [serde_json::json!({ "id": "a", "session": "s", "at": 90 }), serde_json::json!({ "id": "a", "session": "s", "at": 90, "deniedAt": 95 })] {
            let sent = for_peer(&of(ask.clone()), true, true, true, false);
            assert_eq!((sent.list.len(), sent.gone), (0, vec![Gone { id: "s-1".into(), at: 89 }]));
            assert_eq!(for_peer(&of(ask.clone()), true, true, true, true), of(ask));
        }
        assert_eq!(for_peer(&of(serde_json::Value::Null), true, true, true, false).list.len(), 1, "allowed");
    }

    #[test]
    fn reads_what_a_machine_sends_and_leaves_out_what_it_lacks() {
        let s: Shared = serde_json::from_value(serde_json::json!({ "list": [{ "id": "s-1", "schedule": { "id": "s-1", "name": "Triage" }, "able": true, "took": 900 }] })).unwrap();
        assert_eq!(s.get("s-1").map(|x| (x.able, x.took)), Some((true, Some(900))));
        assert!(s.gone.is_empty());
        let back = serde_json::to_value(&s).unwrap();
        assert!(back["list"][0].get("whyNot").is_none() && back["list"][0].get("runs").is_none());
    }
}
