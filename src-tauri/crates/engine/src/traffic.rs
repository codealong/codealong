//! How fast this machine is receiving and sending, for the heartbeat's card (pulse.rs): what its
//! Wi-Fi and Ethernet have counted (`os::system::traffic`, a system call or two), as a rate over the
//! last ten seconds.
//!
//! It's read as a window asks for the heartbeat, every couple of seconds while the window is shown,
//! and not at all otherwise. It isn't part of the machine's load (load.rs): a rate moves at every
//! reading, which would have the board change and go out to every window and machine each time, and
//! nothing says how fast the connection could go, so there's no telling a busy one from a full one.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::os::system::{self, Traffic};

/// How far back a rate looks: long enough for a download that comes in bursts to have one rate,
/// short enough to be what's going on now.
const WINDOW_MS: i64 = 10_000;
/// Two windows asking at once share a reading: over a few milliseconds, one packet is a flood.
const APART_MS: i64 = 1_000;

/// What the machine receives and sends, in bytes a second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PulseNetwork"))]
#[serde(rename_all = "camelCase")]
pub struct Network {
    pub received: u64,
    pub sent: u64,
}

/// What came and went between two readings.
struct Step {
    /// When it ended, and how long it was.
    at: i64,
    ms: i64,
    /// None when a counter went down: macOS's start again every 4 GB, and any does with its
    /// interface. What it counted in between isn't known, so the step is left out of the rate.
    received: Option<u64>,
    sent: Option<u64>,
}

#[derive(Default)]
struct Rates {
    last: Option<(i64, Vec<Traffic>)>,
    steps: VecDeque<Step>,
    now: Option<Network>,
}

static RATES: Mutex<Rates> = Mutex::new(Rates { last: None, steps: VecDeque::new(), now: None });

/// How fast the machine is receiving and sending; None on the first ask in a while, with nothing to
/// go by yet, and where the OS doesn't say.
pub fn now(now: i64) -> Option<Network> {
    RATES.lock().unwrap_or_else(|e| e.into_inner()).on_ask(now, system::traffic)
}

impl Rates {
    fn on_ask(&mut self, now: i64, read: impl FnOnce() -> Option<Vec<Traffic>>) -> Option<Network> {
        if self.last.as_ref().is_some_and(|(at, _)| (0..APART_MS).contains(&(now - at))) {
            return self.now;
        }
        let Some(counts) = read() else {
            *self = Rates::default();
            return None;
        };
        match &self.last {
            Some((at, before)) if (1..=WINDOW_MS).contains(&(now - at)) => {
                let (received, sent) = (counted(before, &counts, |t| t.received), counted(before, &counts, |t| t.sent));
                self.steps.push_back(Step { at: now, ms: now - at, received, sent });
            }
            // The first reading, the first in a while, or a clock that went back.
            _ => self.steps.clear(),
        }
        self.last = Some((now, counts));
        self.steps.retain(|s| s.at > now - WINDOW_MS);
        self.now = rate(&self.steps, |s| s.received).zip(rate(&self.steps, |s| s.sent)).map(|(received, sent)| Network { received, sent });
        self.now
    }
}

/// How much further `of` counted on every interface between two readings; None when one of them went
/// down. One that has just appeared counts from the next reading on.
fn counted(before: &[Traffic], after: &[Traffic], of: impl Fn(&Traffic) -> u64) -> Option<u64> {
    after.iter().filter_map(|a| before.iter().find(|b| b.name == a.name).map(|b| of(a).checked_sub(of(b)))).sum()
}

/// Bytes a second over the steps that were counted; None when none was.
fn rate(steps: &VecDeque<Step>, of: impl Fn(&Step) -> Option<u64>) -> Option<u64> {
    let (bytes, ms) = steps.iter().filter_map(|s| of(s).map(|b| (b, s.ms))).fold((0, 0), |(bytes, ms), (b, m)| (bytes + b, ms + m));
    (ms > 0).then(|| (bytes as f64 * 1_000.0 / ms as f64).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_790_000_000_000;

    fn on(name: &str, received: u64, sent: u64) -> Traffic {
        Traffic { name: name.into(), received, sent }
    }

    /// What the last of `readings` answers, each some ms after NOW with what Wi-Fi had counted.
    fn after(readings: &[(i64, u64, u64)]) -> Option<Network> {
        let mut rates = Rates::default();
        readings.iter().map(|&(ms, received, sent)| rates.on_ask(NOW + ms, || Some(vec![on("en0", received, sent)]))).last().flatten()
    }

    fn at(received: u64, sent: u64) -> Option<Network> {
        Some(Network { received, sent })
    }

    #[test]
    fn a_rate_is_what_was_counted_over_the_last_ten_seconds() {
        assert_eq!(after(&[(0, 5_000_000, 1_000)]), None, "one reading is no rate");
        assert_eq!(after(&[(0, 5_000_000, 1_000), (2_000, 5_000_000, 1_000)]), at(0, 0));
        assert_eq!(after(&[(0, 5_000_000, 1_000), (2_000, 13_000_000, 5_000)]), at(4_000_000, 2_000));
        // A burst counts for ten seconds, and then no more.
        let burst: Vec<(i64, u64, u64)> = (0..=6).map(|i| (i * 2_000, if i == 0 { 0 } else { 20_000_000 }, 0)).collect();
        assert_eq!(after(&burst[..6]), at(2_000_000, 0));
        assert_eq!(after(&burst), at(0, 0));
    }

    /// macOS's counters start again every 4 GB: taken as they are, that's 4 GB less, or a flood.
    #[test]
    fn a_counter_that_starts_again_is_left_out_of_the_rate() {
        let full = u32::MAX as u64;
        assert_eq!(after(&[(0, full - 6_000_000, 0), (2_000, full - 2_000_000, 2_000), (4_000, 2_000_000, 4_000)]), at(2_000_000, 1_000));
        assert_eq!(after(&[(0, full, 0), (2_000, 1_000, 2_000)]), None, "nothing else to go by yet");
        assert_eq!(after(&[(0, full, 0), (2_000, 1_000, 2_000), (4_000, 9_000, 4_000)]), at(4_000, 1_000));
    }

    #[test]
    fn it_starts_again_after_a_while_unasked_or_a_clock_gone_back() {
        assert_eq!(after(&[(0, 0, 0), (2_000, 8_000, 0), (60_000, 9_000_000, 0)]), None);
        assert_eq!(after(&[(0, 0, 0), (2_000, 8_000, 0), (-60_000, 9_000, 0)]), None);
        assert_eq!(after(&[(0, 0, 0), (60_000, 9_000_000, 0), (62_000, 9_002_000, 0)]), at(1_000, 0));
    }

    #[test]
    fn two_windows_asking_at_once_share_a_reading() {
        let mut rates = Rates::default();
        rates.on_ask(NOW, || Some(vec![on("en0", 0, 0)]));
        let first = rates.on_ask(NOW + 2_000, || Some(vec![on("en0", 2_000, 0)]));
        assert_eq!(first, at(1_000, 0));
        assert_eq!(rates.on_ask(NOW + 2_005, || panic!("read again at once")), first);
    }

    #[test]
    fn interfaces_are_added_up_and_one_that_appears_counts_from_then_on() {
        let mut rates = Rates::default();
        rates.on_ask(NOW, || Some(vec![on("en0", 1_000, 0)]));
        // A dock's Ethernet, with what it had counted before the first reading of it.
        assert_eq!(rates.on_ask(NOW + 2_000, || Some(vec![on("en0", 3_000, 0), on("en7", 50_000_000, 0)])), at(1_000, 0));
        assert_eq!(rates.on_ask(NOW + 4_000, || Some(vec![on("en0", 5_000, 0), on("en7", 50_008_000, 0)])), at(3_000, 0));
        // Unplugged again.
        assert_eq!(rates.on_ask(NOW + 6_000, || Some(vec![on("en0", 7_000, 0)])), at(2_333, 0));
        assert_eq!(rates.on_ask(NOW + 8_000, || None), None, "the OS stopped saying");
    }
}
