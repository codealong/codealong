//! Where the engine's thread is in a long piece of its work, part by part. Composing a board is
//! some fifty parts, and one that waits (on the kernel, a lock another thread holds, a disk)
//! holds every change behind it: two boards took 15 and 28 s where they take a quarter of one
//! (2026-12-29 and 12-31), and the log said only that they had. So the work says what it's on as
//! it goes (`doing`), a slow one's line says where its time went (`Timed::over`), and the
//! engine's watcher says what one that's stuck is on while it's stuck (`now_doing`,
//! `super::watch_engine`).

use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Work that takes this long says where its time went.
const SLOW: Duration = Duration::from_secs(1);

/// How many of its parts a slow one names, the longest first.
const NAMED: usize = 3;

/// The parts of one piece of work, each with the time it took, and the one it's on.
#[derive(Debug, PartialEq)]
struct Parts {
    what: &'static str,
    began: Instant,
    took: Vec<(&'static str, Duration)>,
    on: Option<(&'static str, Instant)>,
}

impl Parts {
    fn new(what: &'static str, at: Instant) -> Parts {
        Parts { what, began: at, took: Vec::new(), on: None }
    }

    /// The part begun at `at`, the one before it over. A part gone back to adds to its time: one
    /// done for each session counts once, for them all.
    fn doing(&mut self, part: &'static str, at: Instant) {
        self.done(at);
        self.on = Some((part, at));
    }

    fn done(&mut self, at: Instant) {
        let Some((part, since)) = self.on.take() else { return };
        let took = at.saturating_duration_since(since);
        match self.took.iter_mut().find(|(p, _)| *p == part) {
            Some((_, all)) => *all += took,
            None => self.took.push((part, took)),
        }
    }

    /// Where the time of work that was slow went, for the log; None for one that wasn't.
    fn over(mut self, at: Instant) -> Option<String> {
        self.done(at);
        let took = at.saturating_duration_since(self.began);
        if took < SLOW {
            return None;
        }
        self.took.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
        let named: Vec<String> = self.took.iter().take(NAMED).map(|(part, t)| format!("{part} {} ms", t.as_millis())).collect();
        Some(format!("slow {}, {} ms: {}", self.what, took.as_millis(), named.join(", ")))
    }
}

thread_local! {
    /// The work timed on this thread, if any.
    static TIMED: RefCell<Option<Parts>> = const { RefCell::new(None) };
    /// Where a test has this thread's clock standing (`pass`).
    static STANDS: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// What the engine's thread is on now, for its watcher: there's one engine in a process.
static NOW: Mutex<Option<&'static str>> = Mutex::new(None);

fn note_now(part: Option<&'static str>) {
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = part;
}

/// What the work timed now is on; None between such work.
pub fn now_doing() -> Option<&'static str> {
    *NOW.lock().unwrap_or_else(|e| e.into_inner())
}

fn clock() -> Instant {
    STANDS.get().unwrap_or_else(Instant::now)
}

/// Puts this thread's clock on by `by`, as something slow would: a test's stand-in for a wait.
/// From the first on, the clock goes by these alone, however long the test itself takes.
#[cfg(any(test, feature = "in-tests"))]
pub fn pass(by: Duration) {
    STANDS.set(Some(clock() + by));
}

/// The work timed on this thread goes on to `part`, by a name that says what's waited on if it's
/// slow. Nothing when nothing's timed, as with the perf log off.
pub fn doing(part: &'static str) {
    TIMED.with_borrow_mut(|timed| {
        if let Some(parts) = timed {
            parts.doing(part, clock());
            note_now(Some(part));
        }
    });
}

/// A piece of work timed part by part on this thread, from `begin` until it's over, or dropped
/// (a panic).
pub struct Timed(());

impl Timed {
    /// Times what this thread does from here, `what` naming it in the log.
    pub fn begin(what: &'static str) -> Timed {
        TIMED.set(Some(Parts::new(what, clock())));
        Timed(())
    }

    /// It's over: the log's line on where its time went, when it was slow.
    pub fn over(self) -> Option<String> {
        TIMED.take().and_then(|parts| parts.over(clock()))
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        TIMED.set(None);
        note_now(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_work_says_which_parts_took_its_time() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut parts = Parts::new("compose", at(0));
        parts.doing("usage", at(10));
        parts.doing("modes", at(50));
        parts.doing("held messages", at(51));
        // The next session's, added to the last one's.
        parts.doing("modes", at(53));
        parts.doing("held messages", at(15_053));
        parts.doing("todos", at(15_060));
        assert_eq!(parts.over(at(15_100)).as_deref(), Some("slow compose, 15100 ms: modes 15001 ms, usage 40 ms, todos 40 ms"));
    }

    #[test]
    fn work_that_wasnt_slow_says_nothing() {
        let t = Instant::now();
        let mut parts = Parts::new("compose", t);
        parts.doing("usage", t);
        assert_eq!(parts.over(t + SLOW - Duration::from_millis(1)), None);
    }

    /// A part outside timed work costs nothing and is noted nowhere; one that's timed ends with
    /// its work, however that ends.
    #[test]
    fn parts_are_timed_only_within_work() {
        pass(Duration::ZERO);
        doing("usage");
        assert!(TIMED.with_borrow(Option::is_none));
        let timed = Timed::begin("compose");
        doing("usage");
        pass(Duration::from_secs(20));
        assert_eq!(timed.over().as_deref(), Some("slow compose, 20000 ms: usage 20000 ms"));
        let fell = std::panic::catch_unwind(|| {
            let _timed = Timed::begin("compose");
            doing("usage");
            panic!("a rule's expect");
        });
        assert!(fell.is_err() && TIMED.with_borrow(Option::is_none));
    }
}
