//! The local sockets Codealong's server listens on, and its app and the `codealong` command
//! connect to (server.rs): AF_UNIX sockets, each a path in the folder of Codealong's files. std
//! has them on macOS and Linux; Windows has had them since Windows 10 (1803), through
//! uds_windows, with std's calls. What harnesses keep on their own sockets (Claude Code's, the
//! Codex app's) is connected to the same way, where they have one.

#[cfg(unix)]
pub use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(windows)]
pub use uds_windows::{UnixListener, UnixStream};

/// Whether a socket can be bound and connected to at `path`: the system keeps a socket's path in
/// a field of fixed size (`sun_path`: 104 bytes on macOS, 108 on Linux and Windows, its NUL
/// included), which a home deep in a temporary folder outgrows.
#[cfg(unix)]
pub fn fits(path: &std::path::Path) -> bool {
    std::os::unix::net::SocketAddr::from_pathname(path).is_ok()
}

#[cfg(windows)]
pub fn fits(path: &std::path::Path) -> bool {
    path.to_str().is_some_and(|p| p.len() < 108)
}

/// Which socket a listener's descriptor is now, by its device and inode, which a copy of it
/// shares and no other socket or file has; None once the descriptor is closed (server.rs
/// `accept_on`).
#[cfg(unix)]
pub fn id(listener: &UnixListener) -> Option<(u64, u64)> {
    use std::os::fd::AsRawFd;
    numbered(|| {
        // SAFETY: fstat only writes the struct it's given, and fails on a closed descriptor.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        (unsafe { libc::fstat(listener.as_raw_fd(), &mut st) } == 0).then_some((st.st_dev as u64, st.st_ino as u64))
    })
}

/// The device and inode `ask` tells a socket by, asked again when the inode is 0. macOS numbers a
/// local socket when it's first asked about, from a count that starts at 0 with each boot, and
/// takes 0 for one with no number yet (xnu's `uipc_sense`): so the first socket anything asks about
/// after a boot reads 0 once, and the number it keeps from then on. The server's, as it starts at
/// login, was that one after two restarts (2026-12-03 and 12-18): taken for another's, and opened
/// again.
#[cfg(unix)]
fn numbered(mut ask: impl FnMut() -> Option<(u64, u64)>) -> Option<(u64, u64)> {
    match ask() {
        Some((_, 0)) => ask(),
        told => told,
    }
}

/// A socket's handle stays its own on Windows, where nothing closes one under another part of the
/// app: its number is its id.
#[cfg(windows)]
pub fn id(listener: &UnixListener) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawSocket;
    Some((0, listener.as_raw_socket()))
}

/// The process at the other end of a connection, as the kernel says it: who asks, which it
/// can't make up (server.rs `AccountCheck`). None where the OS doesn't say.
#[cfg(target_os = "macos")]
pub fn peer_pid(stream: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: getsockopt writes at most `len` bytes into the pid it's given.
    let ok = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&mut pid as *mut libc::pid_t).cast(), &mut len) } == 0;
    (ok && pid > 0).then_some(pid as u32)
}

#[cfg(target_os = "linux")]
pub fn peer_pid(stream: &UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt writes at most `len` bytes into the struct it's given.
    let ok = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) } == 0;
    (ok && cred.pid > 0).then_some(cred.pid as u32)
}

/// Interprets a `WSAIoctl(SIO_AF_UNIX_GETPEERPID)` result: on Windows 10 2004 (WSL#4676) Winsock
/// succeeds and writes the `ULONG` peer PID while reporting `returned == 0`, so accept either `0`
/// or `size_of::<u32>()` bytes on success when `pid > 0`.
#[cfg(any(windows, test))]
fn windows_peer_pid(ok: bool, returned: u32, pid: u32) -> Option<u32> {
    (ok && (returned == 0 || returned as usize == std::mem::size_of::<u32>()) && pid > 0).then_some(pid)
}

/// The process at the other end of a connection, via `SIO_AF_UNIX_GETPEERPID` (Windows 10 1803+).
#[cfg(windows)]
pub fn peer_pid(stream: &UnixStream) -> Option<u32> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAIoctl, SIO_AF_UNIX_GETPEERPID, SOCKET};

    let mut pid: u32 = 0;
    let mut returned: u32 = 0;
    // SAFETY: `WSAIoctl` with `SIO_AF_UNIX_GETPEERPID` writes a single `ULONG` (`u32`) into `pid`
    // and its byte count into `returned`; overlapped and completion routine are null for sync I/O.
    let ok = unsafe {
        WSAIoctl(
            stream.as_raw_socket() as SOCKET,
            SIO_AF_UNIX_GETPEERPID,
            std::ptr::null(),
            0,
            (&mut pid as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
            &mut returned,
            std::ptr::null_mut(),
            None,
        )
    } == 0;
    windows_peer_pid(ok, returned, pid)
}

/// Cross-platform wake signal paired with [`WakeRx`] for [`wait_readable`], used by `server.rs`
/// to wake its idle-connection poller immediately when new or keep-alive sockets arrive.
#[cfg(unix)]
pub struct Waker(UnixStream);

#[cfg(unix)]
pub struct WakeRx(UnixStream);

#[cfg(unix)]
pub fn waker() -> std::io::Result<(Waker, WakeRx)> {
    let (tx, rx) = UnixStream::pair()?;
    tx.set_nonblocking(true)?;
    rx.set_nonblocking(true)?;
    Ok((Waker(tx), WakeRx(rx)))
}

#[cfg(unix)]
impl Waker {
    pub fn wake(&self) {
        use std::io::Write;
        let _ = (&self.0).write(&[1]);
    }

    pub fn try_clone(&self) -> std::io::Result<Self> {
        Ok(Self(self.0.try_clone()?))
    }
}

#[cfg(unix)]
impl WakeRx {
    pub fn drain(&self) {
        use std::io::Read;
        let mut buf = [0u8; 64];
        while matches!((&self.0).read(&mut buf), Ok(n) if n > 0) {}
    }
}

/// Waits up to `timeout` until either `wake` is signalled or at least one stream in `streams` is
/// readable/closed/errored, returning a ready flag for each entry in `streams`.
#[cfg(unix)]
pub fn wait_readable(wake: &WakeRx, streams: &[&UnixStream], timeout: std::time::Duration) -> Vec<bool> {
    use std::os::fd::AsRawFd;
    let mut pfds: Vec<libc::pollfd> = Vec::with_capacity(streams.len() + 1);
    pfds.push(libc::pollfd { fd: wake.0.as_raw_fd(), events: libc::POLLIN, revents: 0 });
    for s in streams {
        pfds.push(libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLIN, revents: 0 });
    }
    let ms = if timeout.is_zero() { 0 } else { timeout.as_millis().max(1).min(i32::MAX as u128) as libc::c_int };
    // SAFETY: `pfds` is a valid contiguous buffer of `pfds.len()` `pollfd` entries.
    let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, ms) };
    if rc <= 0 {
        return vec![false; streams.len()];
    }
    if pfds[0].revents != 0 {
        wake.drain();
    }
    pfds[1..].iter().map(|p| p.revents != 0).collect()
}

/// Waits up to `timeout` until `stream` is ready for a non-blocking write (or reports error/hangup).
/// Returns `Ok(true)` if ready or interrupted (so callers enforcing an absolute deadline recompute
/// remaining time), `Ok(false)` on timeout.
#[cfg(unix)]
pub fn wait_writable(stream: &UnixStream, timeout: std::time::Duration) -> std::io::Result<bool> {
    use std::os::fd::AsRawFd;
    let mut pfd = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
    let ms = if timeout.is_zero() { 0 } else { timeout.as_millis().max(1).min(i32::MAX as u128) as libc::c_int };
    // SAFETY: `pfd` is a valid `pollfd` struct.
    let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
    if rc < 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::Interrupted {
            return Ok(true);
        }
        return Err(err);
    }
    Ok(rc > 0 && pfd.revents != 0)
}

#[cfg(windows)]
pub struct Waker(std::net::TcpStream);

#[cfg(windows)]
pub struct WakeRx(std::net::TcpStream);

#[cfg(windows)]
pub fn waker() -> std::io::Result<(Waker, WakeRx)> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let tx = std::net::TcpStream::connect(addr)?;
    let local = tx.local_addr()?;
    let rx = loop {
        let (rx, peer) = listener.accept()?;
        if peer == local {
            break rx;
        }
    };
    tx.set_nonblocking(true)?;
    rx.set_nonblocking(true)?;
    let _ = tx.set_nodelay(true);
    Ok((Waker(tx), WakeRx(rx)))
}

#[cfg(windows)]
impl Waker {
    pub fn wake(&self) {
        use std::io::Write;
        let _ = (&self.0).write(&[1]);
    }

    pub fn try_clone(&self) -> std::io::Result<Self> {
        Ok(Self(self.0.try_clone()?))
    }
}

#[cfg(windows)]
impl WakeRx {
    pub fn drain(&self) {
        use std::io::Read;
        let mut buf = [0u8; 64];
        while matches!((&self.0).read(&mut buf), Ok(n) if n > 0) {}
    }
}

#[cfg(windows)]
pub fn wait_readable(wake: &WakeRx, streams: &[&UnixStream], timeout: std::time::Duration) -> Vec<bool> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAPoll, POLLRDNORM, SOCKET, WSAPOLLFD};

    let mut pfds: Vec<WSAPOLLFD> = Vec::with_capacity(streams.len() + 1);
    pfds.push(WSAPOLLFD { fd: wake.0.as_raw_socket() as SOCKET, events: POLLRDNORM, revents: 0 });
    for s in streams {
        pfds.push(WSAPOLLFD { fd: s.as_raw_socket() as SOCKET, events: POLLRDNORM, revents: 0 });
    }
    let ms = if timeout.is_zero() { 0 } else { timeout.as_millis().max(1).min(i32::MAX as u128) as i32 };
    // SAFETY: `pfds` is a valid contiguous buffer of `pfds.len()` `WSAPOLLFD` entries.
    let rc = unsafe { WSAPoll(pfds.as_mut_ptr(), pfds.len() as u32, ms) };
    if rc <= 0 {
        return vec![false; streams.len()];
    }
    if pfds[0].revents != 0 {
        wake.drain();
    }
    pfds[1..].iter().map(|p| p.revents != 0).collect()
}

#[cfg(windows)]
pub fn wait_writable(stream: &UnixStream, timeout: std::time::Duration) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{WSAPoll, POLLWRNORM, SOCKET, WSAPOLLFD};

    let mut pfd = WSAPOLLFD { fd: stream.as_raw_socket() as SOCKET, events: POLLWRNORM, revents: 0 };
    let ms = if timeout.is_zero() { 0 } else { timeout.as_millis().max(1).min(i32::MAX as u128) as i32 };
    // SAFETY: `pfd` is a valid `WSAPOLLFD` struct.
    let rc = unsafe { WSAPoll(&mut pfd, 1, ms) };
    if rc < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(rc > 0 && pfd.revents != 0)
}

/// Whoever asked on a connection the app holds (a hook's permission request, a command to run in
/// your terminal) has gone: its end is closed, its process having ended.
pub fn hung_up(stream: &mut UnixStream) -> bool {
    use std::io::Read;
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let mut b = [0u8; 1];
    let gone = match stream.read(&mut b) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => e.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = stream.set_nonblocking(false);
    gone
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Duration;

    /// The first socket asked about after a boot reads inode 0, then the number it keeps: that's
    /// the one it's known by, or the server takes its own listener for another's.
    #[test]
    #[cfg(unix)]
    fn a_socket_macos_has_not_numbered_yet_is_asked_about_again() {
        let told = |answers: &[Option<(u64, u64)>]| {
            let mut left = answers.iter().copied();
            (numbered(|| left.next().expect("asked once more than it needs")), left.count())
        };
        assert_eq!(told(&[Some((9, 0)), Some((9, 41))]), (Some((9, 41)), 0));
        assert_eq!(told(&[Some((9, 41)), Some((9, 41))]), (Some((9, 41)), 1), "a numbered one is asked about once");
        assert_eq!(told(&[None, Some((9, 41))]), (None, 1), "a closed one isn't another socket's number");

        let dir = crate::store::test_dir("sock-id");
        let listener = UnixListener::bind(dir.join("s.sock")).unwrap();
        assert_eq!(id(&listener), id(&listener));
        assert_ne!(id(&listener), id(&UnixListener::bind(dir.join("other.sock")).unwrap()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wait_readable_reports_readable_streams_and_wakes_on_signal() {
        let (wake_tx, wake_rx) = waker().unwrap();
        let (mut writer_a, reader_a) = UnixStream::pair().unwrap();
        let (_writer_b, reader_b) = UnixStream::pair().unwrap();
        reader_a.set_nonblocking(true).unwrap();
        reader_b.set_nonblocking(true).unwrap();

        // Signalling the waker wakes `wait_readable` cleanly and leaves unread sockets false.
        wake_tx.wake();
        assert!(wait_readable(&wake_rx, &[], Duration::from_secs(5)).is_empty());

        wake_tx.wake();
        let flags = wait_readable(&wake_rx, &[&reader_a, &reader_b], Duration::from_secs(5));
        assert_eq!(flags, vec![false, false]);

        // Writing to one stream marks only that stream ready.
        writer_a.write_all(b"hi\n").unwrap();
        let flags = wait_readable(&wake_rx, &[&reader_a, &reader_b], Duration::from_secs(5));
        assert_eq!(flags, vec![true, false]);
    }

    #[test]
    fn peer_pid_reports_connected_process_id() {
        let (a, _b) = UnixStream::pair().unwrap();
        assert_eq!(peer_pid(&a), Some(std::process::id()));
    }

    #[test]
    fn windows_peer_pid_accepts_zero_and_four_byte_success_and_rejects_failures() {
        assert_eq!(windows_peer_pid(true, 4, 1234), Some(1234));
        assert_eq!(windows_peer_pid(true, 0, 1234), Some(1234), "Windows 10 2004 reports 0 bytes on success");
        assert_eq!(windows_peer_pid(true, 4, 0), None, "PID 0 is invalid");
        assert_eq!(windows_peer_pid(true, 0, 0), None);
        assert_eq!(windows_peer_pid(false, 4, 1234), None, "failed WSAIoctl must return None");
        assert_eq!(windows_peer_pid(true, 2, 1234), None, "unexpected short byte count");
    }
}
