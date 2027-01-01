//! The programs on this machine: whether one is on the PATH Codealong gives what it runs, whether
//! your shell finds it, and which program a command runs.

use std::path::{Path, PathBuf};

use crate::util::{home, now_ms};

pub fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The first executable for `name` found in `dirs`: by its name, or on Windows its name with an
/// extension Windows runs (`claude.cmd`, `claude.exe`).
pub fn find_in_dirs<P: AsRef<Path>>(dirs: impl Iterator<Item = P>, name: &str) -> Option<PathBuf> {
    let names = crate::os::procs::names_to_find(std::ffi::OsStr::new(name));
    dirs.into_iter().find_map(|d| names.iter().map(|n| d.as_ref().join(n)).find(|p| is_executable(p)))
}

/// Whether a command is in one of `dirs`: by its name, or on Windows its name with an extension
/// Windows runs (`claude.cmd`, `claude.exe`).
pub fn in_dirs<P: AsRef<Path>>(dirs: impl Iterator<Item = P>, name: &str) -> bool {
    find_in_dirs(dirs, name).is_some()
}

pub fn is_executable(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| crate::os::files::runs(p, &m))
}

/// An app in /Applications or ~/Applications.
pub fn app(bundle: &str) -> Option<PathBuf> {
    [PathBuf::from("/Applications"), home().join("Applications")].into_iter().map(|d| d.join(bundle)).find(|p| p.is_dir())
}

/// Whether an app's Info.plist names this bundle id. A binary plist keeps ASCII strings as they
/// are, so looking for the bytes works for either kind without parsing.
pub fn bundle_id_is(app: &Path, id: &str) -> bool {
    std::fs::read(app.join("Contents/Info.plist")).is_ok_and(|b| b.windows(id.len()).any(|w| w == id.as_bytes()))
}

/// The first executable for `name` on the PATH Codealong gives the programs it runs.
pub fn find_on_user_path(name: &str) -> Option<PathBuf> {
    find_in_dirs(std::env::split_paths(crate::procs::user_path()).filter(|p| !p.as_os_str().is_empty()), name)
}

/// Whether a command is on the PATH Codealong gives the programs it runs.
pub fn on_user_path(name: &str) -> bool {
    find_on_user_path(name).is_some()
}

/// A `VAR=value` word, as a command sets one for its program.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(k, _)| !k.is_empty() && k.chars().all(is_word_char))
}

/// The program a command as config.toml gives an account's runs: its first word past any
/// `VAR=value` (`CURSOR_CONFIG_DIR=~/.x cursor-agent` runs `cursor-agent`).
pub fn program_of(command: &str) -> Option<&str> {
    command.split_whitespace().find(|w| !is_assignment(w))
}

/// Whether a command sets `var` for its program (`PATH=~/agent/bin:$PATH cursor-agent`).
pub fn sets_var(command: &str, var: &str) -> bool {
    command.split_whitespace().take_while(|w| is_assignment(w)).any(|w| w.split_once('=').is_some_and(|(k, _)| k == var))
}

/// How long what your shell said of a program is kept (`shell_finds`).
const SHELL_SAID_MS: i64 = 10 * 60 * 1000;

/// What the shell prints for a program it doesn't find (`shell_finds`).
const SHELL_MISSES: &str = "codealong-not-found";

/// What a shell said of the programs it was asked about.
struct ShellSaid {
    /// Each program, whether it was found, and when.
    said: std::sync::Mutex<Vec<(String, bool, i64)>>,
    /// The programs it's being asked about behind a thread that doesn't wait for it.
    asked: std::sync::Mutex<Vec<String>>,
}

/// What yours said.
static YOUR_SHELL: ShellSaid = ShellSaid::new();

thread_local! {
    static WAITS_FOR_SHELL: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// This thread was told a program is there only because the shell hadn't said (`sure_of_shell`).
    static ASSUMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// From here on, this thread goes by what your shell last said (`shell_finds`) and has it asked
/// behind it: the engine's thread, which every change waits on, asks for each board whether an
/// account's command line is there, and a login shell takes half a second at best.
pub fn never_wait_for_shell() {
    WAITS_FOR_SHELL.set(false);
}

/// Runs `f` as `never_wait_for_shell` has a thread go on: for what's done under a lock that the
/// engine's thread waits on.
pub fn by_last_said<T>(f: impl FnOnce() -> T) -> T {
    struct Waited(bool);
    impl Drop for Waited {
        fn drop(&mut self) {
            WAITS_FOR_SHELL.set(self.0);
        }
    }
    let _waited = Waited(WAITS_FOR_SHELL.replace(false));
    f()
}

/// Whether your shell had said of every program `f` asked it about: on a thread that doesn't wait,
/// one it hasn't counts as found meanwhile, which is enough to show but not to act on.
pub fn sure_of_shell(f: impl FnOnce()) -> bool {
    ASSUMED.set(false);
    f();
    !ASSUMED.get()
}

/// Whether your shell runs `program`, as an interactive login shell's `command -v` finds it: it
/// reads your .zshrc as a terminal does, so a node version manager's folder or an alias there
/// counts where the PATH Codealong gives programs (`on_user_path`) has neither. Asked only once
/// a quicker look has missed it, and kept ten minutes, since start.rs asks whenever it lists an
/// account's places; `forget_shell` drops what was kept. A shell that doesn't start or answer in
/// time counts as finding it: a command line said to be missing when it isn't takes starts away.
/// So does one that hasn't answered yet, on a thread that doesn't wait (`never_wait_for_shell`).
pub fn shell_finds(program: &str) -> bool {
    YOUR_SHELL.finds(program, WAITS_FOR_SHELL.get(), now_ms(), ask_shell)
}

impl ShellSaid {
    const fn new() -> ShellSaid {
        ShellSaid { said: std::sync::Mutex::new(Vec::new()), asked: std::sync::Mutex::new(Vec::new()) }
    }

    /// `shell_finds` at `now`, with `ask` what asks the shell, waited for here only when `waits`.
    fn finds(&'static self, program: &str, waits: bool, now: i64, ask: impl FnOnce(&str) -> bool + Send + 'static) -> bool {
        let kept = self.said.lock().ok().and_then(|said| said.iter().find(|(p, _, _)| p == program).map(|(_, found, at)| (*found, *at)));
        match kept {
            Some((found, at)) if now - at < SHELL_SAID_MS => found,
            _ if waits => {
                let found = ask(program);
                self.keep(program, found, now);
                found
            }
            kept => {
                self.ask_behind(program, now, ask);
                ASSUMED.set(ASSUMED.get() || kept.is_none());
                kept.is_none_or(|(found, _)| found)
            }
        }
    }

    /// Has the shell asked about `program` on a thread of its own, unless it's being asked already.
    fn ask_behind(&'static self, program: &str, now: i64, ask: impl FnOnce(&str) -> bool + Send + 'static) {
        {
            let mut asked = self.asked();
            if asked.iter().any(|p| p == program) {
                return;
            }
            asked.push(program.to_string());
        }
        let (of, program) = (program.to_string(), program.to_string());
        crate::throttle::background("codealong-shell", move || ask(&of), move |found| {
            self.keep(&program, found.unwrap_or(true), now);
            self.asked().retain(|p| *p != program);
        });
    }

    fn asked(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn keep(&self, program: &str, found: bool, now: i64) {
        if let Ok(mut said) = self.said.lock() {
            said.retain(|(p, _, _)| p != program);
            said.push((program.to_string(), found, now));
        }
    }
}

/// Asks your shell, waiting up to 4 s for it.
fn ask_shell(program: &str) -> bool {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    // The answer is a word of its own, since startup files can print what they like.
    let ask = format!("command -v {} >/dev/null 2>&1 || echo {SHELL_MISSES}", crate::util::sh_quote(program));
    crate::procs::run(&shell, &["-ilc", &ask], None, std::time::Duration::from_secs(4)).map_or(true, |out| !out.lines().any(|l| l.trim() == SHELL_MISSES))
}

/// Drops what the shell said of programs, so the next `shell_finds` asks again: Settings ›
/// Accounts reads the accounts afresh after an agent installed a command line.
pub fn forget_shell() {
    if let Ok(mut said) = YOUR_SHELL.said.lock() {
        said.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_runs_its_first_word_past_the_variables_it_sets() {
        assert_eq!(program_of("cursor-agent"), Some("cursor-agent"));
        assert_eq!(program_of("CURSOR_CONFIG_DIR=~/.cursor-work cursor-agent --trust"), Some("cursor-agent"));
        assert_eq!(program_of("XDG_DATA_HOME=~/.oc2  opencode"), Some("opencode"));
        assert_eq!(program_of("/opt/agy/bin/agy"), Some("/opt/agy/bin/agy"));
        assert_eq!(program_of("  "), None);
    }

    #[test]
    fn your_shell_is_asked_once_for_a_program_the_path_misses() {
        use std::cell::Cell;
        use std::rc::Rc;
        let asked = Rc::new(Cell::new(0));
        let counted = asked.clone();
        crate::procs::stand_in::set(Some(Box::new(move |_, args, _, _| {
            counted.set(counted.get() + 1);
            let script = args.last().copied().unwrap_or_default();
            // A startup file's own words come first; then what the question printed.
            Ok(if script.contains("'codealong-test-nvm-agent'") { "Welcome back\n".into() } else { format!("Welcome back\n{SHELL_MISSES}\n") })
        })));
        assert!(shell_finds("codealong-test-nvm-agent"));
        assert!(!shell_finds("codealong-test-gone-agent"));
        assert!(!shell_finds("codealong-test-gone-agent"));
        assert_eq!(asked.get(), 2, "the second ask is kept");
        forget_shell();
        assert!(!shell_finds("codealong-test-gone-agent"));
        assert_eq!(asked.get(), 3);
        // A shell that doesn't answer leaves the program be.
        crate::procs::stand_in::set(Some(Box::new(|_, _, _, _| Err(anyhow::anyhow!("timed out")))));
        forget_shell();
        assert!(shell_finds("codealong-test-slow-agent"));
        crate::procs::stand_in::set(None);
    }

    /// The engine's thread never waits for the shell: a program is taken for found until the
    /// shell has said, and then as it last said while it's asked again. Here the shell answers
    /// only once it's let, as one reading slow startup files would.
    #[test]
    fn a_thread_that_doesnt_wait_goes_by_what_the_shell_last_said() {
        use std::sync::mpsc::channel;
        // Its own, which another test's `forget_shell` doesn't clear.
        static SLOW_SHELL: ShellSaid = ShellSaid::new();
        let asking = || !SLOW_SHELL.asked().is_empty();
        let finds = |now: i64, says: bool| {
            let (answer, answered) = channel::<()>();
            let found = SLOW_SHELL.finds("kestrel", false, now, move |_| {
                let _ = answered.recv();
                says
            });
            (found, answer)
        };
        let settled = |answer: std::sync::mpsc::Sender<()>| {
            answer.send(()).unwrap();
            while asking() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        let (found, first) = finds(1_000, false);
        assert!(found, "nothing said yet");
        assert!(!sure_of_shell(|| assert!(finds(1_000, false).0)), "which is only assumed");
        // Asked once, however many boards ask meanwhile.
        let (found, second) = finds(1_001, true);
        assert!(found && second.send(()).is_err(), "it's being asked already");
        settled(first);
        assert!(sure_of_shell(|| assert!(!finds(2_000, true).0)), "as the shell said");
        assert!(!asking(), "and it's kept a while");
        let (found, again) = finds(1_000 + SHELL_SAID_MS, true);
        assert!(!found && asking(), "as it last said, while it's asked again");
        settled(again);
        assert!(finds(1_001 + SHELL_SAID_MS, false).0);
    }

    /// Work under a lock doesn't wait for the shell, and the thread does again after it, a panic in
    /// it too; the engine's goes on not waiting.
    #[test]
    fn a_thread_waits_for_the_shell_again_after_work_that_doesnt() {
        assert!(WAITS_FOR_SHELL.get());
        assert!(!by_last_said(|| WAITS_FOR_SHELL.get()) && WAITS_FOR_SHELL.get());
        let fell = std::panic::catch_unwind(|| by_last_said(|| panic!("a rule's expect")));
        assert!(fell.is_err() && WAITS_FOR_SHELL.get());
        let engines = std::thread::spawn(|| {
            never_wait_for_shell();
            by_last_said(|| ());
            WAITS_FOR_SHELL.get()
        });
        assert!(!engines.join().unwrap());
    }
}
