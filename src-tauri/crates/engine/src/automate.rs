//! Shared state-machine primitives for background automations (`nudges`, `helpers`, `reconnect`,
//! `rerequest`, `agentdone`, `outbox`, `serve`).
//!
//! Pure rules (`RetryBackoff`, `WakeTimer`, `CopyTracker`, `in_turn`) take explicit timestamps so
//! every consumer can test them on made-up clocks; `spawn_wake_loop` wraps `throttle::background`
//! for automations that schedule a follow-up look even when no new board arrives.

use std::collections::HashMap;
use std::time::Duration;

use crate::model::{Session, Status};

/// How long news for a session resumed as a copy (Claude Code background jobs) follows the copy
/// while the board and origin records catch up.
pub const COPY_MS: i64 = 10 * 60_000;

/// Exponential retry backoff for background automation deliveries.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RetryBackoff {
    /// Consecutive failed attempts.
    pub failures: u32,
    /// Earliest timestamp (ms) when the next attempt may run; `0` means immediately.
    pub next_at: i64,
}

impl RetryBackoff {
    /// Exponential delay in ms for `failures` (>= 1): `base_ms * 2^(failures - 1)`, clamped to
    /// `2^10` and optionally capped at `max_ms`.
    pub fn delay_ms(failures: u32, base_ms: i64, max_ms: Option<i64>) -> i64 {
        let shifted = base_ms << failures.saturating_sub(1).min(10);
        match max_ms {
            Some(cap) => shifted.min(cap),
            None => shifted,
        }
    }

    /// True while a retry backoff window is still active at `now`.
    pub fn is_waiting(&self, now: i64) -> bool {
        now < self.next_at
    }

    /// True when the next attempt will be the final allowed try (`max_tries`).
    pub fn is_last(&self, max_tries: u32) -> bool {
        self.failures + 1 >= max_tries
    }

    /// Records a failed attempt at `now` (ms). When another try remains (`failures + 1 < max_tries`),
    /// increments `failures`, schedules `next_at` with exponential backoff, and returns `true`.
    /// When retries are exhausted, returns `false` without mutating `next_at` (callers may reset
    /// or mark the item done).
    pub fn fail(&mut self, now: i64, base_ms: i64, max_ms: Option<i64>, max_tries: u32) -> bool {
        if self.failures + 1 >= max_tries {
            return false;
        }
        self.failures += 1;
        self.next_at = now + Self::delay_ms(self.failures, base_ms, max_ms);
        true
    }

    /// Schedules a flat delay without counting a failure (e.g. while an API is offline).
    pub fn delay(&mut self, now: i64, wait_ms: i64) {
        self.next_at = now + wait_ms;
    }

    /// Clears failure count and backoff timer after success or abandonment.
    pub fn reset(&mut self) {
        self.failures = 0;
        self.next_at = 0;
    }
}

/// Deduplicated follow-up wake timer for an automation that holds work across a quiet or gather
/// window even when no new board arrives (`nudges::Nudger`, `helpers::Reporter`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WakeTimer {
    look_again: Option<i64>,
    woken_for: Option<i64>,
    rev: u64,
}

impl WakeTimer {
    /// Notes the latest board revision observed so a stale wake never overtakes a newer board.
    pub fn observe(&mut self, rev: u64) {
        self.rev = self.rev.max(rev);
    }

    /// Sets (or clears) the earliest timestamp when the automation needs another look.
    pub fn schedule(&mut self, at: Option<i64>) {
        self.look_again = at;
    }

    /// Ensures a follow-up look is scheduled no later than `at`, preserving any earlier deadline.
    pub fn schedule_at(&mut self, at: i64) {
        self.look_again = Some(self.look_again.map_or(at, |w| w.min(at)));
    }

    /// Returns a timestamp to wake at if one is needed and no wake is already scheduled for that
    /// time or earlier.
    pub fn take_wake(&mut self) -> Option<i64> {
        let at = self.look_again?;
        if self.woken_for.is_some_and(|w| w <= at) {
            return None;
        }
        self.woken_for = Some(at);
        Some(at)
    }

    /// Marks the wake scheduled for `at` as fired. Returns `true` when `board_rev` is at least as
    /// new as the last observed revision (so the caller should run `due`).
    pub fn on_woke(&mut self, at: i64, board_rev: u64) -> bool {
        if self.woken_for == Some(at) {
            self.woken_for = None;
        }
        board_rev >= self.rev
    }
}

/// Tracks sessions resumed as a copy (`from -> copy`) for `COPY_MS` so queued notifications and
/// completions follow the copy while the board catches up (`nudges`, `helpers`).
#[derive(Debug, Default, Clone)]
pub struct CopyTracker {
    copies: HashMap<String, (String, i64)>,
}

impl CopyTracker {
    /// Drops entries older than `COPY_MS`.
    pub fn prune(&mut self, now: i64) {
        self.copies.retain(|_, (_, at)| now - *at < COPY_MS);
    }

    /// Records that `from` went on as `copy` at `now` (ms). Ignores self-mappings.
    pub fn record(&mut self, from: &str, copy: &str, now: i64) {
        if from != copy {
            self.copies.insert(from.to_string(), (copy.to_string(), now));
        }
    }

    /// The copy `from` went on as, if recorded.
    pub fn get(&self, from: &str) -> Option<&str> {
        self.copies.get(from).map(|(copy, _)| copy.as_str())
    }

    /// The copy `key` went on as, or `key` itself when no copy is recorded.
    pub fn follow<'a>(&'a self, key: &'a str) -> &'a str {
        self.get(key).unwrap_or(key)
    }

    /// True if `key` is the target copy of any tracked handover.
    pub fn has_copy(&self, key: &str) -> bool {
        self.copies.values().any(|(copy, _)| copy == key)
    }

    /// Iterates `(from, (copy, at))` entries for combining with external move chains.
    pub fn iter(&self) -> impl Iterator<Item = (&str, (&str, i64))> {
        self.copies.iter().map(|(from, (copy, at))| (from.as_str(), (copy.as_str(), *at)))
    }
}

/// Whether `s` is actively in a turn: working, or waiting on you to allow a tool call rather than
/// sitting at its prompt (`rerequest`, `agentdone`).
pub fn in_turn(s: &Session) -> bool {
    s.status == Status::Working || (s.status == Status::Needs && !s.asks)
}

/// Runs a fire-and-forget automation worker on a named thread via `throttle::background`, logging
/// if the thread couldn't start or panicked.
pub fn spawn_worker(name: &'static str, work: impl FnOnce() + Send + 'static) {
    crate::throttle::background(name, work, move |went| {
        if went.is_none() {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "codealong: {name} stopped unexpectedly");
        }
    });
}

/// Runs a named background wake loop through `throttle::background`: sleeps until `first_at`,
/// invokes `on_wake(at)`, and repeats while it returns a next wake timestamp.
pub fn spawn_wake_loop(name: &'static str, mut at: i64, mut on_wake: impl FnMut(i64) -> Option<i64> + Send + 'static) {
    spawn_worker(name, move || loop {
        std::thread::sleep(Duration::from_millis((at - crate::util::now_ms()).max(0) as u64));
        let Some(next) = on_wake(at) else { return };
        at = next;
    });
}

/// A board-driven background automation managed by `Supervisor` (`serve.rs`).
pub trait Automation: Send {
    fn name(&self) -> &'static str;
    /// Runs for a published board. Returning `Err(why)` surfaces an internal fault (such as a
    /// poisoned state mutex) as a dedicated automation notice (`automation-<name>`) rather than
    /// silently no-oping or sharing a `Trouble` channel with worker delivery errors.
    fn on_board(&mut self, engine: &crate::engine::Handle, board: &crate::model::Board) -> Result<(), String>;
}

struct Entry {
    automation: Box<dyn Automation>,
    /// The last panic/fault message surfaced via `engine.automation_fault(name, Some(...))`, kept
    /// so persistent faults stay visible on the board without triggering a publish loop and clear
    /// once this automation succeeds again.
    fault: Option<String>,
}

/// Owns board-driven automations and dispatches each published board to every registered
/// automation with panic isolation (`catch_unwind`), so a fault in one automation cannot break
/// the publish callback or starve subsequent automations, while still surfacing panics and
/// poisoned-state outages as dedicated per-automation board notices (`Handle::automation_fault`).
#[derive(Default)]
pub struct Supervisor {
    automations: Vec<Entry>,
}

impl Supervisor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, automation: impl Automation + 'static) {
        self.automations.push(Entry { automation: Box::new(automation), fault: None });
    }

    #[cfg(test)]
    pub fn names(&self) -> Vec<&'static str> {
        self.automations.iter().map(|e| e.automation.name()).collect()
    }

    pub fn on_board(&mut self, engine: &crate::engine::Handle, board: &crate::model::Board) {
        self.on_board_with_log(engine, board, &mut std::io::stderr());
    }

    /// Dispatches `board` to each automation, writing fault/panic diagnostics through a fallible
    /// `log` sink (never `eprintln!`) so a broken stderr pipe cannot panic while the caller holds
    /// the supervisor mutex.
    fn on_board_with_log(&mut self, engine: &crate::engine::Handle, board: &crate::model::Board, log: &mut impl std::io::Write) {
        for idx in 0..self.automations.len() {
            let name = self.automations[idx].automation.name();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.automations[idx].automation.on_board(engine, board)
            }));
            match outcome {
                Ok(Ok(())) => {
                    if self.automations[idx].fault.take().is_some() {
                        engine.automation_fault(name, None);
                    }
                }
                Ok(Err(why)) => {
                    if self.automations[idx].fault.is_none() {
                        let _ = writeln!(log, "Automation '{name}' faulted: {why}");
                    }
                    let reported = self.automations[idx].fault.get_or_insert(why).clone();
                    engine.automation_fault(name, Some(reported));
                }
                Err(panic) => {
                    let words = crate::carryon::panic_words(panic.as_ref());
                    let _ = writeln!(log, "Automation '{name}' panicked: {words}");
                    let why = format!("The {name} automation stopped unexpectedly ({words}).");
                    self.automations[idx].fault = Some(why.clone());
                    engine.automation_fault(name, Some(why));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_backoff_doubles_caps_and_stops_at_max_tries() {
        let mut r = RetryBackoff::default();
        assert!(!r.is_waiting(1_000));
        assert!(!r.is_last(4));

        assert!(r.fail(1_000, 30_000, Some(90_000), 4));
        assert_eq!((r.failures, r.next_at), (1, 31_000));
        assert!(r.is_waiting(30_999));
        assert!(!r.is_waiting(31_000));

        assert!(r.fail(31_000, 30_000, Some(90_000), 4));
        assert_eq!((r.failures, r.next_at), (2, 91_000));

        assert!(r.fail(91_000, 30_000, Some(90_000), 4));
        assert_eq!((r.failures, r.next_at), (3, 181_000));
        assert!(r.is_last(4));

        // 4th failure exhausts max_tries=4 and returns false.
        assert!(!r.fail(181_000, 30_000, Some(90_000), 4));
        r.reset();
        assert_eq!((r.failures, r.next_at), (0, 0));

        // Flat delay doesn't bump failures.
        r.delay(5_000, 30_000);
        assert_eq!((r.failures, r.next_at), (0, 35_000));
    }

    #[test]
    fn wake_timer_deduplicates_wakes_and_rejects_stale_board_revisions() {
        let mut w = WakeTimer::default();
        assert_eq!(w.take_wake(), None);
        w.observe(10);
        w.schedule(Some(5_000));
        assert_eq!(w.take_wake(), Some(5_000));
        // Asking again for the same or later time does not spawn a second wake.
        assert_eq!(w.take_wake(), None);
        w.schedule(Some(6_000));
        assert_eq!(w.take_wake(), None);
        // An earlier time supersedes the pending wake.
        w.schedule(Some(4_000));
        assert_eq!(w.take_wake(), Some(4_000));
        // Stale board revision is ignored; matching or newer revision runs.
        assert!(!w.on_woke(4_000, 9));
        w.schedule(Some(7_000));
        assert_eq!(w.take_wake(), Some(7_000));
        assert!(w.on_woke(7_000, 10));
    }

    #[test]
    fn copy_tracker_follows_and_prunes_after_window() {
        let mut c = CopyTracker::default();
        c.record("a", "a", 1_000);
        assert_eq!(c.get("a"), None);
        c.record("a", "b", 1_000);
        assert_eq!(c.follow("a"), "b");
        assert_eq!(c.follow("other"), "other");
        assert!(c.has_copy("b"));
        assert!(!c.has_copy("a"));
        c.prune(1_000 + COPY_MS - 1);
        assert_eq!(c.get("a"), Some("b"));
        c.prune(1_000 + COPY_MS);
        assert_eq!(c.get("a"), None);
    }

    #[test]
    fn in_turn_distinguishes_active_turns_from_prompts_and_idle() {
        let make = |status, asks| Session { status, asks, ..crate::fixtures::session("s") };
        assert!(in_turn(&make(Status::Working, false)));
        assert!(in_turn(&make(Status::Needs, false)));
        assert!(!in_turn(&make(Status::Needs, true)));
        assert!(!in_turn(&make(Status::Idle, false)));
        assert!(!in_turn(&make(Status::Unread, false)));
    }

    #[test]
    fn supervisor_isolates_panics_surfaces_notice_and_clears_on_recovery() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};

        struct Recording {
            name: &'static str,
            panic: Arc<AtomicBool>,
            log: Arc<Mutex<Vec<(&'static str, u64)>>>,
        }
        impl Automation for Recording {
            fn name(&self) -> &'static str {
                self.name
            }
            fn on_board(&mut self, _engine: &crate::engine::Handle, board: &crate::model::Board) -> Result<(), String> {
                self.log.lock().unwrap().push((self.name, board.rev));
                if self.panic.load(Ordering::SeqCst) {
                    panic!("simulated fault");
                }
                Ok(())
            }
        }

        let log = Arc::new(Mutex::new(Vec::new()));
        let fail_flag = Arc::new(AtomicBool::new(true));
        let mut sup = Supervisor::new();
        sup.add(Recording { name: "first", panic: Arc::new(AtomicBool::new(false)), log: Arc::clone(&log) });
        sup.add(Recording { name: "faulty", panic: Arc::clone(&fail_flag), log: Arc::clone(&log) });
        sup.add(Recording { name: "third", panic: Arc::new(AtomicBool::new(false)), log: Arc::clone(&log) });

        let (handle, mut next_board) = crate::engine::Handle::for_tests_engine();
        let board = crate::model::Board { rev: 42, ..Default::default() };
        sup.on_board(&handle, &board);

        assert_eq!(*log.lock().unwrap(), vec![("first", 42), ("faulty", 42), ("third", 42)]);
        let b1 = next_board();
        let notice = b1.notices.iter().find(|n| n.key == "automation-faulty").expect("panic surfaced as dedicated automation notice");
        assert!(notice.text.contains("faulty") && notice.text.contains("simulated fault"), "{}", notice.text);

        // Once the automation recovers on the next board, its panic notice clears.
        fail_flag.store(false, Ordering::SeqCst);
        sup.on_board(&handle, &crate::model::Board { rev: 43, ..Default::default() });
        let b2 = next_board();
        assert!(!b2.notices.iter().any(|n| n.key == "automation-faulty"), "{:?}", b2.notices);
    }

    #[test]
    fn supervisor_keeps_notice_when_panic_poisons_automation_mutex() {
        use std::sync::{Arc, Mutex};

        struct SharedState(Arc<Mutex<u32>>);
        impl Automation for SharedState {
            fn name(&self) -> &'static str {
                "shared"
            }
            fn on_board(&mut self, _engine: &crate::engine::Handle, _board: &crate::model::Board) -> Result<(), String> {
                let mut g = self.0.lock().map_err(|_| "shared state mutex poisoned".to_string())?;
                *g += 1;
                panic!("corrupted mid-update");
            }
        }

        let state = Arc::new(Mutex::new(0));
        let mut sup = Supervisor::new();
        sup.add(SharedState(Arc::clone(&state)));

        let (handle, mut next_board) = crate::engine::Handle::for_tests_engine();
        let board = crate::model::Board { rev: 1, ..Default::default() };
        sup.on_board(&handle, &board);
        assert!(state.is_poisoned());
        let b1 = next_board();
        let n1 = b1.notices.iter().find(|n| n.key == "automation-shared").expect("panic notice on first board");
        assert!(n1.text.contains("corrupted mid-update"), "{}", n1.text);

        // Second board hits the poisoned mutex and preserves the board notice instead of clearing it.
        sup.on_board(&handle, &crate::model::Board { rev: 2, ..Default::default() });
        let b2 = next_board();
        assert!(b2.notices.iter().any(|n| n.key == "automation-shared"), "notice must remain while mutex is poisoned");
    }

    #[test]
    fn supervisor_recovery_preserves_worker_delivery_failure_notice() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        struct FlakyHelpers(Arc<AtomicBool>);
        impl Automation for FlakyHelpers {
            fn name(&self) -> &'static str {
                "helpers"
            }
            fn on_board(&mut self, _engine: &crate::engine::Handle, _board: &crate::model::Board) -> Result<(), String> {
                if self.0.load(Ordering::SeqCst) {
                    panic!("transient helpers panic");
                }
                Ok(())
            }
        }

        let should_panic = Arc::new(AtomicBool::new(true));
        let mut sup = Supervisor::new();
        sup.add(FlakyHelpers(Arc::clone(&should_panic)));
        let (handle, mut next_board) = crate::engine::Handle::for_tests_engine();

        // 1. Supervisor catches a panic in `helpers` and surfaces `automation-helpers`.
        sup.on_board(&handle, &crate::model::Board { rev: 1, ..Default::default() });
        let b1 = next_board();
        assert!(b1.notices.iter().any(|n| n.key == "automation-helpers"), "{:?}", b1.notices);

        // 2. A background worker reports an operational delivery failure on `Trouble::Helpers`.
        handle.went(crate::engine::Trouble::Helpers, Err("Couldn't deliver helper update.".into()));
        let b2 = next_board();
        assert!(b2.notices.iter().any(|n| n.key == "automation-helpers"), "{:?}", b2.notices);
        assert!(b2.notices.iter().any(|n| n.key == "helpers" && n.text.contains("helper update")), "{:?}", b2.notices);

        // 3. `helpers` recovers on the next board: only `automation-helpers` clears while the
        //    operational `Trouble::Helpers` delivery notice remains visible.
        should_panic.store(false, Ordering::SeqCst);
        sup.on_board(&handle, &crate::model::Board { rev: 2, ..Default::default() });
        let b3 = next_board();
        assert!(!b3.notices.iter().any(|n| n.key == "automation-helpers"), "{:?}", b3.notices);
        assert!(b3.notices.iter().any(|n| n.key == "helpers" && n.text.contains("helper update")), "worker failure notice must survive supervisor recovery: {:?}", b3.notices);
    }

    #[test]
    fn supervisor_survives_broken_log_writer_on_panic_and_fault() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};

        struct BrokenPipe(Arc<AtomicUsize>);
        impl std::io::Write for BrokenPipe {
            fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "stderr closed"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "stderr closed"))
            }
        }

        struct Panicker;
        impl Automation for Panicker {
            fn name(&self) -> &'static str { "panicker" }
            fn on_board(&mut self, _: &crate::engine::Handle, _: &crate::model::Board) -> Result<(), String> {
                panic!("boom")
            }
        }
        struct Faulter;
        impl Automation for Faulter {
            fn name(&self) -> &'static str { "faulter" }
            fn on_board(&mut self, _: &crate::engine::Handle, _: &crate::model::Board) -> Result<(), String> {
                Err("state poisoned".into())
            }
        }
        struct Counter(Arc<AtomicUsize>);
        impl Automation for Counter {
            fn name(&self) -> &'static str { "counter" }
            fn on_board(&mut self, _: &crate::engine::Handle, _: &crate::model::Board) -> Result<(), String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        }

        let runs = Arc::new(AtomicUsize::new(0));
        let mut sup = Supervisor::new();
        sup.add(Panicker);
        sup.add(Faulter);
        sup.add(Counter(Arc::clone(&runs)));
        let supervisor = Mutex::new(sup);
        let (handle, mut next_board) = crate::engine::Handle::for_tests_engine();

        let writes = Arc::new(AtomicUsize::new(0));
        let mut sink = BrokenPipe(Arc::clone(&writes));
        // Dispatch twice while stderr fails with BrokenPipe: the mutex must stay unpoisoned and
        // the healthy trailing automation must still run on every board.
        for rev in [1, 2] {
            supervisor.lock().unwrap().on_board_with_log(&handle, &crate::model::Board { rev, ..Default::default() }, &mut sink);
        }
        assert!(!supervisor.is_poisoned(), "broken log writer must never poison supervisor mutex");
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        // rev 1 logs panicker + initial fault (2 writes); rev 2 logs panicker only while the same
        // fault stays deduplicated (1 write).
        assert_eq!(writes.load(Ordering::SeqCst), 3, "broken log sink must be exercised on every logged failure");
        let b = next_board();
        assert!(b.notices.iter().any(|n| n.key == "automation-panicker"));
        assert!(b.notices.iter().any(|n| n.key == "automation-faulter"));
    }
}
