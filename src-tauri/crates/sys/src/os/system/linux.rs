//! The machine on Linux: `/proc`, and threads' niceness.

use super::{CpuTime, System, Traffic};

/// Linux's load, memory and swap: `/proc/meminfo`, where what's free is what the kernel says it
/// could give a new program without swapping (`MemAvailable`).
pub fn system() -> System {
    let mut load = [0f64; 3];
    // SAFETY: getloadavg fills at most three doubles.
    unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = |name: &str| meminfo_kb(&info, name);
    let memory = kb("MemTotal").unwrap_or(0) * 1024;
    let available = kb("MemAvailable").map(|a| a * 1024);
    let (swap_total, swap_free) = (kb("SwapTotal").unwrap_or(0) * 1024, kb("SwapFree").unwrap_or(0) * 1024);
    let disk = disk_space(&crate::util::home());
    System {
        load,
        cpus: std::thread::available_parallelism().map_or(0, |n| n.get() as u32),
        memory,
        free_percent: available.filter(|_| memory > 0).map(|a| (a * 100 / memory) as u32),
        compressed: None,
        swap_total,
        swap_used: swap_total.saturating_sub(swap_free),
        pressure: None,
        disk_free: disk.map(|d| d.0),
        disk_size: disk.map(|d| d.1),
        cpu_time: std::fs::read_to_string("/proc/stat").ok().and_then(|s| cpu_time(&s)),
    }
}

/// The CPUs' time in `/proc/stat`'s first line, in ticks: user, nice, system, idle, iowait, irq,
/// softirq and steal. One waiting for a disk (iowait) is free for other work, so it's idle too. The
/// guests' time after those is in user's and nice's already.
fn cpu_time(stat: &str) -> Option<CpuTime> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    let ticks: Vec<u64> = line.split_whitespace().take(8).map_while(|t| t.parse().ok()).collect();
    let idle = *ticks.get(3)? + ticks.get(4).copied().unwrap_or(0);
    Some(CpuTime { idle, total: ticks.iter().sum() })
}

/// The room on the disk `path` is on: what's free for you to write (`f_bavail`, without what's
/// kept for root) and its size, in bytes. `statvfs`, whose counts are 64-bit there.
pub fn disk_space(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs reads the NUL-ended path and fills the struct it's given.
    let mut fs: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut fs) } != 0 {
        return None;
    }
    let unit = fs.f_frsize as u64;
    let size = (fs.f_blocks as u64).saturating_mul(unit);
    (size > 0).then(|| ((fs.f_bavail as u64).saturating_mul(unit), size))
}

/// What each of the machine's hardware network interfaces has received and sent, from sysfs. None
/// when it lists none, as in a container.
pub fn traffic() -> Option<Vec<Traffic>> {
    interfaces(std::path::Path::new("/sys/class/net"))
}

/// The interfaces under `dir` with a device behind them, which a bridge, a VPN's or a container's
/// hasn't.
fn interfaces(dir: &std::path::Path) -> Option<Vec<Traffic>> {
    let count = |path: std::path::PathBuf| std::fs::read_to_string(path).ok()?.trim().parse().ok();
    let found: Vec<Traffic> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().join("device").exists())
        .filter_map(|e| {
            let counts = e.path().join("statistics");
            Some(Traffic { name: e.file_name().to_string_lossy().into_owned(), received: count(counts.join("rx_bytes"))?, sent: count(counts.join("tx_bytes"))? })
        })
        .collect();
    (!found.is_empty()).then_some(found)
}

/// A `Name: <n> kB` line of `/proc/meminfo` or `/proc/<pid>/status`, in kB.
fn meminfo_kb(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':')?.split_whitespace().next()?.parse().ok())
}

/// What a process of yours holds of memory, swapped included: what's resident and what's in
/// swap, from `/proc/<pid>/status`.
pub fn footprint(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    Some((meminfo_kb(&status, "VmRSS")? + meminfo_kb(&status, "VmSwap").unwrap_or(0)) * 1024)
}

/// Work nobody is waiting on, left at the app's own priority. Linux keeps a nice value for each
/// thread and a thread takes its starter's, but only a privileged process can lower one again: a
/// utility thread's nice 10 would hold back for good every thread it starts, the peers' request
/// handlers among them, which `user_initiated_thread` couldn't raise as macOS's classes are.
pub fn utility_thread() {}

/// Work a person waits on: the engine's thread, and another device's requests. A thread can't be
/// raised above the app's own priority without privileges, so it's left at that.
pub fn user_initiated_thread() {}

/// Linux has no App Nap.
pub fn no_app_nap() {}

/// Linux has no AppKit: a picture goes on its clipboard through a program (mod.rs `copy_image`).
pub fn pasteboard_image(_: &std::path::Path) -> anyhow::Result<()> {
    Err(crate::os::only_on_macos("AppKit's pasteboard"))
}

/// Never locked, as far as Codealong goes: each desktop's locker says so in its own way, and a
/// terminal there is a tmux session already (launch/linux.rs), which a locked screen doesn't stop.
pub fn screen_locked() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cpus_time_is_the_first_line_of_proc_stat() {
        let stat = "cpu  100 5 45 800 40 3 7 0 60 0\ncpu0 50 2 20 400 20 1 3 0 30 0\nbtime 1798000000\n";
        assert_eq!(cpu_time(stat), Some(CpuTime { idle: 840, total: 1000 }));
        assert_eq!(cpu_time("cpu0 50 2 20 400\n"), None);
        assert_eq!(cpu_time(""), None);
        // This machine's own, which has been idle for some of the time it's been up.
        let now = system().cpu_time.unwrap();
        assert!(now.total > 0 && now.idle <= now.total, "{now:?}");
    }

    /// A thread started from utility work runs as the app does, so one a person waits on isn't
    /// held back.
    #[test]
    fn threads_started_from_utility_work_keep_the_apps_priority() {
        // SAFETY: getpriority with `who` 0 reads the calling thread's nice value.
        let nice = || unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
        let app = nice();
        let theirs = std::thread::spawn(move || {
            utility_thread();
            std::thread::spawn(move || {
                user_initiated_thread();
                nice()
            })
            .join()
            .unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(theirs, app);
    }

    #[test]
    fn only_interfaces_with_a_device_behind_them_are_counted() {
        let dir = crate::fixtures::scratch("interfaces");
        for (name, device) in [("lo", false), ("wlan0", true), ("docker0", false), ("tailscale0", false)] {
            let of = dir.join(name);
            std::fs::create_dir_all(of.join("statistics")).unwrap();
            std::fs::write(of.join("statistics/rx_bytes"), "2048\n").unwrap();
            std::fs::write(of.join("statistics/tx_bytes"), "1024\n").unwrap();
            if device {
                std::fs::create_dir(of.join("device")).unwrap();
            }
        }
        assert_eq!(interfaces(&dir), Some(vec![Traffic { name: "wlan0".into(), received: 2_048, sent: 1_024 }]));
        std::fs::remove_dir_all(dir.join("wlan0")).unwrap();
        assert_eq!(interfaces(&dir), None, "none to count");
    }

    #[test]
    fn linux_memory_reads_from_its_kb_lines() {
        let info = "MemTotal:       16364112 kB\nMemFree:         9813420 kB\nMemAvailable:   14512340 kB\nSwapTotal:             0 kB\n";
        assert_eq!(meminfo_kb(info, "MemTotal"), Some(16364112));
        assert_eq!(meminfo_kb(info, "MemAvailable"), Some(14512340));
        assert_eq!(meminfo_kb(info, "SwapTotal"), Some(0));
        // A name is a whole name: MemFree isn't Mem.
        assert_eq!(meminfo_kb(info, "Mem"), None);
        assert_eq!(meminfo_kb("Name:\tclaude\nVmRSS:\t  412300 kB\n", "VmRSS"), Some(412300));
    }
}

/// Fills `buf` with random bytes from the kernel.
pub fn random_bytes(buf: &mut [u8]) {
    // SAFETY: it writes at most the length it's given into the buffer.
    unsafe { libc::getrandom(buf.as_mut_ptr().cast(), buf.len(), 0) };
}
