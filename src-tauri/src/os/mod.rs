//! Everything Codealong asks of the operating system it runs on, macOS, Linux or Windows, in one
//! place.
//! What differs between them is of two kinds, kept apart so that as much as can be is compiled
//! and tested on either:
//!
//! - What only one OS has to call: AppKit and WebKit through objc2, GTK, and the kernel's own
//!   calls (`proc_pidinfo`, `sysctl` and kqueue on macOS; `/proc`, eventfd and pidfds on Linux).
//!   On Windows, Win32 through windows-sys. Each area of it here has a `macos.rs`, a `linux.rs`
//!   and a `windows.rs` that give the same functions, and its `mod.rs` picks one as Codealong is
//!   built. Here, and nowhere else, `cfg(target_os)` decides
//!   what's compiled (`tests::only_os_compiles_by_os`).
//! - What differs by OS but calls nothing of it: where an app keeps its files, which program opens
//!   a link, which terminals there are, how Claude Code keeps its sign-in. That goes by
//!   `current()`, a value, so both OSes' ways compile and are tested on either, and a test can
//!   ask as if on the other (`as_if`).
//!
//! What one OS has and another hasn't: where there's nothing to do on the other (no App Nap, no
//! Dock icon), its side does nothing and its comment says why; where something was asked for that
//! can't be done there (an app opened by its name), it fails with `only_on_macos`, or
//! `not_on_windows` for what macOS and Linux have and Windows hasn't yet, in words the caller
//! passes on.

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
compile_error!("Codealong runs on macOS, Linux and Windows.");

pub mod apps;
pub mod background;
pub mod dialog;
pub mod dirs;
pub mod exits;
pub mod files;
pub mod login;
pub mod naps;
pub mod open;
pub mod outline;
pub mod procs;
pub mod pty;
pub mod secrets;
pub mod sock;
pub mod sound;
pub mod system;
pub mod tty;
pub mod windows;

/// An operating system Codealong runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
    Windows,
}

/// The OS Codealong was built for, whatever a test asks as if on.
pub const NATIVE: Os = if cfg!(target_os = "macos") {
    Os::MacOs
} else if cfg!(target_os = "windows") {
    Os::Windows
} else {
    Os::Linux
};

/// The OS whose ways Codealong goes by: the one it runs on, or in a test / debug fixture run the
/// one it asks as if on.
pub fn current() -> Os {
    #[cfg(any(test, debug_assertions))]
    if let Some(os) = AS_IF.with(|a| a.get()) {
        return os;
    }
    NATIVE
}

pub fn is_macos() -> bool {
    current() == Os::MacOs
}

pub fn is_windows() -> bool {
    current() == Os::Windows
}

static IN_TESTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True while running under `cargo test`, across workspace crates. Guards that keep unit tests
/// from writing to real user data (ledger, stops log, config prices, lockfiles) must call this
/// instead of `cfg!(test)`, because `cfg!(test)` is `false` inside dependency crates.
pub fn in_tests() -> bool {
    cfg!(test) || IN_TESTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Marks this process as running tests so dependency crates' `in_tests()` guards stay active.
#[allow(dead_code)]
pub fn enable_test_mode() {
    IN_TESTS.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What's said of something asked for that only macOS does: "Opening an app by its name is only
/// on macOS."
pub fn only_on_macos(what: &str) -> anyhow::Error {
    anyhow::anyhow!("{what} is only on macOS.")
}

/// What's said of something macOS and Linux do that Windows doesn't yet: "Typing into a terminal
/// isn't on Windows yet."
#[cfg_attr(not(windows), allow(dead_code))]
pub fn not_on_windows(what: &str) -> anyhow::Error {
    anyhow::anyhow!("{what} isn't on Windows yet.")
}

#[cfg(any(test, debug_assertions))]
thread_local! {
    static AS_IF: std::cell::Cell<Option<Os>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` as if on `os`: what goes by `current()` goes by it, on this thread.
#[cfg(any(test, debug_assertions))]
#[allow(dead_code)]
pub fn as_if<T>(os: Os, f: impl FnOnce() -> T) -> T {
    let _on = AsIf::new(os);
    f()
}

/// `as_if` for the rest of a scope, a whole test or fixture snapshot say: until it's dropped.
#[cfg(any(test, debug_assertions))]
pub struct AsIf(Option<Os>);

#[cfg(any(test, debug_assertions))]
impl AsIf {
    pub fn new(os: Os) -> AsIf {
        AsIf(AS_IF.with(|a| a.replace(Some(os))))
    }
}

#[cfg(any(test, debug_assertions))]
impl Drop for AsIf {
    fn drop(&mut self) {
        AS_IF.with(|a| a.set(self.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each of the engine's source files, but those under `skip`, with its path under src/.
    fn sources(skip: Option<&str>) -> Vec<(String, String)> {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        let mut files = vec![src.clone()];
        while let Some(at) = files.pop() {
            if at.is_dir() {
                if skip.is_none_or(|s| at != src.join(s)) {
                    files.extend(std::fs::read_dir(&at).unwrap().flatten().map(|e| e.path()));
                }
                continue;
            }
            if at.extension().is_some_and(|e| e == "rs") {
                out.push((at.strip_prefix(&src).unwrap().display().to_string(), std::fs::read_to_string(&at).unwrap()));
            }
        }
        out
    }

    /// Only the OS's own calls are picked as the engine is built, and only here: everything else
    /// compiles on either OS and goes by `current()`. A test of what only one OS has (its sounds,
    /// its `sips`) may say so by its `#[test]`.
    #[test]
    fn only_os_compiles_by_os() {
        let mut found = Vec::new();
        for (file, text) in sources(Some("os")) {
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let under_test = i > 0 && lines[i - 1].trim() == "#[test]";
                if line.contains(&format!("target_{}", "os")) && !under_test {
                    found.push(format!("{file}:{}", i + 1));
                }
            }
        }
        assert!(found.is_empty(), "OS conditions outside os/: {found:?}");
    }

    /// std's canonicalize puts `\\?\` before every path on Windows, which Claude Code's, Codex's
    /// and Antigravity's settings and git don't take for the same folder; dunce's leaves it off.
    #[test]
    fn paths_are_made_real_by_dunce() {
        let std_ones = [format!("fs::{}(", "canonicalize"), format!(".{}()", "canonicalize")];
        let found: Vec<String> = sources(None)
            .into_iter()
            .flat_map(|(file, text)| {
                let lines: Vec<String> = text.lines().enumerate().filter(|(_, l)| std_ones.iter().any(|s| l.contains(s.as_str()))).map(|(i, _)| format!("{file}:{}", i + 1)).collect();
                lines
            })
            .collect();
        assert!(found.is_empty(), "std's canonicalize, not dunce's: {found:?}");
    }

    #[test]
    fn a_test_can_ask_as_if_on_the_other_os() {
        let other = if NATIVE == Os::MacOs { Os::Linux } else { Os::MacOs };
        assert_eq!(current(), NATIVE);
        assert_eq!(as_if(other, || (current(), as_if(NATIVE, current), current())), (other, NATIVE, other));
        assert_eq!(current(), NATIVE);
    }

    #[test]
    fn in_tests_is_true_under_cargo_test() {
        assert!(in_tests());
    }
}
