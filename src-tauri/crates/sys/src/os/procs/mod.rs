//! The kernel's process table, read without starting `ps`: a process's start, parent, name,
//! terminal, folder, environment, open files and listening ports; and what's asked of a process
//! (signals), of a program as it's started, and of its pipes. procs.rs builds on these and
//! re-exports them; macOS's are `macos.rs`, Linux's (`/proc`) `linux.rs`, Windows' `windows.rs`,
//! and what macOS and Linux do alike through POSIX `posix.rs`.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;
#[cfg(unix)]
mod posix;
#[cfg(unix)]
pub use posix::*;

/// What a process is told (`signal`): POSIX's signals. Windows has none of them; there, those that
/// end a process end it, Continue does nothing (nothing is stopped there), and an interrupt
/// can't be sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// SIGHUP: its terminal went.
    HangUp,
    /// SIGINT: Ctrl-C.
    Interrupt,
    /// SIGTERM: asked to quit.
    Terminate,
    /// SIGKILL.
    Kill,
    /// SIGCONT.
    Continue,
}

/// How much of a write to a child's input went before it was given up on (`write_within`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrote {
    All,
    /// None of it: POSIX says so; Windows can't tell this from `Part`.
    #[cfg_attr(windows, allow(dead_code))]
    Nothing,
    /// Part of it, or on Windows perhaps none: the child reads the rest of a line run into the next.
    Part,
}

/// A process as one look at the whole table finds it: its parent, the CPU it has used, when it
/// started, and its command line, its arguments joined with spaces (`table`).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub pid: u32,
    pub ppid: u32,
    pub cpu_ms: Option<u64>,
    pub started_ms: Option<i64>,
    pub command: String,
}

/// A descriptor passed on through `exec_keeping`: POSIX's number for an open file. Windows has
/// handles instead, and never passes one on this way.
#[cfg(unix)]
pub type Fd = std::os::fd::RawFd;
#[cfg(windows)]
pub type Fd = i32;

/// How many descriptors a process holds, of each kind (`open_kinds`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kinds {
    pub files: usize,
    pub sockets: usize,
    pub pipes: usize,
    /// kqueues, epolls, eventfds and the rest.
    pub other: usize,
}

/// A process and every one under it, as one look found them (`tree`): which they are and the CPU
/// they've used between them. Two looks a moment apart tell a command at rest, waiting on
/// something (you, the network, a timer), from one at work (terminals.rs `Asking`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree {
    /// The process first, then those under it, nearest first.
    pub pids: Vec<u32>,
    /// Nanoseconds of CPU, their own and the kernel's for them, of the processes there now.
    pub cpu_ns: u64,
}

impl Tree {
    /// The most CPU a tree at rest uses between two looks a second apart: a runtime's timers
    /// (Go's, a Node program's) wake now and then, which comes to a few milliseconds.
    pub const AT_REST_NS: u64 = 20_000_000;

    /// Whether nothing happened between `before` and this look: no process started or ended, and
    /// together they used next to no CPU.
    pub fn rested_since(&self, before: &Tree) -> bool {
        self.pids == before.pids && self.cpu_ns.saturating_sub(before.cpu_ns) < Tree::AT_REST_NS
    }
}

/// The most processes a tree is followed to: a command's are a handful.
const TREE_MOST: usize = 256;

/// A process as `ps` lists it: its parent, short name, terminal device and the process group in
/// the foreground of that terminal.
pub(crate) struct Listed {
    pub ppid: u32,
    pub name: String,
    pub tdev: u32,
    pub tpgid: i32,
}

/// Maximum bytes kept for stdout's rolling tail once a bounded command overflows its head cap,
/// so a stdout-only failure still keeps its final diagnostic line without unbounded memory.
const OUT_TAIL_MAX: usize = 8 * 1024;

/// Bounded byte accumulator for a child's stdout or stderr pipe.
///
/// When `limit` is `Some(max)`:
/// - `tail = false` (stdout): keeps the first `max` bytes, plus a rolling suffix of up to
///   `max.min(OUT_TAIL_MAX)` bytes once stdout overflows `max` so a failing command that logs only
///   to stdout still preserves its final diagnostic line.
/// - `tail = true` (stderr): keeps the last `max` bytes.
///
/// Records whether bytes were dropped at the cap so decoding trims any multibyte UTF-8 character
/// split at the boundary instead of introducing `\u{FFFD}`.
pub(crate) struct Buffer {
    bytes: Vec<u8>,
    overflow_tail: Vec<u8>,
    limit: Option<usize>,
    tail: bool,
    truncated: bool,
}

impl Buffer {
    pub(crate) fn new(limit: Option<usize>, tail: bool) -> Self {
        Buffer { bytes: Vec::new(), overflow_tail: Vec::new(), limit, tail, truncated: false }
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        let Some(max) = self.limit else {
            self.bytes.extend_from_slice(chunk);
            return;
        };
        if max == 0 {
            if !chunk.is_empty() {
                self.truncated = true;
            }
            return;
        }
        if !self.tail {
            let room = max.saturating_sub(self.bytes.len());
            if chunk.len() <= room {
                self.bytes.extend_from_slice(chunk);
            } else {
                if room > 0 {
                    self.bytes.extend_from_slice(&chunk[..room]);
                }
                let overflow = &chunk[room..];
                let tail_cap = max.min(OUT_TAIL_MAX);
                if !self.truncated {
                    self.truncated = true;
                    // Seed the rolling tail from the end of `bytes` so a final line straddling
                    // the head cap isn't cut in half.
                    let start = self.bytes.len().saturating_sub(tail_cap);
                    self.overflow_tail.extend_from_slice(&self.bytes[start..]);
                }
                push_tail(&mut self.overflow_tail, overflow, tail_cap);
            }
        } else {
            if self.bytes.len().saturating_add(chunk.len()) > max {
                self.truncated = true;
            }
            push_tail(&mut self.bytes, chunk, max);
        }
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Decodes a head-capped stdout buffer (and its rolling overflow tail, when stdout exceeded
    /// the cap), trimming any incomplete UTF-8 sequence split at the truncation edge.
    pub(crate) fn into_head_and_tail_strings(self) -> (String, Option<String>) {
        let head = if self.truncated { trim_utf8_suffix(&self.bytes) } else { &self.bytes };
        let out = String::from_utf8_lossy(head).into_owned();
        let tail = (self.truncated && !self.overflow_tail.is_empty()).then(|| String::from_utf8_lossy(trim_utf8_prefix(&self.overflow_tail)).into_owned());
        (out, tail)
    }

    /// Decodes a tail-capped stderr buffer, trimming any orphaned UTF-8 continuation bytes left at
    /// the start when prefix bytes were dropped.
    pub(crate) fn into_tail_string(self) -> String {
        let slice = if self.truncated { trim_utf8_prefix(&self.bytes) } else { &self.bytes };
        String::from_utf8_lossy(slice).into_owned()
    }
}

fn push_tail(got: &mut Vec<u8>, chunk: &[u8], max: usize) {
    if max == 0 {
        return;
    }
    if chunk.len() >= max {
        got.clear();
        got.extend_from_slice(&chunk[chunk.len() - max..]);
    } else {
        let drop_n = (got.len() + chunk.len()).saturating_sub(max);
        if drop_n > 0 {
            got.drain(..drop_n);
        }
        got.extend_from_slice(chunk);
    }
}

/// Drops an incomplete trailing UTF-8 multibyte sequence caused by cutting a stream at a byte cap.
pub(crate) fn trim_utf8_suffix(bytes: &[u8]) -> &[u8] {
    let mut cont = 0usize;
    while cont < 3 && cont < bytes.len() && (bytes[bytes.len() - 1 - cont] & 0xC0) == 0x80 {
        cont += 1;
    }
    if cont == bytes.len() {
        return bytes;
    }
    let lead_idx = bytes.len() - 1 - cont;
    let lead = bytes[lead_idx];
    let expected = if lead < 0x80 {
        1
    } else if (lead & 0xE0) == 0xC0 {
        2
    } else if (lead & 0xF0) == 0xE0 {
        3
    } else if (lead & 0xF8) == 0xF0 {
        4
    } else {
        return bytes;
    };
    if cont + 1 < expected {
        &bytes[..lead_idx]
    } else {
        bytes
    }
}

/// Drops orphaned leading UTF-8 continuation bytes caused by keeping only the tail of a byte stream.
pub(crate) fn trim_utf8_prefix(bytes: &[u8]) -> &[u8] {
    let mut drop = 0usize;
    while drop < 3 && drop < bytes.len() && (bytes[drop] & 0xC0) == 0x80 {
        drop += 1;
    }
    &bytes[drop..]
}

/// A process pinned by its PID and kernel start key (microseconds on macOS, ticks since boot on
/// Linux, creation FILETIME on Windows) so later checks and signals never act on a recycled PID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VerifiedProc {
    pub pid: u32,
    pub start_key: u64,
}

/// Non-reaping state of a direct child process (`peek_child`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildState {
    /// Still running.
    Running,
    /// Exited and waiting to be reaped (zombie, still pinning its PID and PGID on POSIX).
    Exited,
    /// Not a direct child of this process (already reaped or never ours).
    NotChild,
}

/// Outcome of attempting to reap a grouped child (`Group::try_reap_child`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupReap {
    /// Leader or group/descendant workers are still alive; keep `Owner::Child`.
    Pending,
    /// Leader and all owned group/descendant workers are confirmed gone and reaped.
    Reaped,
    /// Leader was reaped on Windows, where the Job Object's kernel handle keeps the group pinned.
    #[cfg_attr(unix, allow(dead_code))]
    GroupOnly,
}

/// Whether `proc` is still the same live (non-zombie) process instance.
pub fn verified_alive(proc: VerifiedProc) -> bool {
    proc.pid > 1 && proc_start_key(proc.pid) == Some(proc.start_key) && !is_zombie(proc.pid)
}

/// Sends `sig` to `proc` only after verifying its kernel start key still matches.
pub fn signal_verified(proc: VerifiedProc, sig: Signal) -> bool {
    if proc.pid > 1 && proc_start_key(proc.pid) == Some(proc.start_key) {
        signal(proc.pid, sig).is_ok()
    } else {
        false
    }
}

/// A TCP port one of your processes listens on.
#[derive(Clone, Debug, PartialEq)]
pub struct Listener {
    pub pid: u32,
    pub port: u16,
    /// Where to reach it on this Mac: the address it's bound to, or loopback when it listens on
    /// every address.
    pub addr: std::net::IpAddr,
    /// The executable's short name (`node`), as `ps -c` has it.
    pub name: String,
    /// The folder it runs in.
    pub cwd: std::path::PathBuf,
    pub started_ms: i64,
}
