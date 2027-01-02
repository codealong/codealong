//! The process table on Windows: a Toolhelp snapshot for each process's parent and name,
//! `GetProcessTimes` for its start and CPU, the TCP table for what listens, and a process's own
//! memory (its PEB's process parameters) for its folder and environment, which Windows keeps
//! nowhere else. A process has no terminal device there, and only yours (in your session) are
//! read, as macOS answers.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, HANDLE, INVALID_HANDLE_VALUE, NO_ERROR, STILL_ACTIVE};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetExitCodeProcess, GetProcessTimes, IsWow64Process, OpenProcess, SetPriorityClass, TerminateProcess, BELOW_NORMAL_PRIORITY_CLASS, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_TERMINATE, PROCESS_VM_READ};

use super::{Listed, Listener, Signal};

/// A process as the snapshot lists it.
#[derive(Clone)]
struct Entry {
    pid: u32,
    ppid: u32,
    name: String,
}

/// How long one snapshot answers for: a walk up a process's parents, or down its tree, asks
/// for many in a moment, and a snapshot of every process costs a millisecond or two.
const FRESH: Duration = Duration::from_millis(250);

static LAST_SNAPSHOT: Mutex<Option<(Instant, Arc<Vec<Entry>>)>> = Mutex::new(None);

fn snapshot() -> Arc<Vec<Entry>> {
    let mut last = LAST_SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, list)) = last.as_ref().filter(|(at, _)| at.elapsed() < FRESH) {
        let _ = at;
        return list.clone();
    }
    let list = Arc::new(take_snapshot());
    *last = Some((Instant::now(), list.clone()));
    list
}

/// Drops the cached Toolhelp process snapshot so the next lookup reads a fresh one from Windows
/// (used when verifying a newly launched socket caller whose PID isn't in the 250 ms cache yet).
pub fn refresh_snapshot() {
    *LAST_SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn take_snapshot() -> Vec<Entry> {
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed before returning; each entry is a struct with its
    // size set, which the calls fill.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e) != 0;
        while more {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let exe = String::from_utf16_lossy(&e.szExeFile[..len]);
            // `ps -c` names a program without its extension, as macOS and Linux have none.
            let name = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(&exe).to_string();
            out.push(Entry { pid: e.th32ProcessID, ppid: e.th32ParentProcessID, name });
            more = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

fn entry(pid: u32) -> Option<Entry> {
    snapshot().iter().find(|e| e.pid == pid).cloned()
}

/// A process opened to ask about, closed when dropped.
struct Process(HANDLE);

impl Process {
    fn open(pid: u32, access: u32) -> Option<Process> {
        // SAFETY: OpenProcess takes plain values; null is an error (gone, or not ours to open).
        let h = unsafe { OpenProcess(access, 0, pid) };
        // Built only once it's open: a Process drops by closing its handle.
        if h.is_null() {
            None
        } else {
            Some(Process(h))
        }
    }

    /// When it started, and the CPU it has used, its own and the kernel's for it, in 100 ns.
    fn times(&self) -> Option<(FILETIME, u64)> {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open; the four structs are filled by the call.
        let ok = unsafe { GetProcessTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user) } != 0;
        ok.then(|| (created, ticks(kernel) + ticks(user)))
    }

    /// `len` bytes of its memory at `at`.
    fn read(&self, at: usize, len: usize) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len];
        let mut got = 0usize;
        // SAFETY: the buffer holds `len` bytes; the call says how many it copied.
        let ok = unsafe { ReadProcessMemory(self.0, at as *const c_void, buf.as_mut_ptr().cast(), len, &mut got) } != 0;
        (ok && got == len).then_some(buf)
    }

    fn read_usize(&self, at: usize) -> Option<usize> {
        Some(usize::from_ne_bytes(self.read(at, std::mem::size_of::<usize>())?.try_into().ok()?))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and nothing uses it after this.
        unsafe { CloseHandle(self.0) };
    }
}

fn ticks(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
}

/// 100 ns intervals from 1601 to 1970, where a FILETIME's count starts and an epoch's.
const EPOCH_TICKS: u64 = 116_444_736_000_000_000;

pub fn proc_start_ms(pid: u32) -> Option<i64> {
    let (created, _) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.times()?;
    Some((ticks(created).checked_sub(EPOCH_TICKS)? / 10_000) as i64)
}

/// Checks `proc` against its creation FILETIME start key.
pub(crate) fn verified_status_inner(proc: super::VerifiedProc) -> super::ProcStatus {
    match proc_start_key(proc.pid) {
        Some(key) if key == proc.start_key => super::ProcStatus::SameAlive,
        Some(_) => super::ProcStatus::Gone,
        None => {
            if alive(proc.pid) {
                super::ProcStatus::Unknown
            } else {
                super::ProcStatus::Gone
            }
        }
    }
}

/// Sends `sig` to `proc` after verifying its creation FILETIME start key still matches.
pub(crate) fn signal_verified_inner(proc: super::VerifiedProc, sig: super::Signal) -> bool {
    proc_start_key(proc.pid) == Some(proc.start_key) && super::signal(proc.pid, sig).is_ok()
}

/// Process start identity key (100 ns FILETIME creation ticks) for PID-reuse verification.
pub fn proc_start_key(pid: u32) -> Option<u64> {
    let (created, _) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.times()?;
    Some(ticks(created))
}

/// Non-reaping direct-child state on Windows: positively verifies `parent_pid(pid)` matches this
/// process before reporting `Running` so unrelated live PIDs are never treated as owned children.
pub fn peek_child(pid: u32) -> super::ChildState {
    if pid == 0 || parent_pid(pid) != Some(std::process::id()) {
        super::ChildState::NotChild
    } else if alive(pid) {
        super::ChildState::Running
    } else {
        super::ChildState::Exited
    }
}

/// Windows uses Job Objects (`Group`) rather than POSIX process groups.
pub fn other_group_members(_pgid: u32, _exclude: &[u32]) -> Option<bool> {
    Some(false)
}

/// Windows uses Job Objects (`Group`) rather than POSIX descendant walks across `exec`.
pub fn snapshot_descendants(_root_pid: u32) -> super::DescendantScan {
    super::DescendantScan { procs: Vec::new(), complete: true }
}

/// Its parent, when that's still the process that started it: Windows keeps the parent's pid
/// after the parent exits, and gives the pid to the next process, which started after its
/// "child".
pub fn parent_pid(pid: u32) -> Option<u32> {
    let ppid = entry(pid)?.ppid;
    if ppid == 0 {
        return None;
    }
    match (proc_start_ms(pid), proc_start_ms(ppid)) {
        (Some(child), Some(parent)) if parent > child => None,
        _ => Some(ppid),
    }
}

/// As macOS's process table has it, a process without a terminal on NODEV (all ones): none has
/// one on Windows.
pub(crate) fn listed(pid: u32) -> Option<Listed> {
    let e = entry(pid)?;
    Some(Listed { ppid: e.ppid, name: e.name, tdev: u32::MAX, tpgid: -1 })
}

/// A process's parent and name, for any process.
pub(crate) fn parent_and_name(pid: u32) -> Option<(u32, String)> {
    listed(pid).map(|l| (l.ppid, l.name))
}

/// Windows has no terminal devices: a console is no file a session is known by.
pub fn tty(_pid: u32) -> Option<PathBuf> {
    None
}

pub fn your_tty(pid: u32) -> Option<PathBuf> {
    tty(pid)
}

/// Whether a process runs in your session, which is how far "yours" is told on Windows without
/// reading each one's owner.
fn in_my_session(pid: u32) -> bool {
    static MINE: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    let session = |pid: u32| {
        let mut s = 0u32;
        // SAFETY: it writes the session's id into the one u32 it's given.
        (unsafe { ProcessIdToSessionId(pid, &mut s) } != 0).then_some(s)
    };
    // SAFETY: GetCurrentProcessId can't fail.
    let mine = *MINE.get_or_init(|| session(unsafe { GetCurrentProcessId() }));
    mine.is_some() && session(pid) == mine
}

/// A TCP table of one family's listening sockets, with their owners: its rows as bytes, sized
/// as the call asks.
fn tcp_table(family: u16) -> Vec<u8> {
    let mut len = 0u32;
    // SAFETY: the first call asks only for the size; the second fills a buffer of it, and is
    // asked again if the table grew in between.
    unsafe {
        GetExtendedTcpTable(std::ptr::null_mut(), &mut len, 0, family as u32, TCP_TABLE_OWNER_PID_LISTENER, 0);
        for _ in 0..3 {
            let mut buf = vec![0u8; len as usize + 1024];
            len = buf.len() as u32;
            if GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut len, 0, family as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) == NO_ERROR {
                buf.truncate(len as usize);
                return buf;
            }
        }
    }
    Vec::new()
}

/// The rows of a table the call wrote: a u32 count, then the rows, aligned as `T` is.
fn rows<T: Copy>(table: &[u8]) -> Vec<T> {
    if table.len() < 4 {
        return Vec::new();
    }
    let n = u32::from_ne_bytes(table[..4].try_into().unwrap()) as usize;
    let start = 4usize.next_multiple_of(std::mem::align_of::<T>());
    (0..n)
        .filter_map(|i| {
            let at = start + i * std::mem::size_of::<T>();
            let bytes = table.get(at..at + std::mem::size_of::<T>())?;
            // SAFETY: the bytes are a whole row of the table's kind, read unaligned.
            Some(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
        })
        .collect()
}

pub fn listeners() -> Vec<Listener> {
    let mut by_pid: HashMap<u32, Vec<(u16, std::net::IpAddr)>> = HashMap::new();
    let mut add = |pid: u32, port: u16, addr: std::net::IpAddr| {
        let ports = by_pid.entry(pid).or_default();
        match ports.iter_mut().find(|(p, _)| *p == port) {
            // Listening on both families: IPv4 is reached the same way everywhere.
            Some(have) if have.1.is_ipv6() && addr.is_ipv4() => have.1 = addr,
            Some(_) => {}
            None => ports.push((port, addr)),
        }
    };
    for r in rows::<MIB_TCPROW_OWNER_PID>(&tcp_table(AF_INET)) {
        let a = std::net::Ipv4Addr::from(u32::from_be(r.dwLocalAddr));
        let a = if a.is_unspecified() { std::net::Ipv4Addr::LOCALHOST } else { a };
        add(r.dwOwningPid, u16::from_be(r.dwLocalPort as u16), a.into());
    }
    for r in rows::<MIB_TCP6ROW_OWNER_PID>(&tcp_table(AF_INET6)) {
        let a = std::net::Ipv6Addr::from(r.ucLocalAddr);
        let a = if a.is_unspecified() { std::net::Ipv6Addr::LOCALHOST } else { a };
        add(r.dwOwningPid, u16::from_be(r.dwLocalPort as u16), a.into());
    }
    let mut out = Vec::new();
    for (pid, ports) in by_pid {
        if pid == 0 || !in_my_session(pid) {
            continue;
        }
        let name = entry(pid).map(|e| e.name).unwrap_or_default();
        let cwd = cwd_of(pid).unwrap_or_default();
        let started_ms = proc_start_ms(pid).unwrap_or(0);
        out.extend(ports.into_iter().map(|(port, addr)| Listener { pid, port, addr, name: name.clone(), cwd: cwd.clone(), started_ms }));
    }
    out
}

/// A process and every one under it, with the CPU they've used: each one's children from the
/// snapshot (those that started after it, `parent_pid`'s rule), and its CPU from
/// `GetProcessTimes`. None when the process has gone.
pub fn tree(pid: u32) -> Option<super::Tree> {
    let list = snapshot();
    let mut pids = vec![pid];
    let mut i = 0;
    while i < pids.len() && pids.len() < super::TREE_MOST {
        let parent = pids[i];
        let started = proc_start_ms(parent);
        for e in list.iter().filter(|e| e.ppid == parent && e.pid != parent) {
            let after = match (started, proc_start_ms(e.pid)) {
                (Some(p), Some(c)) => c >= p,
                _ => true,
            };
            if after && !pids.contains(&e.pid) {
                pids.push(e.pid);
            }
        }
        i += 1;
    }
    pids.truncate(super::TREE_MOST);
    let mut cpu: u64 = 0;
    for (at, &p) in pids.iter().enumerate() {
        match Process::open(p, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|h| h.times()) {
            Some((_, t)) => cpu = cpu.saturating_add(t),
            None if at == 0 => return None,
            // One that ended between the listing and now: the next look won't list it.
            None => {}
        }
    }
    Some(super::Tree { pids, cpu_ns: cpu.saturating_mul(100) })
}

/// Windows lists a process's handles only to a debugger's way of asking: not read.
pub fn open_kinds(_pid: u32) -> Option<super::Kinds> {
    None
}

/// Nor the files it has open.
pub fn open_files(_pid: u32) -> Option<Vec<PathBuf>> {
    None
}

/// What `NtQueryInformationProcess` says of a process: where its PEB is.
#[repr(C)]
struct BasicInformation {
    exit_status: i32,
    peb: usize,
    affinity: usize,
    priority: i32,
    pid: usize,
    ppid: usize,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(process: HANDLE, class: u32, info: *mut c_void, len: u32, returned: *mut u32) -> i32;
}

/// Where a 64-bit process's PEB keeps its process parameters, and where those keep its folder
/// (a UNICODE_STRING), its environment block and the block's size. Windows doesn't document
/// these, but every 64-bit Windows since 8 has them here, x64 and ARM64 alike.
const PEB_PARAMETERS: usize = 0x20;
const PARAMETERS_CWD: usize = 0x38;
const PARAMETERS_COMMAND_LINE: usize = 0x70;
const PARAMETERS_ENVIRONMENT: usize = 0x80;
const PARAMETERS_ENVIRONMENT_SIZE: usize = 0x3F0;

/// A process's parameters, opened to read: none for a 32-bit process, whose PEB is laid out
/// otherwise.
fn parameters(pid: u32) -> Option<(Process, usize)> {
    let p = Process::open(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let mut wow = 0;
    // SAFETY: the handle is open; it writes one BOOL.
    if unsafe { IsWow64Process(p.0, &mut wow) } == 0 || wow != 0 {
        return None;
    }
    // SAFETY: class 0 is ProcessBasicInformation, which fills the struct it's given.
    let mut info: BasicInformation = unsafe { std::mem::zeroed() };
    let status = unsafe { NtQueryInformationProcess(p.0, 0, (&mut info as *mut BasicInformation).cast(), std::mem::size_of::<BasicInformation>() as u32, std::ptr::null_mut()) };
    if status < 0 || info.peb == 0 {
        return None;
    }
    let params = p.read_usize(info.peb + PEB_PARAMETERS)?;
    Some((p, params))
}

/// A UNICODE_STRING in another process: its length in bytes, then (aligned) where its text is.
fn unicode_string(p: &Process, at: usize) -> Option<String> {
    let len = u16::from_ne_bytes(p.read(at, 2)?.try_into().ok()?) as usize;
    let text = p.read_usize(at + 8)?;
    let bytes = p.read(text, len)?;
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).collect();
    Some(String::from_utf16_lossy(&wide))
}
/// The file a process runs (`QueryFullProcessImageNameW`), canonical as `this_binary` is: what it
/// runs whatever it says of itself. None once it's gone, or where Windows won't say.
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    let p = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut wide = vec![0u16; 32_768];
    let mut len = wide.len() as u32;
    // SAFETY: the handle is open; the call writes at most `len` characters and sets `len` to them.
    let ok = unsafe { QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, wide.as_mut_ptr(), &mut len) } != 0;
    if !ok || len == 0 {
        return None;
    }
    dunce::canonicalize(std::ffi::OsString::from_wide(&wide[..len as usize])).ok()
}


pub fn cwd_of(pid: u32) -> Option<PathBuf> {
    let (p, params) = parameters(pid)?;
    let dir = unicode_string(&p, params + PARAMETERS_CWD)?;
    // `C:\work\` keeps its last backslash there; a drive's root keeps it.
    let dir = if dir.len() > 3 { dir.trim_end_matches('\\') } else { dir.as_str() };
    (!dir.is_empty()).then(|| PathBuf::from(dir))
}

/// A process's command line as it was started, which Windows keeps as one string.
pub fn command_line(pid: u32) -> Option<String> {
    let (p, params) = parameters(pid)?;
    unicode_string(&p, params + PARAMETERS_COMMAND_LINE).filter(|c| !c.is_empty())
}

/// Every process, as `ps` would list them: the snapshot's, each with its times and its command
/// line, or its program's name where Windows won't let it be read (another user's, an elevated
/// one's).
pub fn table() -> Option<Vec<super::Row>> {
    let rows = snapshot()
        .iter()
        .filter(|e| e.pid != 0)
        .map(|e| {
            let times = Process::open(e.pid, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|p| p.times());
            super::Row {
                pid: e.pid,
                ppid: e.ppid,
                tty: "??".into(),
                cpu_ms: times.map(|(_, cpu)| cpu / 10_000),
                started_ms: times.and_then(|(created, _)| ticks(created).checked_sub(EPOCH_TICKS)).map(|t| (t / 10_000) as i64),
                command: command_line(e.pid).unwrap_or_else(|| e.name.clone()),
            }
        })
        .collect();
    Some(rows)
}

/// The CPU a process has used (`super::CpuUsed`); Windows keeps none for its ended children. None
/// once it's gone, or where Windows won't say (an elevated one's).
pub fn cpu_used(pid: u32) -> Option<super::CpuUsed> {
    let (created, cpu) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.times()?;
    Some(super::CpuUsed { own_ns: cpu.saturating_mul(100), ended_ns: 0, started: ticks(created) })
}

/// Windows holds no process answerable for another; the ones above it say whose it is.
pub fn responsible(_pid: u32) -> Option<u32> {
    None
}

/// Windows uses `table()` in `procs::child_commands`.
pub fn child_commands(_pid: u32) -> Option<Vec<(u32, Option<i64>, String)>> {
    None
}

pub fn environment(pid: u32) -> Option<HashMap<String, String>> {
    let (p, params) = parameters(pid)?;
    let block = p.read_usize(params + PARAMETERS_ENVIRONMENT)?;
    let size = p.read_usize(params + PARAMETERS_ENVIRONMENT_SIZE)?.min(1 << 20);
    let bytes = p.read(block, size)?;
    let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).collect();
    Some(environ(&wide))
}

/// An environment block: `NAME=value` wide strings, each ending in a NUL, the block in another.
/// Windows' own entries for each drive's folder (`=C:=C:\work`) start with `=`, and aren't
/// variables. Names come back in capitals: Windows matches them whatever their case (its own
/// `Path` is `PATH`), and the names asked for here are written so.
fn environ(wide: &[u16]) -> HashMap<String, String> {
    wide.split(|&c| c == 0)
        .take_while(|v| !v.is_empty())
        .filter_map(|v| {
            let s = String::from_utf16_lossy(v);
            let (k, v) = s.split_once('=')?;
            (!k.is_empty()).then(|| (k.to_uppercase(), v.to_string()))
        })
        .collect()
}

/// Windows can't become another program in place: a process starts a new one.
pub fn exec_keeping(_exe: &std::path::Path, _args: &[std::ffi::OsString], _env: &[(std::ffi::OsString, std::ffi::OsString)], _keep: &[super::Fd]) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Unsupported, "Windows can't replace a running program in place")
}

/// Whether a process is there, yours or not: one Windows won't open for you is someone's.
pub fn alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Some(p) = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
        // SAFETY: reads this thread's last error, which the failed open just set.
        return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
    };
    let mut code = 0u32;
    // SAFETY: the handle is open; it writes one u32. A process that has exited has its exit
    // code there, and one still running STILL_ACTIVE.
    (unsafe { GetExitCodeProcess(p.0, &mut code) }) != 0 && code == STILL_ACTIVE as u32
}

/// Tells the process `pid`: those that end it end it at once, as SIGKILL does.
pub fn signal(pid: u32, sig: Signal) -> std::io::Result<()> {
    match sig {
        Signal::Continue => Ok(()),
        Signal::Interrupt => Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "Windows can't interrupt another console's program")),
        Signal::HangUp | Signal::Terminate | Signal::Kill => {
            let p = Process::open(pid, PROCESS_TERMINATE).ok_or_else(std::io::Error::last_os_error)?;
            // SAFETY: the handle is open with the right to end it.
            match unsafe { TerminateProcess(p.0, 1) } {
                0 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            }
        }
    }
}

/// Windows has no process groups: what a process started is its tree, which is told from the
/// last started first, so none is left without its parent for long.
pub fn signal_group(group: u32, sig: Signal) -> std::io::Result<()> {
    let pids = tree(group).map(|t| t.pids).unwrap_or_else(|| vec![group]);
    let mut first = Ok(());
    for pid in pids.into_iter().rev() {
        if let Err(e) = signal(pid, sig) {
            if pid == group {
                first = Err(e);
            }
        }
    }
    first
}

/// The group that `signal_group` tells: the process itself, whose tree it is.
pub fn group_of(pid: u32) -> Option<u32> {
    alive(pid).then_some(pid)
}

/// Whether the process representing `group` is still running.
pub fn group_alive(group: u32) -> bool {
    alive(group)
}

/// Windows has no POSIX zombie state.
pub fn is_zombie(_pid: u32) -> bool {
    false
}

/// A program on Windows is told its name in its command line, which `Command` writes from the
/// program as given.
pub fn set_arg0(_cmd: &mut std::process::Command, _name: &std::ffi::OsStr) {}

/// Whether a file runs: Windows runs a file by its extension, which a name found with
/// `names_to_find` has.
pub fn may_run(at: &std::path::Path) -> bool {
    at.is_file()
}

/// A program's names to look for in a folder of a PATH: as given when it has an extension, else
/// with each extension Windows runs (`PATHEXT`: `.COM;.EXE;.BAT;.CMD` and the rest), so that a
/// `.cmd` npm installs for a command (`claude.cmd`) is found as `claude`.
pub fn names_to_find(program: &std::ffi::OsStr) -> Vec<std::ffi::OsString> {
    if std::path::Path::new(program).extension().is_some() {
        return vec![program.to_os_string()];
    }
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    exts.split(';')
        .filter(|e| !e.is_empty())
        .map(|e| {
            let mut name = program.to_os_string();
            name.push(e.to_ascii_lowercase());
            name
        })
        .collect()
}

/// Lowers a process just started below the app's priority, so under load it yields to the
/// agents and to the windows.
pub fn lower_priority(pid: u32) {
    if let Some(p) = Process::open(pid, PROCESS_SET_INFORMATION) {
        // SAFETY: the handle is open with the right to change its priority.
        unsafe { SetPriorityClass(p.0, BELOW_NORMAL_PRIORITY_CLASS) };
    }
}

/// An anonymous pipe on Windows can't answer at once instead of waiting (std takes a pipe set
/// not to wait for a broken one), so writes to one wait until the child reads.
pub fn nonblocking<P>(_pipe: &P) {}

/// Windows doesn't hand pipes across an exec, so the reader blocks directly in `read`.
pub fn readable_within(_pipe: &std::fs::File, _wait: Duration) -> bool {
    true
}

/// Turns a child's stdin pipe into a `File`.
pub fn pipe_in_from_child(pipe: std::process::ChildStdin) -> std::fs::File {
    std::os::windows::io::OwnedHandle::from(pipe).into()
}

/// Turns a child's stdout pipe into a `File`.
pub fn pipe_out_from_child(pipe: std::process::ChildStdout) -> std::fs::File {
    std::os::windows::io::OwnedHandle::from(pipe).into()
}

/// Nothing is handed over on Windows.
pub fn dup_pipe(_pipe: &std::fs::File) -> Option<super::Fd> {
    None
}

/// Windows does not pass live pipe descriptors across `exec`, so `Client::hand_over` can skip
/// pausing idle stdout readers.
pub fn supports_pipe_handover() -> bool {
    false
}

/// Nothing is handed over on Windows.
///
/// # Safety
///
/// None needed: nothing is taken.
pub unsafe fn pipe_from_handed(_fd: super::Fd) -> std::io::Result<std::fs::File> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, crate::os::not_on_windows("Handing agent pipes to a new build")))
}

/// Checks whether `pid` has exited on Windows.
pub fn try_reap(pid: u32) -> bool {
    !alive(pid)
}

/// Writes all of `bytes` to a child's input. A write there waits until the child takes it
/// (`nonblocking`), so a thread of its own asks every `tick` whether to give up, and then cancels
/// it (`CancelIoEx`, as `Pipes` does). Windows doesn't say how much of a cancelled write went, so
/// a cancelled write is taken for part of it; giving up before writing returns `Wrote::Nothing`,
/// and hard I/O errors report `(error, wrote_any)`.
pub fn write_within(
    pipe: &mut (impl std::io::Write + std::os::windows::io::AsRawHandle),
    bytes: &[u8],
    tick: Duration,
    give_up: &(dyn Fn() -> bool + Sync),
) -> std::result::Result<super::Wrote, (std::io::Error, bool)> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use windows_sys::Win32::System::IO::CancelIoEx;
    if give_up() {
        return Ok(super::Wrote::Nothing);
    }
    let handle = pipe.as_raw_handle() as usize;
    let cancelled = &AtomicBool::new(false);
    let (done, waiting) = channel::<()>();
    std::thread::scope(|s| {
        s.spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = waiting.recv_timeout(tick) {
                if give_up() {
                    cancelled.store(true, Ordering::SeqCst);
                    // SAFETY: the pipe's own handle, open until the write below has returned and
                    // this scope has ended; one with nothing waiting on it answers that there was
                    // nothing to cancel, and the next tick cancels a write that started after.
                    unsafe { CancelIoEx(handle as HANDLE, std::ptr::null()) };
                }
            }
        });
        let mut rest = bytes;
        let mut res: std::result::Result<super::Wrote, (std::io::Error, bool)> = Ok(super::Wrote::All);
        while !rest.is_empty() {
            if give_up() {
                res = Ok(if rest.len() < bytes.len() { super::Wrote::Part } else { super::Wrote::Nothing });
                break;
            }
            match pipe.write(rest) {
                Ok(0) => {
                    res = Err((std::io::Error::new(std::io::ErrorKind::WriteZero, "failed to write whole buffer"), rest.len() < bytes.len()));
                    break;
                }
                Ok(n) => rest = &rest[n..],
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    res = if cancelled.load(Ordering::SeqCst) {
                        Ok(super::Wrote::Part)
                    } else {
                        Err((e, rest.len() < bytes.len()))
                    };
                    break;
                }
            }
        }
        drop(done);
        res
    })
}

/// Starts `cmd`. Rust starts one program at a time on Windows, so that none is given another's
/// handles, and it needs no turn of ours (POSIX's `start.rs`).
pub fn spawn(cmd: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    cmd.spawn()
}

/// Starts `cmd` apart from this process, so it outlives it. A child there does already: nothing
/// ends a process with the one that started it unless a job says so, and none is made here.
pub fn detach(_cmd: &mut std::process::Command) {}

/// The watcher that ends a process group should this process go (POSIX's `lifeline.rs`), which
/// Windows never needs: a Job Object made with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` ends every
/// process in it as this process ends (`Group::attach_kill_on_close`). None is ever made, and
/// nothing is handed over here (`supports_pipe_handover`).
pub enum Lifeline {}

impl Lifeline {
    pub fn watch(_group: u32) -> std::io::Result<Lifeline> {
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "Windows ends a group with its Job Object"))
    }

    pub fn pid(&self) -> u32 {
        match *self {}
    }

    pub fn release(&mut self) {
        match *self {}
    }

    pub fn try_reap(&mut self) -> bool {
        match *self {}
    }

    pub fn copy_for_hand_over(&self) -> Option<(u32, super::Fd)> {
        match *self {}
    }

    pub fn let_go(&mut self) {
        match *self {}
    }

    /// Nothing is handed over here.
    ///
    /// # Safety
    ///
    /// None needed: nothing is taken.
    pub unsafe fn from_handed(_watcher: u32, _fd: super::Fd) -> Option<Lifeline> {
        None
    }
}

/// Starts a grouped child suspended on Windows so `Group::attach` assigns it to a Job Object
/// before its primary thread runs a single instruction (and before a launcher such as Git Bash
/// can spawn any descendant outside the job).
pub fn own_group(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
    cmd.creation_flags(CREATE_SUSPENDED);
}

/// Holds a Windows Job Object assigned to a child process before it resumes, so a timeout
/// terminates every descendant—including launchers that spawn a shell immediately and orphaned
/// Git Bash background jobs whose intermediate parent exited.
pub struct Group {
    job: std::os::windows::io::OwnedHandle,
}

impl Group {
    /// Creates an anonymous Job Object, assigns the suspended `child` to it, and resumes `child`
    /// only once job assignment succeeds. On failure, terminates and reaps the suspended child so
    /// nothing escapes unassigned.
    pub fn attach(child: &mut std::process::Child) -> std::io::Result<Self> {
        Self::attach_with(child, false)
    }

    /// As `attach`, additionally setting `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` so closing the job
    /// handle (including when the server exits via `process::exit`, skipping `Drop`) terminates
    /// every process in the job.
    pub fn attach_kill_on_close(child: &mut std::process::Child) -> std::io::Result<Self> {
        Self::attach_with(child, true)
    }

    fn attach_with(child: &mut std::process::Child, kill_on_close: bool) -> std::io::Result<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // SAFETY: null security attributes and null name create an unnamed job object owned by
        // this process; null return means creation failed.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            let err = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        // SAFETY: `raw` is a non-null, newly created kernel handle we own exclusively.
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        if kill_on_close {
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `job` is a valid job handle and `limits` matches `JobObjectExtendedLimitInformation`.
            if unsafe {
                SetInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            } == 0
            {
                let err = std::io::Error::last_os_error();
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
        }
        // SAFETY: both `job` and `child`'s process handle are valid open handles; `child` is still
        // suspended from `own_group`.
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let err = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        if let Err(err) = resume_threads(child.id()) {
            // SAFETY: `job` is a valid job object handle owned by us.
            unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        Ok(Group { job })
    }

    /// No-op on Windows: the Job Object kernel handle already contains every descendant.
    pub fn capture_descendants(&mut self) {}

    /// Job Object membership is kernel-enforced and complete on Windows.
    pub fn workers_verified(&self) -> bool {
        true
    }

    /// Windows does not hand pipes across `exec`; export matches `Group`'s POSIX signature.
    pub fn export_state(&self) -> super::CleanupState {
        super::CleanupState { pid: 0, own_group: true, escaped_procs: Vec::new(), incomplete: false }
    }

    /// A Job Object has no watcher: the kernel ends the job as its handle closes.
    pub fn lifeline(&mut self) -> Option<&mut Lifeline> {
        None
    }

    /// None is ever made here.
    pub fn keep_lifeline(&mut self, lifeline: Lifeline) {
        match lifeline {}
    }

    /// Terminates every process in the job object.
    pub fn kill(&mut self, child: &mut std::process::Child) {
        self.kill_group();
        let _ = child.kill();
    }

    /// Reaps `child` once it exits; if any other process remains in the Job Object (or its query
    /// fails), returns `GroupOnly` so the kernel Job Object handle stays owned until confirmed empty.
    pub fn try_reap_child(&mut self, child: &mut std::process::Child) -> super::GroupReap {
        if matches!(child.try_wait(), Ok(Some(_))) {
            if self.any_alive() {
                super::GroupReap::GroupOnly
            } else {
                super::GroupReap::Reaped
            }
        } else {
            super::GroupReap::Pending
        }
    }

    /// Terminates every remaining process in the job object (used after the leader is reaped).
    pub fn kill_group(&self) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: `self.job` is a valid job object handle owned by `self`.
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }

    /// Whether any process in the job object is still active (or cannot be verified gone because
    /// `QueryInformationJobObject` failed: keep ownership on query failure).
    pub fn any_alive(&self) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{JobObjectBasicAccountingInformation, QueryInformationJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION};
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: `self.job` is a valid job handle and `info` matches `JobObjectBasicAccountingInformation`.
        let ok = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        ok == 0 || info.ActiveProcesses > 0
    }
}

/// Resumes every thread of `pid`, started suspended by `own_group`.
fn resume_threads(pid: u32) -> std::io::Result<()> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{Thread32First, Thread32Next, THREADENTRY32, TH32CS_SNAPTHREAD};
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    // SAFETY: taking a system-wide thread snapshot has no invalid pointer inputs.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
    let mut resumed = 0usize;
    let mut first_err: Option<std::io::Error> = None;
    // SAFETY: `snap` is a valid snapshot handle and `entry.dwSize` is initialized.
    if unsafe { Thread32First(snap, &mut entry) } != 0 {
        loop {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: opening a thread we just spawned with suspend/resume access.
                let th = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if !th.is_null() {
                    // SAFETY: `th` is a valid open thread handle.
                    let prev = unsafe { ResumeThread(th) };
                    unsafe { CloseHandle(th) };
                    if prev != u32::MAX {
                        resumed += 1;
                    } else if first_err.is_none() {
                        first_err = Some(std::io::Error::last_os_error());
                    }
                } else if first_err.is_none() {
                    first_err = Some(std::io::Error::last_os_error());
                }
            }
            entry.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
            if unsafe { Thread32Next(snap, &mut entry) } == 0 {
                break;
            }
        }
    }
    // SAFETY: `snap` is valid and owned by this call.
    unsafe { CloseHandle(snap) };
    if resumed > 0 {
        Ok(())
    } else {
        Err(first_err.unwrap_or_else(|| std::io::Error::other("no suspended thread found to resume")))
    }
}

/// A child's stdin, stdout and stderr, read and written on threads of their own so one drive loop
/// drives them without blocking, as POSIX's `Pipes` does with non-blocking pipes. A process that
/// the child left behind can hold its pipes open past it, so the threads are stopped as the
/// command is done with (`Drop`).
pub struct Pipes {
    got: std::sync::mpsc::Receiver<(bool, Option<Vec<u8>>)>,
    out: (super::Buffer, bool),
    err: (super::Buffer, bool),
    workers: Option<Workers>,
}

/// The threads that read and write a child's pipes, and what stops them. std reads and writes a
/// child's pipes as overlapped I/O, which only `CancelIoEx` on the pipe's handle cancels: copies
/// of the handles are kept for that, which keep the pipes open, so a number is never another's by
/// the time it's cancelled. The input's copy goes as soon as the input is written, since the child
/// reads the end of its input only once every handle that writes to it is closed.
struct Workers {
    threads: Vec<std::thread::JoinHandle<()>>,
    reads: Vec<std::os::windows::io::OwnedHandle>,
    input: std::sync::Arc<std::sync::Mutex<Option<std::os::windows::io::OwnedHandle>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Workers {
    fn done(&self) -> bool {
        self.threads.iter().all(|t| t.is_finished())
    }

    /// Cancels whatever the threads wait on now.
    fn cancel(&self) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::IO::CancelIoEx;
        let input = self.input.lock().unwrap_or_else(|e| e.into_inner());
        for h in self.reads.iter().chain(input.as_ref()) {
            // SAFETY: a handle of this struct's own, open while it's held (the input's while its
            // lock is); a pipe with nothing waiting on it just answers there was nothing to cancel.
            unsafe { CancelIoEx(h.as_raw_handle(), std::ptr::null()) };
        }
    }
}

impl Pipes {
    /// Takes the child's pipes, with `input` to write to it, each to a thread of its own.
    pub fn new(child: &mut std::process::Child, input: &[u8]) -> Pipes {
        Self::new_capped(child, input, None)
    }

    /// `new`, bounding stdout (head) and stderr (tail) to at most `limit` bytes each while
    /// continuing to drain both pipes so the child never blocks on a full pipe.
    pub fn new_capped(child: &mut std::process::Child, input: &[u8], limit: Option<usize>) -> Pipes {
        use std::io::{Read, Write};
        use std::os::windows::io::AsHandle;
        use std::sync::atomic::Ordering;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut threads = Vec::new();
        let copy = |pipe: &dyn AsHandle| pipe.as_handle().try_clone_to_owned().ok();
        let reads: Vec<_> = [child.stdout.as_ref().and_then(|p| copy(p)), child.stderr.as_ref().and_then(|p| copy(p))].into_iter().flatten().collect();
        let held = std::sync::Arc::new(std::sync::Mutex::new(child.stdin.as_ref().and_then(|p| copy(p))));
        if let Some(mut stdin) = child.stdin.take() {
            let (input, held) = (input.to_vec(), held.clone());
            // Closed once it's all written, its copy first, so the program sees the end of its
            // input; a program that closes it without reading it all ends the write, which is its
            // call.
            threads.push(std::thread::spawn(move || {
                let _ = stdin.write_all(&input);
                held.lock().unwrap_or_else(|e| e.into_inner()).take();
            }));
        }
        let (tx, got) = std::sync::mpsc::sync_channel(64);
        let reader = |mut pipe: Box<dyn Read + Send>, is_err: bool, tx: std::sync::mpsc::SyncSender<(bool, Option<Vec<u8>>)>| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                while !stop.load(Ordering::SeqCst) {
                    match pipe.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.send((is_err, Some(buf[..n].to_vec()))).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = tx.send((is_err, None));
            })
        };
        let out = child.stdout.take().map(|p| threads.push(reader(Box::new(p), false, tx.clone()))).is_some();
        let err = child.stderr.take().map(|p| threads.push(reader(Box::new(p), true, tx))).is_some();
        Pipes { got, out: (super::Buffer::new(limit, false), out), err: (super::Buffer::new(limit, true), err), workers: Some(Workers { threads, reads, input: held, stop }) }
    }

    /// The input goes on its thread.
    pub fn write(&mut self) {}

    /// The input's thread ends as the child does, or as this is dropped.
    pub fn close_input(&mut self) {}

    fn take(&mut self, (is_err, chunk): (bool, Option<Vec<u8>>)) {
        let (got, open) = if is_err { &mut self.err } else { &mut self.out };
        match chunk {
            Some(c) => got.push(&c),
            None => *open = false,
        }
    }

    /// Takes what the readers have read by now.
    pub fn read(&mut self) {
        while let Ok(m) = self.got.try_recv() {
            self.take(m);
        }
    }

    /// Whether either of its outputs is still open.
    pub fn open(&self) -> bool {
        self.out.1 || self.err.1
    }

    /// Waits up to `wait` for a reader to have read something.
    pub fn wait(&mut self, wait: Duration) {
        if !self.open() {
            std::thread::sleep(wait);
        } else if let Ok(m) = self.got.recv_timeout(wait) {
            self.take(m);
        }
    }

    /// What it wrote to stdout and stderr.
    pub(crate) fn output(mut self) -> (super::Buffer, super::Buffer) {
        (std::mem::replace(&mut self.out.0, super::Buffer::new(None, false)), std::mem::replace(&mut self.err.0, super::Buffer::new(None, true)))
    }
}

impl Drop for Pipes {
    /// Stops the threads still waiting on a pipe, as when a process the child left behind holds
    /// one: each is told to stop and what it waits on is cancelled. A thread can start another
    /// read or write just after that, so one still going is left to a thread of its own, which
    /// cancels again every 50 ms until each has ended. A command whose pipes all closed has none.
    fn drop(&mut self) {
        let Some(workers) = self.workers.take() else { return };
        workers.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        if workers.done() {
            return;
        }
        std::thread::spawn(move || {
            while !workers.done() {
                workers.cancel();
                std::thread::sleep(Duration::from_millis(50));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_environment_block_without_the_drives_folders() {
        let block: Vec<u16> = "=C:=C:\\work\0HOME=C:\\Users\\me\0EMPTY=\0EQ=a=b\0Path=C:\\Windows\0\0".encode_utf16().collect();
        let env = environ(&block);
        assert_eq!(env.len(), 4);
        assert_eq!(env["HOME"], "C:\\Users\\me");
        assert_eq!(env["EMPTY"], "");
        assert_eq!(env["EQ"], "a=b");
        assert_eq!(env["PATH"], "C:\\Windows");
    }

    #[test]
    fn reads_this_processs_own_start_folder_and_environment() {
        let me = std::process::id();
        let started = proc_start_ms(me).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        assert!(started <= now && now - started < 3_600_000, "{started} {now}");
        assert_eq!(cwd_of(me).unwrap(), std::env::current_dir().unwrap());
        assert_eq!(environment(me).unwrap().get("PATH").cloned(), std::env::var("PATH").ok());
        let tree = tree(me).unwrap();
        assert_eq!(tree.pids[0], me);
    }
}

/// Nothing asks on Windows: what reads them is only macOS's, the answer to Chrome's prompt for
/// Codealong's own connections to it (devtools/allow.rs) and Screen Sharing (the app's screens.rs).
pub fn sockets_on(_port: u16) -> Vec<super::Socket> {
    Vec::new()
}
