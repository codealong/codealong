//! Auto-snooze duration and event wakeup rules for sessions and PRs: the three-tier cascade
//! mirrored by `src/snooze.ts` (`autoSnooze`, `autoPrSnooze`).
//!
//! - Tier 1 (hard facts): usage limit (`resets_at` or `SnoozeWake::Room`), agent-tagged
//!   `waits_until`, pending CI checks (`SnoozeWake::ChecksDone`), an actively running turn
//!   (`SnoozeWake::TurnDone`), or a live background job/poll.
//! - Tier 2 (decision model read, `insights.rs`): explicit future day (`waits_until`) or semantic
//!   snooze horizon (`snooze_for`, with a staleness guard on short waits from turns >2h old and
//!   `SnoozeWake::PrActivity` attached when waiting on an open PR review).
//! - Tier 3 (deterministic fallback): works offline, with `[decisions]` off, or in a `none`
//!   boundary group, going by PR state, session status, and time of day.

use serde::Serialize;

use crate::model::{Pr, PrItem, PrState, Session, SnoozeWake, Status};
use crate::schedules::rule::Zone;
use crate::snoozewhen::{words_at, MORNING};
use crate::util::{civil_from_days, days_from_civil, DAY_MS};

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const ROOM_LONGEST: i64 = 31 * DAY_MS;
const WORTH: i64 = 5 * MIN;
const STALE_SHORT: i64 = 2 * HOUR;
const SNOOZE_FOR_MIN_P: f64 = 0.45;
const SMALL_HOURS: i64 = 5;
const EVENING: i64 = 17;
/// `3h` pressed at or after this hour snaps to next morning so it doesn't wake late at night.
const LATE_THREE_HOUR: i64 = 18;

/// What auto-snooze picks for a session or PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoSnooze {
    /// When the snooze ends at the latest (ms since the epoch).
    pub until: i64,
    /// Optional event that wakes the snooze early before `until`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wake: Option<SnoozeWake>,
    /// Compact label for the split button (`CI`, `room`, `30m`, `3h`, `tmrw`, `Thu`, `Mon`).
    pub short: String,
    /// Full menu/confirmation label (`Until CI finishes`, `For 30 minutes`, `Until Thu 9 AM`).
    pub label: String,
    /// Plain-language reason for tooltips and CLI output.
    pub why: String,
    /// Which tier picked this (1 = hard fact, 2 = decision read, 3 = deterministic fallback).
    pub tier: u8,
}

/// The next morning at 9 AM on `zone`'s clock; in the small hours (< 5 AM), this morning at 9.
pub fn next_morning(now: i64, zone: &dyn Zone) -> i64 {
    let c = zone.civil(now);
    let today = days_from_civil(c.year, c.month, c.day);
    let day = if c.hour < SMALL_HOURS { today } else { today + 1 };
    let (y, m, d) = civil_from_days(day);
    zone.at(y, m, d, MORNING, 0).unwrap_or(now + 12 * HOUR)
}

/// The next Monday at 9 AM after `next_morning` (a week on when `next_morning` is Monday).
fn next_monday(now: i64, zone: &dyn Zone) -> i64 {
    let morning = next_morning(now, zone);
    let c = zone.civil(morning);
    let day = days_from_civil(c.year, c.month, c.day);
    // 1970-01-01 was Thursday (4); Monday is 1.
    let weekday = (day + 4).rem_euclid(7);
    let add = match (1 - weekday + 7) % 7 {
        0 => 7,
        n => n,
    };
    let (y, m, d) = civil_from_days(day + add);
    zone.at(y, m, d, MORNING, 0).unwrap_or(morning + 7 * DAY_MS)
}

/// 5 PM today on `zone`'s clock, if it is after small hours and at least an hour off.
pub fn this_evening(now: i64, zone: &dyn Zone) -> Option<i64> {
    let c = zone.civil(now);
    if c.hour < SMALL_HOURS {
        return None;
    }
    let at = zone.at(c.year, c.month, c.day, EVENING, 0)?;
    (at - now >= HOUR).then_some(at)
}

fn morning_short(now: i64, zone: &dyn Zone) -> String {
    if zone.civil(now).hour < SMALL_HOURS { "9 AM".into() } else { "tmrw".into() }
}

/// Compact token for an anchored timestamp (`8 PM`, `tmrw`, `Thu`, `Nov 14`).
pub fn compact_until(at: i64, now: i64, zone: &dyn Zone) -> String {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (a, n) = (zone.civil(at), zone.civil(now));
    let diff = days_from_civil(a.year, a.month, a.day) - days_from_civil(n.year, n.month, n.day);
    if diff <= 0 {
        let half = if a.hour < 12 { "AM" } else { "PM" };
        let hour = match a.hour % 12 {
            0 => 12,
            h => h,
        };
        if a.minute == 0 { format!("{hour} {half}") } else { format!("{hour}:{:02}", a.minute) }
    } else if diff == 1 {
        "tmrw".into()
    } else if diff < 7 {
        WEEKDAYS[(days_from_civil(a.year, a.month, a.day) + 4).rem_euclid(7) as usize].into()
    } else {
        format!("{} {}", MONTHS[(a.month - 1) as usize], a.day)
    }
}

fn three_hours_or_morning(now: i64, zone: &dyn Zone) -> (i64, String, String) {
    if zone.civil(now).hour >= LATE_THREE_HOUR {
        let at = next_morning(now, zone);
        (at, morning_short(now, zone), format!("Until {}", words_at(at, now, zone)))
    } else {
        (now + 3 * HOUR, "3h".into(), "For 3 hours".into())
    }
}

/// Auto-snooze choice for a session, given its worktree's PR when it has one.
pub fn for_session(s: &Session, pr: Option<&Pr>, now: i64, zone: &dyn Zone) -> AutoSnooze {
    // Tier 1A: Usage limit (while not actively working).
    if s.status != Status::Working {
        if let Some(limit) = &s.limit {
            let latest = limit.resets_at.unwrap_or(limit.at + ROOM_LONGEST);
            if latest - now >= WORTH {
                if limit.spend_capped || limit.resets_at.is_none() {
                    return AutoSnooze {
                        until: latest,
                        wake: Some(SnoozeWake::Room),
                        short: "room".into(),
                        label: "Until it has room".into(),
                        why: "until its account has room again".into(),
                        tier: 1,
                    };
                }
                let when = words_at(latest, now, zone);
                return AutoSnooze {
                    until: latest,
                    wake: None,
                    short: compact_until(latest, now, zone),
                    label: format!("Until {when}"),
                    why: "when its limit lifts".into(),
                    tier: 1,
                };
            }
        }
    }

    // Tier 1B: Agent-tagged waits_until.
    if let Some(ins) = &s.insight {
        if ins.by.is_some() && !ins.waits_by_jev {
            if let Some(until) = ins.waits_until.filter(|&u| u - now >= WORTH) {
                let reader = ins.by_title.as_deref().unwrap_or("an agent");
                let when = words_at(until, now, zone);
                return AutoSnooze {
                    until,
                    wake: None,
                    short: compact_until(until, now, zone),
                    label: format!("Until {when}"),
                    why: format!("as {reader} read its reply"),
                    tier: 1,
                };
            }
        }
    }

    // Tier 1C: Pending CI checks on an open PR.
    if let Some(p) = pr.filter(|p| p.state.is_open() && p.checks.pending > 0) {
        return AutoSnooze {
            until: now + 30 * MIN,
            wake: Some(SnoozeWake::ChecksDone),
            short: "CI".into(),
            label: "Until CI finishes".into(),
            why: format!("CI checks pending on PR #{} (30m max)", p.number),
            tier: 1,
        };
    }

    // A bot's open questions outlast its turn, even when you snooze it again.
    let status = if s.status == Status::Working && s.bot.as_ref().is_some_and(|b| b.current && b.asked_at.is_some()) { Status::Needs } else { s.status };
    // Tier 1D: Actively working turn (wakes when the turn finishes).
    if status == Status::Working && s.agents.is_empty() && s.background.is_none() {
        return AutoSnooze {
            until: now + 30 * MIN,
            wake: Some(SnoozeWake::TurnDone),
            short: "done".into(),
            label: "Until turn ends".into(),
            why: "wakes when this turn finishes (30m max)".into(),
            tier: 1,
        };
    }

    // Tier 1E: Background job or polling command.
    if s.background.is_some() {
        if let Some(bg) = s.insight.as_ref().and_then(|i| i.background.as_deref()) {
            if matches!(bg, "job" | "polling") {
                return AutoSnooze {
                    until: now + 30 * MIN,
                    wake: None,
                    short: "30m".into(),
                    label: "For 30 minutes".into(),
                    why: if bg == "job" { "background job running".into() } else { "background command polling".into() },
                    tier: 1,
                };
            }
        }
    }

    // Tier 2A: Decision model explicit future day (waits_until).
    if let Some(until) = s.insight.as_ref().and_then(|i| i.waits_until).filter(|&u| u - now >= WORTH) {
        let when = words_at(until, now, zone);
        return AutoSnooze {
            until,
            wake: None,
            short: compact_until(until, now, zone),
            label: format!("Until {when}"),
            why: "as its reply says".into(),
            tier: 2,
        };
    }

    // Tier 2B: Decision model snooze_for bucket.
    let awaiting_pr_review = pr.filter(|p| p.state == PrState::Open && p.checks.failed == 0);
    if let Some(ins) = &s.insight {
        if let Some(bucket) = ins.snooze_for.as_deref() {
            let sure = ins.snooze_for_p.unwrap_or(1.0) >= SNOOZE_FOR_MIN_P;
            let replied = crate::insights::replied_at(s);
            let stale_short = matches!(bucket, "15m" | "30m") && s.background.is_none() && now - replied > STALE_SHORT;
            if sure && !stale_short {
                if let Some((until, short, label)) = resolve_bucket(bucket, now, zone) {
                    let wake = awaiting_pr_review.filter(|_| matches!(bucket, "3h" | "evening" | "tomorrow")).map(|_| SnoozeWake::PrActivity);
                    let why = match (wake, awaiting_pr_review) {
                        (Some(_), Some(p)) => format!("from session contents; wakes early on PR #{} activity", p.number),
                        _ => "from session contents".into(),
                    };
                    return AutoSnooze { until, wake, short, label, why, tier: 2 };
                }
            }
        }
    }

    // Tier 3: Deterministic fallback.
    if let Some(p) = awaiting_pr_review {
        let (until, short, label) = three_hours_or_morning(now, zone);
        return AutoSnooze {
            until,
            wake: Some(SnoozeWake::PrActivity),
            short,
            label,
            why: format!("waiting for review on PR #{}; wakes early on activity", p.number),
            tier: 3,
        };
    }
    match status {
        Status::Needs | Status::Error => AutoSnooze {
            until: now + HOUR,
            wake: None,
            short: "1h".into(),
            label: "For 1 hour".into(),
            why: "default for a session needing attention".into(),
            tier: 3,
        },
        Status::Working => AutoSnooze {
            until: now + 30 * MIN,
            wake: Some(SnoozeWake::TurnDone),
            short: "done".into(),
            label: "Until turn ends".into(),
            why: "wakes when this turn finishes (30m max)".into(),
            tier: 3,
        },
        Status::Unread => {
            let h = zone.civil(now).hour;
            if h >= EVENING || h < SMALL_HOURS {
                let at = next_morning(now, zone);
                AutoSnooze {
                    until: at,
                    wake: None,
                    short: morning_short(now, zone),
                    label: format!("Until {}", words_at(at, now, zone)),
                    why: "revisit next morning".into(),
                    tier: 3,
                }
            } else {
                AutoSnooze {
                    until: now + 3 * HOUR,
                    wake: None,
                    short: "3h".into(),
                    label: "For 3 hours".into(),
                    why: "revisit later today".into(),
                    tier: 3,
                }
            }
        }
        Status::Idle | Status::Stopped => {
            let at = next_morning(now, zone);
            AutoSnooze {
                until: at,
                wake: None,
                short: morning_short(now, zone),
                label: format!("Until {}", words_at(at, now, zone)),
                why: "revisit next morning".into(),
                tier: 3,
            }
        }
    }
}

fn resolve_bucket(bucket: &str, now: i64, zone: &dyn Zone) -> Option<(i64, String, String)> {
    match bucket {
        "15m" => Some((now + 15 * MIN, "15m".into(), "For 15 minutes".into())),
        "30m" => Some((now + 30 * MIN, "30m".into(), "For 30 minutes".into())),
        "1h" => Some((now + HOUR, "1h".into(), "For 1 hour".into())),
        "3h" => Some(three_hours_or_morning(now, zone)),
        "evening" => match this_evening(now, zone) {
            Some(at) => Some((at, "5 PM".into(), format!("Until {}", words_at(at, now, zone)))),
            None => {
                let at = next_morning(now, zone);
                Some((at, morning_short(now, zone), format!("Until {}", words_at(at, now, zone))))
            }
        },
        "tomorrow" => {
            let at = next_morning(now, zone);
            Some((at, morning_short(now, zone), format!("Until {}", words_at(at, now, zone))))
        }
        "week" => {
            let at = next_monday(now, zone);
            Some((at, "Mon".into(), format!("Until {}", words_at(at, now, zone))))
        }
        _ => None,
    }
}

/// Auto-snooze choice for an open PR waiting on review or merge.
pub fn for_pr(pr: &PrItem, now: i64, zone: &dyn Zone) -> AutoSnooze {
    if pr.checks.pending > 0 {
        return AutoSnooze {
            until: now + 30 * MIN,
            wake: Some(SnoozeWake::ChecksDone),
            short: "CI".into(),
            label: "Until CI finishes".into(),
            why: format!("CI checks pending on #{} (30m max)", pr.number),
            tier: 1,
        };
    }
    if pr.checks.failed > 0 {
        let (until, short, label) = three_hours_or_morning(now, zone);
        return AutoSnooze {
            until,
            wake: Some(SnoozeWake::PrActivity),
            short,
            label,
            why: format!("checks failing on #{}; wakes early on new commits", pr.number),
            tier: 1,
        };
    }
    if pr.state == PrState::Draft {
        let at = next_morning(now, zone);
        return AutoSnooze {
            until: at,
            wake: Some(SnoozeWake::PrActivity),
            short: morning_short(now, zone),
            label: format!("Until {}", words_at(at, now, zone)),
            why: format!("draft PR #{}; wakes early on updates", pr.number),
            tier: 1,
        };
    }
    if pr.waits_to_merge && !pr.review_requested {
        return AutoSnooze {
            until: now + HOUR,
            wake: None,
            short: "1h".into(),
            label: "For 1 hour".into(),
            why: format!("#{} is ready to merge; check back in 1 hour", pr.number),
            tier: 3,
        };
    }
    let large = pr.additions + pr.deletions >= 500 || pr.changed_files >= 15;
    if large {
        let h = zone.civil(now).hour;
        if h >= EVENING || h < SMALL_HOURS {
            let at = next_morning(now, zone);
            return AutoSnooze {
                until: at,
                wake: Some(SnoozeWake::PrActivity),
                short: morning_short(now, zone),
                label: format!("Until {}", words_at(at, now, zone)),
                why: format!("large PR #{}; wakes early on updates", pr.number),
                tier: 3,
            };
        }
        return AutoSnooze {
            until: now + 3 * HOUR,
            wake: Some(SnoozeWake::PrActivity),
            short: "3h".into(),
            label: "For 3 hours".into(),
            why: format!("large PR #{}; wakes early on updates", pr.number),
            tier: 3,
        };
    }
    AutoSnooze {
        until: now + HOUR,
        wake: Some(SnoozeWake::PrActivity),
        short: "1h".into(),
        label: "For 1 hour".into(),
        why: format!("review requested on #{}; wakes early on updates", pr.number),
        tier: 3,
    }
}

/// Phrases a snooze's wake condition or time, matching `src/snooze.ts` `snoozedWords`.
pub fn snoozed_words(until: i64, wake: Option<SnoozeWake>, now: i64, zone: &dyn Zone) -> String {
    match wake {
        Some(SnoozeWake::Room) => "it has room".into(),
        Some(SnoozeWake::ChecksDone) => "CI finishes".into(),
        Some(SnoozeWake::TurnDone) => "turn ends".into(),
        Some(SnoozeWake::PrActivity) => format!("{} or PR activity", words_at(until, now, zone)),
        None => words_at(until, now, zone),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Checks, Merge, SessionInsight, SessionLimit};
    use crate::schedules::rule::tests::{ms, Fake};

    fn zone() -> Fake {
        Fake { offset_hours: -7, summer: None }
    }
    // Wednesday 2026-10-28 14:10 local.
    fn now() -> i64 {
        ms(&zone(), 2026, 10, 28, 14, 10)
    }
    fn pr(pending: u32, failed: u32) -> Pr {
        Pr { number: 42, title: "Fix auth".into(), url: String::new(), state: PrState::Open, checks: Checks { passed: 3, failed, pending, skipped: 0, failing: vec![] }, merge: Merge::Clean, updated_at: now(), merged_at: None, closed_at: None, stale_approval: None }
    }

    #[test]
    fn tier1_limit_and_pending_ci_and_working_win_first() {
        let z = zone();
        let mut s = crate::fixtures::session("s1");
        s.status = Status::Unread;
        s.limit = Some(SessionLimit { at: now() - MIN, resets_at: Some(now() + 2 * HOUR), spend_capped: false, continues: false, meter: None, model: None, move_to: None });
        let a = for_session(&s, Some(&pr(2, 0)), now(), &z);
        assert_eq!((a.tier, a.until, a.wake), (1, now() + 2 * HOUR, None));

        s.limit = Some(SessionLimit { at: now() - MIN, resets_at: None, spend_capped: true, continues: false, meter: None, model: None, move_to: None });
        let a = for_session(&s, Some(&pr(2, 0)), now(), &z);
        assert_eq!((a.tier, a.wake, a.short.as_str()), (1, Some(SnoozeWake::Room), "room"));

        s.limit = None;
        let a = for_session(&s, Some(&pr(2, 0)), now(), &z);
        assert_eq!((a.tier, a.wake, a.short.as_str()), (1, Some(SnoozeWake::ChecksDone), "CI"));

        s.status = Status::Working;
        let a = for_session(&s, None, now(), &z);
        assert_eq!((a.tier, a.wake, a.short.as_str()), (1, Some(SnoozeWake::TurnDone), "done"));
    }

    #[test]
    fn a_bots_unanswered_questions_stay_snoozed_across_turns() {
        let mut s = crate::fixtures::session("watch");
        s.status = Status::Working;
        s.bot = Some(crate::model::SessionBot { current: true, asked_at: Some(now() - MIN), ..Default::default() });
        for background in [None, Some("Building".into())] {
            s.background = background;
            let a = for_session(&s, None, now(), &zone());
            assert_eq!((a.tier, a.until, a.wake), (3, now() + HOUR, None));
            s.snoozed_until = Some(a.until);
        }
    }

    #[test]
    fn tier2_uses_snooze_for_and_guards_stale_short_waits() {
        let z = zone();
        let mut s = crate::fixtures::session("s2");
        s.status = Status::Unread;
        s.last_activity = now() - 5 * MIN;
        s.insight = Some(SessionInsight { snooze_for: Some("15m".into()), snooze_for_p: Some(0.8), ..Default::default() });
        let a = for_session(&s, None, now(), &z);
        assert_eq!((a.tier, a.until, a.short.as_str()), (2, now() + 15 * MIN, "15m"));

        // Older than 2h: stale 15m falls through to Tier 3.
        s.last_activity = now() - 3 * HOUR;
        let a = for_session(&s, None, now(), &z);
        assert_eq!((a.tier, a.short.as_str()), (3, "3h"));

        // 3h on an open PR attaches PrActivity wakeup.
        s.last_activity = now() - 5 * MIN;
        s.insight = Some(SessionInsight { snooze_for: Some("3h".into()), snooze_for_p: Some(0.75), ..Default::default() });
        let a = for_session(&s, Some(&pr(0, 0)), now(), &z);
        assert_eq!((a.tier, a.wake, a.short.as_str()), (2, Some(SnoozeWake::PrActivity), "3h"));
    }

    #[test]
    fn late_evening_snaps_3h_and_evening_to_next_morning() {
        let z = zone();
        let late = ms(&z, 2026, 10, 28, 19, 0);
        let morning = ms(&z, 2026, 10, 29, 9, 0);
        let mut s = crate::fixtures::session("s3");
        s.status = Status::Unread;
        s.last_activity = late - MIN;
        s.insight = Some(SessionInsight { snooze_for: Some("3h".into()), snooze_for_p: Some(0.9), ..Default::default() });
        let a = for_session(&s, None, late, &z);
        assert_eq!((a.until, a.short.as_str()), (morning, "tmrw"));

        s.insight = Some(SessionInsight { snooze_for: Some("evening".into()), snooze_for_p: Some(0.9), ..Default::default() });
        let a = for_session(&s, None, late, &z);
        assert_eq!((a.until, a.short.as_str()), (morning, "tmrw"));
    }

    #[test]
    fn pr_auto_snooze_handles_ci_failing_large_and_merge() {
        let z = zone();
        let base = PrItem {
            key: "o/r#7".into(), repo_slug: "o/r".into(), repo: "r".into(), project: "P".into(), number: 7, title: "T".into(), url: String::new(),
            state: PrState::Open, author: None, mine: false, review_requested: true, requested_by: None, requested_at: None, reviewers_asked: vec![],
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None, snoozed_wake: None, nudge: false, nudge_by_default: false, watched: false, review_first: false, waits_to_merge: false,
            taken_over: false, primary: None, primary_by: None, head: "f".into(), base: None, checks: Checks::default(), merge: Merge::Clean,
            additions: 20, deletions: 10, changed_files: 2, created_at: 0, updated_at: 0, merged_at: None, closed_at: None, lanes: vec![],
            sessions: vec![], head_oid: None, authored_by: None, labels: vec![], auto_review: None, last_review: None, stale_approval: None, turn: None, deploy: None, shared_review: Default::default(),
        };
        let ci = for_pr(&PrItem { checks: Checks { pending: 1, ..Default::default() }, ..base.clone() }, now(), &z);
        assert_eq!((ci.wake, ci.short.as_str()), (Some(SnoozeWake::ChecksDone), "CI"));
        let fail = for_pr(&PrItem { checks: Checks { failed: 1, ..Default::default() }, ..base.clone() }, now(), &z);
        assert_eq!((fail.wake, fail.short.as_str()), (Some(SnoozeWake::PrActivity), "3h"));
        let small = for_pr(&base, now(), &z);
        assert_eq!((small.wake, small.short.as_str()), (Some(SnoozeWake::PrActivity), "1h"));
        let large = for_pr(&PrItem { additions: 600, ..base.clone() }, now(), &z);
        assert_eq!((large.wake, large.short.as_str()), (Some(SnoozeWake::PrActivity), "3h"));
        let merge = for_pr(&PrItem { review_requested: false, waits_to_merge: true, ..base }, now(), &z);
        assert_eq!((merge.wake, merge.short.as_str()), (None, "1h"));
    }
}
