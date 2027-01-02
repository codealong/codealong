//! The process table on Linux, read from `/proc` as `ps` reads it: a process's `stat` line (its
//! parent, terminal, foreground group and start), its `cwd`, `environ` and `fd` links, and the
//! kernel's tables of TCP sockets (`/proc/net/tcp`, `tcp6`). A process's `stat`, `cwd` and
//! `fd` are only yours to read for your own processes, as macOS answers.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{Listed, Listener};

/// The fields of `/proc/<pid>/stat` read here.
#[derive(Debug, PartialEq)]
struct Stat {
    name: String,
    zombie: bool,
    ppid: u32,
    pgrp: u32,
    /// The terminal's device number as the kernel encodes it, 0 for none.
    tty_nr: u32,
    tpgid: i32,
    /// When it started, in clock ticks since boot.
    start_ticks: u64,
    /// The CPU it has used, and its children that were waited for have, in clock ticks.
    own_ticks: u64,
    ended_ticks: u64,
}

/// `pid (name) state ppid pgrp session tty_nr tpgid … utime stime cutime cstime … starttime …`. The name is in parentheses
/// and may hold spaces, parentheses, or non-UTF-8 bytes, so the fields after it are parsed from
/// raw bytes after the last `)`.
fn parse_stat_bytes(bytes: &[u8]) -> Option<Stat> {
    let open = bytes.iter().position(|&b| b == b'(')?;
    let close = bytes.iter().rposition(|&b| b == b')')?;
    if close <= open {
        return None;
    }
    let name = String::from_utf8_lossy(&bytes[open + 1..close]).into_owned();
    let rest = std::str::from_utf8(bytes.get(close + 1..)?).ok()?;
    // The fields from the third (state) on.
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks = |at: usize| f.get(at).and_then(|t| t.parse::<u64>().ok());
    Some(Stat {
        name,
        zombie: *f.first()? == "Z",
        ppid: f.get(1)?.parse().ok()?,
        pgrp: f.get(2)?.parse().ok()?,
        tty_nr: f.get(4)?.parse::<i64>().ok()? as u32,
        tpgid: f.get(5)?.parse().ok()?,
        start_ticks: f.get(19)?.parse().ok()?,
        own_ticks: ticks(11)? + ticks(12)?,
        ended_ticks: ticks(13)? + ticks(14)?,
    })
}

/// Linux has `ps`, which procs.rs runs for the whole table and parses.
pub fn table() -> Option<Vec<super::Row>> {
    None
}

/// The CPU a process has used and its ended children have (`super::CpuUsed`). None once it's gone.
pub fn cpu_used(pid: u32) -> Option<super::CpuUsed> {
    let s = stat(pid)?;
    // SAFETY: sysconf only reads a setting.
    let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|&hz| hz > 0)?;
    let ns = |ticks: u64| ticks.saturating_mul(1_000_000_000 / hz);
    Some(super::CpuUsed { own_ns: ns(s.own_ticks), ended_ns: ns(s.ended_ticks), started: s.start_ticks })
}

/// Linux holds no process answerable for another; the ones above it say whose it is.
pub fn responsible(_pid: u32) -> Option<u32> {
    None
}

enum StatRead {
    Ok(Stat),
    Gone,
    Unreadable,
}

fn read_stat(pid: u32) -> StatRead {
    match std::fs::read(format!("/proc/{pid}/stat")) {
        // procfs can return 0 bytes when a process exits between `open` and `read`.
        Ok(bytes) if bytes.is_empty() => StatRead::Gone,
        Ok(bytes) => match parse_stat_bytes(&bytes) {
            Some(s) => StatRead::Ok(s),
            None if !super::alive(pid) => StatRead::Gone,
            None => StatRead::Unreadable,
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH) => StatRead::Gone,
        Err(_) => StatRead::Unreadable,
    }
}

/// Checks `proc` from a single `/proc/<pid>/stat` read so start ticks and zombie state are read
/// atomically without confusing a vanished process for an unreadable live one. Under Linux
/// `hidepid=2`, a live process whose credentials changed returns `ENOENT`, so `StatRead::Gone`
/// checks `alive(proc.pid)` before confirming `Gone`.
pub(crate) fn verified_status_inner(proc: super::VerifiedProc) -> super::ProcStatus {
    match read_stat(proc.pid) {
        StatRead::Ok(s) => {
            if s.start_ticks == proc.start_key && !s.zombie {
                super::ProcStatus::SameAlive
            } else {
                super::ProcStatus::Gone
            }
        }
        StatRead::Gone => {
            if super::alive(proc.pid) {
                super::ProcStatus::Unknown
            } else {
                super::ProcStatus::Gone
            }
        }
        StatRead::Unreadable => {
            if super::alive(proc.pid) && !is_zombie(proc.pid) {
                super::ProcStatus::Unknown
            } else {
                super::ProcStatus::Gone
            }
        }
    }
}

fn stat(pid: u32) -> Option<Stat> {
    match read_stat(pid) {
        StatRead::Ok(s) => Some(s),
        StatRead::Gone | StatRead::Unreadable => None,
    }
}

/// When this machine booted, in epoch seconds (`/proc/stat`'s `btime`), and the clock's ticks a
/// second, which a process's start is counted in.
fn boot() -> Option<(i64, i64)> {
    static BOOT: OnceLock<Option<(i64, i64)>> = OnceLock::new();
    *BOOT.get_or_init(|| {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let btime = stat.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())?;
        // SAFETY: sysconf only reads a setting.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        (hz > 0).then_some((btime, hz as i64))
    })
}

pub fn proc_start_ms(pid: u32) -> Option<i64> {
    let (btime, hz) = boot()?;
    Some(btime * 1000 + stat(pid)?.start_ticks as i64 * 1000 / hz)
}

/// Process start identity key (`starttime` in kernel clock ticks since boot) for PID-reuse verification.
pub fn proc_start_key(pid: u32) -> Option<u64> {
    stat(pid).map(|s| s.start_ticks)
}

/// Sends `sig` to `proc` via Linux `pidfd_open` + `pidfd_send_signal`, verifying `proc_start_key`
/// while holding the open pidfd so PID reuse cannot occur between identity verification and signal
/// delivery. Never falls back to unpinned numeric-PID `kill` if `pidfd_open` is unavailable.
pub(crate) fn signal_verified_inner(proc: super::VerifiedProc, sig: super::Signal) -> bool {
    // SAFETY: `pidfd_open` takes a pid and flags (0) and returns an owned fd or -1.
    let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, proc.pid as libc::c_long, 0 as libc::c_long) } as libc::c_int;
    if pidfd < 0 {
        return false;
    }
    let ok = if proc_start_key(proc.pid) == Some(proc.start_key) {
        let sig_num = super::signal_number(sig);
        // SAFETY: `pidfd` is an open pidfd owned by this function; `siginfo` is null and `flags` is 0.
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, pidfd as libc::c_long, sig_num as libc::c_long, std::ptr::null::<libc::c_void>(), 0 as libc::c_long) == 0 }
    } else {
        false
    };
    // SAFETY: `pidfd` is owned exclusively by this function and closed once.
    unsafe { libc::close(pidfd) };
    ok
}

/// Whether any non-zombie process but those in `exclude` currently belongs to process group `pgid`.
/// Uses `getpgid` to rule out unreadable unrelated processes under `hidepid=1`, returning `None`
/// only when `/proc` cannot be enumerated or an unreadable live process cannot be ruled out of
/// `pgid`.
pub fn other_group_members(pgid: u32, exclude: &[u32]) -> Option<bool> {
    if pgid <= 1 {
        return Some(false);
    }
    let entries = std::fs::read_dir("/proc").ok()?;
    for entry in entries {
        let entry = entry.ok()?;
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if exclude.contains(&pid) {
            continue;
        }
        match read_stat(pid) {
            StatRead::Ok(s) => {
                if s.pgrp == pgid && !s.zombie {
                    return Some(true);
                }
            }
            StatRead::Gone => {}
            StatRead::Unreadable => match super::group_of(pid) {
                Some(g) if g != pgid => {}
                Some(_) => return Some(true),
                None if !super::alive(pid) => {}
                None => return None,
            },
        }
    }
    Some(false)
}

/// Captures verified live descendants of `root_pid` (including any that moved into a different
/// process group or session via `setpgid`/`setsid`), checking parent-child links against monotonic
/// kernel start ticks. Preserves all readable descendants even when `/proc` encounters an
/// unreadable entry or truncation, setting `complete = false` so callers still kill observed
/// workers while withholding automatic recovery.
pub fn snapshot_descendants(root_pid: u32) -> super::DescendantScan {
    if root_pid <= 1 || is_zombie(root_pid) {
        return super::DescendantScan { procs: Vec::new(), complete: true };
    }
    let Some(root_start) = proc_start_key(root_pid) else {
        return super::DescendantScan { procs: Vec::new(), complete: is_zombie(root_pid) };
    };
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return super::DescendantScan { procs: Vec::new(), complete: false };
    };
    let mut complete = true;
    let mut by_ppid: HashMap<u32, Vec<(u32, u64, bool)>> = HashMap::new();
    for entry in entries {
        let Ok(entry) = entry else {
            complete = false;
            continue;
        };
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        match read_stat(pid) {
            StatRead::Ok(s) => by_ppid.entry(s.ppid).or_default().push((pid, s.start_ticks, s.zombie)),
            StatRead::Gone => {}
            StatRead::Unreadable => {
                // Keep scanning so readable descendants are still returned; mark incomplete only
                // if the unreadable entry is still live (not a process that vanished mid-read).
                if super::alive(pid) {
                    complete = false;
                }
            }
        }
    }
    // Verify `root_pid` still refers to the same process instance (either running or un-reaped
    // zombie). If its start key changed mid-scan, `by_ppid` could hold children of a replacement
    // root process, so discard this scan's candidates and keep only previously verified workers.
    if proc_start_key(root_pid) != Some(root_start) {
        return super::DescendantScan { procs: Vec::new(), complete: false };
    }
    walk_descendants(root_pid, root_start, &by_ppid, complete, |pid, start| proc_start_key(pid) == Some(start))
}

/// Walks `by_ppid` from `(root_pid, root_start)`, validating each intermediate parent's identity
/// via `parent_still_matches` before accepting its children so a recycled intermediate parent PID
/// during `/proc` enumeration can never cause an unrelated replacement process's children to be
/// signaled.
fn walk_descendants(
    root_pid: u32,
    root_start: u64,
    by_ppid: &HashMap<u32, Vec<(u32, u64, bool)>>,
    mut complete: bool,
    mut parent_still_matches: impl FnMut(u32, u64) -> bool,
) -> super::DescendantScan {
    let mut seen = std::collections::HashSet::from([root_pid]);
    let mut queue = vec![(root_pid, root_start)];
    let mut out = Vec::new();
    let mut idx = 0;
    while idx < queue.len() {
        let (parent_pid, parent_start) = queue[idx];
        idx += 1;
        let Some(children) = by_ppid.get(&parent_pid) else { continue };
        if parent_pid != root_pid && !parent_still_matches(parent_pid, parent_start) {
            complete = false;
            continue;
        }
        for &(kid, kid_start, zombie) in children {
            if kid_start < parent_start || !seen.insert(kid) {
                continue;
            }
            if out.len() >= 1024 {
                complete = false;
                return super::DescendantScan { procs: out, complete };
            }
            if !zombie {
                out.push(super::VerifiedProc { pid: kid, start_key: kid_start });
            }
            queue.push((kid, kid_start));
        }
    }
    super::DescendantScan { procs: out, complete }
}

pub fn parent_pid(pid: u32) -> Option<u32> {
    stat(pid).map(|s| s.ppid).filter(|&p| p > 0)
}

/// Whether `pid` has exited and is waiting to be reaped (zombie, state `Z` in `/proc/<pid>/stat`).
pub fn is_zombie(pid: u32) -> bool {
    stat(pid).is_some_and(|s| s.zombie)
}

/// As macOS's process table has it, a process without a terminal on NODEV (all ones).
pub(crate) fn listed(pid: u32) -> Option<Listed> {
    let s = stat(pid)?;
    Some(Listed { ppid: s.ppid, name: s.name, tdev: if s.tty_nr == 0 { u32::MAX } else { s.tty_nr }, tpgid: s.tpgid })
}

/// A process's parent and name, for any process.
pub(crate) fn parent_and_name(pid: u32) -> Option<(u32, String)> {
    listed(pid).map(|l| (l.ppid, l.name))
}

/// The device a terminal's number names, as `ps` names it: a pseudo-terminal's `/dev/pts/<n>`
/// (majors 136 to 143), else the one the kernel's table of terminal drivers has for it
/// (`/proc/tty/drivers`: a console's `/dev/tty<n>`, a serial line's `/dev/ttyS<n>`), checked
/// against the device itself.
fn tty_path(tty_nr: u32) -> Option<PathBuf> {
    let major = (tty_nr >> 8) & 0xfff;
    let minor = (tty_nr & 0xff) | ((tty_nr >> 12) & 0xfff00);
    if (136..=143).contains(&major) {
        return Some(PathBuf::from(format!("/dev/pts/{}", (major - 136) * 256 + minor)));
    }
    let drivers = std::fs::read_to_string("/proc/tty/drivers").ok()?;
    let device = libc::makedev(major, minor);
    named_by_driver(&drivers, major, minor).into_iter().find(|p| std::fs::metadata(p).is_ok_and(|m| m.rdev() == device))
}

/// What the drivers table may name a device: a driver of one device by its path, and one of a
/// range by its prefix and a number, which counts from the range's start for some (serial
/// lines' `/dev/ttyS 4 64-111`: 4:65 is `/dev/ttyS1`) and is the minor for others (consoles'
/// `/dev/tty 4 1-63`: 4:2 is `/dev/tty2`).
fn named_by_driver(drivers: &str, major: u32, minor: u32) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in drivers.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(dev), Some(Ok(maj)), Some(range)) = (f.get(1), f.get(2).map(|m| m.parse::<u32>()), f.get(3)) else { continue };
        let (first, last) = range.split_once('-').unwrap_or((range, range));
        let (Ok(first), Ok(last)) = (first.parse::<u32>(), last.parse::<u32>()) else { continue };
        if maj != major || !(first..=last).contains(&minor) {
            continue;
        }
        if first == last {
            out.push(PathBuf::from(dev));
        } else {
            out.extend([format!("{dev}{minor}"), format!("{dev}{}", minor - first)].map(PathBuf::from));
        }
    }
    out
}

pub fn tty(pid: u32) -> Option<PathBuf> {
    let s = stat(pid)?;
    (s.tty_nr != 0).then(|| tty_path(s.tty_nr)).flatten()
}

/// `tty`, which waits on no process here, whoever's it is.
pub fn your_tty(pid: u32) -> Option<PathBuf> {
    tty(pid)
}

/// A listening socket in `/proc/net/tcp` or `tcp6`: its inode, port and address.
fn parse_net_tcp(table: &str) -> Vec<(u64, u16, std::net::IpAddr)> {
    const LISTEN: &str = "0A";
    table
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.get(3)? != &LISTEN {
                return None;
            }
            let (addr, port) = f.get(1)?.split_once(':')?;
            let port = u16::from_str_radix(port, 16).ok()?;
            let inode = f.get(9)?.parse().ok()?;
            Some((inode, port, kernel_addr(addr)?))
        })
        .collect()
}

/// An address as the kernel writes it there: each 32-bit word in hex, in the machine's order.
/// One bound to every address is reached through loopback.
fn kernel_addr(hex: &str) -> Option<std::net::IpAddr> {
    let words: Vec<u32> = (0..hex.len() / 8).map(|i| u32::from_str_radix(hex.get(i * 8..i * 8 + 8)?, 16).ok()).collect::<Option<_>>()?;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
    match bytes.len() {
        4 => {
            let a = std::net::Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]);
            Some(if a.is_unspecified() { std::net::Ipv4Addr::LOCALHOST.into() } else { a.into() })
        }
        16 => {
            let a = std::net::Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?);
            Some(if a.is_unspecified() { std::net::Ipv6Addr::LOCALHOST.into() } else { a.into() })
        }
        _ => None,
    }
}

/// The inode of a descriptor that's a socket, from its link (`socket:[1234]`).
fn socket_inode(link: &Path) -> Option<u64> {
    link.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
}

pub fn listeners() -> Vec<Listener> {
    let mut sockets: HashMap<u64, (u16, std::net::IpAddr)> = HashMap::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for (inode, port, addr) in parse_net_tcp(&std::fs::read_to_string(table).unwrap_or_default()) {
            sockets.insert(inode, (port, addr));
        }
    }
    if sockets.is_empty() {
        return Vec::new();
    }
    // SAFETY: getuid can't fail.
    let me = unsafe { libc::getuid() };
    let Ok(procs) = std::fs::read_dir("/proc") else { return Vec::new() };
    let mut out = Vec::new();
    for entry in procs.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if entry.metadata().ok().map(|m| m.uid()) != Some(me) {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else { continue };
        let mut ports: Vec<(u16, std::net::IpAddr)> = Vec::new();
        for fd in fds.flatten() {
            let Some((port, addr)) = std::fs::read_link(fd.path()).ok().as_deref().and_then(socket_inode).and_then(|i| sockets.get(&i)) else { continue };
            match ports.iter_mut().find(|(p, _)| p == port) {
                // Listening on both families: IPv4 is reached the same way everywhere.
                Some(have) if have.1.is_ipv6() && addr.is_ipv4() => have.1 = *addr,
                Some(_) => {}
                None => ports.push((*port, *addr)),
            }
        }
        if ports.is_empty() {
            continue;
        }
        let name = stat(pid).map(|s| s.name).unwrap_or_default();
        let cwd = cwd_of(pid).unwrap_or_default();
        let started_ms = proc_start_ms(pid).unwrap_or(0);
        out.extend(ports.into_iter().map(|(port, addr)| Listener { pid, port, addr, name: name.clone(), cwd: cwd.clone(), started_ms }));
    }
    out
}

/// A process and every one under it, with the CPU they've used: each one's children from its
/// threads' `task/<tid>/children`, and its CPU from its `stat` (`utime` and `stime`, the
/// fourteenth and fifteenth fields, in clock ticks). None when the process has gone.
pub fn tree(pid: u32) -> Option<super::Tree> {
    let mut pids = vec![pid];
    let mut i = 0;
    while i < pids.len() && pids.len() < super::TREE_MOST {
        let mut kids = Vec::new();
        for task in std::fs::read_dir(format!("/proc/{}/task", pids[i])).into_iter().flatten().flatten() {
            let listed = std::fs::read_to_string(task.path().join("children")).unwrap_or_default();
            kids.extend(listed.split_whitespace().filter_map(|k| k.parse::<u32>().ok()));
        }
        for k in kids {
            if !pids.contains(&k) {
                pids.push(k);
            }
        }
        i += 1;
    }
    pids.truncate(super::TREE_MOST);
    let hz = boot().map_or(100, |(_, hz)| hz).max(1) as u64;
    let mut ticks: u64 = 0;
    for (at, &p) in pids.iter().enumerate() {
        match std::fs::read_to_string(format!("/proc/{p}/stat")).ok().and_then(|l| cpu_ticks(&l)) {
            Some(t) => ticks = ticks.saturating_add(t),
            None if at == 0 => return None,
            // One that ended between the listing and now: the next look won't list it.
            None => {}
        }
    }
    Some(super::Tree { pids, cpu_ns: ticks.saturating_mul(1_000_000_000 / hz) })
}

/// A `stat` line's `utime` and `stime` together, counted from the last `)` as `parse_stat` does.
fn cpu_ticks(line: &str) -> Option<u64> {
    let f: Vec<&str> = line.get(line.rfind(')')? + 1..)?.split_whitespace().collect();
    Some(f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)
}

/// The files it has open: its descriptors that link to a path, not a socket, pipe or the like.
/// What each of `/proc/<pid>/fd`'s links names: a path, `socket:[…]`, `pipe:[…]`, or an
/// `anon_inode:` (an eventfd or epoll), counted as the others. Reading the folder takes a
/// descriptor of its own, which a process out of them doesn't have: then None.
pub fn open_kinds(pid: u32) -> Option<super::Kinds> {
    let mut kinds = super::Kinds::default();
    for fd in std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?.flatten() {
        let Ok(to) = std::fs::read_link(fd.path()) else { continue };
        let to = to.to_string_lossy();
        if to.starts_with('/') {
            kinds.files += 1;
        } else if to.starts_with("socket:") {
            kinds.sockets += 1;
        } else if to.starts_with("pipe:") {
            kinds.pipes += 1;
        } else {
            kinds.other += 1;
        }
    }
    Some(kinds)
}

pub fn open_files(pid: u32) -> Option<Vec<PathBuf>> {
    let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?;
    Some(fds.flatten().filter_map(|fd| std::fs::read_link(fd.path()).ok()).filter(|p| p.is_absolute()).collect())
}
/// The file a process runs, from `/proc/<pid>/exe`, canonical as `this_binary` is: what it runs
/// whatever it says of itself. None once it's gone, or once its file was replaced (` (deleted)`).
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    dunce::canonicalize(std::fs::read_link(format!("/proc/{pid}/exe")).ok()?).ok()
}


pub fn cwd_of(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok().filter(|p| !p.as_os_str().is_empty())
}

pub fn environment(pid: u32) -> Option<HashMap<String, String>> {
    Some(environ(&std::fs::read(format!("/proc/{pid}/environ")).ok()?))
}

/// Direct children's commands: Linux falls back to `pgrep`/`ps` in `procs::child_commands`.
pub fn child_commands(_pid: u32) -> Option<Vec<(u32, Option<i64>, String)>> {
    None
}

/// `/proc/<pid>/environ`: `NAME=value` strings, each ending in a NUL.
fn environ(bytes: &[u8]) -> HashMap<String, String> {
    bytes.split(|&b| b == 0).filter_map(|v| std::str::from_utf8(v).ok()?.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_stat_line_whatever_the_name_holds() {
        let line = b"4102 (tmux: server) S 1 4102 4102 0 -1 4194624 2310 0 0 0 31 18 7 2 20 0 1 0 8817 9416704 891 18446744073709551615 1 1 0 0 0 0 0 4096 1 0 0 0 17 3 0 0 0 0 0";
        assert_eq!(parse_stat_bytes(line), Some(Stat { name: "tmux: server".into(), zombie: false, ppid: 1, pgrp: 4102, tty_nr: 0, tpgid: -1, start_ticks: 8817, own_ticks: 49, ended_ticks: 9 }));
        let shell = b"4110 (we (ird) name) S 4102 4110 4110 34819 4290 4194304 917 0 0 0 1 0 0 0 20 0 1 0 8840 8650752 1280 18446744073709551615";
        let s = parse_stat_bytes(shell).unwrap();
        assert_eq!((s.name.as_str(), s.ppid, s.tty_nr, s.tpgid, s.start_ticks), ("we (ird) name", 4102, 34819, 4290, 8840));
        // Non-UTF-8 bytes inside `(comm)` must not prevent parsing the numeric fields after `)`.
        let mut non_utf8 = b"4111 (bad\xff\xfe)name) Z 4102 4111 4111 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 9001".to_vec();
        non_utf8.push(b'\n');
        let z = parse_stat_bytes(&non_utf8).expect("non-UTF-8 comm parses");
        assert!(z.zombie);
        assert_eq!((z.ppid, z.pgrp, z.start_ticks), (4102, 4111, 9001));
        assert_eq!(parse_stat_bytes(b"4110 (sh"), None);
    }

    #[test]
    fn pidfd_signal_verified_pins_child_identity() {
        let mut child = crate::os::procs::spawn(std::process::Command::new("/bin/sleep").arg("30")).expect("spawn sleep");
        let pid = child.id();
        let key = proc_start_key(pid).expect("start key");
        // Wrong start key must refuse to signal.
        assert!(!super::super::signal_verified(super::super::VerifiedProc { pid, start_key: key.wrapping_add(1) }, super::super::Signal::Kill));
        assert!(super::super::alive(pid));
        // Matching start key delivers SIGKILL via pidfd_open + pidfd_send_signal.
        assert!(super::super::signal_verified(super::super::VerifiedProc { pid, start_key: key }, super::super::Signal::Kill));
        let _ = child.wait();
    }

    #[test]
    fn walk_descendants_rejects_children_of_recycled_intermediate_parent() {
        let mut by_ppid: HashMap<u32, Vec<(u32, u64, bool)>> = HashMap::new();
        // Root 100 (start 10) -> intermediate 200 (start 20) and sibling 201 (start 21).
        by_ppid.insert(100, vec![(200, 20, false), (201, 21, false)]);
        // Replacement process reused PID 200 and spawned child 300 (start 30); sibling 201 spawned 301 (start 31).
        by_ppid.insert(200, vec![(300, 30, false)]);
        by_ppid.insert(201, vec![(301, 31, false)]);
        // Intermediate 200 fails identity recheck (recycled); sibling 201 still matches.
        let scan = walk_descendants(100, 10, &by_ppid, true, |pid, start| match pid {
            200 => false,
            201 => start == 21,
            _ => true,
        });
        assert!(!scan.complete, "recycled intermediate parent must mark scan incomplete");
        let pids: Vec<u32> = scan.procs.iter().map(|p| p.pid).collect();
        assert!(pids.contains(&200));
        assert!(pids.contains(&201));
        assert!(pids.contains(&301), "verified sibling's child must still be preserved");
        assert!(!pids.contains(&300), "replacement intermediate parent's child must NOT be accepted for signaling");
    }

    #[test]
    fn a_terminal_number_names_its_device() {
        // 34819 is major 136, minor 3.
        assert_eq!(tty_path(34819), Some(PathBuf::from("/dev/pts/3")));
        // Minors past 255 spill into the high bits, and majors past 136 count on.
        assert_eq!(tty_path((136 << 8) | (1 << 20)), Some(PathBuf::from("/dev/pts/256")));
        assert_eq!(tty_path(137 << 8), Some(PathBuf::from("/dev/pts/256")));
        // The rest by the drivers table, as this one (a GitHub runner's) has them.
        let drivers = "/dev/tty             /dev/tty        5       0 system:/dev/tty\n/dev/console         /dev/console    5       1 system:console\nserial               /dev/ttyS       4 64-111 serial\npty_slave            /dev/pts      136 0-1048575 pty:slave\nunknown              /dev/tty        4 1-63 console\n";
        let named = |major, minor| named_by_driver(drivers, major, minor).into_iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(named(4, 65), ["/dev/ttyS65", "/dev/ttyS1"]);
        assert_eq!(named(4, 2), ["/dev/tty2", "/dev/tty1"]);
        assert_eq!(named(5, 1), ["/dev/console"]);
        assert!(named(204, 64).is_empty());
    }

    #[test]
    fn listening_sockets_read_from_the_kernels_tables() {
        let v4 = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 31337 1 0000000000000000 100 0 0 10 0\n   1: 0100007F:A2C4 0100007F:1F90 01 00000000:00000000 00:00000000 00000000  1000        0 31338 1\n   2: 00000000:1538 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 31339 1\n";
        assert_eq!(parse_net_tcp(v4), vec![(31337, 8080, std::net::IpAddr::from([127, 0, 0, 1])), (31339, 5432, std::net::IpAddr::from([127, 0, 0, 1]))]);
        let v6 = "  sl  local_address                         remote_address                        st\n   0: 00000000000000000000000001000000:0BB8 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41000 1\n";
        assert_eq!(parse_net_tcp(v6), vec![(41000, 3000, std::net::IpAddr::from(std::net::Ipv6Addr::LOCALHOST))]);
        assert_eq!(socket_inode(Path::new("socket:[31337]")), Some(31337));
        assert_eq!(socket_inode(Path::new("pipe:[31337]")), None);
    }

    #[test]
    fn reads_an_environment_of_nul_ended_strings() {
        let env = environ(b"HOME=/home/me\0EMPTY=\0EQ=a=b\0\0");
        assert_eq!(env.len(), 3);
        assert_eq!(env["HOME"], "/home/me");
        assert_eq!(env["EMPTY"], "");
        assert_eq!(env["EQ"], "a=b");
    }
}

/// Becomes the program `exe` in place (this process, its pid and its children kept), passing on
/// the descriptors in `keep` too, let through just before the exec, in the call that makes it: a
/// process another thread starts in that moment would get them as well, which is why the server
/// hands over one socket this way rather than its terminals (serve.rs `hand_over`). Returns only
/// when it couldn't: why.
pub fn exec_keeping(exe: &Path, args: &[std::ffi::OsString], env: &[(std::ffi::OsString, std::ffi::OsString)], keep: &[super::Fd]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let keep = keep.to_vec();
    let mut become_it = std::process::Command::new(exe);
    become_it.args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v)));
    // SAFETY: runs in this process just before exec, and only clears a flag on descriptors it owns.
    unsafe {
        become_it.pre_exec(move || {
            for fd in &keep {
                let flags = libc::fcntl(*fd, libc::F_GETFD);
                if flags >= 0 {
                    libc::fcntl(*fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
                }
            }
            Ok(())
        });
    }
    become_it.exec()
}

/// Nothing asks on Linux: what reads them is only macOS's, the answer to Chrome's prompt for
/// Codealong's own connections to it (devtools/allow.rs) and Screen Sharing (the app's screens.rs).
pub fn sockets_on(_port: u16) -> Vec<super::Socket> {
    Vec::new()
}
