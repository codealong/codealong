//! Starting programs one at a time, so that none is given another's pipes.
//!
//! macOS makes a pipe in one step and marks it as this process's alone (close-on-exec) in the
//! next, and has no call that does both. A program another thread starts in between gets a copy of
//! the pipe, and holds it for as long as it runs. When that's the end a third program's input is
//! written to, that program never sees its input end: on 2026-12-25 a `sleep 10` started beside a
//! `sh` that reads to the end of its input held it up for the ten seconds, past its deadline. Any
//! program `run_stdin` gives input could be held up the same way, `osascript` and `gh` among them.
//! A terminal's two sides are made in two steps too, on Linux as well.
//!
//! So whatever makes such a pair takes a turn, and so does every start (`spawn`), whose own pipes
//! Rust makes inside it. Rust does the same on Windows, with a lock of its own around each start
//! (`CREATE_PROCESS_LOCK`). A start takes 0.4 ms (3 ms for one in a hundred; measured that day).
//!
//! Outside it: a pipe or a socket made by a library, and a program one starts itself.

use std::process::{Child, Command};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a turn is waited for. A start can be stuck in the kernel (its folder on a network
/// drive that's gone), and one that is mustn't hold up every start after it: the next takes over,
/// which leaves it no worse off than with no turns at all.
const PATIENCE: Duration = Duration::from_secs(2);

static TURNS: Turns = Turns::new();

/// Starts `cmd`, as `Command::spawn` does, in a turn of its own. Everything Codealong starts is
/// started through here (src/conventions.test.ts).
pub fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    let _turn = TURNS.take(PATIENCE);
    cmd.spawn()
}

/// Runs `make`, which makes a pair of descriptors and marks them close-on-exec, while nothing is
/// started. It mustn't start anything itself: that would wait for this turn to end.
pub fn unshared<T>(make: impl FnOnce() -> T) -> T {
    let _turn = TURNS.take(PATIENCE);
    make()
}

/// Whose turn it is.
struct Turns {
    now: Mutex<Now>,
    over: Condvar,
}

struct Now {
    /// The last turn given, by number: one that was taken over from ends without ending the next.
    turn: u64,
    /// When it began; None once it's over.
    since: Option<Instant>,
}

struct Turn<'a> {
    turns: &'a Turns,
    turn: u64,
}

impl Turns {
    const fn new() -> Turns {
        Turns { now: Mutex::new(Now { turn: 0, since: None }), over: Condvar::new() }
    }

    /// Waits for the turn there is to end, or to have lasted `patience`.
    fn take(&self, patience: Duration) -> Turn<'_> {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(left) = now.since.and_then(|since| patience.checked_sub(since.elapsed())).filter(|left| !left.is_zero()) {
            now = self.over.wait_timeout(now, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        now.turn += 1;
        now.since = Some(Instant::now());
        Turn { turns: self, turn: now.turn }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut now = self.turns.now.lock().unwrap_or_else(PoisonError::into_inner);
        if now.turn == self.turn {
            now.since = None;
            self.turns.over.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Threads that each start a program with pipes, over and over: none of the programs is given
    /// another's. In a copy of this test binary with nothing else in it, as other tests start
    /// programs of their own without a turn.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_program_is_given_no_pipe_of_anothers() {
        use std::process::Stdio;
        const NAME: &str = "os::procs::start::tests::a_program_is_given_no_pipe_of_anothers";
        const ALONE: &str = "CODEALONG_TEST_STARTS_ALONE";
        if std::env::var_os(ALONE).is_none() {
            let mut again = Command::new(std::env::current_exe().unwrap());
            again.args([NAME, "--exact", "--nocapture"]).env(ALONE, "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let run = spawn(&mut again).unwrap().wait_with_output().unwrap();
            let said = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&run.stderr));
            return;
        }
        // How many pipes a program holds. It waits on its input, so it's there to be looked at.
        let start_and_look = || {
            let mut cat = spawn(Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())).unwrap();
            let pipes = crate::os::procs::open_kinds(cat.id()).map(|k| k.pipes);
            drop(cat.stdin.take());
            let _ = cat.wait();
            pipes.expect("a program that's running")
        };
        // Its own three, and any this process was itself started with, which all of them get.
        let own = start_and_look();
        assert!(own >= 3, "{own}");
        let looks: Vec<usize> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..8).map(|_| s.spawn(|| (0..100).map(|_| start_and_look()).collect::<Vec<_>>())).collect();
            threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
        });
        let others = looks.iter().filter(|pipes| **pipes != own).count();
        assert_eq!(others, 0, "of {} programs, holding pipes beside their own", looks.len());
    }

    #[test]
    fn a_turn_waits_for_the_one_before_it() {
        let turns = Turns::new();
        let first = turns.take(PATIENCE);
        let over = AtomicBool::new(false);
        std::thread::scope(|s| {
            let next = s.spawn(|| {
                let _next = turns.take(Duration::from_secs(600));
                over.load(Ordering::SeqCst)
            });
            // Long enough for it to be waiting, most times; it holds either way.
            std::thread::sleep(Duration::from_millis(50));
            over.store(true, Ordering::SeqCst);
            drop(first);
            assert!(next.join().unwrap(), "the next turn began before the first was over");
        });
    }

    /// One that's stuck is taken over from, and ends without ending the turn that took over.
    #[test]
    fn a_stuck_turn_is_taken_over_from() {
        let turns = Turns::new();
        let stuck = turns.take(PATIENCE);
        let next = turns.take(Duration::from_millis(20));
        assert_eq!(next.turn, stuck.turn + 1);
        drop(stuck);
        assert!(turns.now.lock().unwrap().since.is_some(), "the next turn goes on");
        drop(next);
        assert!(turns.now.lock().unwrap().since.is_none());
    }
}
