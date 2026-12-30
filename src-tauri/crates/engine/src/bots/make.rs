//! Making a bot whole (`Op::Make`: New bot's page, `codealong bot add`): the bot, the schedules that
//! wake it and its first run or message, all of it or none. Saved one after another, a time that
//! can't be read would leave a bot nothing wakes, and look made.

use std::path::Path;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use super::Bot;
use crate::config::Config;
use crate::model::Board;
use crate::schedules::{self, rule, Fired, Run, Schedule, To, When};

/// A schedule a new bot is made with: when it wakes the bot, and what it wants of it then.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "BotWake"))]
pub struct Wake {
    /// What Schedules calls it: with a number after it where there's one of that name.
    pub name: String,
    /// Its time, as a schedule's is written (rule.rs): `weekdays 9:00`.
    pub rule: String,
    pub prompt: String,
    /// Run once as soon as it's made too, as `schedule run` would.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub right_away: bool,
}

/// Makes `bot`, a new one, woken by `wakes` and sent `first`, if anything, as soon as it's made.
pub(super) fn make_in(support: &Path, bot: Bot, wakes: Vec<Wake>, first: &str, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64) -> Result<Bot> {
    // What can be told before anything is saved is.
    if let Some(why) = super::wont_save_in(support, &bot, cfg) {
        bail!("{why}");
    }
    for w in &wakes {
        rule::parse_checked(&w.rule).map_err(anyhow::Error::msg)?;
    }
    if super::load_in(support)?.bots.iter().any(|b| b.id == bot.id) {
        bail!("{} is a bot already.", bot.name);
    }
    let bot = super::save_in(support, bot, by, cfg, now)?;
    let mut made = Vec::new();
    let went = wake_in(support, &bot, wakes, &mut made, by, board, cfg, now).and_then(|right_away| {
        if !first.trim().is_empty() {
            super::send_locked(support, &bot, first, by, board, now)?;
        }
        run_in(support, right_away, now)
    });
    if let Err(e) = went {
        unmake_in(support, &bot, &made);
        return Err(e);
    }
    Ok(bot)
}

/// Takes back a bot that couldn't be made whole. Each file by itself, and no reason given but for
/// the log: the one that failed the making may be the one that can't be read, and it's why the
/// making failed that you're told.
fn unmake_in(support: &Path, bot: &Bot, made: &[String]) {
    let schedules = if made.is_empty() { Ok(()) } else {
        schedules::change_in(support, |file| {
            file.schedules.retain(|s| !made.contains(&s.id));
            Ok(())
        })
    };
    let sent = schedules::change_runs_in(support, |r| r.fired.retain(|f| f.schedule != bot.id && !made.contains(&f.schedule)));
    let gone = super::change_in(support, |file| {
        file.bots.retain(|b| b.id != bot.id);
        Ok(())
    });
    for e in [schedules.err(), sent.err(), gone.err()].into_iter().flatten() {
        eprintln!("codealong: couldn't take back all of a bot that couldn't be made ({}): {e:#}", bot.name);
    }
}

/// Saves the schedules that wake `bot`, noting each in `made` as it's there: those to run right away.
#[allow(clippy::too_many_arguments)]
fn wake_in(support: &Path, bot: &Bot, wakes: Vec<Wake>, made: &mut Vec<String>, by: Option<&str>, board: Option<&Board>, cfg: &Config, now: i64) -> Result<Vec<String>> {
    let mut right_away = Vec::new();
    for w in wakes {
        let name = free_name(&schedules::load_in(support)?, w.name.trim());
        let run = Run { to: To::Bot, bot: bot.id.clone(), prompt: w.prompt, ..Run::default() };
        let schedule = Schedule { name, when: When::Time { rule: w.rule }, run, ..Schedule::default() };
        let id = schedules::save_in(support, schedule, by, board, cfg, now, &rule::Local)?.id;
        made.push(id.clone());
        if w.right_away {
            right_away.push(id);
        }
    }
    Ok(right_away)
}

/// Asks for a run of each of these schedules, as `schedules::Op::Run` does of one.
fn run_in(support: &Path, ids: Vec<String>, now: i64) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    schedules::change_runs_in(support, |r| r.fired.extend(ids.into_iter().map(|id| Fired { id: schedules::fired_id(), schedule: id, at: now, by_hand: true, ..Fired::default() })))
}

/// `name`, or with the first number after it that no schedule has: you named the bot, not this.
fn free_name(file: &schedules::File, name: &str) -> String {
    let taken = |n: &str| file.schedules.iter().any(|s| s.name.eq_ignore_ascii_case(n)) || file.unread.iter().any(|u| u.name.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(n)));
    if !taken(name) {
        return name.to_string();
    }
    (2..).map(|i| format!("{name} {i}")).find(|n| !taken(n)).expect("a number no schedule has")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::{apply_op_in, load_in, voice, Op, OpResult};

    fn brief() -> Bot {
        Bot { name: "Morning brief".into(), prompt: "Tell me what changed.".into(), ..Bot::default() }
    }
    fn wake(rule: &str) -> Wake {
        Wake { name: "Morning brief".into(), rule: rule.into(), prompt: "Do your job now.".into(), right_away: false }
    }
    fn make(dir: &Path, bot: Bot, wakes: Vec<Wake>, first: &str) -> Result<Bot> {
        match apply_op_in(dir, Op::Make { bot, wakes, first: first.into() }, None, None, &Config::default(), 100)? {
            OpResult::Bot(b) => Ok(b),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_bot_is_made_with_what_wakes_it_and_its_first_message_as_yours() {
        let dir = crate::fixtures::scratch("bots-make");
        let b = make(&dir, brief(), vec![wake("weekdays 9:00")], "Do a first run now.").unwrap();
        assert_eq!((b.slug.as_str(), b.created_by.as_deref()), ("morning-brief", None));
        let file = schedules::load_in(&dir).unwrap();
        let [s] = file.schedules.as_slice() else { panic!("{:?}", file.schedules) };
        assert_eq!((s.name.as_str(), s.run.to, s.run.bot.as_str(), s.run.prompt.as_str()), ("Morning brief", To::Bot, b.id.as_str(), "Do your job now."));
        assert_eq!(s.when, When::Time { rule: "weekdays 9:00".into() });
        assert!(s.created_by.is_none() && !s.paused, "yours, so what it sends goes as yours");
        let runs = schedules::load_runs_in(&dir).unwrap();
        assert!(matches!(runs.fired.as_slice(), [f] if f.schedule == b.id && !f.codealong && f.text == "Do a first run now."), "{:?}", runs.fired);
        assert!(voice::read_in(&dir, &b.id).iter().any(|e| e.text == "Do a first run now."), "it's in the conversation you're shown");
    }

    /// `bot add --run-now`: the first run is its schedule's, so it goes as every later one will.
    #[test]
    fn its_schedule_runs_right_away_when_it_says_to() {
        let dir = crate::fixtures::scratch("bots-make-run");
        make(&dir, brief(), vec![Wake { right_away: true, ..wake("weekdays 9:00") }, wake("fri 16:00")], "").unwrap();
        let file = schedules::load_in(&dir).unwrap();
        let runs = schedules::load_runs_in(&dir).unwrap();
        assert!(matches!(runs.fired.as_slice(), [f] if f.schedule == file.schedules[0].id && f.by_hand && f.text.is_empty()), "{:?}", runs.fired);
    }

    #[test]
    fn with_nothing_to_wake_it_and_nothing_sent_it_waits_for_you() {
        let dir = crate::fixtures::scratch("bots-make-quiet");
        make(&dir, brief(), vec![], " ").unwrap();
        assert!(schedules::load_in(&dir).unwrap().schedules.is_empty());
        assert!(schedules::load_runs_in(&dir).unwrap().fired.is_empty());
    }

    #[test]
    fn a_time_that_cant_be_read_makes_no_bot() {
        let dir = crate::fixtures::scratch("bots-make-time");
        assert!(make(&dir, brief(), vec![wake("weekdays 9:00"), wake("whenever")], "Go.").is_err());
        assert!(load_in(&dir).unwrap().bots.is_empty());
        assert!(schedules::load_in(&dir).unwrap().schedules.is_empty());
        // Read, but past: only saving the schedule finds that out, with the bot and the first saved.
        assert!(make(&dir, brief(), vec![Wake { right_away: true, ..wake("weekdays 9:00") }, wake("once 1969-01-01 9:00")], "Go.").is_err());
        assert!(load_in(&dir).unwrap().bots.is_empty(), "no bot is left");
        assert!(schedules::load_in(&dir).unwrap().schedules.is_empty(), "nor what would have woken it");
        assert!(schedules::load_runs_in(&dir).unwrap().fired.is_empty());
    }

    #[test]
    fn schedules_that_cant_be_read_make_no_bot_either() {
        let dir = crate::fixtures::scratch("bots-make-unread");
        std::fs::write(dir.join("schedules.json"), "{ not json").unwrap();
        assert!(make(&dir, brief(), vec![wake("weekdays 9:00")], "Go.").is_err());
        assert!(load_in(&dir).unwrap().bots.is_empty(), "so Make bot can be pressed again once they can");
        assert!(schedules::load_runs_in(&dir).unwrap().fired.is_empty());
        assert_eq!(std::fs::read_to_string(dir.join("schedules.json")).unwrap(), "{ not json", "and what's there is left for you to mend");
    }

    #[test]
    fn a_schedule_of_its_name_already_there_is_no_reason_not_to_make_it() {
        let dir = crate::fixtures::scratch("bots-make-named");
        make(&dir, brief(), vec![wake("weekdays 9:00")], "").unwrap();
        make(&dir, Bot { name: "Evening brief".into(), ..brief() }, vec![wake("daily 18:00"), wake("mon 9:00")], "").unwrap();
        let names: Vec<String> = schedules::load_in(&dir).unwrap().schedules.into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["Morning brief", "Morning brief 2", "Morning brief 3"]);
        assert!(make(&dir, brief(), vec![wake("daily 9:00")], "").unwrap_err().to_string().contains("already"), "a bot of its name is");
        assert_eq!(schedules::load_in(&dir).unwrap().schedules.len(), 3);
    }

    /// What New bot's When writes (src/botJobs.ts `ruleOf`), each a time a schedule takes.
    #[test]
    fn the_times_new_bot_writes_are_read() {
        for rule in ["weekdays 9:00", "daily 18:30", "fri 16:00", "monthly 1 9:00", "every 1h"] {
            assert!(rule::parse_checked(rule).is_ok(), "{rule}");
        }
    }
}
