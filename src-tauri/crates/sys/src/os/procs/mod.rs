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
#[cfg(unix)]
mod start;
#[cfg(unix)]
pub use start::*;
#[cfg(unix)]
mod lifeline;
#[cfg(unix)]
pub use lifeline::Lifeline;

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

/// A process as one look at the whole table finds it: its parent, its terminal as `ps` names it
/// (`ttys004`, or `??` for none), the CPU it has used, when it started, and its command line, its
/// arguments joined with spaces (`table`).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub pid: u32,
    pub ppid: u32,
    pub tty: String,
    pub cpu_ms: Option<u64>,
    pub started_ms: Option<i64>,
    pub command: String,
}

/// The CPU a process has used (`cpu_used`), the kernel's time for it included, in nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuUsed {
    /// Its own.
    pub own_ns: u64,
    /// Its children's that have ended, each with what its own had used as it ended: a child's time
    /// comes here as it's waited for, so a command that came and went between two looks is still
    /// counted. Windows keeps none (0).
    pub ended_ns: u64,
    /// When it started, in the OS's own unit: with its pid, which process it is.
    pub started: u64,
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

#[cfg(any(test, feature = "in-tests"))]
thread_local! {
    /// How many times this thread has asked the kernel of a process in a way that waits for one in
    /// the middle of an exec (macOS's `kinfo_proc`; nothing does elsewhere): what a test holds work
    /// that mustn't wait to.
    pub static WAITING_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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

/// Result of checking a `VerifiedProc` without confusing an unreadable live PID for one that exited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcStatus {
    /// Confirmed the same live (non-zombie) process instance.
    SameAlive,
    /// Confirmed exited, zombie, or replaced by a different process instance.
    Gone,
    /// A live non-zombie process still occupies `pid`, but its start key could not be queried.
    Unknown,
    /// The same process instance, working on exiting (macOS's `P_WEXIT`): it runs nothing more
    /// and isn't signaled, but holds `pid` until it's a zombie, so it's kept until then without
    /// counting toward an unverifiable tree. A worker killed just now reads so for a while: taken
    /// for gone, `take_over` returned with it still there; taken for `Unknown`, one that took long
    /// to end marked its tree unverifiable.
    Exiting,
}

/// Checks whether `proc` is still the same live process, confirmed gone/replaced, or unverifiable.
pub fn verified_status(proc: VerifiedProc) -> ProcStatus {
    if proc.pid <= 1 {
        return ProcStatus::Gone;
    }
    verified_status_inner(proc)
}

/// Whether `proc` is still the same live (non-zombie) process instance.
pub fn verified_alive(proc: VerifiedProc) -> bool {
    verified_status(proc) == ProcStatus::SameAlive
}

/// Sends `sig` to `proc` only after verifying its kernel start key still matches (and on Linux,
/// pinning the process via `pidfd_open` + `pidfd_send_signal` so PID reuse cannot occur between
/// identity verification and signal delivery).
pub fn signal_verified(proc: VerifiedProc, sig: Signal) -> bool {
    if proc.pid <= 1 {
        return false;
    }
    signal_verified_inner(proc, sig)
}

/// Complete ownership state of a process tree exported across `Link::disarm_for_handover`,
/// `procs::take_pending_orphan_reapers`, and `acp::handover::Handed`. Carrying the owned `pid`
/// (`0` once leader ownership is relinquished), `own_group`, `escaped_procs`, and `incomplete`
/// together ensures a relinquished PID can never be re-read from `Link::pid()`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CleanupState {
    pub pid: u32,
    pub own_group: bool,
    pub escaped_procs: Vec<(u32, u64)>,
    pub incomplete: bool,
}

/// Outcome of scanning a process's live descendants (`snapshot_descendants`), preserving every
/// readable descendant even when part of the scan could not be verified complete.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescendantScan {
    pub procs: Vec<VerifiedProc>,
    pub complete: bool,
}

/// Consecutive `ProcStatus::Unknown` checks required before treating an unreadable live PID as
/// persistently unverifiable (so transient `SIGKILL` teardown states like Linux mid-exit procfs
/// reads resolve cleanly to `Gone` on the next poll tick instead of falsely tainting
/// `workers_verified()`; macOS reads one working on exiting, `P_WEXIT`, as `ProcStatus::Exiting`).
const UNKNOWN_CONFIRM_TICKS: u8 = 10;

/// Shared ownership and verified-descendant state for a POSIX process tree (`Group`,
/// `rpc::Owner::Handed`, and `procs::ChildTree`): tracks a direct child leader, its pinned
/// process group (when `own_group` is true), and verified escaped descendants so capture,
/// signaling, non-reaping group checks, and recovery verification follow one set of rules.
pub struct ProcessTree {
    pid: u32,
    own_group: bool,
    captured: bool,
    /// `(proc, consecutive_unknown_checks)`.
    escaped: Vec<(VerifiedProc, u8)>,
    incomplete: bool,
    /// The watcher in the group that ends it should this process go (`Lifeline`): left out of
    /// the group's members, and told to go once the rest have.
    lifeline: Option<Lifeline>,
}

impl ProcessTree {
    pub fn new(pid: u32, own_group: bool) -> Self {
        ProcessTree {
            pid,
            own_group: own_group && pid > 1 && group_of(std::process::id()) != Some(pid),
            captured: false,
            escaped: Vec::new(),
            incomplete: false,
            lifeline: None,
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn own_group(&self) -> bool {
        self.own_group
    }

    /// Whether every owned worker's termination can be verified (requires an owned process group
    /// and complete descendant/identity checks).
    pub fn workers_verified(&self) -> bool {
        self.own_group && !self.incomplete
    }

    pub fn mark_incomplete(&mut self) {
        self.incomplete = true;
    }

    pub fn is_incomplete(&self) -> bool {
        self.incomplete
    }

    /// Permanently relinquishes leader/group ownership once `peek_child` reports `NotChild` (or
    /// when starting from an unowned PID), converting this tree into an escaped-only cleanup that
    /// operates exclusively on verified `escaped` identities and can never signal a recycled PID.
    pub fn drop_leader(&mut self) {
        self.pid = 0;
        self.own_group = false;
        self.incomplete = true;
        // The group is let go of, its watcher with it: what's left of it is the watcher's to end.
        self.lifeline = None;
    }

    /// The watcher that ends the group should this process go, if it has one.
    pub fn lifeline(&mut self) -> Option<&mut Lifeline> {
        self.lifeline.as_mut()
    }

    /// Takes `lifeline` as the group's watcher: a server hand-over's (`Lifeline::from_handed`), or
    /// the one started with the group. A group has one, and only one this tree owns: another is
    /// told to go, leaving the group be.
    pub fn keep_lifeline(&mut self, mut lifeline: Lifeline) {
        if self.lifeline.is_some() || !self.own_group {
            lifeline.release();
            return;
        }
        self.lifeline = Some(lifeline);
    }

    /// What's left in the group once its work is done: the leader, a zombie until reaped, and the
    /// watcher, which stays until it's told to go.
    fn spared(&self) -> [u32; 2] {
        [self.pid, self.lifeline.as_ref().map_or(0, Lifeline::pid)]
    }

    /// Tells the watcher to go once the rest of the group has, and whether it has gone: the
    /// leader is reaped only after it, so the group the watcher would signal is never another's.
    fn release_lifeline(&mut self) -> bool {
        let Some(lifeline) = self.lifeline.as_mut() else { return true };
        lifeline.release();
        if !lifeline.try_reap() {
            return false;
        }
        self.lifeline = None;
        true
    }

    /// Whether any escaped descendant identities remain retained (including transient `Unknown`
    /// entries awaiting confirmation ticks).
    pub(crate) fn has_retained_escaped(&self) -> bool {
        !self.escaped.is_empty()
    }

    /// Seeds previously captured escaped descendant identities and incomplete state (e.g. carried
    /// across a server `exec` handover after an `abort()` or `take_over` timeout).
    pub fn seed_escaped(&mut self, procs: &[(u32, u64)], incomplete: bool) {
        if incomplete {
            self.incomplete = true;
        }
        for &(pid, start_key) in procs {
            let vp = VerifiedProc { pid, start_key };
            if pid > 1 && !self.escaped.iter().any(|(p, _)| *p == vp) {
                self.escaped.push((vp, 0));
            }
        }
    }

    /// Exports the tree's owned `pid` (`0` after `drop_leader`), `own_group`, `escaped_procs`,
    /// and `incomplete` flag for carrying pending cleanup across `exec`.
    pub fn export_state(&self) -> CleanupState {
        CleanupState {
            pid: self.pid,
            own_group: self.own_group,
            escaped_procs: self.escaped.iter().map(|(p, _)| (p.pid, p.start_key)).collect(),
            incomplete: self.incomplete,
        }
    }

    /// Captures verified live descendants once before stdin EOF or killing, confirming direct-child
    /// ownership first so an externally reaped/recycled PID's tree is never enumerated.
    pub fn capture_once(&mut self) {
        if self.captured {
            return;
        }
        self.captured = true;
        if self.pid <= 1 {
            return;
        }
        match peek_child(self.pid) {
            ChildState::NotChild => self.drop_leader(),
            ChildState::Exited => {}
            ChildState::Running => self.scan_descendants(),
        }
    }

    /// Merges newly spawned live descendants while the direct child is still running (e.g. during
    /// graceful stdin-EOF disposal before force-killing). Permanently drops leader ownership if
    /// `peek_child` reports `NotChild`.
    pub fn capture_refresh(&mut self) {
        self.captured = true;
        if self.pid <= 1 {
            return;
        }
        match peek_child(self.pid) {
            ChildState::Running => self.scan_descendants(),
            ChildState::Exited => {}
            ChildState::NotChild => self.drop_leader(),
        }
    }

    fn scan_descendants(&mut self) {
        if is_zombie(self.pid) {
            return;
        }
        let scan = snapshot_descendants(self.pid);
        for proc in scan.procs {
            if !self.escaped.iter().any(|(p, _)| *p == proc) {
                self.escaped.push((proc, 0));
            }
        }
        if !scan.complete {
            self.incomplete = true;
        }
    }

    /// Drops escaped descendants confirmed gone/replaced; retains exiting ones until they've gone,
    /// and transient `Unknown` entries (such as processes mid-`SIGKILL` teardown) without
    /// signaling them until they either resolve to `Gone` or persist for `UNKNOWN_CONFIRM_TICKS`,
    /// at which point verification is marked incomplete and the entry is dropped so the reaper
    /// does not spin forever (`prune_step`).
    pub fn prune_escaped(&mut self) {
        let mut incomplete = false;
        self.escaped.retain_mut(|(p, unknown_ticks)| match prune_step(verified_status(*p), *unknown_ticks) {
            Prune::Keep(ticks) => {
                *unknown_ticks = ticks;
                true
            }
            Prune::Drop => false,
            Prune::DropUnverified => {
                incomplete = true;
                false
            }
        });
        if incomplete {
            self.incomplete = true;
        }
    }

    /// Signals tracked escaped descendants confirmed `SameAlive` (skipping entries currently in
    /// transient `Unknown` state). Marks verification incomplete if a confirmed live descendant
    /// cannot be safely signaled (e.g. Linux kernel without `pidfd_open`).
    pub fn kill_escaped(&mut self) -> bool {
        self.prune_escaped();
        let mut ok = true;
        for &(proc, unknown_ticks) in &self.escaped {
            if unknown_ticks == 0 && !signal_verified(proc, Signal::Kill) && verified_status(proc) == ProcStatus::SameAlive {
                self.incomplete = true;
                ok = false;
            }
        }
        ok
    }

    /// Captures descendants if needed, kills the pinned process group (when owned and still our
    /// direct child), kills verified escaped descendants, and kills the leader via `kill_leader`.
    /// When leader ownership has been relinquished (`pid == 0`), operates on `escaped` only.
    pub fn kill_tree(&mut self, kill_leader: impl FnOnce() -> bool) -> bool {
        if self.pid <= 1 {
            return self.kill_escaped();
        }
        self.capture_once();
        if self.pid <= 1 {
            return self.kill_escaped();
        }
        let child_state = peek_child(self.pid);
        if child_state == ChildState::NotChild {
            self.drop_leader();
            return self.kill_escaped();
        }
        let mut ok = true;
        if self.own_group {
            // macOS returns `EPERM` from `kill(-pgid, SIGKILL)` and `kill(-pgid, 0)` when only a
            // zombie leader remains in `pgid`; treat that as an error only when the leader is
            // still alive or another non-zombie group member may remain.
            if signal_group(self.pid, Signal::Kill).is_err()
                && ((!is_zombie(self.pid) && group_alive(self.pid)) || other_group_members(self.pid, &self.spared()) != Some(false))
            {
                ok = false;
            }
        }
        if !self.kill_escaped() {
            ok = false;
        }
        if !kill_leader() {
            ok = false;
        }
        ok
    }

    /// Checks whether the direct child leader, every other non-zombie member of its pinned process
    /// group, and every verified escaped descendant have exited, reaping the leader via
    /// `reap_leader` ONLY once the group and escaped list are empty so PGID `pid` stays pinned.
    pub fn try_reap_tree(&mut self, reap_leader: impl FnOnce() -> bool) -> bool {
        self.prune_escaped();
        if self.pid <= 1 {
            return self.escaped.is_empty();
        }
        match peek_child(self.pid) {
            ChildState::Running => false,
            ChildState::Exited => {
                if !self.escaped.is_empty() {
                    return false;
                }
                if self.own_group && other_group_members(self.pid, &self.spared()) != Some(false) {
                    return false;
                }
                if !self.release_lifeline() {
                    return false;
                }
                reap_leader()
            }
            ChildState::NotChild => {
                // Leader is no longer our child: relinquish it permanently without invoking
                // `reap_leader` on the stale numeric PID, and finish only once escaped workers clear.
                self.drop_leader();
                self.escaped.is_empty()
            }
        }
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn kill_escaped_readonly(&self) {
        for &(proc, _) in &self.escaped {
            signal_verified(proc, Signal::Kill);
        }
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn any_escaped_alive(&self) -> bool {
        self.escaped.iter().any(|&(p, _)| verified_status(p) == ProcStatus::SameAlive)
    }

    #[cfg(all(test, target_os = "macos"))]
    fn push_escaped_for_test(&mut self, proc: VerifiedProc) {
        self.escaped.push((proc, 0));
    }
}

/// What `ProcessTree::prune_escaped` does with one escaped descendant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prune {
    /// Kept, with its count of consecutive unreadable checks.
    Keep(u8),
    Drop,
    /// Dropped after `UNKNOWN_CONFIRM_TICKS` unreadable checks: the tree can't be verified.
    DropUnverified,
}

/// What a prune does with an escaped descendant read as `status`, after `unknown_ticks`
/// consecutive unreadable checks.
fn prune_step(status: ProcStatus, unknown_ticks: u8) -> Prune {
    match status {
        ProcStatus::SameAlive | ProcStatus::Exiting => Prune::Keep(0),
        ProcStatus::Gone => Prune::Drop,
        ProcStatus::Unknown if unknown_ticks.saturating_add(1) >= UNKNOWN_CONFIRM_TICKS => Prune::DropUnverified,
        ProcStatus::Unknown => Prune::Keep(unknown_ticks + 1),
    }
}

#[cfg(test)]
mod proc_tree_tests {
    use super::*;

    /// A worker working on exiting is kept until it has gone, however long that takes, and never
    /// counts toward an unverifiable tree; one that can't be read is, once it has stayed so.
    /// A command that came and went is counted in what waited for it (Windows keeps no such count).
    #[test]
    fn cpu_used_counts_a_child_that_ended() {
        let me = std::process::id();
        let before = cpu_used(me).expect("this process is there");
        let since = std::time::Instant::now();
        loop {
            let mut busy = spawn(std::process::Command::new(if crate::os::is_windows() { "cmd" } else { "/bin/sh" }).args(if crate::os::is_windows() { ["/c", "ver"] } else { ["-c", "i=0; while [ $i -lt 100000 ]; do i=$((i+1)); done"] }).stdout(std::process::Stdio::null())).unwrap();
            busy.wait().unwrap();
            let now = cpu_used(me).unwrap();
            assert_eq!(now.started, before.started, "the same process");
            assert!(now.own_ns >= before.own_ns);
            if crate::os::is_windows() {
                assert_eq!(now.ended_ns, 0);
                return;
            }
            if now.ended_ns > before.ended_ns {
                return;
            }
            assert!(since.elapsed() < std::time::Duration::from_secs(120), "never counted");
        }
    }

    #[test]
    fn an_exiting_worker_is_kept_until_gone_and_never_unverified() {
        for ticks in [0, 1, UNKNOWN_CONFIRM_TICKS - 1, UNKNOWN_CONFIRM_TICKS + 5] {
            assert_eq!(prune_step(ProcStatus::Exiting, ticks), Prune::Keep(0));
        }
        assert_eq!(prune_step(ProcStatus::SameAlive, 3), Prune::Keep(0));
        assert_eq!(prune_step(ProcStatus::Gone, 0), Prune::Drop);
        assert_eq!(prune_step(ProcStatus::Unknown, 0), Prune::Keep(1));
        assert_eq!(prune_step(ProcStatus::Unknown, UNKNOWN_CONFIRM_TICKS - 2), Prune::Keep(UNKNOWN_CONFIRM_TICKS - 1));
        assert_eq!(prune_step(ProcStatus::Unknown, UNKNOWN_CONFIRM_TICKS - 1), Prune::DropUnverified);
    }

    #[test]
    fn verified_status_and_process_tree_carry_unknown_and_unowned_pid_as_incomplete() {
        // PID 1 (init/launchd) is alive and non-zombie, but on macOS `proc_pidinfo` refuses it
        // (`None`) while on Linux `/proc/1/stat` is readable with a different start_key. Verify
        // both the `ProcStatus` contract and `ProcessTree::capture_once` ownership check.
        let unowned = ProcessTree::new(1, true);
        assert!(!unowned.own_group());
        assert!(!unowned.workers_verified());

        // A live PID that is not our direct child (our own PID) must never be enumerated, must
        // permanently drop leader ownership (`pid == 0`), and must mark verification incomplete.
        let me = std::process::id();
        let mut not_child = ProcessTree::new(me, true);
        not_child.capture_once();
        assert_eq!(not_child.pid(), 0, "NotChild must permanently drop leader PID so retries never signal a recycled PID");
        assert!(!not_child.own_group());
        assert!(!not_child.workers_verified());
        // Escaped-only cleanup after `drop_leader` must never invoke `kill_leader` or `reap_leader`.
        let mut leader_killed = false;
        let _ = not_child.kill_tree(|| {
            leader_killed = true;
            true
        });
        assert!(!leader_killed, "escaped-only ProcessTree must never signal leader");

        // `try_reap_tree` and `capture_refresh` on a non-child PID must drop ownership permanently
        // without invoking `reap_leader`.
        let mut not_child_reap = ProcessTree::new(me, true);
        let mut leader_reaped = false;
        assert!(not_child_reap.try_reap_tree(|| {
            leader_reaped = true;
            true
        }));
        assert!(!leader_reaped, "NotChild must never invoke reap_leader on an unowned PID");
        assert_eq!(not_child_reap.pid(), 0);
        assert_eq!(not_child_reap.export_state().pid, 0);

        let mut not_child_refresh = ProcessTree::new(me, true);
        not_child_refresh.capture_refresh();
        assert_eq!(not_child_refresh.pid(), 0, "capture_refresh must permanently drop leader on NotChild");
        assert!(!not_child_refresh.workers_verified());

        // On macOS, PID 1 is alive (`EPERM`) and `proc_start_key(1)` returns `None`, so
        // `verified_status` reports `ProcStatus::Unknown` and `prune_escaped` marks `incomplete`.
        #[cfg(target_os = "macos")]
        {
            let p = VerifiedProc { pid: 1, start_key: 12345 };
            // `pid <= 1` is treated as `Gone` by guard; find a live non-owned process if present,
            // or verify the Unknown path via `verified_status` on any root daemon (`pid > 1`).
            assert_eq!(verified_status(p), ProcStatus::Gone);
            // PID 0/1 are guarded; check our own PID with a mismatched key returns Gone.
            assert_eq!(verified_status(VerifiedProc { pid: me, start_key: 0 }), ProcStatus::Gone);
            let my_key = proc_start_key(me).expect("start key for self");
            assert_eq!(verified_status(VerifiedProc { pid: me, start_key: my_key }), ProcStatus::SameAlive);
            // Any live root-owned PID > 1 (e.g. launchd/syslogd/etc.) has `alive == true` and
            // `proc_start_key == None`, exercising `ProcStatus::Unknown` -> `incomplete = true`.
            if let Some(root_pid) = (2u32..500).find(|&pid| alive(pid) && !is_zombie(pid) && proc_start_key(pid).is_none()) {
                assert_eq!(verified_status(VerifiedProc { pid: root_pid, start_key: 1 }), ProcStatus::Unknown);
                let mut tree = ProcessTree::new(999_999, true);
                assert!(tree.workers_verified());
                tree.push_escaped_for_test(VerifiedProc { pid: root_pid, start_key: 1 });
                // First prune keeps the entry pending (does not falsely report gone or immediately
                // taint a transient teardown); sustained `Unknown` marks `incomplete` and drops it.
                tree.prune_escaped();
                assert!(tree.workers_verified(), "single transient Unknown stays pending before confirming");
                for _ in 1..UNKNOWN_CONFIRM_TICKS {
                    tree.prune_escaped();
                }
                assert!(!tree.workers_verified(), "sustained ProcStatus::Unknown must mark ProcessTree incomplete");
                assert!(!tree.any_escaped_alive(), "Unknown PID is dropped after marking incomplete so reaper does not spin");
            }
        }
    }
}

/// A TCP socket one of your processes holds with a given port at one end (`sockets_on`): the
/// listener, a connection it accepted, or one connected to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Socket {
    pub pid: u32,
    pub local: std::net::SocketAddr,
    /// The other end; unspecified for a listener.
    pub remote: std::net::SocketAddr,
    pub listening: bool,
    /// Connected at both ends (TCP's ESTABLISHED).
    pub open: bool,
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
