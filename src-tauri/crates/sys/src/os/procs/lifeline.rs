//! A watcher in a child's process group that ends the group once this process lets go of it
//! without a word: when this process ends, however it ends (a crash, SIGKILL, `process::exit`),
//! or drops the group without having seen it out. The ACP adapters run in groups of their own
//! (rpc.rs `spawn_grouped`), and what they start (Claude Code, Codex's app-server, MCP servers,
//! the shells their commands run in) can go on after its input closes: with nothing watching, a
//! server that crashed left all of it running. Windows needs none: the Job Object that kills on
//! close does the same in the kernel (`Group::attach_kill_on_close`), and this is POSIX's.
//!
//! The watcher is a `sh` that reads one line from a pipe whose only writing end is this
//! process's, close-on-exec so that nothing this process starts holds it. A line is the word to
//! go (`release`): it leaves and touches nothing, which is how a group seen out by this process
//! (rpc.rs's reaping) lets it go. The end of the pipe without a line means this process has gone,
//! or given the group up: the watcher sends the group SIGTERM and, five seconds later, SIGKILL.
//! It's in the group itself, so the group it signals is always the one it watches: a group with a
//! member can't end and have its id taken by another. So it's a member Codealong's own checks
//! for an empty group leave out, and one told to go before the leader is reaped
//! (`ProcessTree::try_reap_tree`).
//!
//! A server hand-over (serve.rs `hand_over`) passes a copy of the writing end on with the
//! adapter's pipes (`copy_for_hand_over`, `from_handed`), so the watcher sees nothing as the
//! server becomes the next build. A copy the next build doesn't take on is closed with the rest
//! it doesn't use, and that adapter's group ends.

use std::io::{PipeWriter, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

/// What the watcher runs. It takes no SIGTERM, so the one it sends its group doesn't end it
/// before the SIGKILL, which ends it with the rest.
const WATCH: &str = "trap '' TERM\nread -r _ && exit 0\nkill -s TERM 0\nsleep 5\nkill -s KILL 0\n";

/// The name the watcher has in the process table (`$0`).
const NAME: &str = "codealong-lifeline";

/// The watcher of one process group, and the writing end of the pipe it waits on.
pub struct Lifeline {
    watcher: u32,
    /// None once the watcher has been told to go, or a copy has gone to the next build.
    pipe: Option<PipeWriter>,
    /// Whether the watcher has been reaped, or is the next build's to reap.
    done: bool,
}

impl Lifeline {
    /// Starts a watcher in `group`, the process group a child of this process leads (started
    /// with `own_group`): the child's own pid.
    pub fn watch(group: u32) -> std::io::Result<Lifeline> {
        let (read, write) = super::unshared(std::io::pipe)?;
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", WATCH, NAME]).env_clear().env("PATH", "/usr/bin:/bin").stdin(read).stdout(Stdio::null()).stderr(Stdio::null());
        // Joins the group as it's started (`POSIX_SPAWN_SETPGROUP`), so it's never outside it.
        cmd.process_group(group as i32);
        let watcher = super::spawn(&mut cmd)?.id();
        Ok(Lifeline { watcher, pipe: Some(write), done: false })
    }

    /// The watcher's pid.
    pub fn pid(&self) -> u32 {
        self.watcher
    }

    /// Tells the watcher to go, leaving the group be.
    pub fn release(&mut self) {
        if let Some(mut pipe) = self.pipe.take() {
            // A watcher that has already gone (its group killed) leaves the pipe with no reader:
            // the write fails, which is nothing to this process, which ignores SIGPIPE as Rust's
            // programs do.
            let _ = pipe.write_all(b"\n");
        }
    }

    /// Whether the watcher has ended and been reaped: it's this process's child.
    pub fn try_reap(&mut self) -> bool {
        if !self.done {
            self.done = super::try_reap(self.watcher);
        }
        self.done
    }

    /// A close-on-exec copy of the pipe's writing end for a server hand-over, with the watcher's
    /// pid, which keeps the watcher waiting through the exec; None when it couldn't be made. This
    /// one is still the watcher's until `let_go`.
    pub fn copy_for_hand_over(&self) -> Option<(u32, super::Fd)> {
        let fd = super::posix::dup_cloexec(self.pipe.as_ref()?.as_raw_fd())?;
        Some((self.watcher, fd))
    }

    /// Lets go of the watcher once a copy of the pipe has gone to the next build: this end
    /// closes without the watcher seeing it, and it's the next build's to reap.
    pub fn let_go(&mut self) {
        self.pipe = None;
        self.done = true;
    }

    /// Takes on a watcher a server hand-over passed on (`copy_for_hand_over`): None when it had
    /// none (`fd` negative).
    ///
    /// # Safety
    ///
    /// `fd`, when not negative, is open and the caller's alone, and `watcher` this process's child.
    pub unsafe fn from_handed(watcher: u32, fd: super::Fd) -> Option<Lifeline> {
        if fd < 0 {
            return None;
        }
        super::posix::set_cloexec(fd);
        // SAFETY: the caller's word that `fd` is open and the caller's alone.
        let pipe = unsafe { PipeWriter::from_raw_fd(fd) };
        if watcher <= 1 {
            // No watcher to wait on it: closing it is nothing to anyone.
            return None;
        }
        Some(Lifeline { watcher, pipe: Some(pipe), done: false })
    }
}

impl Drop for Lifeline {
    /// Lets go without a word: the pipe's end closes and the watcher ends what's left of the
    /// group. It's waited for on a thread of its own, as that takes it up to five seconds.
    fn drop(&mut self) {
        self.pipe = None;
        if !self.try_reap() {
            let pid = self.watcher;
            let _ = std::thread::Builder::new().name("lifeline-reaper".into()).spawn(move || crate::os::pty::reap(pid));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// A group led by a `sh` that started a `sleep` of its own in the background, as an adapter
    /// starts an MCP server, and the `sleep`'s pid.
    fn group_with_a_worker() -> (std::process::Child, u32) {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "sleep 60 & echo $!; wait"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        super::super::own_group(&mut cmd);
        let mut leader = crate::os::procs::spawn(&mut cmd).unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(leader.stdout.take().unwrap()), &mut line).unwrap();
        (leader, line.trim().parse().unwrap())
    }

    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        // Generous: on a busy Mac a signal and an exit can take seconds to show.
        let until = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Its end closed without a word, as a crash closes it, the watcher ends the whole group:
    /// the leader and what the leader started.
    #[test]
    fn a_group_let_go_without_a_word_is_ended() {
        let (mut leader, worker) = group_with_a_worker();
        let lifeline = Lifeline::watch(leader.id()).unwrap();
        let watcher = lifeline.pid();
        assert_eq!(super::super::group_of(watcher), Some(leader.id()), "the watcher is in the group it watches");
        drop(lifeline);
        let status = leader.wait().unwrap();
        assert_eq!(std::os::unix::process::ExitStatusExt::signal(&status), Some(libc::SIGTERM), "the leader got the watcher's SIGTERM");
        wait_until("the worker to end", || !super::super::alive(worker));
    }

    /// Told to go, the watcher leaves by itself and the group goes on.
    #[test]
    fn a_released_watcher_leaves_the_group_be() {
        let (mut leader, worker) = group_with_a_worker();
        let mut lifeline = Lifeline::watch(leader.id()).unwrap();
        lifeline.release();
        wait_until("the released watcher to end", || lifeline.try_reap());
        // One that had seen its pipe end would have signalled the group first, and taken five
        // seconds over its own end.
        assert_eq!(leader.try_wait().unwrap(), None, "nothing in the group was signalled");
        assert!(super::super::alive(worker));
        drop(lifeline);
        let _ = super::super::signal_group(leader.id(), super::super::Signal::Kill);
        let _ = leader.wait();
    }

    /// A copy handed on keeps the watcher waiting once this end has gone, as an exec closes it;
    /// the next build, taking the copy on, tells it to go as this one would have.
    #[test]
    fn a_watcher_handed_on_waits_for_the_next_build() {
        let (mut leader, worker) = group_with_a_worker();
        let mut lifeline = Lifeline::watch(leader.id()).unwrap();
        let (pid, fd) = lifeline.copy_for_hand_over().unwrap();
        assert_eq!(pid, lifeline.pid());
        lifeline.let_go();
        drop(lifeline);
        // SAFETY: `fd` is the copy just made, and nothing else has it.
        let mut taken = unsafe { Lifeline::from_handed(pid, fd) }.unwrap();
        taken.release();
        wait_until("the watcher to end", || taken.try_reap());
        // A watcher that had seen its pipe end would have signalled the group first.
        assert_eq!(leader.try_wait().unwrap(), None, "the watcher never saw its pipe end");
        assert!(super::super::alive(worker));
        let _ = super::super::signal_group(leader.id(), super::super::Signal::Kill);
        let _ = leader.wait();
    }

    /// Nothing handed is none to take on.
    #[test]
    fn no_descriptor_is_no_watcher() {
        // SAFETY: a negative descriptor is never used.
        assert!(unsafe { Lifeline::from_handed(4242, -1) }.is_none());
    }
}
