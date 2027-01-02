//! The process table on macOS, from the kernel: `proc_pidinfo` for your own processes, `sysctl`
//! for any (`.claude/rules/tauri.md` says what each answers).

use std::collections::HashMap;

use super::{Listed, Listener, Socket};

/// What the kernel keeps about one of your processes: its parent and start. None once it's
/// gone, and for another user's process.
fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
    // SAFETY: proc_pidinfo fills a plain-old-data struct of the size we pass.
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        let n = libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut libc::proc_bsdinfo as *mut libc::c_void, size);
        (n == size).then_some(info)
    }
}

/// What the kernel says in short of any process, another user's too, and of one that has exited
/// and waits to be reaped: its parent, its state and its name, cut to 15 characters. None once
/// it's gone, or has begun to exit. Answers at once, whatever the process is in the middle of.
fn short_info(pid: u32) -> Option<libc::proc_bsdshortinfo> {
    // Zombies are looked for only when asked (`proc_pidinfo`'s `arg`).
    const ZOMBIES_TOO: u64 = 1;
    // SAFETY: proc_pidinfo fills a plain-old-data struct of the size we pass.
    unsafe {
        let mut info: libc::proc_bsdshortinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
        let n = libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDT_SHORTBSDINFO, ZOMBIES_TOO, &mut info as *mut libc::proc_bsdshortinfo as *mut libc::c_void, size);
        (n == size).then_some(info)
    }
}

/// A name the kernel keeps in a fixed number of bytes, ending at the first NUL.
fn name_in(bytes: &[libc::c_char]) -> String {
    let name: Vec<u8> = bytes.iter().map(|&c| c as u8).take_while(|&b| b != 0).collect();
    String::from_utf8_lossy(&name).into_owned()
}

/// Process start time in epoch milliseconds, read from the kernel.
pub fn proc_start_ms(pid: u32) -> Option<i64> {
    let info = bsd_info(pid)?;
    Some(info.pbi_start_tvsec as i64 * 1000 + info.pbi_start_tvusec as i64 / 1000)
}

/// Process start identity key (microseconds from `proc_bsdinfo`) for PID-reuse verification.
pub fn proc_start_key(pid: u32) -> Option<u64> {
    bsd_info(pid).map(|info| bsd_start(&info))
}

fn bsd_start(info: &libc::proc_bsdinfo) -> u64 {
    (info.pbi_start_tvsec as u64).saturating_mul(1_000_000).saturating_add(info.pbi_start_tvusec as u64)
}

/// Checks `proc` against `bsd_info` and `kinfo_proc` so zombies and vanished processes report
/// `Gone`, the same process working on exiting `Exiting`, and live processes whose start key
/// cannot be queried `Unknown`.
pub(crate) fn verified_status_inner(proc: super::VerifiedProc) -> super::ProcStatus {
    match proc_start_key(proc.pid) {
        Some(key) if key == proc.start_key => {
            if is_zombie(proc.pid) {
                super::ProcStatus::Gone
            } else {
                super::ProcStatus::SameAlive
            }
        }
        Some(_) => super::ProcStatus::Gone,
        None => match seen(proc.pid) {
            Seen::Exiting { start, .. } if start == proc.start_key => super::ProcStatus::Exiting,
            Seen::Running { start, .. } if start == proc.start_key => super::ProcStatus::SameAlive,
            Seen::Unreadable => super::ProcStatus::Unknown,
            Seen::Running { .. } | Seen::Exiting { .. } | Seen::Zombie | Seen::Gone => super::ProcStatus::Gone,
        },
    }
}

/// Sends `sig` to `proc` after verifying its kernel start key still matches (macOS has no `pidfd`
/// syscall to bind identity across signal delivery).
pub(crate) fn signal_verified_inner(proc: super::VerifiedProc, sig: super::Signal) -> bool {
    proc_start_key(proc.pid) == Some(proc.start_key) && super::signal(proc.pid, sig).is_ok()
}

/// Whether any non-zombie process but those in `exclude` currently belongs to process group `pgid`.
/// Clears and checks `errno` around `proc_listpgrppids` because macOS `libproc` translates kernel
/// errors to a zero return value; returns `None` if enumeration fails or truncates.
pub fn other_group_members(pgid: u32, exclude: &[u32]) -> Option<bool> {
    other_group_members_with(pgid, exclude, |g, buf| {
        let bytes = (buf.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
        // SAFETY: `__error()` returns this thread's `errno` slot; `proc_listpgrppids` writes at
        // most `bytes` into `buf`.
        unsafe {
            *libc::__error() = 0;
            let n = libc::proc_listpgrppids(g as libc::pid_t, buf.as_mut_ptr() as *mut libc::c_void, bytes);
            (n, *libc::__error())
        }
    })
}

fn other_group_members_with(pgid: u32, exclude: &[u32], mut list_pgrp: impl FnMut(u32, &mut [libc::pid_t]) -> (libc::c_int, libc::c_int)) -> Option<bool> {
    if pgid <= 1 {
        return Some(false);
    }
    let mut cap = 64usize;
    loop {
        let mut pids = vec![0 as libc::pid_t; cap];
        let (n, err) = list_pgrp(pgid, &mut pids);
        if n < 0 || (n == 0 && err != 0) {
            return (err == libc::ESRCH).then_some(false);
        }
        if n == 0 {
            return Some(false);
        }
        let full = pids[cap - 1] != 0 || (n as usize) >= pids.len() * std::mem::size_of::<libc::pid_t>();
        if !full {
            return Some(pids.iter().any(|&p| p > 0 && !exclude.contains(&(p as u32)) && !is_zombie(p as u32)));
        }
        if cap >= 4096 {
            return None;
        }
        cap *= 2;
    }
}

/// Captures verified live descendants of `root_pid` (including any that moved into a different
/// process group or session via `setpgid`/`setsid`), checking parent-child links against kernel
/// start keys. Preserves all observed descendants even if part of the scan fails or truncates,
/// reporting `complete = false` so callers still kill observed workers while withholding recovery.
pub fn snapshot_descendants(root_pid: u32) -> super::DescendantScan {
    snapshot_descendants_with(
        root_pid,
        |parent, buf| {
            let bytes = (buf.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
            // SAFETY: `__error()` returns this thread's `errno` slot; `proc_listchildpids` writes
            // at most `bytes` into zeroed `buf` (libproc translates `-1` to `0` while keeping errno).
            unsafe {
                *libc::__error() = 0;
                let n = libc::proc_listchildpids(parent as libc::pid_t, buf.as_mut_ptr() as *mut libc::c_void, bytes);
                (n, *libc::__error())
            }
        },
        seen,
    )
}

/// What the descendant scan reads of one process besides its children (`seen`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// Running, as `proc_pidinfo` reads it: its parent and start key.
    Running { ppid: u32, start: u64 },
    /// Working on exiting (`P_WEXIT`, `ended_in`), as only `kinfo_proc` still reads it. It starts
    /// nothing more, but the children it started are listed as its own until it hands them to
    /// launchd, and one may be a worker in a group of its own that's still running.
    Exiting { ppid: u32, start: u64 },
    /// A zombie, whose children have been handed to launchd.
    Zombie,
    /// There, but neither table reads it: another user's process, or one caught between the two.
    Unreadable,
    Gone,
}

impl Seen {
    fn start(self) -> Option<u64> {
        match self {
            Seen::Running { start, .. } | Seen::Exiting { start, .. } => Some(start),
            Seen::Zombie | Seen::Unreadable | Seen::Gone => None,
        }
    }
}

fn seen(pid: u32) -> Seen {
    if let Some(info) = bsd_info(pid) {
        return Seen::Running { ppid: info.pbi_ppid, start: bsd_start(&info) };
    }
    match kinfo_proc(pid) {
        Some(bytes) if bytes[P_STAT] == SZOMB => Seen::Zombie,
        Some(bytes) if ended_in(&bytes) => Seen::Exiting { ppid: kinfo_int(&bytes, E_PPID) as u32, start: kinfo_start(&bytes) },
        Some(_) => Seen::Unreadable,
        None if super::alive(pid) => Seen::Unreadable,
        None => Seen::Gone,
    }
}

fn list_child_pids(
    parent_pid: u32,
    root_pid: u32,
    list_children: &mut impl FnMut(u32, &mut [libc::pid_t]) -> (libc::c_int, libc::c_int),
    seen: &mut impl FnMut(u32) -> Seen,
) -> (Vec<libc::pid_t>, bool) {
    let mut cap = 64usize;
    loop {
        let mut buf = vec![0 as libc::pid_t; cap];
        let (n, err) = list_children(parent_pid, &mut buf);
        if n < 0 || (n == 0 && err != 0) {
            // A zombie's children are launchd's, but an exiting parent's may not be yet.
            let ok = match seen(parent_pid) {
                Seen::Zombie => true,
                Seen::Gone => parent_pid != root_pid,
                Seen::Running { .. } | Seen::Exiting { .. } | Seen::Unreadable => false,
            };
            return (Vec::new(), ok);
        }
        let full = n > 0 && (buf[cap - 1] != 0 || (n as usize) >= buf.len() * std::mem::size_of::<libc::pid_t>());
        if !full {
            return (buf, true);
        }
        if cap >= 4096 {
            return (buf, false);
        }
        cap *= 2;
    }
}

/// How a process listed among a parent's children stands.
enum Kid {
    /// The parent's, running or working on exiting, with its start key: one of the tree's, kept
    /// until it has gone (`ProcStatus::Exiting`), and its own children looked through.
    Its(u64),
    /// Ended, or not the parent's after all.
    Not,
    /// There, and not to be read.
    Unverified,
}

/// How `kid`, listed among `parent`'s children at `listed_at` (a start key's microseconds), stands.
/// It's the parent's while its parent is, or once handed to launchd as the parent ended, if it
/// started before the listing: a process that did is the one that was listed, as no other could
/// have had its pid since. One that started after is another process under a pid used again.
fn kid_of(kid: u32, parent: u32, parent_start: u64, listed_at: u64, seen: &mut impl FnMut(u32) -> Seen) -> Kid {
    let mut look = seen(kid);
    if look == Seen::Unreadable {
        // A live child can fail to read for a moment: once more, through the same checks.
        std::thread::sleep(std::time::Duration::from_millis(5));
        look = seen(kid);
    }
    let (ppid, start) = match look {
        Seen::Running { ppid, start } | Seen::Exiting { ppid, start } => (ppid, start),
        Seen::Zombie | Seen::Gone => return Kid::Not,
        Seen::Unreadable => return Kid::Unverified,
    };
    let still_its = ppid == parent && seen(parent).start() == Some(parent_start);
    let handed_on = ppid == 1 && start < listed_at;
    if still_its || handed_on {
        Kid::Its(start)
    } else {
        Kid::Not
    }
}

fn snapshot_descendants_with(
    root_pid: u32,
    mut list_children: impl FnMut(u32, &mut [libc::pid_t]) -> (libc::c_int, libc::c_int),
    mut seen: impl FnMut(u32) -> Seen,
) -> super::DescendantScan {
    if root_pid <= 1 {
        return super::DescendantScan { procs: Vec::new(), complete: true };
    }
    let root_start = match seen(root_pid) {
        Seen::Zombie => return super::DescendantScan { procs: Vec::new(), complete: true },
        look => match look.start() {
            Some(start) => start,
            None => return super::DescendantScan { procs: Vec::new(), complete: false },
        },
    };
    let mut complete = true;
    let mut listed = std::collections::HashSet::from([root_pid]);
    let mut queue = vec![(root_pid, root_start)];
    let mut out = Vec::new();
    let mut idx = 0;
    while idx < queue.len() {
        let (parent_pid, parent_start) = queue[idx];
        idx += 1;
        let listed_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64);
        let (kids, listed_ok) = list_child_pids(parent_pid, root_pid, &mut list_children, &mut seen);
        complete &= listed_ok;
        for &k in &kids {
            if k <= 0 || !listed.insert(k as u32) {
                continue;
            }
            if out.len() >= 1024 {
                return super::DescendantScan { procs: out, complete: false };
            }
            match kid_of(k as u32, parent_pid, parent_start, listed_at, &mut seen) {
                Kid::Its(start) => {
                    out.push(super::VerifiedProc { pid: k as u32, start_key: start });
                    queue.push((k as u32, start));
                }
                Kid::Not => {}
                Kid::Unverified => complete = false,
            }
        }
    }
    super::DescendantScan { procs: out, complete }
}

/// A process's parent, from the kernel; None once it's gone.
pub fn parent_pid(pid: u32) -> Option<u32> {
    bsd_info(pid).map(|info| info.pbi_ppid).filter(|&p| p > 0)
}

/// Raw `struct kinfo_proc` (648 bytes on 64-bit macOS) from `sysctl` KERN_PROC_PID, verifying
/// `p_pid` matches `pid`. Returns `Some` for live AND zombie processes alike (unlike
/// `proc_pidinfo(PROC_PIDTBSDINFO)`, which fails on zombies).
///
/// It waits for a process in the middle of becoming another program (an exec) until it has,
/// seconds or minutes on a busy Mac (`table`), which `proc_pidinfo` doesn't, asked of the same
/// process. So it's the last to be asked, for what only it says: the terminal of another user's
/// process, and a process working on exiting. The engine's thread asks it nothing as it composes
/// a board (engine/publish.rs).
fn kinfo_proc(pid: u32) -> Option<[u8; 648]> {
    const SIZE: usize = 648;
    const P_PID: usize = 40;
    let mut buf = [0u64; SIZE / 8];
    let mut len: libc::size_t = SIZE;
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid as libc::c_int];
    #[cfg(any(test, feature = "in-tests"))]
    super::WAITING_LOOKUPS.set(super::WAITING_LOOKUPS.get() + 1);
    // SAFETY: sysctl writes at most `len` bytes into `buf`, which holds that many.
    let r = unsafe { libc::sysctl(mib.as_mut_ptr(), 4, buf.as_mut_ptr() as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0) };
    if r != 0 || len != SIZE {
        return None;
    }
    let mut out = [0u8; SIZE];
    // SAFETY: `buf` is `SIZE` initialized bytes.
    unsafe { std::ptr::copy_nonoverlapping(buf.as_ptr() as *const u8, out.as_mut_ptr(), SIZE) };
    let got_pid = i32::from_ne_bytes([out[P_PID], out[P_PID + 1], out[P_PID + 2], out[P_PID + 3]]);
    (got_pid == pid as i32).then_some(out)
}

/// Where `struct kinfo_proc` keeps `p_starttime`, `p_flag` and `p_stat` (its `struct
/// extern_proc`), and `e_ppid` (its `struct eproc`): `sys/proc.h`, `sys/sysctl.h`.
const P_STARTTIME: usize = 0;
const P_FLAG: usize = 32;
const P_STAT: usize = 36;
const E_PPID: usize = 560;
/// `p_stat` of a process that has exited and waits to be reaped.
const SZOMB: u8 = 5;
/// `p_flag` of a process working on exiting, which it can't come back from.
const P_WEXIT: i32 = 0x0000_2000;

/// Whether `pid` has exited and is waiting to be reaped (zombie, `SZOMB == 5` in `sys/proc.h`).
pub fn is_zombie(pid: u32) -> bool {
    short_info(pid).is_some_and(|info| info.pbsi_status == u32::from(SZOMB))
}

/// Whether a process's `kinfo_proc` says it has exited (a zombie) or has begun to (`P_WEXIT`):
/// either way it runs nothing of its own any more. One working on exiting isn't a zombie yet and
/// still answers `kill(pid, 0)`, but `proc_pidinfo` already refuses it, so the descendant scan
/// took it for a live process it couldn't read: a tree caught as it ended was recorded as
/// unverifiable though it was then killed and reaped, and its account was kept from dispatching
/// (2026-12-09: an adapter's leader read so, `p_flag` 0x6004 and `p_stat` 2, a zombie a moment
/// later). It's read as exiting (`Seen::Exiting`, `ProcStatus::Exiting`) instead.
fn ended_in(kinfo: &[u8; 648]) -> bool {
    kinfo[P_STAT] == SZOMB || kinfo_int(kinfo, P_FLAG) & P_WEXIT != 0
}

fn kinfo_int(kinfo: &[u8; 648], at: usize) -> i32 {
    i32::from_ne_bytes([kinfo[at], kinfo[at + 1], kinfo[at + 2], kinfo[at + 3]])
}

/// A process's start key (`proc_start_key`) from its `kinfo_proc`, which still reads a process
/// working on exiting: `p_starttime`, a `timeval` (64-bit seconds, then 32-bit microseconds).
fn kinfo_start(kinfo: &[u8; 648]) -> u64 {
    let mut secs = [0u8; 8];
    secs.copy_from_slice(&kinfo[P_STARTTIME..P_STARTTIME + 8]);
    (i64::from_ne_bytes(secs) as u64).saturating_mul(1_000_000).saturating_add(kinfo_int(kinfo, P_STARTTIME + 8) as u64)
}

/// A process's entry in the kernel's process table, for any process. None once it's gone. Of
/// one of your own, `proc_pidinfo` says it, at once whatever the process is doing. It doesn't say
/// another user's terminal (a `sudo`'s in a run), so of those KERN_PROC_PID is asked
/// (`kinfo_proc`), which waits for a process in the middle of an exec. Until 2027-01-01 that was
/// asked of every process, yours too, several times for each session of each board: one whose exec
/// took 5 s held a board 5 s. Asking either starts no process: `ps`, asked the same on a Mac that
/// had stalled, took minutes, and a send waiting on it gave up on the session's terminal.
pub(crate) fn listed(pid: u32) -> Option<Listed> {
    listed_by(pid, your_listed, |pid| Some(listed_in(&kinfo_proc(pid)?)))
}

/// `listed`, by what's known at once of your own processes (`yours`), then by what may wait
/// (`any`).
fn listed_by(pid: u32, yours: impl FnOnce(u32) -> Option<Listed>, any: impl FnOnce(u32) -> Option<Listed>) -> Option<Listed> {
    yours(pid).or_else(|| any(pid))
}

/// `listed` of one of your own processes, without waiting. None for another user's, and for one
/// that has ended or begun to.
fn your_listed(pid: u32) -> Option<Listed> {
    let info = bsd_info(pid)?;
    Some(Listed { ppid: info.pbi_ppid, name: comm_of(&info.pbi_comm, &info.pbi_name), tdev: info.e_tdev, tpgid: info.e_tpgid as i32 })
}

/// A process's name as `ps` and `kinfo_proc` have it, 16 characters of its program's: `comm` has
/// 15 of them, and `name` more, unless the process has named itself something else since (the
/// simulator's `SimMetalHost (iPhone …)`), which `ps` doesn't say.
fn comm_of(comm: &[libc::c_char], name: &[libc::c_char]) -> String {
    let full = comm.iter().take_while(|&&c| c != 0).count() == comm.len() - 1;
    name_in(if full && name.starts_with(&comm[..comm.len() - 1]) { &name[..comm.len()] } else { comm })
}

/// A process's parent and name, for any process and without waiting: another user's name is cut
/// to 15 characters, where yours has 16 (`short_info`).
pub(crate) fn parent_and_name(pid: u32) -> Option<(u32, String)> {
    your_listed(pid).map(|l| (l.ppid, l.name)).or_else(|| short_info(pid).map(|i| (i.pbsi_ppid, name_in(&i.pbsi_comm))))
}

/// `listed`, from a process's `kinfo_proc`.
fn listed_in(bytes: &[u8; 648]) -> Listed {
    const P_COMM: usize = 243;
    const COMM_LEN: usize = 17;
    const E_TDEV: usize = 572;
    const E_TPGID: usize = 576;
    let int = |at: usize| i32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let comm = &bytes[P_COMM..P_COMM + COMM_LEN];
    let name = String::from_utf8_lossy(&comm[..comm.iter().position(|&b| b == 0).unwrap_or(COMM_LEN)]).into_owned();
    Listed { ppid: int(E_PPID) as u32, name, tdev: int(E_TDEV) as u32, tpgid: int(E_TPGID) }
}

/// The terminal a process runs in (`/dev/ttys006`), from the kernel; None for one with no
/// terminal, such as a background job, or once it's gone.
pub fn tty(pid: u32) -> Option<std::path::PathBuf> {
    tty_of(listed(pid)?.tdev)
}

/// The terminal one of your own processes runs in, without waiting (`listed`): what's asked of a
/// session's process. None for another user's.
pub fn your_tty(pid: u32) -> Option<std::path::PathBuf> {
    tty_of(bsd_info(pid)?.e_tdev)
}

/// The terminal with device number `dev`; None for NODEV, all ones, which a process without a
/// terminal has.
fn tty_of(dev: u32) -> Option<std::path::PathBuf> {
    if dev == u32::MAX {
        return None;
    }
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<u32, std::path::PathBuf>>> = std::sync::OnceLock::new();
    tty_cached(CACHE.get_or_init(Default::default), dev, dev_tty)
}

/// Resolves a character device number to its name under `/dev` via `devname_r`.
fn dev_tty(dev: u32) -> Option<String> {
    extern "C" {
        fn devname_r(dev: libc::dev_t, kind: libc::mode_t, buf: *mut libc::c_char, len: libc::c_int) -> *mut libc::c_char;
    }
    let mut buf = [0 as libc::c_char; 64];
    // SAFETY: devname_r writes at most `len` bytes, ending in a NUL, into `buf`, and returns it
    // (or null when it can't name the device).
    unsafe {
        let p = devname_r(dev as libc::dev_t, libc::S_IFCHR, buf.as_mut_ptr(), buf.len() as libc::c_int);
        if p.is_null() {
            return None;
        }
        Some(std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned())
    }
}

/// Whether `path` is still a character device with device number `dev`.
fn same_char_dev(path: &std::path::Path, dev: u32) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    std::fs::metadata(path).is_ok_and(|m| m.file_type().is_char_device() && m.rdev() == u64::from(dev))
}

/// Resolves `dev` through `cache`, validating a cached `/dev/tty*` path with one `stat` instead
/// of calling `devname_r` every time (on macOS `devname_r` scans `/dev` for dynamic PTY devices,
/// costing ~0.5–1 ms per call, and `compose` asks for every live session while Codealong holds
/// any terminal).
fn tty_cached(cache: &std::sync::Mutex<HashMap<u32, std::path::PathBuf>>, dev: u32, lookup: impl FnOnce(u32) -> Option<String>) -> Option<std::path::PathBuf> {
    let hit = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&dev).cloned();
    if let Some(path) = hit {
        if same_char_dev(&path, dev) {
            return Some(path);
        }
        cache.lock().unwrap_or_else(|e| e.into_inner()).remove(&dev);
    }
    let name = lookup(dev)?;
    let path = name.starts_with("tty").then(|| std::path::Path::new("/dev").join(name))?;
    if same_char_dev(&path, dev) {
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(dev, path.clone());
    }
    Some(path)
}

// `struct socket_fdinfo` (sys/proc_info.h) is 792 bytes on 64-bit macOS; these are the offsets
// of the fields read, from the SDK's layout: `in_sockinfo` from 264, its ports first, then
// `tcp_sockinfo`'s state at 344. `listeners_are_found` and `sockets_on_a_port_are_found` check
// them against ports the tests open.
const PROC_PIDFDSOCKETINFO: libc::c_int = 3;
const SOCKET_INFO: usize = 792;
const SOI_KIND: usize = 256;
const SOCKINFO_TCP: i32 = 2;
const INSI_FPORT: usize = 264;
const INSI_LPORT: usize = 268;
const INSI_VFLAG: usize = 288;
const INI_IPV6: u8 = 2;
const INSI_FADDR: usize = 296;
const INSI_LADDR: usize = 312;
const TCPSI_STATE: usize = 344;
const TSI_S_LISTEN: i32 = 1;
const TSI_S_ESTABLISHED: i32 = 4;

/// Your processes, each with what the kernel says of it in short: the kernel doesn't answer for
/// other users' processes, so they're left out.
fn your_processes() -> Vec<(libc::c_int, libc::proc_bsdshortinfo)> {
    // SAFETY: getuid can't fail.
    let me = unsafe { libc::getuid() };
    all_pids()
        .into_iter()
        .filter_map(|pid| {
            // SAFETY: proc_pidinfo fills a plain-old-data struct of the size we pass.
            let short = unsafe {
                let mut info: libc::proc_bsdshortinfo = std::mem::zeroed();
                let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
                let got = libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, &mut info as *mut _ as *mut libc::c_void, size);
                (got == size).then_some(info)
            };
            short.filter(|i| i.pbsi_uid == me).map(|i| (pid, i))
        })
        .collect()
}

/// Every process there is, whoever's; none when the kernel doesn't say.
fn all_pids() -> Vec<libc::c_int> {
    // SAFETY: with no buffer, proc_listallpids says how many processes there are.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) }.max(0) as usize;
    let mut pids = vec![0 as libc::c_int; count + 64];
    // SAFETY: proc_listallpids writes at most the buffer's size in pids, and says how many.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr() as *mut libc::c_void, (pids.len() * std::mem::size_of::<libc::c_int>()) as libc::c_int) }.max(0) as usize;
    pids.truncate(n.min(pids.len()));
    pids.retain(|&p| p > 0);
    pids
}

/// Each TCP socket among `pid`'s descriptors `fds`, as `socket_fdinfo`'s bytes.
fn each_tcp_socket(pid: libc::c_int, fds: &[libc::proc_fdinfo], mut each: impl FnMut(&[u8])) {
    let mut buf = [0u64; SOCKET_INFO / 8];
    for fd in fds {
        if fd.proc_fdtype as libc::c_int != libc::PROX_FDTYPE_SOCKET {
            continue;
        }
        // SAFETY: proc_pidfdinfo writes at most SOCKET_INFO bytes into `buf`, which holds that many.
        let got = unsafe { libc::proc_pidfdinfo(pid, fd.proc_fd, PROC_PIDFDSOCKETINFO, buf.as_mut_ptr() as *mut libc::c_void, SOCKET_INFO as libc::c_int) };
        if got as usize != SOCKET_INFO {
            continue;
        }
        // SAFETY: the bytes of the buffer just filled.
        let b = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, SOCKET_INFO) };
        if int_at(b, SOI_KIND) == SOCKINFO_TCP {
            each(b);
        }
    }
}

fn int_at(b: &[u8], at: usize) -> i32 {
    i32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A socket's port at `at`, which it keeps in network order.
fn port_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

/// A socket's address at `at`: an IPv6 one, or an IPv4 one in the last four of its 16 bytes.
fn addr_at(b: &[u8], at: usize) -> std::net::IpAddr {
    if b[INSI_VFLAG] & INI_IPV6 != 0 {
        let mut a = [0u8; 16];
        a.copy_from_slice(&b[at..at + 16]);
        std::net::Ipv6Addr::from(a).into()
    } else {
        std::net::Ipv4Addr::new(b[at + 12], b[at + 13], b[at + 14], b[at + 15]).into()
    }
}

/// Every TCP port your processes listen on, from the kernel: one pass over the process table
/// and each process's sockets, starting no `lsof`. With 730 of your processes holding 1,400
/// sockets it took 4 to 6 ms, at a load of 15 to 25 (2026-09-28). The kernel doesn't answer
/// for other users' processes, so they're left out.
pub fn listeners() -> Vec<Listener> {
    let mut fds: Vec<libc::proc_fdinfo> = Vec::with_capacity(256);
    let mut out: Vec<Listener> = Vec::new();
    for (pid, short) in your_processes() {
        list_fds(pid, &mut fds);
        let mut ports: Vec<(u16, std::net::IpAddr)> = Vec::new();
        each_tcp_socket(pid, &fds, |b| {
            if int_at(b, TCPSI_STATE) != TSI_S_LISTEN {
                return;
            }
            let port = port_at(b, INSI_LPORT);
            let addr = match addr_at(b, INSI_LADDR) {
                std::net::IpAddr::V6(a) if a.is_unspecified() => std::net::Ipv6Addr::LOCALHOST.into(),
                std::net::IpAddr::V4(a) if a.is_unspecified() => std::net::Ipv4Addr::LOCALHOST.into(),
                a => a,
            };
            match ports.iter_mut().find(|(p, _)| *p == port) {
                // Listening on both families: IPv4 is reached the same way everywhere.
                Some(have) if have.1.is_ipv6() && addr.is_ipv4() => have.1 = addr,
                Some(_) => {}
                None => ports.push((port, addr)),
            }
        });
        if ports.is_empty() {
            continue;
        }
        let pid = pid as u32;
        let comm = short.pbsi_comm.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect::<Vec<u8>>();
        let name = String::from_utf8_lossy(&comm).into_owned();
        let cwd = cwd_of(pid).unwrap_or_default();
        let started_ms = proc_start_ms(pid).unwrap_or(0);
        out.extend(ports.into_iter().map(|(port, addr)| Listener { pid, port, addr, name: name.clone(), cwd: cwd.clone(), started_ms }));
    }
    out
}

/// Every TCP socket of your processes with `port` at either end: the one listening on it, those
/// it accepted, and those connected to it. From the kernel, in one pass as `listeners` makes;
/// other users' processes are left out, so a connection from one of theirs shows only at its
/// listener's end.
pub fn sockets_on(port: u16) -> Vec<Socket> {
    let mut fds: Vec<libc::proc_fdinfo> = Vec::with_capacity(256);
    let mut out: Vec<Socket> = Vec::new();
    for (pid, _) in your_processes() {
        list_fds(pid, &mut fds);
        each_tcp_socket(pid, &fds, |b| {
            let (local, remote) = (port_at(b, INSI_LPORT), port_at(b, INSI_FPORT));
            if local != port && remote != port {
                return;
            }
            let state = int_at(b, TCPSI_STATE);
            out.push(Socket {
                pid: pid as u32,
                local: std::net::SocketAddr::new(addr_at(b, INSI_LADDR), local),
                remote: std::net::SocketAddr::new(addr_at(b, INSI_FADDR), remote),
                listening: state == TSI_S_LISTEN,
                open: state == TSI_S_ESTABLISHED,
            });
        });
    }
    out
}

/// Fills `fds` with a process's open file descriptors, from the kernel. False, and `fds` empty,
/// when the kernel doesn't answer: another user's process, or one that has gone.
fn list_fds(pid: libc::c_int, fds: &mut Vec<libc::proc_fdinfo>) -> bool {
    if fds.capacity() == 0 {
        fds.reserve(256);
    }
    loop {
        // SAFETY: proc_pidinfo writes at most the capacity's worth of `proc_fdinfo`s and says
        // how many bytes it wrote; `set_len` covers only those.
        let got = unsafe {
            let bytes = (fds.capacity() * std::mem::size_of::<libc::proc_fdinfo>()) as libc::c_int;
            let got = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr() as *mut libc::c_void, bytes);
            fds.set_len(0);
            if got <= 0 {
                return false;
            }
            got as usize / std::mem::size_of::<libc::proc_fdinfo>()
        };
        if got < fds.capacity() {
            // SAFETY: proc_pidinfo just wrote `got` entries.
            unsafe { fds.set_len(got) };
            return true;
        }
        // Full: there may be more than fit.
        fds.reserve(fds.capacity() * 2);
    }
}

/// One of your processes and every one under it, with the CPU they've used, from the kernel:
/// `proc_listchildpids` for each one's children and `proc_pid_rusage` for its CPU, which arm64
/// Macs count in the clock's ticks, not nanoseconds (`mach_timebase_info` says how many go to
/// one). None when the process has gone.
pub fn tree(pid: u32) -> Option<super::Tree> {
    let mut pids = vec![pid];
    let mut i = 0;
    while i < pids.len() && pids.len() < super::TREE_MOST {
        let mut kids = [0 as libc::pid_t; 64];
        // SAFETY: proc_listchildpids writes at most the buffer's size in bytes into it. It counts
        // what it wrote in pids on one macOS and in bytes on another, so only the slots it filled
        // (the buffer starts zeroed, and no pid is 0) are taken.
        let n = unsafe { libc::proc_listchildpids(pids[i] as libc::pid_t, kids.as_mut_ptr() as *mut libc::c_void, std::mem::size_of_val(&kids) as libc::c_int) };
        if n > 0 {
            pids.extend(kids.iter().filter(|&&k| k > 0).map(|&k| k as u32).filter(|k| !pids.contains(k)).collect::<Vec<_>>());
        }
        i += 1;
    }
    pids.truncate(super::TREE_MOST);
    let mut ticks: u64 = 0;
    for (at, &p) in pids.iter().enumerate() {
        match cpu_ticks(p) {
            Some(t) => ticks = ticks.saturating_add(t),
            None if at == 0 => return None,
            // One that ended between the listing and now: the next look won't list it.
            None => {}
        }
    }
    Some(super::Tree { pids, cpu_ns: ticks_ns(ticks) })
}

/// The CPU one of your processes has used, in the clock's ticks. None once it's gone, and for
/// another user's process.
fn cpu_ticks(pid: u32) -> Option<u64> {
    // SAFETY: proc_pid_rusage fills a plain-old-data struct of the flavor asked for.
    unsafe {
        let mut info: libc::rusage_info_v0 = std::mem::zeroed();
        let ok = libc::proc_pid_rusage(pid as libc::c_int, libc::RUSAGE_INFO_V0, &mut info as *mut libc::rusage_info_v0 as *mut libc::rusage_info_t) == 0;
        ok.then(|| info.ri_user_time.saturating_add(info.ri_system_time))
    }
}

/// The CPU one of your processes has used and its ended children have (`super::CpuUsed`). None once
/// it's gone, and for another user's process.
pub fn cpu_used(pid: u32) -> Option<super::CpuUsed> {
    // SAFETY: proc_pid_rusage fills a plain-old-data struct of the flavor asked for.
    unsafe {
        let mut info: libc::rusage_info_v1 = std::mem::zeroed();
        let ok = libc::proc_pid_rusage(pid as libc::c_int, libc::RUSAGE_INFO_V1, &mut info as *mut libc::rusage_info_v1 as *mut libc::rusage_info_t) == 0;
        ok.then(|| super::CpuUsed {
            own_ns: ticks_ns(info.ri_user_time.saturating_add(info.ri_system_time)),
            ended_ns: ticks_ns(info.ri_child_user_time.saturating_add(info.ri_child_system_time)),
            started: info.ri_proc_start_abstime,
        })
    }
}

/// The process macOS holds answerable for this one, itself when that's its own: an app, for the
/// helpers and XPC services launchd starts for it, whose parent is launchd and whose program is
/// often the system's (a web view's `com.apple.WebKit.WebContent`, a virtual machine's
/// `com.apple.Virtualization.VirtualMachine`). It's what the privacy prompts go by. No header has
/// the call, so it's looked up, and a macOS without it answers None.
pub fn responsible(pid: u32) -> Option<u32> {
    type Ask = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
    static ASK: std::sync::OnceLock<Option<Ask>> = std::sync::OnceLock::new();
    let ask = (*ASK.get_or_init(|| {
        // SAFETY: dlsym only looks the name up; where there is one it's this function, a pid in and
        // a pid out (libquarantine's, in libSystem since 10.14).
        unsafe {
            let found = libc::dlsym(libc::RTLD_DEFAULT, c"responsibility_get_pid_responsible_for_pid".as_ptr());
            (!found.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, Ask>(found))
        }
    }))?;
    // SAFETY: as above; it takes any pid, and answers -1 for one that's gone.
    u32::try_from(unsafe { ask(pid as libc::pid_t) }).ok().filter(|&p| p > 0)
}

/// The clock's ticks in nanoseconds (`timebase`).
fn ticks_ns(ticks: u64) -> u64 {
    let (numer, denom) = timebase();
    (u128::from(ticks) * u128::from(numer) / u128::from(denom.max(1))) as u64
}

/// How the clock's ticks turn into nanoseconds: one to one on an Intel Mac, 125 to 3 on arm64.
fn timebase() -> (u32, u32) {
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
    }
    static BASE: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    *BASE.get_or_init(|| {
        let mut t = Timebase { numer: 1, denom: 1 };
        // SAFETY: mach_timebase_info fills the two numbers of the struct it's given.
        let ok = unsafe { mach_timebase_info(&mut t) } == 0;
        if ok && t.denom > 0 {
            (t.numer, t.denom)
        } else {
            (1, 1)
        }
    })
}

/// How many descriptors one of your processes holds of each kind, from the kernel, opening none
/// itself: what a server that ran out of them was holding (server.rs `out_of_files`).
pub fn open_kinds(pid: u32) -> Option<super::Kinds> {
    let mut fds = Vec::new();
    if !list_fds(pid as libc::c_int, &mut fds) {
        return None;
    }
    let mut kinds = super::Kinds::default();
    for fd in &fds {
        match fd.proc_fdtype as libc::c_int {
            libc::PROX_FDTYPE_VNODE => kinds.files += 1,
            libc::PROX_FDTYPE_SOCKET => kinds.sockets += 1,
            libc::PROX_FDTYPE_PIPE => kinds.pipes += 1,
            _ => kinds.other += 1,
        }
    }
    Some(kinds)
}

/// The files one of your processes has open, from the kernel, starting no `lsof`. None when the
/// kernel doesn't answer: another user's process, or one that has gone.
pub fn open_files(pid: u32) -> Option<Vec<std::path::PathBuf>> {
    use std::os::unix::ffi::OsStrExt;
    // `struct vnode_fdinfowithpath` (sys/proc_info.h): a 24-byte `proc_fileinfo`, then the
    // vnode's details and its path. `open_files_are_found` checks the layout against a file the
    // test opens.
    const PROC_PIDFDVNODEPATHINFO: libc::c_int = 2;
    #[repr(C)]
    struct WithPath {
        file: [u8; 24],
        vnode: libc::vnode_info_path,
    }
    let mut fds = Vec::new();
    if !list_fds(pid as libc::c_int, &mut fds) {
        return None;
    }
    let mut out = Vec::new();
    for fd in fds.iter().filter(|fd| fd.proc_fdtype as libc::c_int == libc::PROX_FDTYPE_VNODE) {
        // SAFETY: all zeroes is a valid WithPath, and proc_pidfdinfo writes at most its size.
        let mut info: WithPath = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<WithPath>() as libc::c_int;
        // SAFETY: as above; the call says how many bytes it wrote.
        let got = unsafe { libc::proc_pidfdinfo(pid as libc::c_int, fd.proc_fd, PROC_PIDFDVNODEPATHINFO, &mut info as *mut _ as *mut libc::c_void, size) };
        if got != size {
            continue;
        }
        let bytes: Vec<u8> = info.vnode.vip_path.iter().flatten().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        if !bytes.is_empty() {
            out.push(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(&bytes)));
        }
    }
    Some(out)
}
/// The file a process runs, as the kernel has it (`proc_pidpath`), canonical as `this_binary` is:
/// what it runs whatever it says of itself. None once it's gone.
pub fn exe_of(pid: u32) -> Option<std::path::PathBuf> {
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: proc_pidpath writes at most the buffer's size and returns how much it wrote.
    let n = unsafe { libc::proc_pidpath(pid as libc::c_int, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    use std::os::unix::ffi::OsStrExt;
    dunce::canonicalize(std::ffi::OsStr::from_bytes(&buf)).ok()
}


/// The folder one of your processes runs in, from the kernel; None once it's gone.
pub fn cwd_of(pid: u32) -> Option<std::path::PathBuf> {
    // SAFETY: proc_pidinfo fills a plain-old-data struct of the size we pass; the path in it
    // ends in a NUL.
    unsafe {
        let mut info: libc::proc_vnodepathinfo = std::mem::zeroed();
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
        if libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDVNODEPATHINFO, 0, &mut info as *mut _ as *mut libc::c_void, size) != size {
            return None;
        }
        let path = std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char);
        let path = path.to_string_lossy();
        (!path.is_empty()).then(|| std::path::PathBuf::from(path.as_ref()))
    }
}

/// Raw KERN_PROCARGS2 bytes for one of your processes, from the kernel. None once it's gone or
/// for another user's process.
fn procargs(pid: u32) -> Option<Vec<u8>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
    let mut len: libc::size_t = 0;
    // SAFETY: with no buffer, sysctl only writes the size it needs into `len`.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) } != 0 || len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len];
    // SAFETY: sysctl writes at most `len` bytes into `buf`, which holds that many, and sets
    // `len` to how many it wrote.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr() as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    buf.truncate(len);
    Some(buf)
}

/// The environment one of your processes was started with, from the kernel (`sysctl`
/// KERN_PROCARGS2, which `ps -E` reads): what it inherited, whoever its parent is now. None once
/// it's gone, and for another user's process. Apple's own programs (`/bin/sleep`, `/bin/zsh`)
/// show none but to root, which `ps` runs as: only their arguments come back (macOS 26).
pub fn environment(pid: u32) -> Option<HashMap<String, String>> {
    procargs_environment(&procargs(pid)?)
}

/// The command line in KERN_PROCARGS2's bytes: `argv[0..argc]` joined with spaces, matching
/// `ps -ww -o command=`.
fn procargs_command(buf: &[u8]) -> Option<String> {
    let argc = usize::try_from(i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?)).ok()?;
    if argc == 0 {
        return None;
    }
    let rest = &buf[4..];
    let mut at = rest.iter().position(|&b| b == 0)?;
    while rest.get(at) == Some(&0) {
        at += 1;
    }
    let mut args = Vec::with_capacity(argc.min(64));
    for _ in 0..argc {
        let end = rest.get(at..)?.iter().position(|&b| b == 0)?;
        args.push(String::from_utf8_lossy(&rest[at..at + end]));
        at += end + 1;
    }
    let cmd = args.join(" ");
    (!cmd.trim().is_empty()).then_some(cmd)
}

/// Direct children of `pid` with their start time and full command line, read straight from the
/// kernel (`proc_listchildpids`, `proc_pidinfo`, `KERN_PROCARGS2`) so callers on the engine thread
/// never spawn `pgrep`/`ps` (which hit 2 s timeouts under heavy Mac load). Returns `None` only if
/// enumeration failed or truncated so the caller can fall back.
pub fn child_commands(pid: u32) -> Option<Vec<(u32, Option<i64>, String)>> {
    if pid == 0 {
        return Some(Vec::new());
    }
    let mut cap = 64usize;
    let kids = loop {
        let mut buf = vec![0 as libc::pid_t; cap];
        let bytes = (buf.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
        // SAFETY: `__error()` returns this thread's `errno` slot; `proc_listchildpids` writes at
        // most `bytes` into zeroed `buf`.
        let (n, err) = unsafe {
            *libc::__error() = 0;
            let n = libc::proc_listchildpids(pid as libc::pid_t, buf.as_mut_ptr() as *mut libc::c_void, bytes);
            (n, *libc::__error())
        };
        if n < 0 || (n == 0 && err != 0) {
            return (err == libc::ESRCH).then_some(Vec::new());
        }
        let full = n > 0 && (buf[cap - 1] != 0 || (n as usize) >= buf.len() * std::mem::size_of::<libc::pid_t>());
        if !full {
            break buf;
        }
        if cap >= 4096 {
            return None;
        }
        cap *= 2;
    };
    let mut seen_pids = std::collections::HashSet::new();
    let mut out = Vec::new();
    for k in kids {
        if k <= 0 || !seen_pids.insert(k as u32) {
            continue;
        }
        let child = k as u32;
        let Some(info) = bsd_info(child) else { continue };
        if info.pbi_ppid != pid {
            continue;
        }
        let Some(cmd) = procargs(child).and_then(|buf| procargs_command(&buf)) else { continue };
        let started_ms = info.pbi_start_tvsec as i64 * 1000 + info.pbi_start_tvusec as i64 / 1000;
        out.push((child, Some(started_ms), cmd));
    }
    Some(out)
}

/// Every process, as `ps` lists them (`procs::list`), without running it. `ps` reads the whole
/// table in one call (KERN_PROC_ALL), and that call waits for any process working on becoming
/// another program (an exec) until it has: 25 s in a test here with 300 background threads
/// busy, and minutes on a Mac starting an iOS simulator, whose daemons each start with one: `ps`
/// ran out of its 20 s ten times in a row (2026-12-25). So does KERN_PROC_PID asked of that
/// process, but of no other, and what `proc_pidinfo` and KERN_PROCARGS2 say of your own answers
/// meanwhile. So each process is asked by itself: yours with those, and KERN_PROC_PID only for
/// the rest, another user's or one that has ended. 1,175 processes took 16 ms, where `ps` took
/// about 90. By pid, as `ps` has them.
///
/// Another user's process in a long exec can still hold it up, for as long as that takes, whatever
/// time `procs::list` was given. None has been seen to, and leaving theirs out would hide the
/// `sudo` a terminal is busy with from Close stale terminals.
///
/// Of another user's process the kernel says neither the arguments nor the CPU it has used,
/// which `ps` reads as root: its command is its program's path.
pub fn table() -> Option<Vec<super::Row>> {
    let mut pids = all_pids();
    pids.sort_unstable();
    (!pids.is_empty()).then(|| pids.into_iter().filter_map(|pid| row(pid as u32)).collect())
}

/// One process of the table. None once it's gone.
fn row(pid: u32) -> Option<super::Row> {
    let terminal = |dev: u32| tty_of(dev).and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_else(|| "??".into());
    if let Some(info) = bsd_info(pid) {
        // One whose arguments can't be read is named in parentheses, as `ps` has it.
        let command = procargs(pid).and_then(|buf| procargs_command(&buf)).unwrap_or_else(|| {
            let name: Vec<u8> = info.pbi_comm.iter().map(|&c| c as u8).take_while(|&b| b != 0).collect();
            format!("({})", String::from_utf8_lossy(&name))
        });
        return Some(super::Row {
            pid,
            ppid: info.pbi_ppid,
            tty: terminal(info.e_tdev),
            cpu_ms: cpu_ticks(pid).map(|t| ticks_ns(t) / 1_000_000),
            started_ms: Some((bsd_start(&info) / 1000) as i64),
            command: as_ps_writes(&command),
        });
    }
    let kinfo = kinfo_proc(pid)?;
    let l = listed_in(&kinfo);
    let command = match kinfo[P_STAT] {
        SZOMB => "<defunct>".into(),
        _ if ended_in(&kinfo) => format!("({})", l.name),
        _ => exe_of(pid).map_or_else(|| format!("({})", l.name), |p| p.to_string_lossy().into_owned()),
    };
    Some(super::Row { pid, ppid: l.ppid, tty: terminal(l.tdev), cpu_ms: None, started_ms: Some((kinfo_start(&kinfo) / 1000) as i64), command: as_ps_writes(&command) })
}

/// A command line with each control character in octal, as `ps` writes a tab and a newline
/// (`\011`, `\012`): what reads the table goes by that (`harness::listed_as`). Without the space an
/// empty last argument leaves at its end, as `procs.rs` reads `ps`'s.
fn as_ps_writes(command: &str) -> String {
    let written = command.chars().fold(String::with_capacity(command.len()), |mut out, c| {
        match c.is_ascii_control() {
            true => out.push_str(&format!("\\{:03o}", c as u32)),
            false => out.push(c),
        }
        out
    });
    written.trim().to_string()
}

/// The environment in KERN_PROCARGS2's bytes: the argument count, the executable's path and
/// the NULs that pad it, the arguments and then the environment, each ending in a NUL, and an
/// empty string after the last. An argument can be empty (`--tools ''`), so they're counted
/// rather than skipped; the padding is skipped as `ps` skips it.
fn procargs_environment(buf: &[u8]) -> Option<HashMap<String, String>> {
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    let rest = &buf[4..];
    let mut at = rest.iter().position(|&b| b == 0)?;
    while rest.get(at) == Some(&0) {
        at += 1;
    }
    for _ in 0..argc {
        at += rest.get(at..)?.iter().position(|&b| b == 0)? + 1;
    }
    let vars = rest.get(at..)?.split(|&b| b == 0).take_while(|v| !v.is_empty());
    Some(vars.filter_map(|v| std::str::from_utf8(v).ok()?.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listener, the connection it accepted and the one connected to it, each with its ends as
    /// the kernel has them: `socket_fdinfo`'s offsets read right.
    #[test]
    fn sockets_on_a_port_are_found() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let client = std::net::TcpStream::connect(at).unwrap();
        let (_accepted, from) = listener.accept().unwrap();
        assert_eq!(from, client.local_addr().unwrap());
        let found: Vec<Socket> = sockets_on(at.port()).into_iter().filter(|s| s.pid == std::process::id()).collect();
        let me = std::process::id();
        assert!(found.contains(&Socket { pid: me, local: at, remote: "0.0.0.0:0".parse().unwrap(), listening: true, open: false }), "{found:?}");
        assert!(found.contains(&Socket { pid: me, local: at, remote: from, listening: false, open: true }), "{found:?}");
        assert!(found.contains(&Socket { pid: me, local: from, remote: at, listening: false, open: true }), "{found:?}");
        assert_eq!(found.len(), 3, "{found:?}");
    }

    #[test]
    fn reads_the_environment_past_the_arguments_empty_ones_too() {
        let mut buf = 3i32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/usr/local/bin/claude\0\0\0\0claude\0--tools\0\0HOME=/Users/me\0SESSION=a=b\0\0ptr_munge=\0");
        let env = procargs_environment(&buf).unwrap();
        // The empty argument isn't taken for the end of the arguments, and nothing past the
        // environment's end is in it.
        assert_eq!(env, HashMap::from([("HOME".to_string(), "/Users/me".to_string()), ("SESSION".to_string(), "a=b".to_string())]));
        assert_eq!(procargs_environment(&3i32.to_ne_bytes()), None);
    }

    #[test]
    fn tty_device_cache_reuses_valid_entry_and_revalidates_stale_one() {
        use std::os::unix::fs::MetadataExt;
        use std::path::PathBuf;
        use std::sync::Mutex;

        let dev = std::fs::metadata("/dev/tty").unwrap().rdev() as u32;
        assert_eq!(dev_tty(dev).as_deref(), Some("tty"));

        let cache = Mutex::new(HashMap::new());
        let mut calls = 0usize;
        let first = tty_cached(&cache, dev, |d| {
            calls += 1;
            dev_tty(d)
        });
        assert_eq!(first, Some(PathBuf::from("/dev/tty")));
        assert_eq!(calls, 1);

        // Cache hit: validated by stat without calling lookup again.
        let second = tty_cached(&cache, dev, |_| {
            calls += 1;
            Some("tty".into())
        });
        assert_eq!(second, Some(PathBuf::from("/dev/tty")));
        assert_eq!(calls, 1);

        // A stale/wrong path in the cache fails rdev validation and falls back to lookup.
        cache.lock().unwrap().insert(dev, PathBuf::from("/dev/null"));
        let refreshed = tty_cached(&cache, dev, |d| {
            calls += 1;
            dev_tty(d)
        });
        assert_eq!(refreshed, Some(PathBuf::from("/dev/tty")));
        assert_eq!(calls, 2);

        // Non-tty names aren't returned or cached.
        let null_dev = std::fs::metadata("/dev/null").unwrap().rdev() as u32;
        assert_eq!(tty_cached(&cache, null_dev, |_| Some("null".into())), None);
        assert!(!cache.lock().unwrap().contains_key(&null_dev));
    }

    /// The table says what `ps` does of a process: its parent, its terminal and its command line,
    /// empty arguments, a tab and a newline in it too. One that has ended and isn't reaped yet
    /// is in it (the server reaps what a build before it left by it), and so is another user's.
    #[test]
    fn the_table_says_what_ps_does() {
        use std::process::{Command, Stdio};
        let row = |found: &dyn Fn(&crate::os::procs::Row) -> bool| {
            let since = std::time::Instant::now();
            loop {
                if let Some(r) = table().expect("the kernel lists the processes").into_iter().find(|r| found(r)) {
                    return r;
                }
                assert!(since.elapsed() < std::time::Duration::from_secs(60), "never listed");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        let by_ps = |pid: u32| {
            let out = crate::os::procs::spawn(Command::new("/bin/ps").args(["-ww", "-o", "ppid=,tty=,command=", "-p", &pid.to_string()]).env("LC_ALL", "en_US.UTF-8").stdout(Stdio::piped())).unwrap().wait_with_output().unwrap();
            let said = String::from_utf8(out.stdout).unwrap();
            let (ppid, rest) = said.trim_start().split_once(' ').unwrap();
            let (tty, command) = rest.trim_start().split_once(' ').unwrap();
            (ppid.parse::<u32>().unwrap(), tty.to_string(), command.trim().to_string())
        };
        let said = |r: &crate::os::procs::Row| (r.ppid, r.tty.clone(), r.command.clone());
        let me = std::process::id();

        // Waiting on its input, so there until it's ended.
        let mut waiting = crate::os::procs::spawn(Command::new("/bin/sh").args(["-c", "read x; :", "one\ttwo\nthree", "", "caf\u{e9}  au lait", ""]).stdin(Stdio::piped())).unwrap();
        let listed = row(&|r| r.pid == waiting.id() && r.command.contains("read x"));
        assert_eq!(said(&listed), by_ps(waiting.id()));
        assert_eq!((listed.ppid, listed.command.as_str()), (me, "/bin/sh -c read x; : one\\011two\\012three  caf\u{e9}  au lait"));
        assert!(listed.cpu_ms.is_some());
        assert_eq!(listed.started_ms, proc_start_ms(waiting.id()));

        // `script` gives what it runs a terminal of its own.
        let mut on_terminal = crate::os::procs::spawn(Command::new("/usr/bin/script").args(["-q", "/dev/null", "/bin/cat"]).stdin(Stdio::piped()).stdout(Stdio::null())).unwrap();
        let cat = row(&|r| r.ppid == on_terminal.id() && r.command == "/bin/cat");
        assert!(cat.tty.starts_with("ttys"), "{cat:?}");
        assert_eq!(said(&cat), by_ps(cat.pid));

        let mut ended = crate::os::procs::spawn(&mut Command::new("/usr/bin/true")).unwrap();
        let left = row(&|r| r.pid == ended.id() && r.command == "<defunct>");
        // On the terminal the tests run from, if any, until it's reaped, as the one above is.
        assert_eq!((left.ppid, &left.tty), (me, &listed.tty));

        let launchd = row(&|r| r.pid == 1);
        assert_eq!((launchd.ppid, launchd.tty.as_str(), launchd.command.as_str()), (0, "??", "/sbin/launchd"));
        assert!(launchd.started_ms.is_some());

        let _ = (waiting.kill(), waiting.wait(), on_terminal.kill(), on_terminal.wait(), ended.wait());
    }

    #[test]
    fn list_pids_errno_distinguishes_empty_from_error() {
        // Non-existent PGID returns empty (`Some(false)`), not `None`.
        assert_eq!(other_group_members(999_999, &[]), Some(false));
        // A libproc zero return accompanied by `EPERM` must report failure (`None`), not empty.
        assert_eq!(other_group_members_with(42, &[], |_, _| (0, libc::EPERM)), None);
        // `ESRCH` on a vanished PGID still maps cleanly to confirmed empty.
        assert_eq!(other_group_members_with(42, &[], |_, _| (0, libc::ESRCH)), Some(false));
        // A live child with zero children scans as complete and empty; injecting `(0, EPERM)` on
        // the same live child must report `complete == false`.
        let mut child = crate::os::procs::spawn(std::process::Command::new("/bin/sleep").arg("30")).expect("spawn sleep");
        let pid = child.id();
        let scan = snapshot_descendants(pid);
        assert!(scan.complete, "empty child list on live process must scan complete");
        assert!(scan.procs.is_empty());
        let failed = snapshot_descendants_with(pid, |_, _| (0, libc::EPERM), seen);
        assert!(!failed.complete, "zero return with EPERM on live parent must mark descendant scan incomplete");
        let _ = child.kill();
        let _ = child.wait();
    }

    /// A process working on exiting has ended as far as running anything goes, as a zombie has,
    /// though `proc_pidinfo` already refuses it and `kill(pid, 0)` still finds it. A running one
    /// hasn't, whatever else its flags say.
    #[test]
    fn a_process_working_on_exiting_has_ended() {
        let kinfo = |flag: i32, stat: u8| {
            let mut bytes = [0u8; 648];
            bytes[P_FLAG..P_FLAG + 4].copy_from_slice(&flag.to_ne_bytes());
            bytes[P_STAT] = stat;
            bytes
        };
        const SRUN: u8 = 2;
        const SSLEEP: u8 = 3;
        // An exec'd 64-bit process (P_EXEC | P_LP64), running or asleep.
        assert!(!ended_in(&kinfo(0x4004, SRUN)));
        assert!(!ended_in(&kinfo(0x4004, SSLEEP)));
        // The same with P_WEXIT, as an adapter's leader read between its signal and its zombie.
        assert!(ended_in(&kinfo(0x6004, SRUN)));
        assert!(ended_in(&kinfo(0x4004, SZOMB)));

        // This process runs; a child that has exited and isn't reaped is a zombie, gone as far as
        // a tree's workers go, and a scan from it is complete.
        assert!(matches!(seen(std::process::id()), Seen::Running { .. }));
        let mut child = crate::os::procs::spawn(&mut std::process::Command::new("/usr/bin/true")).expect("spawn true");
        let pid = child.id();
        let start = proc_start_key(pid);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !is_zombie(pid) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(seen(pid), Seen::Zombie, "an exited child not yet reaped is a zombie");
        if let Some(start_key) = start {
            assert_eq!(verified_status_inner(super::super::VerifiedProc { pid, start_key }), super::super::ProcStatus::Gone);
        }
        assert!(snapshot_descendants(pid).complete);
        let _ = child.wait();
    }

    /// What may wait for a process in the middle of an exec is asked only of one that what
    /// doesn't wait says nothing of.
    #[test]
    fn what_may_wait_is_asked_last() {
        let login = || Listed { ppid: 1, name: "login".into(), tdev: 268_435_462, tpgid: 11_479 };
        let slow = |_: u32| -> Option<Listed> { panic!("its exec would be waited for") };
        assert_eq!(listed_by(7, |_| Some(login()), slow).map(|l| l.name), Some("login".to_string()));
        assert_eq!(listed_by(7, |_| None, |pid| (pid == 7).then(login)).map(|l| l.tpgid), Some(11_479));

        // Of your own processes, and of anyone's parent and name, nothing that waits is asked; only
        // another user's terminal takes it. launchd is root's.
        let waited = |ask: &dyn Fn()| {
            let before = crate::os::procs::WAITING_LOOKUPS.get();
            ask();
            crate::os::procs::WAITING_LOOKUPS.get() - before
        };
        let me = std::process::id();
        let mut ended = crate::os::procs::spawn(&mut std::process::Command::new("/usr/bin/true")).expect("spawn true");
        while !is_zombie(ended.id()) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(waited(&|| assert!(listed(me).is_some() && tty(me) == your_tty(me))), 0);
        assert_eq!(waited(&|| assert_eq!(parent_and_name(1), Some((0, "launchd".into())))), 0);
        assert_eq!(waited(&|| assert_eq!(parent_and_name(ended.id()).map(|p| p.0), Some(me))), 0);
        assert_eq!(waited(&|| assert!(is_zombie(ended.id()) && !is_zombie(me) && !is_zombie(1))), 0);
        assert_eq!(waited(&|| assert!(listed(1).is_some() && your_tty(1).is_none())), 1);
        let _ = ended.wait();
        assert_eq!(parent_and_name(ended.id()), None);
    }

    #[test]
    fn a_process_is_named_as_ps_has_it() {
        let named = |comm: &str, name: &str| {
            let fixed = |s: &str, len: usize| -> Vec<libc::c_char> { s.bytes().map(|b| b as libc::c_char).chain(std::iter::repeat(0)).take(len).collect() };
            comm_of(&fixed(comm, 16), &fixed(name, 32))
        };
        assert_eq!(named("sleep", "sleep"), "sleep");
        assert_eq!(named("northwind-app-w", "northwind-app-worker"), "northwind-app-wo", "the one character it cuts");
        assert_eq!(named("SimMetalHost", "SimMetalHost (iPhone 18)"), "SimMetalHost", "one that named itself");
        assert_eq!(named("northwind-app-w", "kestrel"), "northwind-app-w");
    }

    /// What's said at once of one of your processes is what KERN_PROC_PID says of it, a name
    /// longer than either keeps included.
    #[test]
    fn your_processes_read_the_same_either_way() {
        let dir = std::env::temp_dir().join(format!("codealong-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let long = dir.join("northwind-app-worker");
        std::os::unix::fs::symlink("/bin/sleep", &long).unwrap();
        for program in [std::path::Path::new("/bin/sleep"), &long] {
            let mut child = crate::os::procs::spawn(std::process::Command::new(program).arg("30")).expect("spawn sleep");
            let all = |l: Listed| (l.ppid, l.name, l.tdev, l.tpgid);
            let (at_once, by_sysctl) = (your_listed(child.id()).map(all), kinfo_proc(child.id()).map(|k| all(listed_in(&k))));
            let _ = (child.kill(), child.wait());
            assert!(at_once.is_some());
            assert_eq!(at_once, by_sysctl, "{}", program.display());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The program of the test below: becomes `sleep` beside a thread in one read of two
    /// gigabytes, which its exec waits for. Run by it alone.
    #[test]
    #[ignore = "the other half of an_exec_holds_up_only_what_asks_kern_proc_pid"]
    fn becomes_sleep_beside_a_long_read() {
        if std::env::var_os("CODEALONG_LONG_EXEC").is_none() {
            return;
        }
        use std::os::{fd::AsRawFd, unix::process::CommandExt};
        std::thread::spawn(|| {
            let from = std::fs::File::open("/dev/random").unwrap();
            let mut into = vec![0u8; 2 << 20];
            let one = libc::iovec { iov_base: into.as_mut_ptr().cast(), iov_len: into.len() };
            // SAFETY: each of them is the whole of `into`, which outlives the read.
            unsafe { libc::readv(from.as_raw_fd(), [one; 1023].as_ptr(), 1023) };
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        panic!("{}", std::process::Command::new("/bin/sleep").arg("60").exec());
    }

    /// What was behind boards held for 15 and 28 s, as far as could be shown (2027-01-01): a
    /// process in the middle of an exec holds KERN_PROC_PID of it until it's over, 5 s here, and
    /// nothing else that's asked of it. Prints what each took:
    ///
    ///   scripts/cargo.sh test -p codealong-sys --lib an_exec_holds_up -- --ignored --nocapture
    #[test]
    #[ignore = "holds a process of its own in an exec for some seconds, reading 2 GB of /dev/random"]
    fn an_exec_holds_up_only_what_asks_kern_proc_pid() {
        let mut itself = std::process::Command::new(std::env::current_exe().unwrap());
        itself.args(["--exact", "os::procs::macos::tests::becomes_sleep_beside_a_long_read", "--ignored"]).env("CODEALONG_LONG_EXEC", "1").stdout(std::process::Stdio::null());
        let mut held = crate::os::procs::spawn(&mut itself).expect("this test's own program");
        let pid = held.id();
        // Under way: a while past when it asks for it.
        std::thread::sleep(std::time::Duration::from_secs(1));
        let (over, is_over) = std::sync::mpsc::channel();
        let began = std::time::Instant::now();
        std::thread::spawn(move || over.send((kinfo_proc(pid).is_some(), began.elapsed())));
        let mut looks = 0u32;
        let mut longest = std::time::Duration::ZERO;
        let (listed_it, held_for) = loop {
            if let Ok(said) = is_over.try_recv() {
                break said;
            }
            let t = std::time::Instant::now();
            assert!(parent_and_name(pid).is_some() && listed(pid).is_some() && !is_zombie(pid));
            let _ = (your_tty(pid), proc_start_key(pid), procargs(pid), cpu_ticks(pid));
            longest = longest.max(t.elapsed());
            looks += 1;
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        let _ = (held.kill(), held.wait());
        println!("KERN_PROC_PID {held_for:?}; {looks} looks at everything else meanwhile, the longest {longest:?}");
        assert!(listed_it, "it answered once the exec was over");
        assert!(looks > 10, "the rest was asked {looks} times while it waited");
    }

    /// `kinfo_proc`'s start key is `proc_pidinfo`'s, so a parent read by one when it was queued
    /// and by the other once it began to exit is still the same parent.
    #[test]
    fn a_process_starts_when_both_tables_say() {
        let me = std::process::id();
        assert_eq!(Some(kinfo_start(&kinfo_proc(me).unwrap())), proc_start_key(me));
        let mut child = crate::os::procs::spawn(std::process::Command::new("/bin/sleep").arg("30")).expect("spawn sleep");
        let pid = child.id();
        assert_eq!(seen(pid), Seen::Running { ppid: me, start: kinfo_start(&kinfo_proc(pid).unwrap()) });
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(seen(pid), Seen::Gone);
    }

    /// The scan over a made-up process table: each pid as it's read, and the children listed as
    /// its own.
    fn scan_over(root: u32, table: &[(u32, Seen, &[i32])]) -> crate::os::procs::DescendantScan {
        let table: HashMap<u32, (Seen, Vec<i32>)> = table.iter().map(|(pid, look, kids)| (*pid, (*look, kids.to_vec()))).collect();
        snapshot_descendants_with(
            root,
            |parent, buf| {
                let kids = table.get(&parent).map(|(_, kids)| kids.clone()).unwrap_or_default();
                buf[..kids.len()].copy_from_slice(&kids);
                (kids.len() as libc::c_int, 0)
            },
            |pid| table.get(&pid).map_or(Seen::Gone, |(look, _)| *look),
        )
    }

    /// A tree caught as its leader exits: the children it hasn't handed to launchd yet are still
    /// its own, a worker in a group of its own among them, and one exiting too is looked through
    /// for its own. Only what's read and checked makes the scan complete.
    #[test]
    fn a_tree_caught_exiting_still_has_its_workers_found() {
        let running = |ppid, start| Seen::Running { ppid, start };
        let exiting = |ppid, start| Seen::Exiting { ppid, start };
        let found = |scan: &crate::os::procs::DescendantScan| {
            let mut procs: Vec<(u32, u64)> = scan.procs.iter().map(|p| (p.pid, p.start_key)).collect();
            procs.sort();
            procs
        };
        // The leader (100) is exiting; 200 is a worker that moved to a session of its own; 250 is
        // exiting with a worker of its own, 300.
        let tree = [
            (100, exiting(1, 10), &[200, 250][..]),
            (200, running(100, 20), &[][..]),
            (250, exiting(100, 25), &[300][..]),
            (300, running(250, 30), &[][..]),
        ];
        // 250, exiting, is the tree's too until it has gone.
        let scan = scan_over(100, &tree);
        assert_eq!(found(&scan), vec![(200, 20), (250, 25), (300, 30)], "the workers of a leader working on exiting are still found");
        assert!(scan.complete);

        // A worker that can't be read leaves the scan incomplete, the rest found all the same.
        let mut unreadable = tree;
        unreadable[1].1 = Seen::Unreadable;
        let scan = scan_over(100, &unreadable);
        assert_eq!(found(&scan), vec![(250, 25), (300, 30)]);
        assert!(!scan.complete, "a listed worker that can't be checked keeps the scan incomplete");

        // Handed to launchd between the listing and the reading: still the leader's, as it started
        // before the listing. One that started after is another process under that pid.
        let mut handed_on = tree;
        handed_on[1].1 = running(1, 20);
        assert_eq!(found(&scan_over(100, &handed_on)), vec![(200, 20), (250, 25), (300, 30)]);
        handed_on[1].1 = running(1, u64::MAX / 2);
        assert_eq!(found(&scan_over(100, &handed_on)), vec![(250, 25), (300, 30)]);

        // A zombie's children are launchd's already: nothing more to find. A leader that can't be
        // read, or is gone, says nothing of its workers.
        let zombie = [(100, Seen::Zombie, &[200][..]), (200, running(100, 20), &[][..])];
        let scan = scan_over(100, &zombie);
        assert!(scan.complete && scan.procs.is_empty());
        for look in [Seen::Unreadable, Seen::Gone] {
            let scan = scan_over(100, &[(100, look, &[200][..]), (200, running(100, 20), &[][..])]);
            assert!(!scan.complete && scan.procs.is_empty());
        }

        // An exiting leader whose children can't be listed may still have some.
        let failed = snapshot_descendants_with(100, |_, _| (0, libc::EPERM), |pid| if pid == 100 { exiting(1, 10) } else { Seen::Gone });
        assert!(!failed.complete, "an exiting parent's children may not have been handed to launchd yet");
    }

    #[test]
    fn procargs_command_parses_argv_past_exec_path_and_padding() {
        let build = |argc: i32, exec: &[u8], pad: usize, args: &[&[u8]], env: &[&[u8]]| {
            let mut buf = argc.to_ne_bytes().to_vec();
            buf.extend_from_slice(exec);
            buf.resize(buf.len() + pad, 0);
            for a in args {
                buf.extend_from_slice(a);
                buf.push(0);
            }
            for e in env {
                buf.extend_from_slice(e);
                buf.push(0);
            }
            buf
        };
        let buf = build(3, b"/bin/zsh", 4, &[b"/bin/zsh", b"-c", b"eval 'npm test' < /dev/null"], &[b"HOME=/tmp"]);
        assert_eq!(procargs_command(&buf).as_deref(), Some("/bin/zsh -c eval 'npm test' < /dev/null"));
        let with_empty = build(3, b"/bin/tool", 1, &[b"tool", b"", b"arg"], &[]);
        assert_eq!(procargs_command(&with_empty).as_deref(), Some("tool  arg"));
        assert_eq!(procargs_command(&build(0, b"/bin/zsh", 1, &[], &[])), None);
        assert_eq!(procargs_command(&[1, 0]), None);
    }

    #[test]
    fn child_commands_reads_direct_children_from_kernel() {
        struct Kill(std::process::Child);
        impl Drop for Kill {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let arg = "eval 'echo codealong-child-commands' < /dev/null; read _";
        let child = Kill(
            crate::os::procs::spawn(std::process::Command::new("/bin/sh").args(["-c", arg]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())).expect("spawn sh"),
        );
        let pid = child.0.id();
        let found = child_commands(std::process::id()).expect("kernel child listing");
        let entry = found.iter().find(|(p, _, _)| *p == pid);
        let (_, started, cmd) = entry.expect("spawned child listed");
        assert!(started.is_some());
        assert_eq!(cmd, &format!("/bin/sh -c {arg}"));
        drop(child);
        assert_eq!(child_commands(0), Some(Vec::new()));
    }

    /// An exec in place waits for every other thread to end, and one left in the background class
    /// held it up for minutes (2026-12-23): none is left there, the pool's among them.
    #[test]
    fn no_thread_is_left_in_the_background_class_for_an_exec_to_wait_on() {
        extern "C" {
            fn dispatch_get_global_queue(class: libc::intptr_t, flags: libc::uintptr_t) -> *mut libc::c_void;
            fn dispatch_async_f(queue: *mut libc::c_void, context: *mut libc::c_void, work: extern "C" fn(*mut libc::c_void));
        }
        extern "C" fn sit(_: *mut libc::c_void) {
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        const UTILITY: i32 = 20;
        let background = libc::qos_class_t::QOS_CLASS_BACKGROUND;
        // The priority its class gives it, and a raise; None once it has ended. The background class
        // is 4, and the one above it 20, which is as high as any thread goes where the whole process
        // is held to that class, as CI's are. Not `pth_curpri`, what the scheduler has it at this
        // instant: that's 0 for any thread that has just yielded, and other tests' threads do.
        let priority = |t: libc::mach_port_t| unsafe {
            let mut info: libc::thread_extended_info = std::mem::zeroed();
            let mut n = libc::THREAD_EXTENDED_INFO_COUNT;
            (libc::thread_info(t, libc::THREAD_EXTENDED_INFO as u32, (&raw mut info).cast(), &mut n) == libc::KERN_SUCCESS).then_some(info.pth_priority)
        };

        let (ready, is_ready) = std::sync::mpsc::channel();
        let (end, ended) = std::sync::mpsc::channel::<()>();
        let own = std::thread::spawn(move || {
            let _ = ready.send(unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) });
            unsafe { libc::pthread_set_qos_class_self_np(background, 0) };
            let _ = ended.recv();
        });
        let own_port = is_ready.recv().expect("the background thread started");
        // One of the pool's, which may not have had its first turn when they're raised.
        unsafe { dispatch_async_f(dispatch_get_global_queue(background as libc::intptr_t, 0), std::ptr::null_mut(), sit) };
        // Seen from here, as it goes into the class: nothing here waits for it to have a turn once
        // it's there, which took this test 40 s on a busy Mac.
        let in_background = || priority(own_port).expect("a thread that's running") < UTILITY;
        while !in_background() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        let raised = Raised::all();
        assert!(raised.calls.is_some(), "libpthread's calls are there");
        assert!(raised.threads.contains(&own_port));
        let low: Vec<i32> = raised.threads.iter().filter_map(|t| priority(*t)).filter(|p| *p < UTILITY).collect();
        assert_eq!(low, Vec::<i32>::new(), "of {} threads", raised.threads.len());

        // An exec that failed leaves the process as it was.
        drop(raised);
        assert!(in_background());
        // Raised again to end, as an exec has it.
        let _raised = Raised::all();
        drop(end);
        own.join().expect("the background thread ended");
    }
}

extern "C" {
    // In libSystem since macOS 10.15; the libc crate doesn't declare it.
    fn posix_spawn_file_actions_addinherit_np(actions: *mut libc::posix_spawn_file_actions_t, fd: libc::c_int) -> libc::c_int;
    // This task's own port (`mach_task_self()` in C), and letting go of a port it was given.
    static mach_task_self_: libc::mach_port_t;
    fn mach_port_deallocate(task: libc::mach_port_t, name: libc::mach_port_t) -> libc::kern_return_t;
}

/// Every thread of this process, raised to macOS's user-interactive class until this is dropped.
///
/// An exec in place waits in the kernel, with no limit and deaf to signals, until each of the
/// process's other threads has run far enough to end. One in the background class runs only on
/// the efficiency cores, behind every other background thread there is, so on a Mac with a
/// thousand of those waiting (a booted iOS simulator brings as many) it can wait minutes for its
/// turn, and the exec with it: 159 and 274 s on 2026-12-23. The server starts no thread in that
/// class, but macOS's frameworks do on its behalf, in the pool libdispatch keeps, where an idle one
/// stays. At that day's loads an exec took 0.7 to 3.6 s with one such thread beside it, and 0.00
/// to 0.03 s with none, or with it raised first.
///
/// They're raised by their kernel ports, which only libpthread's calls for libdispatch do: the
/// public `pthread_override_qos_class_start_np` takes a `pthread_t`, which a pool thread that
/// hasn't had its first turn yet doesn't have, and that's the thread an exec waits longest for.
/// Looked up as it runs, so a macOS without them only leaves the threads as they are.
struct Raised {
    threads: Vec<libc::mach_port_t>,
    calls: Option<OverrideCalls>,
}

#[derive(Clone, Copy)]
struct OverrideCalls {
    start: unsafe extern "C" fn(libc::mach_port_t, libc::c_ulong, *mut libc::c_void) -> libc::c_int,
    end: unsafe extern "C" fn(libc::mach_port_t, *mut libc::c_void) -> libc::c_int,
    encode: unsafe extern "C" fn(libc::qos_class_t, libc::c_int, libc::c_ulong) -> libc::c_ulong,
}

impl OverrideCalls {
    fn find() -> Option<OverrideCalls> {
        // SAFETY: each name is libpthread's, with the signature its private headers give it
        // (pthread/qos_private.h), and is used only when it's there.
        unsafe {
            let find = |name: &std::ffi::CStr| Some(libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr())).filter(|f| !f.is_null());
            Some(OverrideCalls {
                start: std::mem::transmute(find(c"_pthread_qos_override_start_direct")?),
                end: std::mem::transmute(find(c"_pthread_qos_override_end_direct")?),
                encode: std::mem::transmute(find(c"_pthread_qos_class_encode")?),
            })
        }
    }
}

impl Raised {
    fn all() -> Raised {
        let calls = OverrideCalls::find();
        // SAFETY: task_threads gives this process's threads, a port each to let go of (`drop`), in
        // memory it made for the list, which is freed once copied.
        let threads = unsafe {
            let mut list: libc::thread_act_array_t = std::ptr::null_mut();
            let mut n: libc::mach_msg_type_number_t = 0;
            if libc::task_threads(mach_task_self_, &mut list, &mut n) != libc::KERN_SUCCESS {
                return Raised { threads: Vec::new(), calls };
            }
            let threads = std::slice::from_raw_parts(list, n as usize).to_vec();
            libc::vm_deallocate(mach_task_self_, list as libc::vm_address_t, n as usize * std::mem::size_of::<libc::mach_port_t>());
            threads
        };
        if let Some(c) = calls {
            for t in &threads {
                // SAFETY: a port held here; one whose thread has ended is refused, harmlessly.
                unsafe { (c.start)(*t, (c.encode)(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0, 0), std::ptr::null_mut()) };
            }
        }
        Raised { threads, calls }
    }
}

/// For an exec that failed: the process goes on, its threads as they were.
impl Drop for Raised {
    fn drop(&mut self) {
        for t in &self.threads {
            // SAFETY: the ports `all` was given, each let go of once.
            unsafe {
                if let Some(c) = self.calls {
                    (c.end)(*t, std::ptr::null_mut());
                }
                mach_port_deallocate(mach_task_self_, *t);
            }
        }
    }
}

/// Becomes the program `exe` in place (this process, its pid and its children kept), passing on
/// stdin, stdout, stderr and the descriptors in `keep` and nothing else: posix_spawn's
/// `POSIX_SPAWN_SETEXEC` with `POSIX_SPAWN_CLOEXEC_DEFAULT`, the passed ones named to it. macOS
/// passes only a descriptor not marked close-on-exec (one that is fails the exec with EBADF, as
/// does a closed one named: checked 2026-11-04), so `keep`'s are unmarked just before; a process
/// another thread starts in that moment would get them too, which is why the server hands over
/// one socket this way rather than its terminals (serve.rs `hand_over`). Its threads are raised
/// just before, or it can wait minutes on one of them (`Raised`). Returns only when it couldn't:
/// why.
pub fn exec_keeping(exe: &std::path::Path, args: &[std::ffi::OsString], env: &[(std::ffi::OsString, std::ffi::OsString)], keep: &[super::Fd]) -> std::io::Error {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let c = |bytes: &[u8]| CString::new(bytes).map_err(|_| std::io::Error::other("a NUL in what to run"));
    let path = match c(exe.as_os_str().as_bytes()) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let mut argv = vec![path.clone()];
    for a in args {
        match c(a.as_bytes()) {
            Ok(a) => argv.push(a),
            Err(e) => return e,
        }
    }
    let envs: Vec<CString> = env.iter().filter_map(|(k, v)| c(&[k.as_bytes(), b"=", v.as_bytes()].concat()).ok()).collect();
    let argp: Vec<*mut libc::c_char> = argv.iter().map(|a| a.as_ptr().cast_mut()).chain(std::iter::once(std::ptr::null_mut())).collect();
    let envp: Vec<*mut libc::c_char> = envs.iter().map(|e| e.as_ptr().cast_mut()).chain(std::iter::once(std::ptr::null_mut())).collect();
    // SAFETY: the attributes and file actions are made, used and destroyed here; the strings
    // outlive the call, which replaces this process when it succeeds.
    unsafe {
        let mut attr: libc::posix_spawnattr_t = std::mem::zeroed();
        let mut actions: libc::posix_spawn_file_actions_t = std::mem::zeroed();
        if libc::posix_spawnattr_init(&mut attr) != 0 || libc::posix_spawn_file_actions_init(&mut actions) != 0 {
            return std::io::Error::last_os_error();
        }
        for fd in keep {
            let f = libc::fcntl(*fd, libc::F_GETFD);
            if f >= 0 {
                libc::fcntl(*fd, libc::F_SETFD, f & !libc::FD_CLOEXEC);
            }
        }
        let flags = (libc::POSIX_SPAWN_SETEXEC | libc::POSIX_SPAWN_CLOEXEC_DEFAULT) as libc::c_short;
        let mut r = libc::posix_spawnattr_setflags(&mut attr, flags);
        // Stdin, stdout and stderr where they're open (a server may have no stdin): naming a
        // closed one fails the whole exec.
        let open = |fd: libc::c_int| libc::fcntl(fd, libc::F_GETFD) >= 0;
        for fd in [0, 1, 2].into_iter().filter(|fd| open(*fd)).chain(keep.iter().copied()) {
            if r == 0 {
                r = posix_spawn_file_actions_addinherit_np(&mut actions, fd);
            }
        }
        if r == 0 {
            let mut pid: libc::pid_t = 0;
            let _raised = Raised::all();
            r = libc::posix_spawn(&mut pid, path.as_ptr(), &actions, &attr, argp.as_ptr(), envp.as_ptr());
        }
        libc::posix_spawn_file_actions_destroy(&mut actions);
        libc::posix_spawnattr_destroy(&mut attr);
        std::io::Error::from_raw_os_error(r)
    }
}
