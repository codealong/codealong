//! When git runs, and when its results reach the board. Git is the engine's biggest cost and
//! starts during load by construction: agents editing files is what asks for it. So runs in
//! one worktree are spaced out and coalesced, and results alone republish the board in
//! batches, not once per worktree. Pure, so the rules can be tested with made-up clocks.
//!
//! Also how work is sent to the background so that whoever waits on it always hears it's over
//! (`background`), and when an automation that runs there tries again (`RetryBackoff`) and looks
//! again with no new board (`WakeTimer`), the engine's automate.rs re-exporting them.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::time::{Duration, Instant};

/// The least time between two git runs in the same worktree.
pub const GIT_SPACING: Duration = Duration::from_secs(2);
/// Git results alone republish the board this often. A burst of them (launch, a fetch that
/// moves every branch) becomes a few pushes instead of one per worktree.
pub const GIT_PUBLISH_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// Start it now; it's marked running.
    Run,
    /// Held until spacing allows; `due` hands it out then.
    Later,
    /// One is running; it runs again when that one finishes.
    Running,
}

/// Which worktrees git is running in, which are held, and when each last finished.
pub struct GitQueue<K> {
    running: HashSet<K>,
    again: HashSet<K>,
    waiting: HashMap<K, Instant>,
    last: HashMap<K, Instant>,
}

impl<K> Default for GitQueue<K> {
    fn default() -> Self {
        GitQueue { running: HashSet::new(), again: HashSet::new(), waiting: HashMap::new(), last: HashMap::new() }
    }
}

impl<K: Eq + Hash + Clone> GitQueue<K> {
    pub fn request(&mut self, key: K, now: Instant) -> Verdict {
        if self.running.contains(&key) {
            self.again.insert(key);
            return Verdict::Running;
        }
        if let Some(last) = self.last.get(&key) {
            if now.duration_since(*last) < GIT_SPACING {
                self.waiting.entry(key).or_insert(*last + GIT_SPACING);
                return Verdict::Later;
            }
        }
        self.waiting.remove(&key);
        self.running.insert(key);
        Verdict::Run
    }

    /// A run finished. True when changes came in meanwhile, so it should be requested again.
    pub fn done(&mut self, key: &K, now: Instant) -> bool {
        self.running.remove(key);
        self.last.insert(key.clone(), now);
        self.again.remove(key)
    }

    /// Held runs whose time has come, now marked running.
    pub fn due(&mut self, now: Instant) -> Vec<K> {
        let due: Vec<K> = self.waiting.iter().filter(|(_, at)| **at <= now).map(|(k, _)| k.clone()).collect();
        for k in &due {
            self.waiting.remove(k);
            self.running.insert(k.clone());
        }
        due
    }

    /// When the earliest held run is due, for the loop's wait.
    pub fn next_due(&self) -> Option<Instant> {
        self.waiting.values().min().copied()
    }

    pub fn running(&self) -> usize {
        self.running.len()
    }

    pub fn is_running(&self, key: &K) -> bool {
        self.running.contains(key)
    }
}

/// A lane the watcher brought a change in this lately is busy when it drops events.
pub const BUSY_FOR: Duration = Duration::from_secs(2 * 60);
/// How often events the watcher dropped run git in a lane: at once and at most every 30 s in a
/// busy one, whose own events are the ones likely lost; 10 min after the first unserviced drop in
/// a quiet one, where a drop has never yet meant a change; and an hour after it in an idle one,
/// where no agent has been for that long either (asked 2027-01-01: an hour-old status is fine
/// there).
pub const DROPPED_BUSY_EVERY: Duration = Duration::from_secs(30);
pub const DROPPED_QUIET_EVERY: Duration = Duration::from_secs(10 * 60);
pub const DROPPED_IDLE_EVERY: Duration = Duration::from_secs(60 * 60);

/// What git events the file watcher dropped call for. When builds write tens of thousands of
/// files at once, macOS's queue for the watcher overflows, and FSEvents says so for every folder
/// the stream watches, not only the one that overflowed. Taken as a change in each, that ran git
/// in every worktree on the Mac every few seconds for as long as a build wrote: 12,600 of 23,000
/// runs in 17 hours, in repos nobody had touched in months (perf.log, 2026-10-28).
///
/// Busy lanes (changed within `BUSY_FOR`) run git at once and at most every `DROPPED_BUSY_EVERY`,
/// with any held drop owed when that time is up. Quiet lanes never run git on the spot when a
/// drop arrives: the first unserviced drop owes a run `DROPPED_QUIET_EVERY` later, and further
/// drops before that run share it. Overflows arrive in multi-wave episodes minutes apart (not
/// only short bursts) and right after restarts, so sweeping quiet worktrees on the first drop
/// made nearly every episode sweep twice: waiting `DROPPED_QUIET_EVERY` from the first
/// unserviced drop keeps every drop followed by a git run starting after it within 10 minutes
/// while costing one sweep per 10-minute window instead of two.
///
/// Most lanes are idle, though, worktrees whose work is over, and a Mac that builds all day drops
/// events all day: in two weeks 40% of 221,549 git runs were those sweeps (2027-01-01). So an idle
/// lane waits `DROPPED_IDLE_EVERY`, and less once it isn't idle any more. Whoever holds the lanes
/// says which are; one the watcher brought a change in within that time isn't. A git run for
/// any other reason looks at all that was dropped before it, and nothing is owed for that
/// (`on_run`).
pub struct Drops<K> {
    /// When the watcher last brought a change in each lane.
    changed: HashMap<K, Instant>,
    /// When a drop last ran git in each.
    ran: HashMap<K, Instant>,
    /// Owed runs.
    owed: HashMap<K, Owed>,
}

struct Owed {
    /// The first drop since git last looked there: what git said is known good until then.
    since: Instant,
    /// When the run is due.
    at: Instant,
}

impl<K> Default for Drops<K> {
    fn default() -> Self {
        Drops { changed: HashMap::new(), ran: HashMap::new(), owed: HashMap::new() }
    }
}

impl<K: Eq + Hash + Clone> Drops<K> {
    /// The watcher brought a change in the lane.
    pub fn on_change(&mut self, key: K, now: Instant) {
        self.changed.insert(key, now);
    }

    /// The watcher dropped events where these lanes are: the ones to run git in now. Busy lanes
    /// run immediately if none ran in `DROPPED_BUSY_EVERY` (and otherwise owe a run when that
    /// spacing is up); quiet lanes defer to `DROPPED_QUIET_EVERY` after their first unserviced
    /// drop and those `idle` says are to `DROPPED_IDLE_EVERY`, handed out by `due` (or run now if
    /// an earlier owed run is already due).
    pub fn on_dropped(&mut self, lanes: impl IntoIterator<Item = K>, idle: impl Fn(&K) -> bool, now: Instant) -> Vec<K> {
        let mut run = Vec::new();
        for key in lanes {
            let quiet_for = self.changed.get(&key).map(|t| now.saturating_duration_since(*t));
            if quiet_for.is_some_and(|d| d < BUSY_FOR) {
                match self.ran.get(&key) {
                    Some(last) if now.saturating_duration_since(*last) < DROPPED_BUSY_EVERY => {
                        let at = *last + DROPPED_BUSY_EVERY;
                        let owed = self.owed.entry(key).or_insert(Owed { since: now, at });
                        owed.at = owed.at.min(at);
                    }
                    _ => {
                        self.owed.remove(&key);
                        self.ran.insert(key.clone(), now);
                        run.push(key);
                    }
                }
                continue;
            }
            let wait = if quiet_for.is_none_or(|d| d >= DROPPED_IDLE_EVERY) && idle(&key) { DROPPED_IDLE_EVERY } else { DROPPED_QUIET_EVERY };
            let owed = self.owed.entry(key.clone()).or_insert(Owed { since: now, at: now + wait });
            // One that was idle when it was owed, and isn't now, waits no longer than a quiet one.
            owed.at = owed.at.min(owed.since + wait);
            if owed.at <= now {
                self.owed.remove(&key);
                self.ran.insert(key.clone(), now);
                run.push(key);
            }
        }
        run
    }

    /// What's known of an idle lane was known good `ago`, by the server before this one: git runs
    /// there as if events had been dropped since then.
    pub fn known_good(&mut self, key: K, ago: Duration, now: Instant) {
        self.owed.insert(key, Owed { since: now.checked_sub(ago).unwrap_or(now), at: now + DROPPED_IDLE_EVERY.saturating_sub(ago) });
    }

    /// When what git said of the lane stopped being known good: its first unserviced drop, and
    /// none when nothing was dropped since git ran.
    pub fn doubted_since(&self, key: &K) -> Option<Instant> {
        self.owed.get(key).map(|o| o.since)
    }

    /// Git is about to run in the lane, whatever for: it will see what was dropped before now.
    pub fn on_run(&mut self, key: &K) {
        self.owed.remove(key);
    }

    /// Owed runs whose time has come.
    pub fn due(&mut self, now: Instant) -> Vec<K> {
        let due: Vec<K> = self.owed.iter().filter(|(_, o)| o.at <= now).map(|(k, _)| k.clone()).collect();
        for k in &due {
            self.owed.remove(k);
            self.ran.insert(k.clone(), now);
        }
        due
    }

    /// When the earliest owed run is due, for the loop's wait.
    pub fn next_due(&self) -> Option<Instant> {
        self.owed.values().map(|o| o.at).min()
    }

    /// Forgets the lanes `keep` doesn't, which are gone.
    pub fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.changed.retain(|k, _| keep(k));
        self.ran.retain(|k, _| keep(k));
        self.owed.retain(|k, _| keep(k));
    }
}

/// Whether to publish now. Changes to what the board shows go out after `publish_every`; git
/// results alone wait `GIT_PUBLISH_EVERY`. The first publish goes at once either way.
pub fn publish_now(dirty: bool, dirty_git: bool, since_last: Option<Duration>, publish_every: Duration) -> bool {
    match since_last {
        None => dirty || dirty_git,
        Some(d) => (dirty && d >= publish_every) || (dirty_git && d >= GIT_PUBLISH_EVERY),
    }
}

/// Runs `work` on a thread of its own, named `name`, and hands what it returned to `ended`
/// once it's over, however that comes: None when the work panicked, and when its thread
/// couldn't be started. Whoever marks work as on its way takes the mark off in `ended` (by a
/// message to itself, usually). A mark that only the work's own last message took off would
/// stay for good after a panic, and what waits on it would never run again. `ended` runs on
/// the work's thread, or on the caller's when that thread never started.
pub fn background<T: Send + 'static>(name: &str, work: impl FnOnce() -> T + Send + 'static, ended: impl FnOnce(Option<T>) + Send + 'static) {
    let report = Report { result: None, ended: Some(ended) };
    let spawned = std::thread::Builder::new().name(name.to_string()).spawn(move || {
        let mut report = report;
        report.result = Some(work());
    });
    // A thread that couldn't start drops what it was to run, and the report in it: `ended` has
    // been told already.
    if let Err(e) = spawned {
        eprintln!("Couldn't start {name}: {e}");
    }
}

/// Runs a fire-and-forget automation worker on a named thread via `background`, logging
/// if the thread couldn't start or panicked.
pub fn spawn_worker(name: &'static str, work: impl FnOnce() + Send + 'static) {
    background(name, work, move |went| {
        if went.is_none() {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "codealong: {name} stopped unexpectedly");
        }
    });
}

/// What `background` work came to, said when this is dropped: at the end of the work, as a
/// panic unwinds through it, or with a closure that never ran.
struct Report<T, F: FnOnce(Option<T>)> {
    result: Option<T>,
    ended: Option<F>,
}

impl<T, F: FnOnce(Option<T>)> Drop for Report<T, F> {
    fn drop(&mut self) {
        if let Some(ended) = self.ended.take() {
            ended(self.result.take());
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> Instant {
        Instant::now()
    }

    fn no_idle(_: &&str) -> bool {
        false
    }

    #[test]
    fn a_first_request_runs_and_a_second_waits_for_it() {
        let mut q = GitQueue::default();
        let t = clock();
        assert_eq!(q.request("a", t), Verdict::Run);
        assert!(q.is_running(&"a"));
        assert!(!q.is_running(&"b"));
        assert_eq!(q.request("a", t), Verdict::Running);
        assert_eq!(q.running(), 1);
        assert!(q.done(&"a", t + Duration::from_millis(500)), "changes came while it ran");
        assert!(!q.is_running(&"a"));
        assert_eq!(q.running(), 0);
    }

    #[test]
    fn runs_in_one_worktree_are_spaced_out() {
        let mut q = GitQueue::default();
        let t = clock();
        assert_eq!(q.request("a", t), Verdict::Run);
        assert!(!q.done(&"a", t + Duration::from_secs(1)));
        assert_eq!(q.request("a", t + Duration::from_millis(1500)), Verdict::Later);
        assert_eq!(q.request("a", t + Duration::from_millis(1600)), Verdict::Later, "asking twice holds one run");
        assert_eq!(q.next_due(), Some(t + Duration::from_secs(3)));
        assert!(q.due(t + Duration::from_millis(2900)).is_empty());
        assert_eq!(q.due(t + Duration::from_secs(3)), vec!["a"]);
        assert_eq!(q.request("a", t + Duration::from_secs(3)), Verdict::Running);
        assert_eq!(q.next_due(), None);
    }

    #[test]
    fn a_quiet_worktree_runs_at_once() {
        let mut q = GitQueue::default();
        let t = clock();
        assert_eq!(q.request("a", t), Verdict::Run);
        q.done(&"a", t);
        assert_eq!(q.request("a", t + GIT_SPACING), Verdict::Run);
        assert_eq!(q.request("b", t), Verdict::Run, "other worktrees aren't held by this one");
    }

    #[test]
    fn a_burst_sweeps_quiet_lanes_once() {
        let mut d = Drops::default();
        let t = clock();
        // The first drop of a burst defers quiet lanes instead of sweeping them immediately.
        assert!(d.on_dropped(["a", "b"], no_idle, t).is_empty());
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY));
        for s in 1..10 {
            assert!(d.on_dropped(["a", "b"], no_idle, t + Duration::from_secs(s)).is_empty());
        }
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY), "one run owed, however many drops");
        assert!(d.due(t + DROPPED_QUIET_EVERY - Duration::from_secs(1)).is_empty());
        let mut due = d.due(t + DROPPED_QUIET_EVERY);
        due.sort();
        assert_eq!(due, vec!["a", "b"], "one sweep after the burst ends");
        assert_eq!(d.next_due(), None);
        // A later drop starts a fresh quiet wait from its own time.
        let again = t + DROPPED_QUIET_EVERY + Duration::from_secs(1);
        assert!(d.on_dropped(["a"], no_idle, again).is_empty());
        assert_eq!(d.next_due(), Some(again + DROPPED_QUIET_EVERY));
    }

    #[test]
    fn two_bursts_a_minute_apart_share_one_quiet_sweep() {
        let mut d = Drops::default();
        let t = clock();
        for s in [0, 1, 2, 60, 61, 62] {
            assert!(d.on_dropped(["a"], no_idle, t + Duration::from_secs(s)).is_empty());
        }
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY));
        assert_eq!(d.due(t + DROPPED_QUIET_EVERY), vec!["a"]);
        assert_eq!(d.next_due(), None, "no second sweep owed after both bursts were covered");
        // A burst arriving after that sweep schedules a new one 10 min from itself.
        let later = t + DROPPED_QUIET_EVERY + Duration::from_secs(60);
        assert!(d.on_dropped(["a"], no_idle, later).is_empty());
        assert_eq!(d.next_due(), Some(later + DROPPED_QUIET_EVERY));
        assert_eq!(d.due(later + DROPPED_QUIET_EVERY), vec!["a"]);
    }

    #[test]
    fn a_build_dropping_events_for_an_hour_sweeps_every_ten_minutes() {
        let t = clock();
        let drop_times: Vec<Instant> = (0..=720).map(|i| t + Duration::from_secs(i * 5)).collect();

        // Check both engine order (`on_dropped` then `due`) and reverse (`due` then `on_dropped`).
        for drop_first in [true, false] {
            let mut d = Drops::default();
            let mut sweeps = Vec::new();
            for &now in &drop_times {
                if drop_first {
                    if !d.on_dropped(["a"], no_idle, now).is_empty() {
                        sweeps.push(now);
                    }
                    if !d.due(now).is_empty() {
                        sweeps.push(now);
                    }
                } else {
                    if !d.due(now).is_empty() {
                        sweeps.push(now);
                    }
                    if !d.on_dropped(["a"], no_idle, now).is_empty() {
                        sweeps.push(now);
                    }
                }
            }
            if let Some(at) = d.next_due() {
                assert_eq!(d.due(at), vec!["a"]);
                sweeps.push(at);
            }
            assert_eq!(sweeps.len(), if drop_first { 6 } else { 7 }, "one sweep per 10 min over an hour");
            for &dt in &drop_times {
                let first_after = sweeps.iter().copied().find(|&st| st >= dt).expect("every drop must be followed by a sweep");
                assert!(first_after.duration_since(dt) <= DROPPED_QUIET_EVERY, "drop waited {:?} > 10 min", first_after.duration_since(dt));
            }
        }
    }

    #[test]
    fn a_drop_runs_git_in_a_busy_lane_sooner() {
        let mut d = Drops::default();
        let t = clock();
        d.on_change("busy", t);
        assert_eq!(d.on_dropped(["busy", "quiet"], no_idle, t), vec!["busy"], "busy runs immediately, quiet waits");
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY));
        // A second drop within 30 s owes busy a run at 30 s.
        assert!(d.on_dropped(["busy", "quiet"], no_idle, t + Duration::from_secs(5)).is_empty());
        assert_eq!(d.next_due(), Some(t + DROPPED_BUSY_EVERY));
        assert_eq!(d.due(t + DROPPED_BUSY_EVERY), vec!["busy"]);
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY), "quiet still waits its 10 min");
        // Another drop 30 s after that runs busy immediately again.
        let later = t + DROPPED_BUSY_EVERY * 2;
        assert_eq!(d.on_dropped(["busy", "quiet"], no_idle, later), vec!["busy"]);
        // Once its last change is long gone, busy is quiet too and defers by 10 min.
        let long_after = t + BUSY_FOR + DROPPED_BUSY_EVERY;
        assert!(d.on_dropped(["busy"], no_idle, long_after).is_empty());
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY), "quiet's earlier run is due first");
        assert_eq!(d.due(t + DROPPED_QUIET_EVERY), vec!["quiet"]);
        assert_eq!(d.next_due(), Some(long_after + DROPPED_QUIET_EVERY));
    }

    #[test]
    fn a_lane_turning_busy_while_a_quiet_sweep_is_waited_for_runs_sooner() {
        // Case 1: quiet lane with no recent run turns busy while waiting -> next drop runs at once.
        let mut d = Drops::default();
        let t = clock();
        assert!(d.on_dropped(["a"], no_idle, t).is_empty());
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY));
        d.on_change("a", t + Duration::from_secs(5));
        assert_eq!(d.on_dropped(["a"], no_idle, t + Duration::from_secs(6)), vec!["a"]);
        assert_eq!(d.next_due(), None);

        // Case 2: lane ran while busy < 30 s ago, briefly went quiet and deferred, then turned busy
        // again -> owed deadline is pulled forward to `last + DROPPED_BUSY_EVERY`.
        let mut d = Drops::default();
        d.on_change("b", t);
        let busy_run = t + BUSY_FOR - Duration::from_secs(5);
        assert_eq!(d.on_dropped(["b"], no_idle, busy_run), vec!["b"]);
        let quiet_drop = t + BUSY_FOR;
        assert!(d.on_dropped(["b"], no_idle, quiet_drop).is_empty());
        assert_eq!(d.next_due(), Some(quiet_drop + DROPPED_QUIET_EVERY));
        d.on_change("b", quiet_drop + Duration::from_secs(2));
        assert!(d.on_dropped(["b"], no_idle, quiet_drop + Duration::from_secs(3)).is_empty());
        assert_eq!(d.next_due(), Some(busy_run + DROPPED_BUSY_EVERY));
        assert_eq!(d.due(busy_run + DROPPED_BUSY_EVERY), vec!["b"]);

        // Case 3: lane owed a busy run that turns quiet before due keeps its sooner deadline.
        let mut d = Drops::default();
        d.on_change("c", t);
        let run_at = t + BUSY_FOR - Duration::from_secs(5);
        assert_eq!(d.on_dropped(["c"], no_idle, run_at), vec!["c"]);
        assert!(d.on_dropped(["c"], no_idle, run_at + Duration::from_secs(1)).is_empty());
        assert_eq!(d.next_due(), Some(run_at + DROPPED_BUSY_EVERY));
        assert!(d.on_dropped(["c"], no_idle, t + BUSY_FOR).is_empty());
        assert_eq!(d.next_due(), Some(run_at + DROPPED_BUSY_EVERY), "quiet drop never pushes back a sooner busy owed run");
    }

    #[test]
    fn an_idle_lane_is_swept_once_an_hour_and_sooner_once_it_isnt_idle() {
        let mut d = Drops::default();
        let t = clock();
        let minutes = |m: u64| t + Duration::from_secs(m * 60);
        // A build that drops events all day: one run an hour, however many drops.
        let mut ran = Vec::new();
        for m in 0..180 {
            if !d.on_dropped(["idle"], |_| true, minutes(m)).is_empty() || !d.due(minutes(m)).is_empty() {
                ran.push(m);
            }
        }
        assert_eq!(ran, [60, 121], "60 min after the first drop since the run before");
        assert_eq!(d.doubted_since(&"idle"), Some(minutes(122)));
        // An agent starts there: ten minutes from the first drop it hasn't looked at, and here
        // that's gone by.
        assert_eq!(d.on_dropped(["idle"], no_idle, minutes(180)), vec!["idle"]);
        assert_eq!((d.next_due(), d.doubted_since(&"idle")), (None, None));
        // One the watcher brought a change in lately isn't idle, whatever's said of it.
        d.on_change("idle", minutes(200));
        assert!(d.on_dropped(["idle"], |_| true, minutes(210)).is_empty());
        assert_eq!(d.next_due(), Some(minutes(220)));
    }

    #[test]
    fn a_git_run_for_any_reason_looks_at_what_was_dropped_before_it() {
        let mut d = Drops::default();
        let t = clock();
        assert!(d.on_dropped(["a"], no_idle, t).is_empty());
        d.on_run(&"a");
        assert_eq!(d.next_due(), None);
        // What the server before this one knew, it knew 20 minutes ago: git runs 40 from now.
        d.known_good("a", Duration::from_secs(20 * 60), t);
        assert_eq!(d.next_due(), Some(t + Duration::from_secs(40 * 60)));
        assert!(d.on_dropped(["a"], |_| true, t).is_empty());
        assert_eq!(d.next_due(), Some(t + Duration::from_secs(40 * 60)), "a drop puts it off no further");
    }

    #[test]
    fn lanes_that_are_gone_are_forgotten() {
        let mut d = Drops::default();
        let t = clock();
        assert!(d.on_dropped(["a", "b"], no_idle, t).is_empty());
        assert_eq!(d.next_due(), Some(t + DROPPED_QUIET_EVERY));
        d.retain(|k| *k == "a");
        assert_eq!(d.due(t + DROPPED_QUIET_EVERY), vec!["a"]);
        assert_eq!(d.next_due(), None);
        // Removing all waiting lanes clears `next_due`.
        assert!(d.on_dropped(["a"], no_idle, t + DROPPED_QUIET_EVERY + Duration::from_secs(1)).is_empty());
        assert!(d.next_due().is_some());
        d.retain(|_| false);
        assert_eq!(d.next_due(), None);
    }

    #[test]
    fn git_results_alone_publish_in_batches() {
        let every = Duration::from_millis(300);
        assert!(publish_now(false, true, None, every), "the first board goes out at once");
        assert!(!publish_now(false, true, Some(Duration::from_millis(500)), every));
        assert!(publish_now(false, true, Some(GIT_PUBLISH_EVERY), every));
        assert!(publish_now(true, false, Some(every), every), "a session change doesn't wait");
        assert!(!publish_now(true, false, Some(Duration::from_millis(100)), every));
        assert!(!publish_now(false, false, Some(Duration::from_secs(9)), every));
    }

    #[test]
    fn background_work_says_it_is_over_however_it_ends() {
        use std::sync::mpsc::{channel, Sender};
        let (tx, rx) = channel::<Option<u32>>();
        let said = |tx: &Sender<Option<u32>>| {
            let tx = tx.clone();
            move |result| {
                let _ = tx.send(result);
            }
        };
        let wait = Duration::from_secs(30);

        background("test-returns", || 7, said(&tx));
        assert_eq!(rx.recv_timeout(wait), Ok(Some(7)));
        // A panic unwinds through the report. (`resume_unwind` panics without the hook's lines
        // on stderr.)
        background("test-panics", || -> u32 { std::panic::resume_unwind(Box::new("fell over")) }, said(&tx));
        assert_eq!(rx.recv_timeout(wait), Ok(None));
        // A thread that can't start drops the closure it was to run, and the report in it.
        drop(Report { result: None::<u32>, ended: Some(said(&tx)) });
        assert_eq!(rx.recv_timeout(wait), Ok(None));
        // Each said so once.
        drop(tx);
        assert!(rx.recv_timeout(wait).is_err());
    }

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
}
