//! Terminal devices, which macOS and Linux have alike (POSIX's) and Windows hasn't: a console
//! there is no file a program opens by its path, and none is a session's. A session's terminal
//! written to without becoming the writer's own, asked whether its program reads it a key at a
//! time, this process's own terminal put in raw mode and asked its size
//! (`codealong terminal attach`), and the login shell and home folder the user database names.

use std::path::{Path, PathBuf};

/// Opens a terminal device to write to it, without making it this process's controlling terminal
/// and without waiting on it.
#[cfg(unix)]
pub fn open_to_write(tty: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(tty)
}

#[cfg(windows)]
pub fn open_to_write(_tty: &Path) -> std::io::Result<std::fs::File> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "Windows has no terminal devices"))
}

/// Whether a program on the terminal reads it a key at a time, as a shell's line editor does
/// while it waits for you: canonical mode off. Asked of the terminal device; nothing is written.
#[cfg(unix)]
pub fn reads_keys(tty: &Path) -> bool {
    use std::os::fd::AsRawFd;
    let Ok(f) = open_to_write(tty) else { return false };
    // SAFETY: tcgetattr fills a plain-old-data struct for an open descriptor.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        libc::tcgetattr(f.as_raw_fd(), &mut t) == 0 && t.c_lflag & libc::ICANON == 0
    }
}

#[cfg(windows)]
pub fn reads_keys(_tty: &Path) -> bool {
    false
}

/// The login shell, as the user database has it: what a terminal app starts in a new tab. None on
/// Windows, which has no login shell.
#[cfg(unix)]
pub fn login_shell() -> Option<String> {
    user_entry(|pw| pw.pw_shell)
}

#[cfg(windows)]
pub fn login_shell() -> Option<String> {
    None
}

/// The login shell from the user database when its binary exists on disk, else `/bin/zsh`.
pub fn resolved_login_shell() -> String {
    resolve_shell(login_shell(), |p| p.is_file())
}

fn resolve_shell(raw: Option<String>, is_file: impl Fn(&Path) -> bool) -> String {
    raw.filter(|s| is_file(Path::new(s))).unwrap_or_else(|| "/bin/zsh".to_string())
}

/// Your home folder as the user database has it, whatever `$HOME` says: the one a throwaway home
/// (a test's, a script's) isn't (dirs.rs `home_is_yours`).
#[cfg(unix)]
pub fn user_home() -> Option<PathBuf> {
    user_entry(|pw| pw.pw_dir).map(PathBuf::from)
}

/// Windows' profile folder, which the system gives whatever `HOME` says.
#[cfg(windows)]
pub fn user_home() -> Option<PathBuf> {
    dirs::home_dir()
}

/// A field of this user's entry in the user database, as text; None when there's no entry or the
/// field is empty.
#[cfg(unix)]
fn user_entry(field: impl Fn(&libc::passwd) -> *mut libc::c_char) -> Option<String> {
    // SAFETY: getpwuid_r fills `pw` with pointers into `buf`, which outlives their use here.
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        let mut buf = vec![0 as libc::c_char; 4096];
        let r = libc::getpwuid_r(libc::getuid(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut found);
        let p = field(&pw);
        (r == 0 && !found.is_null() && !p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()).filter(|s| !s.is_empty())
    }
}

/// This user's number, which POSIX names some of its folders by (`/tmp/tmux-<uid>`, launchd's
/// `gui/<uid>`). Windows numbers no user: 0 there, where nothing is named by one.
#[cfg(unix)]
pub fn user_id() -> u32 {
    // SAFETY: getuid only reads this process's user id.
    unsafe { libc::getuid() }
}

#[cfg(windows)]
pub fn user_id() -> u32 {
    0
}

/// This process's terminal's settings before `raw` changed them, put back by `restore`.
#[cfg(unix)]
static SAVED: std::sync::OnceLock<libc::termios> = std::sync::OnceLock::new();

/// Reads a single secret line from stdin, disabling terminal echo while reading when stdin is a
/// TTY so credentials typed interactively don't print to the terminal.
#[cfg(unix)]
pub fn read_secret_line(prompt: &str) -> std::io::Result<String> {
    use std::io::{self, BufRead, IsTerminal, Write};
    struct EchoGuard(Option<libc::termios>);
    impl Drop for EchoGuard {
        fn drop(&mut self) {
            if let Some(saved) = self.0 {
                // SAFETY: restores the termios previously read from fd 0.
                unsafe {
                    let _ = libc::tcsetattr(0, libc::TCSANOW, &saved);
                }
            }
        }
    }
    let _guard = if io::stdin().is_terminal() {
        eprint!("{prompt}");
        let _ = io::stderr().flush();
        // SAFETY: tcgetattr/tcsetattr on stdin fd 0 with plain-old-data termios.
        let saved = unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut t) != 0 {
                return Err(std::io::Error::other("could not read terminal settings to disable echo"));
            }
            let mut no_echo = t;
            no_echo.c_lflag &= !libc::ECHO;
            if libc::tcsetattr(0, libc::TCSANOW, &no_echo) != 0 {
                return Err(std::io::Error::other("could not disable terminal echo for secret input"));
            }
            Some(t)
        };
        EchoGuard(saved)
    } else {
        EchoGuard(None)
    };
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    if io::stdin().is_terminal() {
        eprintln!();
    }
    Ok(line)
}

#[cfg(windows)]
pub fn read_secret_line(_prompt: &str) -> std::io::Result<String> {
    use std::io::{self, BufRead, IsTerminal};
    if io::stdin().is_terminal() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "interactive secret input isn't supported on Windows without echo suppression; pipe the secret on stdin instead",
        ));
    }
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(line)
}

/// Puts this process's terminal (its stdin) in raw mode: every key reaches it as it's typed,
/// nothing echoed or taken by the terminal's line discipline (Ctrl+C included).
#[cfg(unix)]
pub fn raw() -> anyhow::Result<()> {
    // SAFETY: tcgetattr fills a plain struct for an open descriptor; cfmakeraw and tcsetattr take it.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        if libc::tcgetattr(0, &mut t) != 0 {
            anyhow::bail!("Couldn't read this terminal's settings: {}", std::io::Error::last_os_error());
        }
        let _ = SAVED.set(t);
        libc::cfmakeraw(&mut t);
        if libc::tcsetattr(0, libc::TCSANOW, &t) != 0 {
            anyhow::bail!("Couldn't put this terminal in raw mode: {}", std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Codealong's own terminals aren't on Windows yet, so nothing attaches to one there.
#[cfg(windows)]
pub fn raw() -> anyhow::Result<()> {
    Err(super::not_on_windows("Attaching to one of Codealong's terminals"))
}

/// Puts this process's terminal back as it was before `raw`.
#[cfg(unix)]
pub fn restore() {
    if let Some(saved) = SAVED.get() {
        // SAFETY: tcsetattr with settings tcgetattr gave for the same descriptor.
        unsafe { libc::tcsetattr(0, libc::TCSANOW, saved) };
    }
}

#[cfg(windows)]
pub fn restore() {}

/// This process's terminal's size in cells, by its stdout.
#[cfg(unix)]
pub fn size() -> Option<(u16, u16)> {
    // SAFETY: TIOCGWINSZ fills a plain struct for an open descriptor.
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        (libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) == 0 && ws.ws_col > 0 && ws.ws_row > 0).then_some((ws.ws_col, ws.ws_row))
    }
}

#[cfg(windows)]
pub fn size() -> Option<(u16, u16)> {
    None
}

/// Whether this process's stdin has something to read within `ms` milliseconds.
#[cfg(unix)]
pub fn stdin_ready(ms: i32) -> bool {
    let mut p = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    // SAFETY: one live pollfd, and a count of one.
    unsafe { libc::poll(&mut p, 1, ms) > 0 }
}

#[cfg(windows)]
pub fn stdin_ready(_ms: i32) -> bool {
    true
}

/// Reads what this process's stdin has, straight from its descriptor rather than through the
/// standard library's buffer, so a wait for more (`stdin_ready`) sees everything that came.
#[cfg(unix)]
pub fn read_stdin(buf: &mut [u8]) -> std::io::Result<usize> {
    // SAFETY: read writes at most `buf.len()` bytes into it.
    let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(n as usize)
    }
}

#[cfg(windows)]
pub fn read_stdin(buf: &mut [u8]) -> std::io::Result<usize> {
    use std::io::Read;
    std::io::stdin().read(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_shell_keeps_existing_binary_and_falls_back_to_zsh() {
        assert_eq!(resolve_shell(Some("/opt/homebrew/bin/fish".into()), |p| p == Path::new("/opt/homebrew/bin/fish")), "/opt/homebrew/bin/fish");
        assert_eq!(resolve_shell(Some("/nonexistent/shell".into()), |_| false), "/bin/zsh");
        assert_eq!(resolve_shell(None, |_| true), "/bin/zsh");
    }
}
