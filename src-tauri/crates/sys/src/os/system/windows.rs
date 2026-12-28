//! The machine on Windows: its memory as `GlobalMemoryStatusEx` counts it, its disk's room, a
//! process's commit, threads' priorities, and whether the workstation is locked.

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_SWITCHDESKTOP};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{GetCurrentThread, GetSystemTimes, OpenProcess, SetThreadPriority, PROCESS_QUERY_LIMITED_INFORMATION, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL};

use super::{CpuTime, System, Traffic};

/// Windows' memory and page file. What's free is what it says is available; the page file is
/// what its commit limit holds beyond the memory itself. It keeps no load average.
pub fn system() -> System {
    // SAFETY: a zeroed struct with its length set, which the call fills.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    let ok = unsafe { GlobalMemoryStatusEx(&mut m) } != 0;
    let swap_total = m.ullTotalPageFile.saturating_sub(m.ullTotalPhys);
    let swap_free = m.ullAvailPageFile.saturating_sub(m.ullAvailPhys).min(swap_total);
    let disk = disk_space(&crate::util::home());
    System {
        load: [0.0; 3],
        cpus: std::thread::available_parallelism().map_or(0, |n| n.get() as u32),
        memory: m.ullTotalPhys,
        free_percent: (ok && m.ullTotalPhys > 0).then(|| (m.ullAvailPhys * 100 / m.ullTotalPhys) as u32),
        compressed: None,
        swap_total,
        swap_used: swap_total - swap_free,
        pressure: None,
        disk_free: disk.map(|d| d.0),
        disk_size: disk.map(|d| d.1),
        cpu_time: cpu_time(),
    }
}

/// The CPUs' time (`GetSystemTimes`), in units of 100 ns. The kernel's has the idle time in it.
fn cpu_time() -> Option<CpuTime> {
    // SAFETY: three zeroed plain structs, which the call fills.
    let (mut idle, mut kernel, mut user): (FILETIME, FILETIME, FILETIME) = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0;
    let units = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    ok.then(|| CpuTime { idle: units(idle), total: units(kernel) + units(user) })
}

/// The room on the disk `path` is on: what's free for you to write (your quota's share of it) and
/// its size, in bytes.
pub fn disk_space(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut free, mut size) = (0u64, 0u64);
    // SAFETY: reads the NUL-ended path and writes the two counts it's given; the third may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut size, std::ptr::null_mut()) } != 0;
    (ok && size > 0).then_some((free, size))
}

/// What each of the machine's hardware network interfaces has received and sent, from the IP
/// helper's table. None when it couldn't be read.
pub fn traffic() -> Option<Vec<Traffic>> {
    /// `InterfaceAndOperStatusFlags`' first two bits: an adapter's own row, and one of the filter
    /// drivers stacked on an adapter, each of which counts the same bytes again.
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 1 << 1;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: on success it hands over a table of `NumEntries` rows, freed once they're read.
    unsafe {
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return None;
        }
        let first = (&raw const (*table).Table).cast::<MIB_IF_ROW2>();
        let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize);
        let found = rows
            .iter()
            .filter(|r| r.InterfaceAndOperStatusFlags._bitfield & (HARDWARE | FILTER) == HARDWARE)
            .map(|r| Traffic { name: r.InterfaceIndex.to_string(), received: r.InOctets, sent: r.OutOctets })
            .collect();
        FreeMibTable(table.cast());
        Some(found)
    }
}

/// What a process of yours holds of memory, paged out included: its commit charge.
pub fn footprint(pid: u32) -> Option<u64> {
    // SAFETY: the handle is closed before returning; the counters are a struct the call fills.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let ok = GetProcessMemoryInfo(h, &mut c, std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32) != 0;
        CloseHandle(h);
        ok.then_some(c.PagefileUsage as u64)
    }
}

/// Work nobody is waiting on, below the app's priority. A thread Windows starts runs at normal
/// priority whatever its starter's, so this holds back none it starts.
pub fn utility_thread() {
    // SAFETY: the pseudo-handle of the calling thread needs no closing.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Work a person waits on, at the app's priority.
pub fn user_initiated_thread() {
    // SAFETY: as above.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) };
}

/// Windows has no App Nap.
pub fn no_app_nap() {}

/// Windows has no AppKit: a picture goes on its clipboard through PowerShell (mod.rs `copy_image`).
pub fn pasteboard_image(_: &std::path::Path) -> anyhow::Result<()> {
    Err(crate::os::only_on_macos("AppKit's pasteboard"))
}

/// Whether the workstation is locked: then the desktop that takes input is the sign-in screen's,
/// which a program of yours can't open.
pub fn screen_locked() -> bool {
    // SAFETY: the desktop handle, when there is one, is closed at once.
    unsafe {
        let desk = OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP);
        if desk.is_null() {
            return true;
        }
        CloseDesktop(desk);
    }
    false
}

/// A moment, in epoch seconds, on this machine's clock in its time zone as it was then.
pub fn localtime(secs: i64) -> libc::tm {
    let secs = secs as libc::time_t;
    // SAFETY: localtime_s fills the struct it's given; a zeroed tm is a valid one.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_s(&mut tm, &secs) };
    tm
}

extern "C" {
    /// The C runtime's `mktime`, with a 64-bit time, which the libc crate leaves out on Windows.
    fn _mktime64(tm: *mut libc::tm) -> i64;
}

/// A time on this machine's clock, its fields normalized as `mktime` does, in epoch seconds; None
/// for one the clock can't say.
pub fn mktime(tm: &mut libc::tm) -> Option<i64> {
    // SAFETY: _mktime64 only reads and normalizes the struct it's given.
    let secs = unsafe { _mktime64(tm) };
    (secs != -1).then_some(secs)
}

/// Windows keeps no load average.
pub fn load_average() -> f64 {
    0.0
}

/// Windows holds a process to no limit on open files worth raising: some 16 million handles.
pub fn more_open_files() -> Option<u64> {
    Some(1 << 24)
}

/// Fills `buf` with random bytes from the system's generator.
pub fn random_bytes(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(u32::MAX as usize) {
        // SAFETY: it writes the length it's given into the buffer.
        unsafe { BCryptGenRandom(std::ptr::null_mut(), chunk.as_mut_ptr(), chunk.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    }
}
