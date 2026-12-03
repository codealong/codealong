//! What macOS and Linux do alike with processes, POSIX's own calls: signals and process groups, a
//! program's name as it's started, whether a file may be run, priorities, and a child's pipes
//! read and written without blocking (`Pipes`), with `poll` waiting on them.

use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use std::time::Duration;

use super::Signal;

fn number(sig: Signal) -> libc::c_int {
    match sig {
        Signal::HangUp => libc::SIGHUP,
        Signal::Interrupt => libc::SIGINT,
        Signal::Terminate => libc::SIGTERM,
        Signal::Kill => libc::SIGKILL,
        Signal::Continue => libc::SIGCONT,
    }
}

/// Whether a process is there, yours or not: a signal of 0 checks without sending one.
pub fn alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: kill with signal 0 only checks for existence and permission.
    let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// macOS and Linux have `ps`, which procs.rs runs for the whole table and parses: there's no table
/// of the OS's own to read here.
pub fn table() -> Option<Vec<super::Row>> {
    None
}

/// Nor a process's command line, which `ps` says.
pub fn command_line(_pid: u32) -> Option<String> {
    None
}

/// Sends `sig` to the process `pid`.
pub fn signal(pid: u32, sig: Signal) -> std::io::Result<()> {
    // SAFETY: kill only sends a signal; a pid that's gone or not ours fails harmlessly.
    match unsafe { libc::kill(pid as libc::pid_t, number(sig)) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// Sends `sig` to every process in the process group `group`.
pub fn signal_group(group: u32, sig: Signal) -> std::io::Result<()> {
    // SAFETY: kill with a negative pid signals that process group.
    match unsafe { libc::kill(-(group as libc::pid_t), number(sig)) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

/// The process group `pid` is in.
pub fn group_of(pid: u32) -> Option<u32> {
    // SAFETY: getpgid takes a plain number; a process that's gone answers an error.
    let g = unsafe { libc::getpgid(pid as libc::pid_t) };
    (g > 0).then_some(g as u32)
}

/// Whether any process in process group `group` still exists (`kill(-group, 0)`).
pub fn group_alive(group: u32) -> bool {
    if group == 0 {
        return false;
    }
    // SAFETY: kill with signal 0 only checks for existence and permission.
    let r = unsafe { libc::kill(-(group as libc::pid_t), 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// The name `cmd`'s program sees itself run by (its `argv[0]`).
pub fn set_arg0(cmd: &mut Command, name: &std::ffi::OsStr) {
    use std::os::unix::process::CommandExt;
    cmd.arg0(name);
}

/// Whether this user may run the file at `at`, as the kernel decides it.
pub fn may_run(at: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(at.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: access reads the NUL-terminated path it's given.
    unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
}

/// A program's own names to look for in a folder of a PATH: just its name.
pub fn names_to_find(program: &std::ffi::OsStr) -> Vec<std::ffi::OsString> {
    vec![program.to_os_string()]
}

/// Lowers a process just started below the app's priority (nice 10), so under load it yields to
/// the agents and to the windows.
pub fn lower_priority(pid: u32) {
    // SAFETY: setpriority on the process just started, which fails harmlessly if it's gone.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, 10);
    }
}

/// Makes reads and writes on `pipe` answer at once, with `WouldBlock` where they'd wait.
pub fn nonblocking(pipe: &impl AsRawFd) {
    set_nonblocking(pipe.as_raw_fd());
}

fn set_nonblocking(fd: RawFd) {
    // SAFETY: fcntl on a descriptor this process owns, changing only its status flags.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

/// Waits up to `wait` for `pipe` to have bytes to read (or hang up).
pub fn readable_within(pipe: &std::fs::File, wait: Duration) -> bool {
    let mut ready = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one live pollfd, and a count of one.
    unsafe { libc::poll(&mut ready, 1, wait.as_millis().max(1) as libc::c_int) > 0 }
}

fn dup_cloexec(fd: RawFd) -> Option<super::Fd> {
    // SAFETY: F_DUPFD_CLOEXEC makes a new close-on-exec descriptor for one we own.
    let copy = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    (copy >= 0).then_some(copy)
}

fn set_cloexec(fd: RawFd) {
    // SAFETY: setting FD_CLOEXEC on a descriptor this process owns.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
        }
    }
}

/// Turns a child's stdin pipe into a `File` that can be dup'd or handed over uniformly.
pub fn pipe_in_from_child(pipe: ChildStdin) -> std::fs::File {
    std::os::fd::OwnedFd::from(pipe).into()
}

/// Turns a child's stdout pipe into a `File` that can be dup'd or handed over uniformly.
pub fn pipe_out_from_child(pipe: ChildStdout) -> std::fs::File {
    std::os::fd::OwnedFd::from(pipe).into()
}

/// Whether this platform supports passing live pipe descriptors across `exec` (`dup_pipe`).
pub fn supports_pipe_handover() -> bool {
    true
}

/// A close-on-exec copy of a pipe `File` for a server hand-over (serve.rs `hand_over`).
pub fn dup_pipe(pipe: &std::fs::File) -> Option<super::Fd> {
    dup_cloexec(pipe.as_raw_fd())
}

/// Takes a pipe descriptor handed across an exec (`dup_pipe`), closed on future execs.
///
/// # Safety
///
/// `fd` is open and owned exclusively by the caller.
pub unsafe fn pipe_from_handed(fd: super::Fd) -> std::io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;
    set_cloexec(fd);
    // SAFETY: caller guarantees `fd` is open and uniquely owned.
    Ok(unsafe { std::fs::File::from_raw_fd(fd) })
}

/// Checks whether direct child `pid` has exited WITHOUT reaping it (`WNOWAIT`), so on POSIX its
/// PID and PGID remain kernel-pinned until we explicitly reap it after all group members exit.
pub fn peek_child(pid: u32) -> super::ChildState {
    if pid == 0 {
        return super::ChildState::NotChild;
    }
    // SAFETY: zeroed `siginfo_t` passed to `waitid` with `WEXITED | WNOHANG | WNOWAIT`.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        let r = libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT);
        if r == 0 {
            if info.si_signo != 0 {
                super::ChildState::Exited
            } else {
                super::ChildState::Running
            }
        } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD) {
            super::ChildState::NotChild
        } else {
            super::ChildState::Running
        }
    }
}

/// Checks without blocking whether a child `pid` handed across an exec has exited, reaping it if so.
pub fn try_reap(pid: u32) -> bool {
    let mut status: libc::c_int = 0;
    // SAFETY: non-blocking waitpid on a child pid.
    let r = unsafe { libc::waitpid(pid as libc::pid_t, &mut status, libc::WNOHANG) };
    if r == pid as libc::pid_t {
        return true;
    }
    if r < 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ECHILD) {
            return true;
        }
    }
    false
}

/// Writes all of `bytes` to a child's input, set not to wait (`nonblocking`), as it takes them,
/// asking before each write and every `tick` it waits whether to give up. On hard I/O error,
/// returns `(error, wrote_any)` so callers know whether any bytes reached the pipe before failure.
pub fn write_within(
    pipe: &mut (impl Write + AsRawFd),
    bytes: &[u8],
    tick: Duration,
    give_up: &(dyn Fn() -> bool + Sync),
) -> std::result::Result<super::Wrote, (std::io::Error, bool)> {
    let mut rest = bytes;
    while !rest.is_empty() {
        if give_up() {
            return Ok(if rest.len() < bytes.len() { super::Wrote::Part } else { super::Wrote::Nothing });
        }
        match pipe.write(rest) {
            Ok(0) => return Err((std::io::Error::new(ErrorKind::WriteZero, "failed to write whole buffer"), rest.len() < bytes.len())),
            Ok(n) => {
                rest = &rest[n..];
                continue;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => return Err((e, rest.len() < bytes.len())),
        }
        if give_up() {
            return Ok(if rest.len() < bytes.len() { super::Wrote::Part } else { super::Wrote::Nothing });
        }
        wait_writable(pipe, tick);
    }
    Ok(super::Wrote::All)
}

/// Waits up to `wait` for a nonblocking pipe that refused a write to take more.
fn wait_writable(pipe: &impl AsRawFd, wait: Duration) {
    let mut ready = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
    // SAFETY: one live pollfd, and a count of one.
    unsafe {
        libc::poll(&mut ready, 1, wait.as_millis().max(1) as libc::c_int);
    }
}

/// Starts `cmd` in a process group of its own (`POSIX_SPAWN_SETPGROUP`, no fork), so a timeout
/// kills the whole tree (`Group::kill`), not just its shell.
pub fn own_group(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

/// Starts `cmd` apart from this process, so it outlives it: in a process group of its own, which
/// what ends this app doesn't reach (launchd, ending an app's job, ends the job's group with it).
pub fn detach(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

/// Tracks a child started with `own_group` so a timeout or abort kills every process in its group
/// AND any verified descendants that moved into another process group/session. Keeps the leader
/// un-reaped until every other member of PGID `pid` has exited so the kernel never recycles PGID
/// `pid` across retries.
pub struct Group {
    pid: u32,
    captured: bool,
    escaped: Vec<super::VerifiedProc>,
    escaped_incomplete: bool,
}

impl Group {
    pub fn attach(child: &mut Child) -> std::io::Result<Self> {
        Ok(Group { pid: child.id(), captured: false, escaped: Vec::new(), escaped_incomplete: false })
    }

    /// POSIX keeps adapters across `exec` hand-over, so `attach_kill_on_close` matches `attach`
    /// here (Windows configures `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` on its Job Object).
    pub fn attach_kill_on_close(child: &mut Child) -> std::io::Result<Self> {
        Self::attach(child)
    }

    /// Captures verified live descendants once before stdin EOF or killing so workers that moved to
    /// a different process group/session (`setpgid`/`setsid`) are tracked and killed without
    /// re-scanning a tree that is already disintegrating under `SIGKILL`.
    pub fn capture_descendants(&mut self) {
        if self.captured {
            return;
        }
        self.captured = true;
        if self.pid <= 1 || super::is_zombie(self.pid) {
            return;
        }
        match super::snapshot_descendants(self.pid) {
            Some(list) => {
                for proc in list {
                    if !self.escaped.contains(&proc) {
                        self.escaped.push(proc);
                    }
                }
            }
            None => self.escaped_incomplete = true,
        }
    }

    /// Whether descendant verification stayed complete (false if kernel enumeration failed/truncated).
    pub fn workers_verified(&self) -> bool {
        !self.escaped_incomplete
    }

    /// Kills `child`, every process in its pinned process group, and every verified descendant.
    pub fn kill(&mut self, child: &mut Child) {
        self.capture_descendants();
        if self.pid > 1 && group_of(std::process::id()) != Some(self.pid) && peek_child(self.pid) != super::ChildState::NotChild {
            let _ = signal_group(self.pid, Signal::Kill);
        }
        for &proc in &self.escaped {
            super::signal_verified(proc, Signal::Kill);
        }
        let _ = child.kill();
    }

    /// Checks whether `child`, every other member of its process group, and every verified
    /// descendant have exited; only reaps `child` once the group is verified empty so PGID `pid`
    /// stays kernel-pinned across retries.
    pub fn try_reap_child(&mut self, child: &mut Child) -> super::GroupReap {
        self.escaped.retain(|&p| super::verified_alive(p));
        match peek_child(self.pid) {
            super::ChildState::Running => super::GroupReap::Pending,
            super::ChildState::Exited => {
                if !self.escaped.is_empty() {
                    return super::GroupReap::Pending;
                }
                if self.pid > 1 && group_of(std::process::id()) != Some(self.pid) && super::other_group_members(self.pid, self.pid) != Some(false) {
                    return super::GroupReap::Pending;
                }
                if matches!(child.try_wait(), Ok(Some(_))) {
                    super::GroupReap::Reaped
                } else {
                    super::GroupReap::Pending
                }
            }
            super::ChildState::NotChild => {
                if !self.escaped.is_empty() {
                    return super::GroupReap::Pending;
                }
                if matches!(child.try_wait(), Ok(Some(_))) {
                    super::GroupReap::Reaped
                } else {
                    super::GroupReap::Pending
                }
            }
        }
    }

    /// Kills remaining verified descendants only (POSIX never transitions to an unpinned numeric
    /// PGID `GroupOnly`; `kill_group` is a safe fallback on verified identities only).
    pub fn kill_group(&self) {
        for &proc in &self.escaped {
            super::signal_verified(proc, Signal::Kill);
        }
    }

    /// Whether any tracked verified descendant is still alive.
    pub fn any_alive(&self) -> bool {
        self.escaped.iter().any(|&p| super::verified_alive(p))
    }
}

/// A child's stdin, stdout and stderr, driven from one thread without blocking: its input written
/// as it takes it, and what it writes read as it comes.
pub struct Pipes {
    stdin: Option<ChildStdin>,
    pending: Vec<u8>,
    out: Drain<ChildStdout>,
    err: Drain<ChildStderr>,
}

impl Pipes {
    /// Takes the child's pipes, with `input` to write to it.
    pub fn new(child: &mut Child, input: &[u8]) -> Pipes {
        Self::new_capped(child, input, None)
    }

    /// `new`, bounding stdout (head) and stderr (tail) to at most `limit` bytes each while
    /// continuing to drain both pipes so the child never blocks on a full pipe.
    pub fn new_capped(child: &mut Child, input: &[u8], limit: Option<usize>) -> Pipes {
        let stdin = child.stdin.take().inspect(nonblocking);
        Pipes { stdin, pending: input.to_vec(), out: Drain::new(child.stdout.take(), limit, false), err: Drain::new(child.stderr.take(), limit, true) }
    }

    /// Writes what the child takes of its input now. Once it's all written, or the child closes
    /// its stdin without reading it all (which is its call), stdin is closed, so the program sees
    /// the end of its input.
    pub fn write(&mut self) {
        let Some(w) = self.stdin.as_mut() else { return };
        loop {
            if self.pending.is_empty() {
                self.stdin = None;
                return;
            }
            match w.write(&self.pending) {
                Ok(n) => drop(self.pending.drain(..n)),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(_) => {
                    self.stdin = None;
                    return;
                }
            }
        }
    }

    /// Closes its stdin, as when it has exited.
    pub fn close_input(&mut self) {
        self.stdin = None;
    }

    /// Takes what's in its stdout and stderr now.
    pub fn read(&mut self) {
        self.out.read();
        self.err.read();
    }

    /// Whether either of its outputs is still open.
    pub fn open(&self) -> bool {
        self.out.open() || self.err.open()
    }

    /// Waits up to `wait` for a pipe to be ready.
    pub fn wait(&mut self, wait: Duration) {
        let mut fds: Vec<libc::pollfd> = [self.out.fd(), self.err.fd()].into_iter().flatten().map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
        if let Some(w) = self.stdin.as_ref() {
            fds.push(libc::pollfd { fd: w.as_raw_fd(), events: libc::POLLOUT, revents: 0 });
        }
        // SAFETY: `fds` is a live array of pollfd of the length passed.
        unsafe {
            libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait.as_millis().max(1) as libc::c_int);
        }
    }

    /// What it wrote to stdout and stderr.
    pub(crate) fn output(self) -> (super::Buffer, super::Buffer) {
        (self.out.got, self.err.got)
    }
}

/// One of a child's output pipes, read without blocking until it ends.
struct Drain<R> {
    pipe: Option<R>,
    got: super::Buffer,
}

impl<R: Read + AsRawFd> Drain<R> {
    fn new(pipe: Option<R>, limit: Option<usize>, tail: bool) -> Self {
        if let Some(p) = &pipe {
            nonblocking(p);
        }
        Drain { pipe, got: super::Buffer::new(limit, tail) }
    }

    fn open(&self) -> bool {
        self.pipe.is_some()
    }

    fn fd(&self) -> Option<RawFd> {
        self.pipe.as_ref().map(|p| p.as_raw_fd())
    }

    /// Takes what's in the pipe now. At most a megabyte a call, far more than a pipe holds, so
    /// something writing as fast as it's read can't keep the deadline from being looked at.
    fn read(&mut self) {
        let Some(p) = self.pipe.as_mut() else { return };
        let mut buf = [0u8; 16 * 1024];
        for _ in 0..64 {
            match p.read(&mut buf) {
                Ok(0) => {
                    self.pipe = None;
                    return;
                }
                Ok(n) => self.got.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(_) => {
                    self.pipe = None;
                    return;
                }
            }
        }
    }
}
