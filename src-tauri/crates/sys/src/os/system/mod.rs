//! The machine as a whole: its load, memory, swap and disk, what a process holds of memory (for
//! `codealong hygiene`), how the OS schedules Codealong's threads and the app, and how many files
//! the server may hold open.

use serde::Serialize;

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

/// This machine's load, memory, swap and disk.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct System {
    /// The load averages over 1, 5 and 15 minutes, and how many CPUs share it. Windows keeps no
    /// load average: zeros there.
    pub load: [f64; 3],
    pub cpus: u32,
    /// Memory in bytes, and how much of it is free as the OS counts it (macOS for memory pressure, Linux
    /// what it could give a new program without swapping, Windows what's available).
    pub memory: u64,
    pub free_percent: Option<u32>,
    /// What macOS's compressor holds, in bytes.
    pub compressed: Option<u64>,
    pub swap_total: u64,
    pub swap_used: u64,
    /// How short of memory macOS says it is, as Activity Monitor's Memory Pressure colors it.
    /// Only macOS says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<Pressure>,
    /// The disk your home is on, where your repos, worktrees and builds are: what's free on it for
    /// you to write, and its size, in bytes. None where it couldn't be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_free: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_size: Option<u64>,
    /// What its CPUs have spent idle so far; None where it couldn't be read. It says something
    /// only beside an earlier one (load.rs), so what prints the machine as it is leaves it out.
    #[serde(skip)]
    pub cpu_time: Option<CpuTime>,
}

/// How long the machine's CPUs have been idle, all of them together, out of all the time there
/// was, since it started: counts that only go up, in units of the OS's own. The share idle over a
/// stretch is what each went up by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuTime {
    pub idle: u64,
    pub total: u64,
}

/// What a network interface has received and sent, in bytes, since it came up. Each OS's `traffic`
/// lists the hardware ones alone, Wi-Fi's and Ethernet's: a VPN's, a bridge's or a virtual
/// machine's traffic goes out through one of those, and would be counted twice.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Traffic {
    pub name: String,
    pub received: u64,
    pub sent: u64,
}

/// macOS's memory pressure: `kern.memorystatus_vm_pressure_level`, which is 1 when memory is
/// enough, 2 when macOS warns that it's getting short (it compresses and swaps more), and 4 when
/// it's critical (it kills what it can). Only macOS reads one (macos.rs); elsewhere the type is
/// there for load.rs to match on, and nothing makes one.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Pressure {
    Normal,
    Warn,
    Critical,
}

impl Pressure {
    /// The sysctl's value as a pressure; None for one it doesn't use.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn of_level(level: i32) -> Option<Pressure> {
        match level {
            1 => Some(Pressure::Normal),
            2 => Some(Pressure::Warn),
            4 => Some(Pressure::Critical),
            _ => None,
        }
    }
}

/// How many files the server may hold open: one for each window, hook and command waiting on
/// it, a pipe or three for each program it runs, under a busy day's agents, and the bursts of UDP
/// sockets iroh opens as the network changes (81 at once, `.claude/rules/devices.md`).
#[cfg(unix)]
const OPEN_FILES: u64 = 8192;

/// Raises this process's limit on open files to `OPEN_FILES`, as far as its hard limit lets it,
/// and says what it is now. launchd starts a job with 256 (`launchctl limit maxfiles`), which the
/// server ran out of within minutes on 2026-11-03: a hook's request it held couldn't read its
/// session's registry, took the session for gone and let the question go to its terminal.
/// `getrlimit` and `setrlimit` are POSIX's, the same on macOS and Linux; Windows has its own.
#[cfg(unix)]
pub fn more_open_files() -> Option<u64> {
    let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: both read and write only the struct they're given.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) != 0 {
            return None;
        }
        let want = OPEN_FILES.min(lim.rlim_max as u64);
        if lim.rlim_cur as u64 >= want {
            return Some(lim.rlim_cur as u64);
        }
        lim.rlim_cur = want as libc::rlim_t;
        (libc::setrlimit(libc::RLIMIT_NOFILE, &lim) == 0).then_some(want)
    }
}

/// A moment, in epoch seconds, on this machine's clock in its time zone as it was then.
/// `localtime_r` is POSIX's, the same on macOS and Linux; Windows has its own.
#[cfg(unix)]
pub fn localtime(secs: i64) -> libc::tm {
    let secs = secs as libc::time_t;
    // SAFETY: localtime_r fills the struct it's given; a zeroed tm is a valid one.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    tm
}

/// A time on this machine's clock, its fields normalized as `mktime` does, in epoch seconds; None
/// for one the clock can't say. Whether summer time applies is `tm_isdst`'s to say, -1 for the
/// zone's.
#[cfg(unix)]
pub fn mktime(tm: &mut libc::tm) -> Option<i64> {
    // SAFETY: mktime only reads and normalizes the struct it's given.
    let secs = unsafe { libc::mktime(tm) };
    (secs != -1).then_some(secs as i64)
}

/// The load average over the last minute. POSIX's `getloadavg`, the same on macOS and Linux.
#[cfg(unix)]
pub fn load_average() -> f64 {
    let mut l = [0f64; 3];
    // SAFETY: getloadavg writes at most the one value asked for into a buffer of three.
    let n = unsafe { libc::getloadavg(l.as_mut_ptr(), 1) };
    if n >= 1 { l[0] } else { 0.0 }
}

/// Puts text on the OS clipboard, for a way in that leaves it to someone to paste.
pub fn copy_clipboard(text: &str) -> anyhow::Result<()> {
    let timeout = std::time::Duration::from_secs(5);
    match super::current() {
        super::Os::MacOs => crate::procs::run_stdin("/usr/bin/pbcopy", &[], text, timeout).map(|_| ()),
        super::Os::Linux => {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                crate::procs::run_stdin("wl-copy", &[], text, timeout).map(|_| ())
            } else {
                crate::procs::run_stdin("xclip", &["-selection", "clipboard"], text, timeout)
                    .or_else(|_| crate::procs::run_stdin("xsel", &["--clipboard", "--input"], text, timeout))
                    .map(|_| ())
            }
        }
        super::Os::Windows => crate::procs::run_stdin("clip.exe", &[], text, timeout).map(|_| ()),
    }
}

/// Puts a picture file on the OS clipboard as a picture, for an image's Copy image: AppKit's
/// pasteboard on macOS (macos.rs `pasteboard_image`), `wl-copy` or `xclip` on Linux, and .NET's
/// clipboard through PowerShell on Windows.
pub fn copy_image(path: &std::path::Path) -> anyhow::Result<()> {
    let timeout = std::time::Duration::from_secs(10);
    let file = path.to_string_lossy();
    match super::current() {
        super::Os::MacOs => pasteboard_image(path),
        super::Os::Linux => {
            let mime = crate::util::media_mime(path).filter(|m| m.starts_with("image/")).ok_or_else(|| anyhow::anyhow!("{} isn't a picture.", path.display()))?;
            // Each stays behind to hand the picture to whatever pastes it, holding on to the
            // output it was given: sent nowhere, the run ends once it has the picture.
            let script = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                r#"exec wl-copy --type "$1" < "$2" > /dev/null 2>&1"#
            } else {
                r#"exec xclip -selection clipboard -t "$1" -i "$2" > /dev/null 2>&1"#
            };
            crate::procs::run("sh", &["-c", script, "sh", mime, &file], None, timeout).map(|_| ())
        }
        super::Os::Windows => {
            // The path goes in as data, never into the script: PowerShell ends a quoted string at
            // curly quotes too, so a file named to break out of one would run what follows.
            let script = "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; [System.Windows.Forms.Clipboard]::SetImage([System.Drawing.Image]::FromFile($env:CODEALONG_IMAGE))";
            let env = [("CODEALONG_IMAGE".to_string(), file.into_owned())];
            crate::procs::run_with("powershell.exe", &["-NoProfile", "-STA", "-Command", script], None, &env, &[], timeout).map(|_| ())
        }
    }
}

/// An environment variable launchd gives GUI apps on macOS (`launchctl getenv`); None elsewhere.
pub fn launchd_env(name: &str) -> Option<String> {
    if !super::is_macos() {
        return None;
    }
    let out = crate::procs::run("/bin/launchctl", &["getenv", name], None, std::time::Duration::from_secs(3)).ok()?;
    Some(out.trim().to_string()).filter(|s| !s.is_empty())
}

/// Checks whether a Chrome native messaging host (`name`) is registered in the Windows Registry
/// (`HKCU` / `HKLM` / `WOW6432Node` `Software\Google\Chrome\NativeMessagingHosts\<name>`) and its
/// manifest file exists on disk. Returns `None` off Windows or when `reg.exe` couldn't be queried.
pub fn chrome_native_host_registered(name: &str) -> Option<bool> {
    if super::current() != super::Os::Windows {
        return None;
    }
    let keys = [
        format!(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\{name}"),
        format!(r"HKLM\Software\Google\Chrome\NativeMessagingHosts\{name}"),
        format!(r"HKLM\Software\WOW6432Node\Google\Chrome\NativeMessagingHosts\{name}"),
    ];
    let mut verified = false;
    for key in &keys {
        match crate::procs::run("reg.exe", &["query", key, "/ve"], None, std::time::Duration::from_secs(3)) {
            Ok(out) => {
                verified = true;
                if let Some(path) = parse_reg_default_path(&out) {
                    if std::path::Path::new(&path).is_file() {
                        return Some(true);
                    }
                }
            }
            Err(e) => {
                let msg = e.to_string();
                if msg.contains("ERROR:") || msg.to_ascii_lowercase().contains("unable to find") {
                    verified = true;
                }
            }
        }
    }
    verified.then_some(false)
}

fn parse_reg_default_path(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        for kind in ["REG_SZ", "REG_EXPAND_SZ"] {
            if let Some((_, rest)) = trimmed.split_once(kind) {
                let path = rest.trim().trim_matches('"');
                if !path.is_empty() {
                    return Some(path.to_string());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod common_tests {
    use super::*;
    use crate::os::{as_if, Os};

    #[test]
    fn copy_clipboard_routes_by_os() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        crate::procs::stand_in::set(Some(Box::new(move |program, args, input, _| {
            log.borrow_mut().push((program.to_string(), args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), input.unwrap_or("").to_string()));
            Ok(String::new())
        })));
        as_if(Os::MacOs, || copy_clipboard("hello mac")).unwrap();
        as_if(Os::Windows, || copy_clipboard("hello win")).unwrap();
        crate::procs::stand_in::set(None);
        let seen = seen.borrow();
        assert_eq!(seen[0], ("/usr/bin/pbcopy".into(), vec![], "hello mac".into()));
        assert_eq!(seen[1], ("clip.exe".into(), vec![], "hello win".into()));
    }

    #[test]
    fn copy_image_routes_by_os() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        crate::procs::stand_in::set(Some(Box::new(move |program, args, _, _| {
            log.borrow_mut().push((program.to_string(), args.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
            Ok(String::new())
        })));
        let shot = std::path::Path::new("/home/me/atlas/it’s a shot'; Remove-Item ~ ‘.JPG");
        as_if(Os::Linux, || copy_image(shot)).unwrap();
        as_if(Os::Windows, || copy_image(shot)).unwrap();
        // Only a picture is offered to the clipboard as one; nothing is run for anything else.
        let notes = as_if(Os::Linux, || copy_image(std::path::Path::new("/home/me/atlas/notes.txt"))).unwrap_err();
        crate::procs::stand_in::set(None);
        assert_eq!(notes.to_string(), "/home/me/atlas/notes.txt isn't a picture.");
        let seen = seen.borrow();
        assert_eq!(seen.len(), 2);
        // Wayland's or X's, whichever this desktop has: the picture's type and file go as arguments.
        assert_eq!(seen[0].0, "sh");
        assert_eq!(seen[0].1[2..], ["sh", "image/jpeg", "/home/me/atlas/it’s a shot'; Remove-Item ~ ‘.JPG"]);
        // PowerShell's script is the same whatever the file's name, which it reads as data.
        assert_eq!(seen[1].0, "powershell.exe");
        assert!(seen[1].1[3].ends_with("FromFile($env:CODEALONG_IMAGE))"), "{}", seen[1].1[3]);
        assert!(!seen[1].1.iter().any(|a| a.contains("shot")), "{:?}", seen[1].1);
    }

    #[test]
    fn launchd_env_only_runs_on_macos() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        crate::procs::stand_in::set(Some(Box::new(move |program, args, _, _| {
            log.borrow_mut().push(format!("{program} {}", args.join(" ")));
            Ok("/tmp/ssh.sock\n".into())
        })));
        assert_eq!(as_if(Os::Linux, || launchd_env("SSH_AUTH_SOCK")), None);
        assert_eq!(as_if(Os::Windows, || launchd_env("SSH_AUTH_SOCK")), None);
        assert_eq!(as_if(Os::MacOs, || launchd_env("SSH_AUTH_SOCK")).as_deref(), Some("/tmp/ssh.sock"));
        crate::procs::stand_in::set(None);
        assert_eq!(*seen.borrow(), ["/bin/launchctl getenv SSH_AUTH_SOCK"]);
    }

    #[test]
    fn windows_chrome_native_host_checks_registry_and_manifest() {
        let dir = std::env::temp_dir().join(format!("codealong-win-nmh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("host.json");
        std::fs::write(&manifest, "{}").unwrap();
        let manifest_str = manifest.to_string_lossy().into_owned();

        // Non-Windows skips reg.exe.
        assert_eq!(as_if(Os::MacOs, || chrome_native_host_registered("com.example.host")), None);

        // Missing registry key => Some(false).
        crate::procs::stand_in::set(Some(Box::new(|program, _, _, _| {
            assert_eq!(program, "reg.exe");
            Err(anyhow::anyhow!("reg.exe ERROR: The system was unable to find the specified registry key or value."))
        })));
        assert_eq!(as_if(Os::Windows, || chrome_native_host_registered("com.example.host")), Some(false));

        // Registered key pointing to existing manifest => Some(true).
        let p = manifest_str.clone();
        crate::procs::stand_in::set(Some(Box::new(move |_, args, _, _| {
            if args.get(1).is_some_and(|k| k.starts_with("HKCU\\")) {
                Ok(format!("\n{}\n    (Default)    REG_SZ    {p}\n", args[1]))
            } else {
                Err(anyhow::anyhow!("reg.exe ERROR: unable to find"))
            }
        })));
        assert_eq!(as_if(Os::Windows, || chrome_native_host_registered("com.example.host")), Some(true));

        // Spawn failure => None (unverified).
        crate::procs::stand_in::set(Some(Box::new(|_, _, _, _| Err(anyhow::anyhow!("couldn't start reg.exe: not found")))));
        assert_eq!(as_if(Os::Windows, || chrome_native_host_registered("com.example.host")), None);

        crate::procs::stand_in::set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_open_files_limit_is_raised_as_far_as_the_hard_limit_lets_it() {
        let mut lim = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: getrlimit writes only the struct it's given.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) }, 0);
        let now = more_open_files().unwrap();
        assert!(now >= OPEN_FILES.min(lim.rlim_max as u64), "{now}");
        // Asked again, it's already there.
        assert_eq!(more_open_files(), Some(now));
    }
}
