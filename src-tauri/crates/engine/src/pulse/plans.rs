//! Recent consumption of the five-hour allowance, from the same provider readings as the
//! status bar. Sample on the ledger thread, including when no window is open, without polling
//! the provider again. Keep just over an hour in the ledger so a relaunch doesn't lose the chart.

use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{HOUR_MS, MINUTE_MS};
use crate::config::AccountCfg;
use crate::ledger;
use crate::model::Usage;

const KEY: &str = "heartbeat.plans.v1";
const STEP: i64 = 5 * MINUTE_MS;
// Allow for a late five-minute poll. A longer break leaves a gap in the chart.
const MAX_GAP: i64 = STEP + 90_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PulsePlan"))]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub account: String,
    /// End of the most recent interval, in milliseconds.
    pub as_of: i64,
    /// Percentage points used in each five minutes, oldest first. Missing is not zero.
    pub bars: Vec<Option<f64>>,
    pub hour: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
struct Reading {
    at: i64,
    used: f64,
    reset: Option<i64>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
struct History {
    identity: u64,
    points: Vec<Reading>,
}

type Histories = BTreeMap<String, History>;

// Don't keep sign-in details in this cache. Reusing a name for a different account or plan
// starts a new line, even when the two have similar readings.
fn identity(account: &AccountCfg, u: &Usage) -> Result<u64> {
    let who = u.signed_in_as.as_ref().map(|w| (&w.email, &w.organization));
    let fields = (crate::accountpoll::identity(account), &u.plan, who);
    let hash = Sha256::digest(serde_json::to_vec(&fields)?);
    Ok(u64::from_be_bytes(hash[..8].try_into().expect("eight bytes")))
}

fn histories(db: &Connection) -> Result<Histories> {
    Ok(ledger::meta(db, KEY)?.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or_default())
}

fn meter(u: &Usage) -> Option<&crate::model::Meter> {
    u.meters.iter().find(|m| m.key == "session" && m.label == "5h" && m.model.is_none())
}

impl History {
    fn observe(&mut self, id: u64, u: &Usage, now: i64) {
        if self.identity != id || u.needs_sign_in {
            self.points.clear();
            self.identity = id;
        }
        self.points.retain(|r| (0..=HOUR_MS + 2 * MAX_GAP).contains(&(now - r.at)));
        let (Some(at), Some(m)) = (u.as_of, meter(u)) else { return };
        if u.error.is_some() || u.loading || u.needs_sign_in || !(0..=MAX_GAP).contains(&(now - at)) {
            return;
        }
        if self.points.last().is_some_and(|last| last.at >= at) {
            return;
        }
        self.points.push(Reading { at, used: m.percent, reset: m.resets_at });
    }

    fn plan(&self, account: &str, now: i64) -> Plan {
        let last = self.points.last().map(|r| r.at).filter(|at| now - at <= MAX_GAP);
        let end = last.unwrap_or(now);
        // The poll clock drifts and starts over on a manual refresh or relaunch. An edge
        // between two timely readings can be as far as half a poll from the nearer one.
        let nearest = |at: i64| {
            self.points.iter().enumerate().min_by_key(|(_, p)| (p.at - at).abs())
                .filter(|(_, p)| (p.at - at).abs() <= MAX_GAP / 2).map(|(i, _)| i)
        };
        let edges: Vec<_> = (0..=12).rev().map(|i| nearest(end - i * STEP)).collect();
        let bars = edges.windows(2).map(|pair| {
            let (a, b) = (pair[0]?, pair[1]?);
            // Don't attribute a whole missed poll to a single five-minute bar.
            if self.points[a..=b].windows(2).any(|p| p[1].at - p[0].at > MAX_GAP) {
                return None;
            }
            self.used(Some(a), Some(b))
        }).collect();
        Plan { account: account.into(), as_of: end, bars, hour: self.used(edges[0], edges[12]) }
    }

    fn used(&self, start: Option<usize>, end: Option<usize>) -> Option<f64> {
        let (start, end) = (start?, end?);
        if start == end {
            return None; // One reading at both edges isn't evidence of zero usage.
        }
        // A reset partway through can leave the percentage higher by the end of the hour.
        // An empty allowance often doesn't get its first reset time until the first call.
        for pair in self.points[start..=end].windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.reset.is_some_and(|t| t <= b.at) || (a.reset != b.reset && a.used != 0.0) || b.used < a.used {
                return None;
            }
        }
        Some(self.points[end].used - self.points[start].used)
    }
}

pub(crate) fn record(db: &Connection, accounts: &[AccountCfg], readings: &[Usage], now: i64) -> Result<()> {
    let mut history = histories(db)?;
    let before = history.clone();
    history.retain(|name, _| accounts.iter().any(|a| &a.name == name && !a.disabled));
    for u in readings {
        let Some(a) = accounts.iter().find(|a| a.name == u.account && !a.disabled) else { continue };
        if !u.loading {
            history.entry(u.account.clone()).or_default().observe(identity(a, u)?, u, now);
        }
    }
    history.retain(|_, h| !h.points.is_empty());
    if before != history {
        ledger::set_meta(db, KEY, &serde_json::to_string(&history)?)?;
    }
    Ok(())
}

/// Include the latest reading even if it arrived after the ledger's last pass.
pub(super) fn recent(db: &Connection, accounts: &[AccountCfg], readings: &[Usage], now: i64) -> Result<Vec<Plan>> {
    let mut history = histories(db)?;
    let mut plans = Vec::new();
    for u in readings.iter().filter(|u| meter(u).is_some() && !u.needs_sign_in && !u.loading) {
        let Some(a) = accounts.iter().find(|a| a.name == u.account && !a.disabled) else { continue };
        let mut h = history.remove(&u.account).unwrap_or_default();
        h.observe(identity(a, u)?, u, now);
        plans.push(h.plan(&u.account, now));
    }
    Ok(plans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Meter, Severity};

    const NOW: i64 = 1_790_000_000_000;

    fn account() -> AccountCfg {
        AccountCfg { name: "atlas".into(), harness: "claude".into(), home: "~/.atlas".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn usage(at: i64, percent: f64) -> Usage {
        let mut u = crate::usage::loading(&account());
        u.loading = false;
        u.as_of = Some(at);
        u.meters.push(Meter { key: "session".into(), label: "5h".into(), window: "5-hour session".into(), percent, resets_at: Some(NOW + HOUR_MS), severity: Severity::Normal, model: None });
        u
    }

    #[test]
    fn a_card_adds_the_latest_reading_and_shows_changes_instead_of_totals() {
        let db = ledger::in_memory();
        let accounts = [account()];
        for step in 0..12 {
            let at = NOW - HOUR_MS + step * STEP;
            let u = usage(at, 30.0 + step as f64);
            record(&db, &accounts, &[u.clone()], at).unwrap();
            record(&db, &accounts, &[u], at + MINUTE_MS).unwrap();
        }
        assert_eq!(histories(&db).unwrap()["atlas"].points.len(), 12);
        let plan = recent(&db, &accounts, &[usage(NOW, 43.5)], NOW).unwrap().remove(0);
        assert_eq!(plan.bars[..11], [Some(1.0); 11]);
        assert_eq!(plan.bars[11], Some(2.5));
        assert_eq!(plan.hour, Some(13.5));
    }

    #[test]
    fn drift_and_a_refresh_halfway_between_polls_keep_the_previous_bars() {
        for interval in [305_000, 310_000] {
            let mut h = History::default();
            for step in 0..=12 {
                let at = NOW - (12 - step) * interval;
                h.observe(1, &usage(at, step as f64), at);
            }
            let plan = h.plan("atlas", NOW);
            assert_eq!(plan.bars, vec![Some(1.0); 12]);
            assert_eq!(plan.hour, Some(12.0));
        }

        let db = ledger::in_memory();
        let accounts = [account()];
        // A refresh two minutes after the seventh reading starts a new poll schedule.
        for i in 0..=13 {
            let at = NOW - (13 - i) * STEP + if i < 7 { 3 * MINUTE_MS } else { 0 };
            record(&db, &accounts, &[usage(at, 20.0 + i as f64)], at).unwrap();
        }
        let plan = recent(&db, &accounts, &[usage(NOW, 33.0)], NOW).unwrap().remove(0);
        // The reading nearest the hour boundary is at -62 min. One bar includes
        // the extra refresh, and every change from 20% to 33% is counted once.
        assert_eq!(plan.hour, Some(13.0));
        assert_eq!(plan.bars, [vec![Some(1.0); 5], vec![Some(2.0)], vec![Some(1.0); 6]].concat());
    }

    #[test]
    fn missing_polls_cannot_turn_one_reading_into_a_zero_or_a_spike() {
        let mut h = History::default();
        for (age, percent) in [(2 * STEP, 35.0), (STEP / 2, 38.0), (0, 40.0)] {
            h.observe(1, &usage(NOW - age, percent), NOW - age);
        }
        let plan = h.plan("atlas", NOW);
        assert_eq!(plan.bars[10], None);
        assert_eq!(plan.bars[11], Some(2.0));
        assert_eq!(h.used(Some(1), Some(1)), None);
    }

    #[test]
    fn a_reset_without_a_deadline_breaks_the_hour_even_if_usage_recovers() {
        let mut h = History::default();
        for (offset, percent) in [(HOUR_MS, 30.0), (2 * STEP, 48.0), (STEP, 12.0), (0, 31.0)] {
            let mut u = usage(NOW - offset, percent);
            u.meters[0].resets_at = None;
            h.observe(1, &u, NOW - offset);
        }
        let plan = h.plan("atlas", NOW);
        assert_eq!(plan.hour, None);
        assert_eq!(plan.bars[10], None);
        assert_eq!(plan.bars[11], Some(19.0));
    }

    #[test]
    fn an_unknown_interval_is_distinct_from_zero_and_an_account_change_starts_over() {
        let db = ledger::in_memory();
        let accounts = [account()];
        let t = NOW - STEP - 3_000;
        record(&db, &accounts, &[usage(t, 60.0)], t).unwrap();
        let read = |u| recent(&db, &accounts, &[u], NOW).unwrap().remove(0);
        let p = read(usage(NOW, 60.0));
        assert_eq!(p.bars[11], Some(0.0));
        assert_eq!(p.bars[10], None);
        assert_eq!(p.hour, None);
        let mut reset = usage(NOW, 72.0);
        reset.meters[0].resets_at = Some(NOW + 5 * HOUR_MS);
        assert_eq!(read(reset).bars[11], None);
        assert_eq!(read(usage(NOW, 12.0)).bars[11], None);
        let mut switched = usage(NOW, 80.0);
        switched.signed_in_as = Some(crate::model::SignedInAs { email: Some("ada@example.com".into()), ..Default::default() });
        assert_eq!(read(switched).bars[11], None);
        let mut weekly = usage(NOW, 11.0);
        weekly.meters[0].key = "week".into();
        assert!(recent(&db, &accounts, &[weekly], NOW).unwrap().is_empty());
        assert_eq!(recent(&db, &accounts, &[usage(t, 60.0)], NOW + HOUR_MS).unwrap()[0].bars[11], None);
        record(&db, &accounts, &[usage(t, 60.0)], NOW + 2 * HOUR_MS).unwrap();
        assert!(histories(&db).unwrap().is_empty());
    }
}
