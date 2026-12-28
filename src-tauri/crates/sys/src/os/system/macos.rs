//! The machine on macOS: `sysctl` and `proc_pid_rusage`, threads' quality-of-service classes, and
//! App Nap.

use super::{CpuTime, System, Traffic};

fn sysctl<T: Copy>(name: &str) -> Option<T> {
    let name = std::ffi::CString::new(name).ok()?;
    // SAFETY: sysctlbyname writes at most `size` bytes into a zeroed plain-old-data value, and
    // the size it reports back is checked against the value's.
    unsafe {
        let mut value: T = std::mem::zeroed();
        let mut size = std::mem::size_of::<T>();
        let ok = libc::sysctlbyname(name.as_ptr(), &mut value as *mut T as *mut libc::c_void, &mut size, std::ptr::null_mut(), 0) == 0;
        (ok && size == std::mem::size_of::<T>()).then_some(value)
    }
}

pub fn system() -> System {
    let mut load = [0f64; 3];
    // SAFETY: getloadavg fills at most three doubles.
    unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    let swap: Option<libc::xsw_usage> = sysctl("vm.swapusage");
    let disk = disk_space(&crate::util::home());
    System {
        load,
        cpus: sysctl::<i32>("hw.ncpu").unwrap_or(0).max(0) as u32,
        memory: sysctl::<u64>("hw.memsize").unwrap_or(0),
        free_percent: sysctl::<i32>("kern.memorystatus_level").map(|l| l.max(0) as u32),
        compressed: sysctl::<u64>("vm.compressor_bytes_used"),
        swap_total: swap.map_or(0, |s| s.xsu_total),
        swap_used: swap.map_or(0, |s| s.xsu_used),
        pressure: sysctl::<i32>("kern.memorystatus_vm_pressure_level").and_then(super::Pressure::of_level),
        disk_free: disk.map(|d| d.0),
        disk_size: disk.map(|d| d.1),
        cpu_time: cpu_time(),
    }
}

/// The CPUs' time from the kernel (`HOST_CPU_LOAD_INFO`, which `top` and Activity Monitor read), in
/// ticks: 100 a second for each CPU. Its counts have 32 bits, so on ten CPUs the idle one starts
/// again from 0 after some seven weeks up at the soonest.
fn cpu_time() -> Option<CpuTime> {
    // The machine's port is asked for once: each ask adds a reference to it.
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    // SAFETY: mach_host_self takes nothing and returns a port.
    #[allow(deprecated)] // libc would have it from the mach2 crate, for this one call.
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    // SAFETY: a zeroed struct of plain counts, which host_statistics fills up to the length given.
    let mut info: libc::host_cpu_load_info = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT as libc::mach_msg_type_number_t;
    let ok = unsafe { libc::host_statistics(host, libc::HOST_CPU_LOAD_INFO, (&raw mut info).cast(), &mut count) } == 0;
    let ticks = info.cpu_ticks;
    ok.then(|| CpuTime { idle: ticks[libc::CPU_STATE_IDLE as usize] as u64, total: ticks.iter().map(|&t| t as u64).sum() })
}

/// The room on the disk `path` is on: what's free for you to write (`f_bavail`, which leaves out
/// what APFS could purge, so a little less than Finder's Available) and its size, in bytes.
/// `statfs`, whose counts are 64-bit on macOS where `statvfs`'s are 32.
pub fn disk_space(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statfs reads the NUL-ended path and fills the struct it's given.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut fs) } != 0 {
        return None;
    }
    let unit = fs.f_bsize as u64;
    let size = fs.f_blocks.saturating_mul(unit);
    (size > 0).then(|| (fs.f_bavail.saturating_mul(unit), size))
}

/// What each of the machine's hardware network interfaces has received and sent (`en0` and on:
/// Wi-Fi, Ethernet, a tethered phone), from the kernel's list of them (`NET_RT_IFLIST2`). Its counts
/// have 64 bits, but macOS gives a program without its entitlement only the low 32 of them, in whole
/// KB (seen on 27.2): they start again from 0 every 4 GB. None when the list couldn't be read.
pub fn traffic() -> Option<Vec<Traffic>> {
    let mut mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    let mut size = 0usize;
    // SAFETY: with no buffer, sysctl only says how big the list is.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), mib.len() as u32, std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    // Room for an interface that comes up in between.
    size += 4096;
    let mut list = vec![0u8; size];
    // SAFETY: sysctl writes at most `size` bytes into the buffer, and says how many it wrote.
    if unsafe { libc::sysctl(mib.as_mut_ptr(), mib.len() as u32, list.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) } != 0 {
        return None;
    }
    list.truncate(size);
    Some(interfaces(&list))
}

/// The hardware interfaces in a `NET_RT_IFLIST2` list: messages one after another, each starting
/// with its length, version and type. An interface's (`RTM_IFINFO2`) is an `if_msghdr2` and then
/// its `sockaddr_dl`, which has its name; the others are its addresses.
fn interfaces(list: &[u8]) -> Vec<Traffic> {
    const HEADER: usize = std::mem::size_of::<libc::if_msghdr2>();
    let mut found = Vec::new();
    let mut rest = list;
    while rest.len() >= 4 {
        let len = u16::from_ne_bytes([rest[0], rest[1]]) as usize;
        if len < 4 || len > rest.len() {
            break;
        }
        let (message, after) = rest.split_at(len);
        rest = after;
        if message[3] as i32 != libc::RTM_IFINFO2 || len < HEADER + 8 {
            continue;
        }
        // The name's length is the address's sixth byte, and the name starts at its ninth.
        let address = &message[HEADER..];
        let Some(name) = address.get(8..8 + address[5] as usize) else { continue };
        let name = String::from_utf8_lossy(name).into_owned();
        if !name.strip_prefix("en").is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
            continue;
        }
        // SAFETY: the message holds a whole if_msghdr2, plain old data, read wherever it's aligned.
        let header = unsafe { std::ptr::read_unaligned(message.as_ptr().cast::<libc::if_msghdr2>()) };
        found.push(Traffic { name, received: header.ifm_data.ifi_ibytes, sent: header.ifm_data.ifi_obytes });
    }
    found
}

/// What a process of yours holds of memory, compressed and swapped included: Activity
/// Monitor's Memory column. None for one that's gone or another user's.
pub fn footprint(pid: u32) -> Option<u64> {
    // SAFETY: proc_pid_rusage fills a plain-old-data struct of the flavor asked for.
    unsafe {
        let mut info: libc::rusage_info_v4 = std::mem::zeroed();
        let ok = libc::proc_pid_rusage(pid as libc::c_int, libc::RUSAGE_INFO_V4, &mut info as *mut libc::rusage_info_v4 as *mut libc::rusage_info_t) == 0;
        ok.then_some(info.ri_phys_footprint)
    }
}

/// Puts the calling thread in macOS's utility class: work nobody is waiting on, which under load
/// yields to the agents and to the windows.
pub fn utility_thread() {
    thread_qos(0x11);
}

/// Puts the calling thread in macOS's user-initiated class, for work a person is waiting on: the
/// engine's thread, which every change goes through to reach the windows, and another device's
/// requests (their phone opening a session, a Mac asking for a page). It goes ahead of the agents'
/// builds rather than behind them, as git's scanning does. Only the calling thread: a thread it
/// starts begins in the default class, whatever its starter's.
pub fn user_initiated_thread() {
    thread_qos(0x19);
}

fn thread_qos(class: u32) {
    extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    // SAFETY: affects the calling thread only, with constant arguments.
    unsafe {
        pthread_set_qos_class_self_np(class, 0);
    }
}

/// Keeps macOS from napping the app for as long as it runs. App Nap takes an app whose windows
/// aren't in front for one that's idle: every thread of it ran at the lowest priority there is
/// (4, where the agents' work runs at 31 and up) and its timers were put off, so a phone or
/// another Mac waited on it whenever this Mac was busy, and the bar's one-second timers ran a
/// second late. The Mac can still sleep when idle.
pub fn no_app_nap() {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let reason = NSString::from_str("Codealong keeps your board live and answers your other devices");
    let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep, &reason);
    // Held until the app quits: ending it lets macOS nap the app again.
    std::mem::forget(activity);
}

/// Whether the screen is locked, as the window server's login session says. Programs carry on
/// then, but an app can't make a working window: Ghostty's new terminals fail to start
/// (".claude/rules/terminals.md"). False for a process outside a login session (over SSH), which
/// has no session to ask.
pub fn screen_locked() -> bool {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSString;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *mut AnyObject;
    }
    // SAFETY: the copy is ours (+1), or null outside a login session; a CFDictionary is toll-free
    // bridged to NSDictionary.
    let Some(session) = (unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) }) else { return false };
    let key = NSString::from_str("CGSSessionScreenIsLocked");
    // SAFETY: NSDictionary's `objectForKey:`, which answers nil for a key it hasn't: the key is
    // there only while the screen is locked.
    let locked: Option<Retained<AnyObject>> = unsafe { msg_send![&*session, objectForKey: &*key] };
    // SAFETY: the value is a CFBoolean, toll-free bridged to NSNumber, which answers `boolValue`.
    locked.is_some_and(|v| unsafe { msg_send![&*v, boolValue] })
}

/// Puts a picture file on the pasteboard as PNG and TIFF, which whatever takes a pasted picture
/// reads one of (Claude Code's paste in a terminal asks for PNG). Whatever AppKit reads goes:
/// JPEG, GIF, HEIC, WebP, as its first frame.
pub fn pasteboard_image(path: &std::path::Path) -> anyhow::Result<()> {
    picture_onto(&objc2_app_kit::NSPasteboard::generalPasteboard(), path)
}

/// `pasteboard_image` onto any pasteboard: a test's own, so it leaves yours alone.
fn picture_onto(board: &objc2_app_kit::NSPasteboard, path: &std::path::Path) -> anyhow::Result<()> {
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSPasteboardTypePNG, NSPasteboardTypeTIFF};
    use objc2_foundation::{NSArray, NSDictionary, NSString};
    let image = NSImage::initWithContentsOfFile(NSImage::alloc(), &NSString::from_str(&path.to_string_lossy()));
    let tiff = image.and_then(|i| i.TIFFRepresentation()).ok_or_else(|| anyhow::anyhow!("{} isn't a picture macOS can read.", path.display()))?;
    // SAFETY: an empty dictionary is a valid set of properties (none).
    let png = NSBitmapImageRep::imageRepWithData(&tiff).and_then(|rep| unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) });
    // SAFETY: AppKit's constants, there for as long as the process.
    let (png_type, tiff_type) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
    let mut items = vec![(tiff_type, tiff)];
    if let Some(png) = png {
        items.insert(0, (png_type, png));
    }
    let types: Vec<&NSString> = items.iter().map(|(t, _)| *t).collect();
    // SAFETY: the types are AppKit's own and there's no owner to be asked for them later: each
    // one's data is set here.
    unsafe { board.declareTypes_owner(&NSArray::from_slice(&types), None) };
    if !items.iter().all(|(t, data)| board.setData_forType(Some(data), t)) {
        anyhow::bail!("The clipboard didn't take the picture.");
    }
    Ok(())
}

/// Fills `buf` with random bytes from the kernel.
pub fn random_bytes(buf: &mut [u8]) {
    // SAFETY: it writes the length it's given into the buffer.
    unsafe { libc::arc4random_buf(buf.as_mut_ptr().cast(), buf.len()) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeTIFF};

    /// A picture one pixel square, as a PNG file holds it.
    const PIXEL: [u8; 70] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68,
        65, 84, 120, 218, 99, 100, 248, 207, 80, 15, 0, 3, 134, 1, 128, 90, 52, 125, 107, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    /// An interface's message as the kernel lists it.
    fn message(name: &str, received: u64, sent: u64) -> Vec<u8> {
        // SAFETY: a zeroed if_msghdr2 is a valid one.
        let mut header: libc::if_msghdr2 = unsafe { std::mem::zeroed() };
        let mut address = vec![20, libc::AF_LINK as u8, 0, 0, 6, name.len() as u8, 6, 0];
        address.extend(name.as_bytes());
        address.resize(20, 0);
        header.ifm_msglen = (std::mem::size_of::<libc::if_msghdr2>() + address.len()) as u16;
        header.ifm_type = libc::RTM_IFINFO2 as u8;
        header.ifm_data.ifi_ibytes = received;
        header.ifm_data.ifi_obytes = sent;
        // SAFETY: plain old data, read as the bytes it is.
        let bytes = unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), std::mem::size_of::<libc::if_msghdr2>()) };
        [bytes, &address].concat()
    }

    #[test]
    fn only_wifi_and_ethernet_are_counted_not_what_goes_out_through_them() {
        // An address's message, which each interface has a few of.
        let address = [8u8, 0, 5, libc::RTM_NEWADDR as u8, 0, 0, 0, 0].to_vec();
        let list = [message("lo0", 9, 9), message("en0", 2_048, 1_024), address, message("utun4", 2_048, 1_024), message("awdl0", 5, 5), message("en12", 7, 8)].concat();
        let en = |name: &str, received, sent| Traffic { name: name.into(), received, sent };
        assert_eq!(interfaces(&list), [en("en0", 2_048, 1_024), en("en12", 7, 8)]);
        // One cut short is left out, and nothing past the end is read.
        assert_eq!(interfaces(&list[..list.len() - 1]), [en("en0", 2_048, 1_024)]);
        assert_eq!(interfaces(&[0; 64]), []);
    }

    #[test]
    fn this_macs_interfaces_can_be_read() {
        assert!(traffic().is_some());
    }

    #[test]
    fn a_picture_goes_on_the_pasteboard_as_png_and_tiff() {
        let dir = crate::fixtures::scratch("pasteboard");
        let (shot, notes) = (dir.join("shot.png"), dir.join("notes.png"));
        std::fs::write(&shot, PIXEL).unwrap();
        std::fs::write(&notes, "not a picture").unwrap();
        let board = NSPasteboard::pasteboardWithUniqueName();
        let wrote = picture_onto(&board, &shot);
        // SAFETY: AppKit's constants.
        let (png, tiff) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
        let read = (board.dataForType(png).map(|d| d.to_vec()), board.dataForType(tiff).is_some());
        let refused = picture_onto(&board, &notes);
        // SAFETY: a pasteboard of the test's own, which nothing uses after this.
        let _: () = unsafe { objc2::msg_send![&*board, releaseGlobally] };
        wrote.unwrap();
        assert!(read.0.is_some_and(|png| png.starts_with(&PIXEL[..8])), "PNG on the pasteboard");
        assert!(read.1, "TIFF on the pasteboard");
        assert!(refused.unwrap_err().to_string().ends_with("notes.png isn't a picture macOS can read."));
    }
}
