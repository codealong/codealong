//! The session a schedule keeps going (a bot's, an orchestrator's, a thread's) and the ones it kept
//! before: each that takes over is numbered after the one before (`took_over`), which goes on the
//! schedule's list with why it was taken over from (`PastSession`, `Ended`), and what was for an
//! earlier one goes to the one it keeps now (`successor`).

use serde::{Deserialize, Serialize};

use super::{orchestrate, Runs, Track};

/// A session a schedule kept going (a bot's) before another took over from it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "SchedulePastSession"))]
#[serde(default, rename_all = "camelCase")]
pub struct PastSession {
    pub key: String,
    /// Its number among them, the first being 1.
    pub n: u32,
    /// When it took over, and when another took over from it.
    pub from: i64,
    pub to: i64,
    pub ended: Ended,
    /// Taken over from because its context had grown past what a bot's session goes on with
    /// (`bots::CONTEXT_CAP`), `ended` saying Stale: a reason beside `ended` rather than one of its
    /// own, which a build from before it would fail to read the runs over, a bot's tools among them
    /// that a session started then still runs (cli/mcp.rs `speaker`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub full: bool,
    /// What it kept watch over (`Track::watched`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub watched: Vec<Option<String>>,
}

/// Why a session a schedule kept going was taken over from.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleEnded"))]
#[serde(rename_all = "kebab-case")]
pub enum Ended {
    /// It had gone on as long as its schedule lets one (`Run::fresh_after`), or its context had
    /// grown past the cap (`PastSession::full`).
    Stale,
    /// It was started afresh (`Op::Fresh`).
    Fresh,
    /// It was marked done, or archived.
    Done,
    /// It left the board; and a reason a later build gives that this one doesn't know, so the
    /// runs it's kept with still read.
    #[default]
    #[serde(other)]
    Gone,
}

/// The session a schedule keeps going now in place of `key`, one it kept going before (`Track::was`):
/// a bot's, an orchestrator's or a thread's. Where what was for that one goes: its helpers' reports,
/// and the rows they're listed under. None for a session that's no schedule's earlier one, or while
/// its schedule keeps none.
pub fn successor(runs: &Runs, key: &str) -> Option<String> {
    runs.of.values().find(|t| t.was.iter().any(|p| p.key == key)).and_then(|t| t.thread.clone()).filter(|now| now != key)
}

/// Whether `key` is a session a schedule keeps going, or kept going before another took over.
pub fn kept(runs: &Runs, key: &str) -> bool {
    runs.of.values().any(|t| t.thread.as_deref() == Some(key) || t.was.iter().any(|p| p.key == key))
}

/// Notes a new session taking over the one a schedule kept going (a start, not a copy that goes
/// on with it): the one before goes on its list, with why (`full` where it had grown past the
/// context cap, `PastSession::full`), and the new one is numbered after it.
pub fn took_over(t: &mut Track, key: &str, ended: Option<Ended>, full: bool, now: i64) {
    if t.thread.as_deref() == Some(key) {
        return;
    }
    let next = next_n(t);
    if let Some(old) = t.thread.clone() {
        let n = t.n.max(1);
        t.was.push(PastSession { key: old, n, from: t.thread_since.unwrap_or(now), to: now, ended: ended.unwrap_or_default(), full: full && ended == Some(Ended::Stale), watched: t.watched.clone() });
        let extra = t.was.len().saturating_sub(crate::bots::KEEP_PAST);
        t.was.drain(..extra);
    }
    t.n = next;
}

/// The number the next session to take over will have (`took_over`): after the one going now, or the last it had.
pub fn next_n(t: &Track) -> u32 {
    if t.thread.is_some() { t.n.max(1) + 1 } else { t.n.max(t.was.last().map_or(0, |p| p.n)) + 1 }
}

/// Notes that the session bot `bot` keeps going, or the one it starts next while it has none,
/// has kept watch over `scope`'s project (None: All projects): its words of it stay under that
/// project's word, the watch moved or gone. Noted as a watch's run reaches the bot (bots/run.rs
/// `post_from`), and as a watch is given, moved or taken away.
pub fn watched(runs: &mut Runs, bot: &str, scope: &orchestrate::Orchestrates) {
    let t = runs.of.entry(bot.to_string()).or_default();
    if !t.watched.contains(&scope.project) {
        t.watched.push(scope.project.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedules::RunRecord;

    /// Every reason a session is taken over for is written as a build from before the context cap
    /// reads it: its `Ended` knew no other, and couldn't read the runs at all past one it didn't,
    /// a bot's tools that a session started then still runs among them (cli/mcp.rs `speaker`).
    /// This build reads back what the cap adds beside it.
    #[test]
    fn why_a_session_was_taken_over_from_is_written_as_a_build_from_before_reads_it() {
        #[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
        #[serde(rename_all = "kebab-case")]
        enum Before {
            Stale,
            Fresh,
            Done,
            Gone,
        }
        #[derive(Deserialize)]
        struct Past {
            ended: Before,
        }
        #[derive(Deserialize)]
        struct Record {
            ends: Option<Before>,
        }
        #[derive(Deserialize)]
        struct Kept {
            was: Vec<Past>,
            runs: Vec<Record>,
        }
        let whys = [(Ended::Stale, true, Before::Stale), (Ended::Stale, false, Before::Stale), (Ended::Fresh, false, Before::Fresh), (Ended::Done, false, Before::Done), (Ended::Gone, false, Before::Gone)];
        for (ended, full, before) in whys {
            let mut t = Track { thread: Some("claude:atlas:old".into()), n: 1, ..Track::default() };
            t.runs.push(RunRecord { ends: Some(ended), full, ..RunRecord::default() });
            took_over(&mut t, "claude:atlas:new", Some(ended), full, 10);
            let written = serde_json::to_string(&Runs { of: [("b-1".to_string(), t)].into(), ..Runs::default() }).unwrap();
            let read: serde_json::Value = serde_json::from_str(&written).unwrap();
            let kept: Kept = serde_json::from_value(read["of"]["b-1"].clone()).unwrap();
            assert_eq!((kept.was[0].ended, kept.runs[0].ends), (before, Some(before)), "{written}");
            let again: Runs = serde_json::from_str(&written).unwrap();
            assert_eq!((again.of["b-1"].was[0].ended, again.of["b-1"].was[0].full, again.of["b-1"].runs[0].full), (ended, full, full), "{written}");
        }
        // Only a session taken over for its age can have grown past the cap.
        let mut t = Track { thread: Some("claude:atlas:old".into()), n: 1, ..Track::default() };
        took_over(&mut t, "claude:atlas:new", Some(Ended::Fresh), true, 10);
        assert!(!t.was[0].full);
        // A reason a later build gives that this one doesn't know still reads.
        let later: PastSession = serde_json::from_str(r#"{"key":"k","n":1,"ended":"outgrown"}"#).unwrap();
        assert_eq!(later.ended, Ended::Gone);
    }
}
