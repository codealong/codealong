//! Bounded, panic-isolating work-stealing pool for `Engine::scan_sessions` and each harness's
//! `Reader::scan_in`.
//!
//! Scanning harnesses, accounts and records shares one bounded set of threads (the calling thread
//! plus up to `threads - 1` `user_initiated_thread` workers) instead of spawning nested pools per
//! harness and per account. Waiting threads help drain the shared queue while waiting on a batch,
//! so nested calls (harnesses → accounts → files) never deadlock at any thread count, including 1.
//! Every task runs inside `catch_unwind`, so a panic in one account or file leaves every other
//! account's and harness's results intact, returned in original input order.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Maximum threads used during `scan_sessions` (calling thread + spawned workers). Six threads
/// saturate multi-account disk and parse work while leaving performance cores and efficiency cores
/// free for the kernel, WindowServer and other active builds on a heavily loaded Mac.
pub const MAX_SCAN_THREADS: usize = 6;

/// Thread budget for a session scan on this machine.
pub fn scan_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, MAX_SCAN_THREADS)
}

/// A unit of work scheduled onto a `ScanPool`.
pub type ScanTask<'a> = Box<dyn FnOnce(&ScanPool<'_, 'a>) + Send + 'a>;

struct Signal {
    queued: usize,
    closed: bool,
    done_gen: u64,
}

struct Shared<'a> {
    /// Lock hierarchy: always lock `tasks` before `signal.0`; `wait` only ever holds `signal.0`.
    tasks: Mutex<VecDeque<ScanTask<'a>>>,
    signal: Arc<(Mutex<Signal>, Condvar)>,
}

impl<'a> Shared<'a> {
    fn new() -> Self {
        Shared {
            tasks: Mutex::new(VecDeque::new()),
            signal: Arc::new((Mutex::new(Signal { queued: 0, closed: false, done_gen: 0 }), Condvar::new())),
        }
    }

    fn push_many(&self, incoming: impl IntoIterator<Item = ScanTask<'a>>) {
        let mut tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        let before = tasks.len();
        tasks.extend(incoming);
        let added = tasks.len() - before;
        if added > 0 {
            let mut s = self.signal.0.lock().unwrap_or_else(|e| e.into_inner());
            s.queued += added;
            self.signal.1.notify_all();
        }
    }

    fn try_pop(&self) -> Option<ScanTask<'a>> {
        let mut tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
        let task = tasks.pop_front()?;
        let mut s = self.signal.0.lock().unwrap_or_else(|e| e.into_inner());
        s.queued -= 1;
        Some(task)
    }

    fn close(&self) {
        let mut s = self.signal.0.lock().unwrap_or_else(|e| e.into_inner());
        s.closed = true;
        self.signal.1.notify_all();
    }

    fn work(&self, threads: usize) {
        let pool = ScanPool { shared: self, threads };
        loop {
            if let Some(task) = self.try_pop() {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&pool)));
                continue;
            }
            let mut s = self.signal.0.lock().unwrap_or_else(|e| e.into_inner());
            while s.queued == 0 && !s.closed {
                s = self.signal.1.wait(s).unwrap_or_else(|e| e.into_inner());
            }
            if s.queued == 0 && s.closed {
                return;
            }
        }
    }

    fn wait_while_helping(&self, threads: usize, remaining: &AtomicUsize) {
        let pool = ScanPool { shared: self, threads };
        while remaining.load(Ordering::Acquire) > 0 {
            if let Some(task) = self.try_pop() {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(&pool)));
                continue;
            }
            let mut s = self.signal.0.lock().unwrap_or_else(|e| e.into_inner());
            while s.queued == 0 && remaining.load(Ordering::Acquire) > 0 {
                s = self.signal.1.wait(s).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

/// Decrements a batch's `remaining` count when dropped (including on unwind) and wakes waiters
/// when the batch hits zero.
struct DoneGuard {
    signal: Arc<(Mutex<Signal>, Condvar)>,
    remaining: Arc<AtomicUsize>,
}

impl Drop for DoneGuard {
    fn drop(&mut self) {
        if self.remaining.fetch_sub(1, Ordering::AcqRel) == 1 {
            let mut s = self.signal.0.lock().unwrap_or_else(|e| e.into_inner());
            s.done_gen = s.done_gen.wrapping_add(1);
            self.signal.1.notify_all();
        }
    }
}

/// A bounded set of scan threads shared across harnesses, accounts and record parses.
pub struct ScanPool<'s, 'a> {
    shared: &'s Shared<'a>,
    threads: usize,
}

impl<'s, 'a> ScanPool<'s, 'a> {
    /// Runs `body` with a bounded pool of `threads` workers (the calling thread plus up to
    /// `threads - 1` `user_initiated_thread` background workers).
    pub fn run<R>(threads: usize, body: impl FnOnce(&ScanPool<'_, 'a>) -> R) -> R {
        let threads = threads.max(1);
        let shared: Shared<'a> = Shared::new();
        struct Close<'s, 'a>(&'s Shared<'a>);
        impl Drop for Close<'_, '_> {
            fn drop(&mut self) {
                self.0.close();
            }
        }
        std::thread::scope(|scope| {
            for _ in 1..threads {
                let shared = &shared;
                let _ = std::thread::Builder::new().name("codealong-scan".into()).spawn_scoped(scope, move || {
                    crate::os::system::user_initiated_thread();
                    shared.work(threads);
                });
            }
            let _close = Close(&shared);
            let pool = ScanPool { shared: &shared, threads };
            body(&pool)
        })
    }

    /// Runs `tasks` across the pool's bounded workers, catching any panic per task and returning
    /// whether each finished without panicking, in input order.
    pub fn run_all(&self, tasks: Vec<ScanTask<'a>>) -> Vec<bool> {
        let total = tasks.len();
        if total == 0 {
            return Vec::new();
        }
        let ok = Arc::new(Mutex::new(vec![false; total]));
        let remaining = Arc::new(AtomicUsize::new(total));
        let signal = self.shared.signal.clone();
        let mut wrapped: Vec<ScanTask<'a>> = tasks
            .into_iter()
            .enumerate()
            .map(|(idx, task)| {
                let ok = ok.clone();
                let done = DoneGuard { signal: signal.clone(), remaining: remaining.clone() };
                Box::new(move |pool: &ScanPool<'_, 'a>| {
                    let _done = done;
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task(pool))).is_ok() {
                        ok.lock().unwrap_or_else(|e| e.into_inner())[idx] = true;
                    }
                }) as ScanTask<'a>
            })
            .collect();
        let first = wrapped.remove(0);
        if !wrapped.is_empty() {
            self.shared.push_many(wrapped);
        }
        first(self);
        self.shared.wait_while_helping(self.threads, &remaining);
        let out = std::mem::take(&mut *ok.lock().unwrap_or_else(|e| e.into_inner()));
        out
    }

    /// Maps `f` over `items` across the pool's bounded workers with dynamic work-stealing,
    /// catching any panic per item and returning results in input order (`None` when an item
    /// panicked).
    pub fn map<T: Send + 'a, R: Send + 'a>(&self, items: Vec<T>, f: impl Fn(T) -> R + Send + Sync + 'a) -> Vec<Option<R>> {
        let total = items.len();
        if total == 0 {
            return Vec::new();
        }
        if total == 1 {
            let item = items.into_iter().next().unwrap();
            return vec![std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(item))).ok()];
        }
        let results: Arc<Mutex<Vec<Option<R>>>> = Arc::new(Mutex::new((0..total).map(|_| None).collect()));
        let iter = Arc::new(Mutex::new(items.into_iter().enumerate()));
        let f = Arc::new(f);
        let remaining = Arc::new(AtomicUsize::new(total));
        let signal = self.shared.signal.clone();
        let pumps = total.min(self.threads);
        let make_pump = || {
            let iter = iter.clone();
            let results = results.clone();
            let f = f.clone();
            let remaining = remaining.clone();
            let signal = signal.clone();
            move || loop {
                let next = iter.lock().unwrap_or_else(|e| e.into_inner()).next();
                let Some((idx, item)) = next else { break };
                let _done = DoneGuard { signal: signal.clone(), remaining: remaining.clone() };
                if let Ok(val) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(item))) {
                    results.lock().unwrap_or_else(|e| e.into_inner())[idx] = Some(val);
                }
            }
        };
        let local = make_pump();
        if pumps > 1 {
            self.shared.push_many((1..pumps).map(|_| {
                let pump = make_pump();
                Box::new(move |_pool: &ScanPool<'_, 'a>| pump()) as ScanTask<'a>
            }));
        }
        local();
        self.shared.wait_while_helping(self.threads, &remaining);
        let out = std::mem::take(&mut *results.lock().unwrap_or_else(|e| e.into_inner()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn runs_nested_maps_without_deadlock_on_one_or_more_threads() {
        for threads in [1, 2, 4] {
            let out = ScanPool::run(threads, |pool| {
                let results: Arc<Mutex<Vec<(usize, Vec<usize>)>>> = Arc::new(Mutex::new(Vec::new()));
                let tasks: Vec<ScanTask<'_>> = (0..4)
                    .map(|outer| {
                        let results = results.clone();
                        Box::new(move |pool: &ScanPool<'_, '_>| {
                            let inner: Vec<usize> = pool
                                .map((0..8).collect(), move |i| outer * 100 + i)
                                .into_iter()
                                .flatten()
                                .collect();
                            results.lock().unwrap().push((outer, inner));
                        }) as ScanTask<'_>
                    })
                    .collect();
                assert_eq!(pool.run_all(tasks), vec![true; 4]);
                let mut got = std::mem::take(&mut *results.lock().unwrap());
                got.sort_by_key(|(o, _)| *o);
                got
            });
            assert_eq!(out.len(), 4);
            for (outer, inner) in out {
                let expected: Vec<usize> = (0..8).map(|i| outer * 100 + i).collect();
                assert_eq!(inner, expected);
            }
        }
    }

    #[test]
    fn isolates_panics_and_preserves_input_order() {
        let got = ScanPool::run(4, |pool| {
            pool.map((0..12).collect(), |i| {
                // Reverse finish order: earlier items sleep slightly longer so workers finish out of order.
                std::thread::sleep(Duration::from_millis((12 - i) as u64));
                assert!(i != 3 && i != 8, "simulated panic on {i}");
                i * 10
            })
        });
        let expected: Vec<Option<usize>> = (0..12).map(|i| (i != 3 && i != 8).then_some(i * 10)).collect();
        assert_eq!(got, expected);
    }

    #[test]
    fn bounds_active_workers_across_nested_batches() {
        let bound = 3usize;
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        ScanPool::run(bound, |pool| {
            let tasks: Vec<ScanTask<'_>> = (0..6)
                .map(|_| {
                    let active = active.clone();
                    let peak = peak.clone();
                    Box::new(move |pool: &ScanPool<'_, '_>| {
                        pool.map((0..20).collect(), move |x| {
                            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                            peak.fetch_max(now, Ordering::SeqCst);
                            std::thread::sleep(Duration::from_millis(2));
                            active.fetch_sub(1, Ordering::SeqCst);
                            x
                        });
                    }) as ScanTask<'_>
                })
                .collect();
            assert!(pool.run_all(tasks).into_iter().all(|ok| ok));
        });
        assert!(peak.load(Ordering::SeqCst) <= bound, "peak concurrency {} exceeded bound {bound}", peak.load(Ordering::SeqCst));
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }
}
