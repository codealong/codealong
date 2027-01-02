//! Processes: liveness checks without spawning, the user's login-shell PATH, and a command
//! runner with a timeout so a stuck `git` or `gh` can never wedge the engine.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};

use crate::util::{home, now_ms, program_and_rest, program_name};

// The kernel's process table (os/procs).
use crate::os::procs::listed;
pub use crate::os::procs::{cpu_used, cwd_of, environment, exe_of, listeners, open_files, open_kinds, parent_pid, proc_start_ms, refresh_snapshot, responsible, sockets_on, tree, tty, your_tty, CpuUsed, Socket, Tree};

/// This process's binary, as its path reads once links are followed.
pub fn this_binary() -> Option<PathBuf> {
    std::env::current_exe().and_then(dunce::canonicalize).ok()
}

pub fn pid_alive(pid: u32) -> bool {
    crate::os::procs::alive(pid)
}

/// A process's parent and name as `ps -c` shows them (its executable's file name, cut to 16
/// characters, or to 15 for another user's on macOS), for any process. None once it's gone. Waits
/// on no process: it's asked of every session's, and those above it, for each board.
pub fn parent_and_name(pid: u32) -> Option<(u32, String)> {
    crate::os::procs::parent_and_name(pid)
}

/// The process group in the foreground of the terminal a process runs in: the one Ctrl-C there
/// would interrupt. None for a process with no terminal, or once it's gone.
pub fn foreground_group(pid: u32) -> Option<u32> {
    let p = listed(pid)?;
    (p.tdev != u32::MAX && p.tpgid > 0).then_some(p.tpgid as u32)
}

/// A process's command line as `ps` has it, its arguments joined with spaces; Windows' own where
/// it keeps one.
pub fn command_line(pid: u32) -> Option<String> {
    if let Some(line) = crate::os::procs::command_line(pid) {
        return Some(line);
    }
    run("/bin/ps", &["-o", "command=", "-p", &pid.to_string()], None, Duration::from_secs(3)).ok()
}

/// A process and its ancestors up to launchd, nearest first.
pub fn ancestors(pid: u32) -> Vec<u32> {
    let mut out = vec![pid];
    let mut p = pid;
    while let Some(parent) = parent_pid(p).filter(|&q| q > 1 && !out.contains(&q)) {
        out.push(parent);
        p = parent;
        if out.len() > 64 {
            break;
        }
    }
    out
}

/// The PATH as the login shell sets it, with none of Codealong's own additions: what a
/// command typed in a terminal can find. None when the shell didn't answer.
pub fn login_path() -> Option<&'static str> {
    static PATH: OnceLock<Option<String>> = OnceLock::new();
    PATH.get_or_init(|| login_var("PATH").filter(|p| p.contains(std::path::MAIN_SEPARATOR))).as_deref()
}

/// A variable as the login shell sets it, which a command typed in a terminal gets and an app
/// opened from the Dock doesn't. None when it's unset or empty, or the shell didn't answer. `name`
/// goes into the shell's command as it is, so it's a variable's name and nothing else. Windows has
/// no login shell, and gives an app the user's environment wherever it's started from: it's read
/// from there.
pub fn login_var(name: &str) -> Option<String> {
    if crate::os::is_windows() {
        return std::env::var(name).ok().filter(|v| !v.is_empty());
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    run_with_path(&shell, &["-lc", &format!("printf %s \"${name}\"")], None, Duration::from_secs(4), "/usr/bin:/bin", false).ok().filter(|v| !v.is_empty())
}

const LOGIN_VARS_START: &str = "__CODEALONG_VARS_START__";
const LOGIN_VARS_END: &str = "__CODEALONG_VARS_END__";

/// Reads several environment variables from the user's login shell in a single shell invocation,
/// returning only non-empty variables whose names are in `names`. Never spawns a shell in unit
/// tests (`os::in_tests()`) or when `names` is empty. On Windows, reads directly from the process
/// environment (apps inherit the user's environment without a login shell).
pub fn login_vars(names: &[&str]) -> HashMap<String, String> {
    if names.is_empty() || crate::os::in_tests() {
        return HashMap::new();
    }
    if crate::os::is_windows() {
        return names.iter().filter_map(|&n| std::env::var(n).ok().filter(|v| !v.is_empty()).map(|v| (n.to_string(), v))).collect();
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let cmd = format!("echo {LOGIN_VARS_START}; env; echo {LOGIN_VARS_END}");
    match run_with_path(&shell, &["-lc", &cmd], None, Duration::from_secs(4), "/usr/bin:/bin", false) {
        Ok(out) => parse_login_vars(&out, names),
        Err(_) => HashMap::new(),
    }
}

/// Extracts only the requested `names` from `env` output framed between `LOGIN_VARS_START` and
/// `LOGIN_VARS_END`, ignoring any startup banner printed by the user's shell profile.
fn parse_login_vars(out: &str, names: &[&str]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let lines: Vec<&str> = out.lines().collect();
    let Some(start) = lines.iter().rposition(|l| l.trim() == LOGIN_VARS_START) else {
        return map;
    };
    for line in &lines[start + 1..] {
        if line.trim() == LOGIN_VARS_END {
            break;
        }
        if let Some((k, v)) = line.split_once('=') {
            if !v.is_empty() && names.contains(&k) {
                map.insert(k.to_string(), v.to_string());
            }
        }
    }
    map
}

/// The PATH of the user's login shell. Apps launched from Finder get a minimal PATH, so
/// `git` and `gh` would otherwise not be found. A program run with it is started through
/// `command`. On Windows the PATH Codealong was given, and `~/.local/bin`, where Claude Code's
/// installer puts it there as on macOS.
pub fn user_path() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let h = home();
        let mut parts: Vec<PathBuf> = login_path().map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
        let extras: Vec<PathBuf> = if crate::os::is_windows() {
            vec![h.join(".local").join("bin")]
        } else {
            vec![h.join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into(), "/usr/bin".into(), "/bin".into(), "/usr/sbin".into(), "/sbin".into()]
        };
        for extra in extras {
            if !parts.contains(&extra) {
                parts.push(extra);
            }
        }
        std::env::join_paths(parts).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    })
}

/// The POSIX shell a command line written for one runs in: an account's command, which may set
/// variables first as in a terminal, or a worktree's hooks. `/bin/sh`; on Windows Git Bash's
/// bash, which Claude Code runs its own commands in there, and whose launcher puts Git's own
/// programs (`sleep`, `cat`) on the PATH, which its `usr\bin\sh.exe` alone doesn't.
pub fn sh() -> Result<String> {
    if !crate::os::is_windows() {
        return Ok("/bin/sh".to_string());
    }
    git_bash().map(|p| p.to_string_lossy().into_owned()).ok_or_else(|| {
        anyhow!("Git Bash isn't installed: on Windows Codealong runs what's written for a shell in its bash, as Claude Code does. Install Git for Windows.")
    })
}

/// Git Bash's bash: on the PATH, but not Windows' own `bash.exe` in System32, which is WSL's and
/// runs in Linux; else where Git for Windows installs it.
pub fn git_bash() -> Option<PathBuf> {
    let system = std::env::var_os("SystemRoot").map(PathBuf::from);
    let names = crate::os::procs::names_to_find(OsStr::new("bash"));
    let on_path = std::env::split_paths(user_path()).flat_map(|d| names.iter().map(move |n| d.join(n)).collect::<Vec<_>>());
    on_path.filter(|p| system.as_ref().is_none_or(|s| !p.starts_with(s))).find(|p| p.is_file()).or_else(|| {
        ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|d| if Path::new(&d).ends_with("Local") { PathBuf::from(d).join("Programs/Git/bin/bash.exe") } else { PathBuf::from(d).join("Git/bin/bash.exe") })
            .find(|p| p.is_file())
    })
}

/// `$!` in a test's shell script, as the OS numbers that process: Git Bash on Windows numbers its
/// processes its own way, and keeps Windows' number for one in `/proc/<its number>/winpid`.
#[cfg(any(test, feature = "in-tests"))]
pub const LAST_PID: &str = r#"$(cat /proc/$!/winpid 2>/dev/null || echo $!)"#;

/// A POSIX program a test starts as a stand-in (`sleep`, `cat`, `echo`): /bin's, else /usr/bin's
/// (macOS keeps `true` there), or on Windows the one Git for Windows has (in its `usr\bin`); `sh`
/// is `sh()`'s.
#[cfg(any(test, feature = "in-tests"))]
pub fn posix_tool(name: &str) -> String {
    if name == "sh" {
        return sh().unwrap();
    }
    if !crate::os::is_windows() {
        let bin = format!("/bin/{name}");
        return if Path::new(&bin).exists() { bin } else { format!("/usr/bin/{name}") };
    }
    let bash = git_bash().expect("Git for Windows, whose programs the tests start");
    let git = bash.ancestors().find(|a| a.join("usr").join("bin").is_dir()).expect("Git for Windows' usr\\bin").to_path_buf();
    git.join("usr").join("bin").join(format!("{name}.exe")).to_string_lossy().into_owned()
}

/// A command that runs `program` in `cwd` (Codealong's own folder when None) with `path` as its
/// PATH, started without forking Codealong. Rust starts a program with `posix_spawn` unless the
/// command changes PATH and names its program without a folder, or runs code of its own before
/// the program does (`pre_exec`): then it forks, and the copy, which has all of the app's memory
/// and none of its threads but the one that forked, runs the program. On macOS 27 the
/// allocator's own check in that copy sometimes fails and kills it before the program starts
/// (2026-10-16), and macOS reports a crash of Codealong. So a name without a folder is found in
/// `path` here as `exec` would find it (`found_in`), and the program started from there, still
/// named as it was given (its `argv[0]`). A name `path` doesn't have fails as `exec` would have:
/// No such file or directory.
pub fn command(program: impl AsRef<OsStr>, path: &str, cwd: Option<&Path>) -> std::io::Result<Command> {
    let program = program.as_ref();
    let mut cmd = if Path::new(program).components().count() > 1 {
        Command::new(program)
    } else {
        // Absolute, so the program is found where it runs, and named from anywhere.
        let parent = std::env::current_dir().unwrap_or_default();
        let here = cwd.map_or_else(|| parent.clone(), |dir| parent.join(dir));
        match found_in(program, path, &here) {
            Some(Found::Runs(at)) => {
                let mut cmd = Command::new(at);
                crate::os::procs::set_arg0(&mut cmd, program);
                cmd
            }
            // `exec` hands a file the kernel won't start to the shell: under the program's name on
            // macOS, which keeps `sh` out of its POSIX mode, and under the shell's elsewhere.
            Some(Found::Script(at)) => {
                let mut cmd = Command::new("/bin/sh");
                crate::os::procs::set_arg0(&mut cmd, if crate::os::current() == crate::os::Os::MacOs { program } else { OsStr::new("/bin/sh") });
                cmd.arg(at);
                cmd
            }
            None => return Err(std::io::Error::from_raw_os_error(libc::ENOENT)),
        }
    };
    cmd.env("PATH", path);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    Ok(cmd)
}

/// How a program found in a PATH is started.
#[derive(Debug, PartialEq)]
enum Found {
    /// By the kernel: a binary, or a script whose `#!` names a program that runs.
    Runs(PathBuf),
    /// By the shell: an executable file the kernel doesn't take for a program.
    Script(PathBuf),
}

/// The first bytes of a program the kernel runs itself: Mach-O, thin or fat, and ELF.
const BINARY: [&[u8]; 7] = [b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xfe\xed\xfa\xce", b"\xca\xfe\xba\xbe", b"\xca\xfe\xba\xbf", b"\x7fELF"];

/// Where `exec` would find `program` in `path`, as it's run from `here`: the first of its folders
/// (a relative one, the empty one too, from `here`) with a file of that name this user may run,
/// passing over one whose `#!` names a program that isn't there, as `exec` does when the kernel
/// can't start it. The kernel reads the `#!` line from the first 512 bytes (macOS's
/// `IMG_SHSIZE`), and only a space or a tab ends the program it names. On Windows a program is
/// found by its name with each extension Windows runs (`os::procs::names_to_find`), and Windows
/// starts whatever it finds, by its extension.
fn found_in(program: &OsStr, path: &str, here: &Path) -> Option<Found> {
    let names = crate::os::procs::names_to_find(program);
    std::env::split_paths(path).flat_map(|dir| names.iter().map(move |name| here.join(&dir).join(name)).collect::<Vec<_>>()).find_map(|at| {
        if !std::fs::metadata(&at).is_ok_and(|m| m.is_file()) || !may_run(&at) {
            return None;
        }
        if crate::os::is_windows() {
            return Some(Found::Runs(at));
        }
        let mut head = [0u8; 512];
        // A file this user may run but not read is the kernel's to start, as a binary can be.
        let Ok(n) = std::fs::File::open(&at).and_then(|mut f| f.read(&mut head)) else {
            return Some(Found::Runs(at));
        };
        let head = &head[..n];
        match head.strip_prefix(b"#!") {
            Some(line) => {
                let line = line.split(|&b| b == b'\n').next().unwrap_or_default();
                let interpreter = line.split(|&b| b == b' ' || b == b'\t').find(|w| !w.is_empty()).unwrap_or_default();
                let interpreter = crate::os::files::path_from_bytes(interpreter).unwrap_or_default();
                (!interpreter.as_os_str().is_empty() && may_run(&here.join(interpreter))).then_some(Found::Runs(at))
            }
            None if BINARY.iter().any(|magic| head.starts_with(magic)) => Some(Found::Runs(at)),
            None => Some(Found::Script(at)),
        }
    })
}

/// Whether this user may run the file at `at`, as the kernel decides it.
fn may_run(at: &Path) -> bool {
    crate::os::procs::may_run(at)
}

/// Every direct child of `pid`, with its start time (when known) and full command line.
pub fn child_commands(pid: u32) -> Vec<(u32, Option<i64>, String)> {
    if let Some(found) = crate::os::procs::child_commands(pid) {
        return found;
    }
    if let Some(rows) = crate::os::procs::table() {
        return rows.into_iter().filter(|r| r.ppid == pid).map(|r| (r.pid, r.started_ms, r.command)).collect();
    }
    let Ok(kids) = run("pgrep", &["-P", &pid.to_string()], None, Duration::from_secs(2)) else { return Vec::new() };
    let pids: Vec<&str> = kids.split_whitespace().filter(|k| k.parse::<u32>().is_ok()).collect();
    if pids.is_empty() {
        return Vec::new();
    }
    let Ok(out) = run_output("ps", &["-ww", "-o", "pid=,command=", "-p", &pids.join(",")], None, Duration::from_secs(2)) else { return Vec::new() };
    parse_pid_commands(&out.out).into_iter().map(|(child, cmd)| (child, proc_start_ms(child), cmd)).collect()
}

/// `ps -ww -o pid=,command=` lines as `(pid, command)`.
fn parse_pid_commands(out: &str) -> Vec<(u32, String)> {
    out.lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            let (pid, cmd) = trimmed.split_once(char::is_whitespace)?;
            let cmd = cmd.trim();
            (!cmd.is_empty()).then(|| Some((pid.parse().ok()?, cmd.to_string()))).flatten()
        })
        .collect()
}

/// What the commands a session runs are made of right now: every process under the children of
/// the session's process that run them (`root`, by command line; a harness says which) with the
/// CPU each has used, in hundredths of a second. For telling a command that polls or builds from
/// one left sitting there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandTree {
    pub cpu: Vec<(u32, u64)>,
}

impl CommandTree {
    /// Whether anything happened between two looks: a process started, or one that was
    /// already there used a tenth of a second of CPU or more. A process that exited took its
    /// CPU with it, so totals can't be compared.
    pub fn active_since(&self, before: &CommandTree) -> bool {
        self.cpu.iter().any(|(pid, cs)| match before.cpu.iter().find(|(p, _)| p == pid) {
            Some((_, was)) => cs.saturating_sub(*was) >= 10,
            None => true,
        })
    }

    /// What a command whose processes do nothing waits behind: the processes outside it that run
    /// the same program as one of its own and have open a lock file it has open too, which one of
    /// them holds exclusively, and every process under them. A build queued for a lock (cargo's
    /// on a build folder another build has) does nothing at all while it waits, and keeps the
    /// file open, as the build that holds it does; so while what it waits behind is active, it's
    /// waiting its turn, not left sitting.
    ///
    /// Cargo 1.98 keeps `.cargo-lock`, `.cargo-build-lock` and `.cargo-artifact-lock` open in a
    /// profile folder, waiting or building, all three read and write. It takes `.cargo-lock`
    /// shared, so builds of one target folder with build folders of their own all hold it and
    /// none waits on another; the other two exclusively (`cargo check` skips the artifact one).
    /// So only a file held exclusively (`held`, which is `held_exclusively`) counts: one process
    /// holds it, and the quiet one that has it open is waiting for it. A lock file is one whose
    /// name says so: every cargo run also keeps `~/.cargo/.global-cache` (a database, locked its
    /// own way) and `.package-cache-mutate` open. `open` is `open_files`, which Windows doesn't
    /// answer: there a build queued for a lock is taken for one left sitting.
    pub fn waits_behind(&self, listed: &[PsLine], open: impl Fn(u32) -> Option<Vec<PathBuf>>, held: impl Fn(&Path) -> bool) -> CommandTree {
        fn program(command: &str) -> Option<&str> {
            program_and_rest(command).map(|(path, _)| program_name(path))
        }
        let locks = |pid: u32| open(pid).unwrap_or_default().into_iter().filter(|f| names_a_lock(f)).collect::<Vec<_>>();
        let mine = |pid: u32| self.cpu.iter().any(|(p, _)| *p == pid);
        let waits: Vec<(&str, PathBuf)> = listed.iter().filter(|p| mine(p.pid)).filter_map(|p| Some((program(&p.command)?, p.pid))).flat_map(|(name, pid)| locks(pid).into_iter().map(move |f| (name, f))).collect();
        if waits.is_empty() {
            return CommandTree::default();
        }
        let ahead: Vec<(u32, u64)> = listed
            .iter()
            .filter(|p| !mine(p.pid))
            .filter_map(|p| Some((p, program(&p.command)?)))
            .filter(|(_, name)| waits.iter().any(|(n, _)| n == name))
            .filter(|(p, name)| locks(p.pid).iter().any(|f| waits.iter().any(|(n, w)| n == name && w == f) && held(f)))
            .filter_map(|(p, _)| Some((p.pid, p.cpu?)))
            .collect();
        under(&cpu_rows(listed), ahead)
    }
}

/// Whether a file's name says it's a lock: `.cargo-lock`, `.cargo-build-lock`, `gradle.lock`.
fn names_a_lock(file: &Path) -> bool {
    file.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("lock"))
}

/// Whether a process holds a lock on `file` exclusively, as cargo holds a build folder's: a
/// shared lock of Codealong's own on it is refused. One that's had is given back at once with
/// `unlock`, not left to closing the descriptor: a concurrent `fork` inherits the open file
/// description until `exec` and would otherwise keep the shared `flock` alive past our return.
/// Only a regular file is asked: opening a named pipe to read waits for something to write to it,
/// and this runs on the engine's thread.
pub fn held_exclusively(file: &Path) -> bool {
    std::fs::metadata(file).is_ok_and(|m| m.is_file()) && std::fs::File::open(file).is_ok_and(|f| probe_exclusive_lock(&f))
}

fn probe_exclusive_lock(file: &std::fs::File) -> bool {
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(_) => false,
    }
}

/// What `ps` listed, as pid, parent, CPU and command line, leaving out a process whose CPU time it
/// didn't give.
fn cpu_rows(listed: &[PsLine]) -> Vec<(u32, u32, u64, &str)> {
    listed.iter().filter_map(|p| Some((p.pid, p.ppid, p.cpu?, p.command.as_str()))).collect()
}

/// `roots` and every process under them, nearest first, with the CPU each has used.
fn under(rows: &[(u32, u32, u64, &str)], mut tree: Vec<(u32, u64)>) -> CommandTree {
    let mut i = 0;
    while i < tree.len() && tree.len() < 512 {
        let parent = tree[i].0;
        tree.extend(rows.iter().filter(|r| r.1 == parent && !tree.iter().any(|(p, _)| *p == r.0)).map(|r| (r.0, r.2)).collect::<Vec<_>>());
        i += 1;
    }
    CommandTree { cpu: tree }
}

/// The command trees of several sessions' processes, from one look at the process table
/// (`Listing`). A process whose CPU time `ps` didn't give isn't in them.
pub fn command_trees(listed: &[PsLine], pids: &[u32], root: fn(&str) -> bool) -> HashMap<u32, CommandTree> {
    let rows = cpu_rows(listed);
    pids.iter().map(|&session| (session, under(&rows, rows.iter().filter(|r| r.1 == session && root(r.3)).map(|r| (r.0, r.2)).collect()))).collect()
}

/// What a process a harness runs a command in is running, by its command line as `ps` gives it:
/// the script of a shell, `/bin/zsh -c <command>` (`-lc` for a login shell; Codex 0.162.1 and
/// `agy` 1.5 on this Mac), or the command line itself, since a shell given one plain command runs
/// it in its own place (`zsh -c 'sleep 8'` is `sleep 8` in the table).
pub fn shell_script(cmdline: &str) -> String {
    let wrapped = cmdline.split_once(' ').and_then(|(program, rest)| {
        let shell = program.rsplit('/').next().is_some_and(|p| matches!(p, "zsh" | "bash" | "sh" | "fish"));
        let script = rest.strip_prefix("-c ").or_else(|| rest.strip_prefix("-lc "))?;
        shell.then_some(script)
    });
    wrapped.unwrap_or(cmdline).to_string()
}

/// How often a harness's reader looks at what the commands sessions left running in the
/// background are doing (`LeftRunning`).
pub const LEFT_RUNNING_EVERY: Duration = Duration::from_secs(60);

/// What the commands sessions left running in the background have been doing, by the process of
/// the session that left them, from looks at the process table a minute apart: when they last
/// started a process or used CPU, or what they wait behind for a lock was. A harness's reader
/// says which sessions have one and since when, and its command trees (`command_trees`, with
/// the harness's word on which of a session's children run its commands); the board takes a
/// command quiet for `board::BACKGROUND_QUIET_MS` for one left sitting there.
#[derive(Default, Clone)]
pub struct LeftRunning {
    watched: HashMap<u32, Watched>,
    looked: Option<Instant>,
}

/// A command a session left running in the background, as last seen.
#[derive(Clone)]
struct Watched {
    /// When its harness says the turn that left it running ended: a new one starts afresh.
    since: i64,
    tree: CommandTree,
    /// What it waited behind at the last look, while its own processes did nothing
    /// (`CommandTree::waits_behind`).
    behind: CommandTree,
    /// When its processes were last seen starting a process or using CPU, or what they wait
    /// behind for a lock was.
    active_at: i64,
}

impl LeftRunning {
    /// Whether it's time for another look (`LEFT_RUNNING_EVERY`), the look counted from now.
    pub fn due(&mut self) -> bool {
        if self.looked.is_some_and(|t| t.elapsed() < LEFT_RUNNING_EVERY) {
            return false;
        }
        self.looked = Some(Instant::now());
        true
    }

    /// Takes a look at the commands of the sessions in `left`, each its process and when its turn
    /// left them running, in the processes `ps` lists at `now`, whose trees under those
    /// processes `trees` finds (`command_trees`). The processes are listed only when there's one.
    /// `quiet_ms` is how long a silent command runs before counting as stalled (`board::BACKGROUND_QUIET_MS`).
    pub fn look(&mut self, ps: &Listing, left: &[(u32, i64)], trees: impl FnOnce(&[PsLine], &[u32]) -> HashMap<u32, CommandTree>, now: i64, quiet_ms: i64) {
        self.watched.retain(|pid, _| left.iter().any(|(p, _)| p == pid));
        if left.is_empty() {
            return;
        }
        // No processes at all is a `ps` that failed or ran out of time: nothing is known.
        let listed = ps.all();
        if listed.is_empty() {
            return;
        }
        let pids: Vec<u32> = left.iter().map(|(p, _)| *p).collect();
        let mut trees = trees(listed, &pids);
        for &(pid, since) in left {
            let Some(tree) = trees.remove(&pid) else { continue };
            match self.watched.get_mut(&pid) {
                Some(w) if w.since == since => {
                    // A build queued for a lock another build holds does nothing until it gets
                    // it: while that one works, this one is waiting its turn.
                    let active = tree.active_since(&w.tree);
                    let behind = if active { CommandTree::default() } else { tree.waits_behind(listed, open_files, held_exclusively) };
                    if active || (!w.behind.cpu.is_empty() && behind.active_since(&w.behind)) {
                        w.active_at = now;
                    }
                    w.tree = tree;
                    w.behind = behind;
                }
                _ => {
                    // Seen for the first time, perhaps long after the turn ended (the app just
                    // started): give it a few looks to show it's doing something.
                    let active_at = since.max(now - quiet_ms + 3 * LEFT_RUNNING_EVERY.as_millis() as i64);
                    self.watched.insert(pid, Watched { since, tree, behind: CommandTree::default(), active_at });
                }
            }
        }
    }

    /// When what the session of process `pid` left running at `since` was last seen doing
    /// something; None when it hasn't been looked at since then.
    pub fn active_at(&self, pid: u32, since: i64) -> Option<i64> {
        self.watched.get(&pid).filter(|w| w.since == since).map(|w| w.active_at)
    }
}

/// `ps`'s `time`: `0:00.88`, `12:34.56` or `1:02:03.45`, in hundredths of a second.
fn cpu_hundredths(t: &str) -> Option<u64> {
    let (whole, frac) = t.split_once('.').unwrap_or((t, "0"));
    let secs = whole.split(':').try_fold(0u64, |acc, part| part.parse::<u64>().ok().map(|n| acc * 60 + n))?;
    let frac: u64 = format!("{:0<2}", frac).get(..2)?.parse().ok()?;
    Some(secs * 100 + frac)
}

/// A process as `ps` lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct PsLine {
    pub pid: u32,
    pub ppid: u32,
    /// Its terminal as `ps` names it (`ttys004`), or `??` for none.
    pub tty: String,
    /// The CPU time it has used, in hundredths of a second, when `ps` gave one that reads.
    pub cpu: Option<u64>,
    /// Its command line: `ps` joins the arguments with spaces.
    pub command: String,
}

/// The processes one look listed, and when.
#[derive(Debug, Default, PartialEq)]
pub struct Listed {
    /// When the look began: a process that started since may not be in it, so what's written after
    /// is no sign that nothing runs it.
    pub at: i64,
    /// None when it failed or ran out of time.
    pub lines: Vec<PsLine>,
}

/// Every process on this Mac, listed once (`list`) and kept. The harnesses' readers each look for
/// their own processes in it, so a tick or parallel scan that asks them all (`harness::Look`)
/// lists them once, even across clones. The engine lists them off its thread, as `ps` takes
/// seconds at a high load, and hands every look the latest it has; one made empty lists them the
/// first time it's asked.
#[derive(Default, Clone)]
pub struct Listing(Arc<OnceLock<Arc<Listed>>>);

impl Listing {
    /// A listing made already.
    pub fn of(listed: Arc<Listed>) -> Listing {
        Listing(Arc::new(OnceLock::from(listed)))
    }

    pub fn all(&self) -> &[PsLine] {
        self.all_with(|| list(Duration::from_secs(3)))
    }

    fn all_with(&self, load: impl FnOnce() -> Listed) -> &[PsLine] {
        &self.0.get_or_init(|| Arc::new(load())).lines
    }

    /// When the processes were listed; none until they are.
    pub fn at(&self) -> Option<i64> {
        self.0.get().map(|l| l.at)
    }

    /// The listing, once it's made.
    pub fn made(&self) -> Option<Arc<Listed>> {
        self.0.get().cloned()
    }
}

/// Every process, with its full command line, and its parent and CPU time for its command trees.
/// Read from the kernel on macOS, whose `ps` can wait minutes for one process
/// (`os::procs::table`), and on Windows, which has no `ps` and no process with a terminal. From
/// one `ps` run on Linux; none when it fails or `timeout` passes.
pub fn list(timeout: Duration) -> Listed {
    let at = now_ms();
    if let Some(rows) = crate::os::procs::table() {
        let lines = rows.into_iter().map(|r| PsLine { pid: r.pid, ppid: r.ppid, tty: r.tty, cpu: r.cpu_ms.map(|ms| ms / 10), command: r.command }).collect();
        return Listed { at, lines };
    }
    let lines = run("/bin/ps", &["-axww", "-o", "pid=,ppid=,tty=,time=,command="], None, timeout).map(|out| ps_lines(&out)).unwrap_or_default();
    Listed { at, lines }
}

/// `ps -o pid=,ppid=,tty=,time=,command=` as processes.
fn ps_lines(out: &str) -> Vec<PsLine> {
    out.lines()
        .filter_map(|line| {
            let mut rest = line.trim_start();
            let mut field = || {
                let (f, r) = rest.split_once(char::is_whitespace)?;
                rest = r.trim_start();
                Some(f)
            };
            let (pid, ppid, tty, time) = (field()?, field()?, field()?, field()?);
            Some(PsLine { pid: pid.parse().ok()?, ppid: ppid.parse().ok()?, tty: tty.to_string(), cpu: cpu_hundredths(time), command: rest.trim().to_string() })
        })
        .collect()
}

/// Runs a program with the user's PATH and returns stdout. Fails on a non-zero exit (with
/// stderr in the message) or when `timeout` passes.
pub fn run(program: &str, args: &[&str], cwd: Option<&Path>, timeout: Duration) -> Result<String> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(answer) = stand_in::run(program, args, None, timeout) {
        return answer;
    }
    run_with_path(program, args, cwd, timeout, user_path(), false)
}

/// `run`, with `unset` left out of the program's environment.
pub fn run_without(program: &str, args: &[&str], cwd: Option<&Path>, unset: &[&str], timeout: Duration) -> Result<String> {
    run_with(program, args, cwd, &[], unset, timeout)
}

/// `run`, with `env` added to the program's environment and `unset` left out of it.
pub fn run_with(program: &str, args: &[&str], cwd: Option<&Path>, env: &[(String, String)], unset: &[&str], timeout: Duration) -> Result<String> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(answer) = stand_in::run(program, args, None, timeout) {
        return answer;
    }
    let mut cmd = command(program, user_path(), cwd).map_err(|e| not_started(program, e))?;
    cmd.args(args);
    for name in unset {
        cmd.env_remove(name);
    }
    for (name, value) in env {
        cmd.env(name, value);
    }
    let o = drive(cmd, program, None, timeout, false)?;
    if o.ok {
        Ok(o.out)
    } else {
        Err(anyhow!("{} {}", program, o.err.trim()))
    }
}

/// `run`, for work nobody is waiting on: the process gets a lower priority (nice 10), so
/// under load it yields to the agents and to the windows.
pub fn run_background(program: &str, args: &[&str], cwd: Option<&Path>, timeout: Duration) -> Result<String> {
    run_with_path(program, args, cwd, timeout, user_path(), true)
}

/// What a program printed, whether or not it succeeded.
#[derive(Debug)]
pub struct Output {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

/// `run`, for a program whose output is worth reading when it fails: `gh api graphql` exits
/// with an error when any part of a query failed, and still prints the parts that didn't.
pub fn run_output(program: &str, args: &[&str], cwd: Option<&Path>, timeout: Duration) -> Result<Output> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(answer) = stand_in::run(program, args, None, timeout) {
        return answer.map(|out| Output { ok: true, out, err: String::new() });
    }
    output_with_path(program, args, cwd, timeout, user_path(), false)
}

fn run_with_path(program: &str, args: &[&str], cwd: Option<&Path>, timeout: Duration, path: &str, background: bool) -> Result<String> {
    let o = output_with_path(program, args, cwd, timeout, path, background)?;
    if o.ok {
        Ok(o.out)
    } else {
        Err(anyhow!("{} {}", program, o.err.trim()))
    }
}

fn output_with_path(program: &str, args: &[&str], cwd: Option<&Path>, timeout: Duration, path: &str, background: bool) -> Result<Output> {
    let mut cmd = command(program, path, cwd).map_err(|e| not_started(program, e))?;
    cmd.args(args).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0");
    drive(cmd, program, None, timeout, background)
}

/// What a bounded command printed (`run_in_bounded`): stdout's prefix (`out`), a rolling stdout
/// suffix (`out_tail`) when stdout exceeded the byte cap so a stdout-only failure still keeps its
/// final diagnostic line, and stderr's suffix (`err`).
#[derive(Debug)]
pub struct BoundedOutput {
    pub ok: bool,
    pub out: String,
    pub out_tail: Option<String>,
    pub err: String,
}

/// Runs a program in `cwd` with `env` added and `input` on stdin, as a repo's hook is run, and
/// returns what it printed whether or not it succeeded. Fails only when it can't start or
/// `timeout` passes.
pub fn run_in(program: &str, args: &[&str], cwd: &Path, env: &[(String, String)], input: &str, timeout: Duration) -> Result<Output> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(answer) = stand_in::run(program, args, Some(input), timeout) {
        return answer.map(|out| Output { ok: true, out, err: String::new() });
    }
    let mut cmd = command(program, user_path(), Some(cwd)).map_err(|e| not_started(program, e))?;
    cmd.args(args);
    for (name, value) in env {
        cmd.env(name, value);
    }
    drive(cmd, program, Some(input.as_bytes()), timeout, false)
}

/// `run_in`, bounding stdout (head, plus a small rolling tail on overflow) and stderr (tail) to
/// `max_bytes` each while draining, and starting the child in its own process group (or Windows
/// Job Object) so a timeout terminates descendants too.
pub fn run_in_bounded(program: &str, args: &[&str], cwd: &Path, env: &[(String, String)], input: &str, timeout: Duration, max_bytes: usize) -> Result<BoundedOutput> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(answer) = stand_in::run(program, args, Some(input), timeout) {
        return answer.map(|out| BoundedOutput { ok: true, out, out_tail: None, err: String::new() });
    }
    let mut cmd = command(program, user_path(), Some(cwd)).map_err(|e| not_started(program, e))?;
    cmd.args(args);
    for (name, value) in env {
        cmd.env(name, value);
    }
    crate::os::procs::own_group(&mut cmd);
    let raw = drive_raw_with(cmd, program, Some(input.as_bytes()), timeout, false, Some(max_bytes), true)?;
    let (out, out_tail) = raw.out.into_head_and_tail_strings();
    let err = raw.err.into_tail_string();
    Ok(BoundedOutput { ok: raw.ok, out, out_tail, err })
}

/// Runs a program with input on stdin (used for AppleScript).
pub fn run_stdin(program: &str, args: &[&str], input: &str, timeout: Duration) -> Result<String> {
    run_stdin_without(program, args, input, &[], timeout)
}

/// As run_stdin, but without inherited credentials or configuration for the child.
pub fn run_stdin_without(program: &str, args: &[&str], input: &str, unset: &[std::ffi::OsString], timeout: Duration) -> Result<String> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(answer) = stand_in::run(program, args, Some(input), timeout) {
        return answer;
    }
    let mut cmd = command(program, user_path(), None).map_err(|e| not_started(program, e))?;
    cmd.args(args);
    for key in unset { cmd.env_remove(key); }
    let o = drive(cmd, program, Some(input.as_bytes()), timeout, false)?;
    if o.ok {
        Ok(o.out)
    } else {
        Err(anyhow!("{}", o.err.trim()))
    }
}

/// How long the output pipes are read after the program exits, for the last of what it wrote
/// to reach them. A program that leaves something running in the background hands it its
/// stdout, which then stays open as long as that runs; what the program itself printed is all
/// in the pipe by the time it exits, so this needn't be long.
const LINGER: Duration = Duration::from_millis(100);

/// Starts `cmd` and sees it through under one deadline: `input` goes in on stdin while stdout
/// and stderr are read, all without blocking, so a program that prints more than a pipe holds
/// before it reads its input, or prints a lot before it exits, never waits on Codealong. The
/// deadline covers the writing, the reading and the exit; once the program has exited its
/// pipes get `LINGER` more, whoever else holds them. A `background` program runs at a lower
/// priority (nice 10), so under load it yields to the agents and to the windows.
fn drive(cmd: Command, program: &str, input: Option<&[u8]>, timeout: Duration, background: bool) -> Result<Output> {
    let raw = drive_raw(cmd, program, input, timeout, background)?;
    Ok(Output { ok: raw.ok, out: String::from_utf8_lossy(&raw.out.into_bytes()).into_owned(), err: String::from_utf8_lossy(&raw.err.into_bytes()).into_owned() })
}

/// What a program wrote, as it wrote it.
struct Raw {
    ok: bool,
    out: crate::os::procs::Buffer,
    err: crate::os::procs::Buffer,
}

/// Runs a program with the user's PATH and returns its stdout as the bytes it wrote, for what
/// isn't necessarily text (a file read from GitHub). Fails as `run` does.
pub fn run_bytes(program: &str, args: &[&str], timeout: Duration) -> Result<Vec<u8>> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(answer) = stand_in::run(program, args, None, timeout) {
        return answer.map(String::into_bytes);
    }
    let mut cmd = command(program, user_path(), None).map_err(|e| not_started(program, e))?;
    cmd.args(args);
    let raw = drive_raw(cmd, program, None, timeout, false)?;
    if raw.ok {
        Ok(raw.out.into_bytes())
    } else {
        Err(anyhow!("{} {}", program, String::from_utf8_lossy(&raw.err.into_bytes()).trim()))
    }
}

/// What a program that didn't start says, which the GitHub view reads for `gh` not being there.
fn not_started(program: &str, e: std::io::Error) -> anyhow::Error {
    anyhow!("couldn't start {program}: {e}")
}

fn drive_raw(cmd: Command, program: &str, input: Option<&[u8]>, timeout: Duration, background: bool) -> Result<Raw> {
    drive_raw_with(cmd, program, input, timeout, background, None, false)
}

fn drive_raw_with(mut cmd: Command, program: &str, input: Option<&[u8]>, timeout: Duration, background: bool, limit: Option<usize>, group: bool) -> Result<Raw> {
    let deadline = Instant::now() + timeout;
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = crate::os::procs::spawn(&mut cmd).map_err(|e| not_started(program, e))?;
    let mut group_handle = if group {
        Some(crate::os::procs::Group::attach(&mut child).map_err(|e| not_started(program, e))?)
    } else {
        None
    };
    if background {
        // Lowered once it's started: lowering it in the child, before its program runs, takes a
        // fork (`command`). The moment between goes to loading the program.
        crate::os::procs::lower_priority(child.id());
    }
    let mut pipes = crate::os::procs::Pipes::new_capped(&mut child, input.unwrap_or_default(), limit);
    let mut exited: Option<(std::process::ExitStatus, Instant)> = None;
    loop {
        pipes.write();
        if exited.is_none() {
            if let Some(status) = child.try_wait()? {
                exited = Some((status, Instant::now()));
                pipes.close_input();
            }
        }
        // Read after the exit is seen, so everything the program wrote is in the pipes by then.
        pipes.read();
        let now = Instant::now();
        match exited {
            Some((status, at)) => {
                if !pipes.open() || now >= (at + LINGER).min(deadline) {
                    let (out, err) = pipes.output();
                    return Ok(Raw { ok: status.success(), out, err });
                }
            }
            None if now >= deadline => {
                if let Some(g) = group_handle.as_mut() {
                    g.kill(&mut child);
                } else {
                    let _ = child.kill();
                }
                // A process stuck in the kernel dies only once the kernel lets it go, minutes later
                // on a Mac that has stalled: it's reaped out of the way, so the timeout holds.
                std::thread::spawn(move || child.wait());
                return Err(anyhow!("{program} timed out after {}s", timeout.as_secs()));
            }
            None => {}
        }
        // Waits for a pipe to be ready, or a few milliseconds for the exit, which no pipe says.
        pipes.wait(deadline.saturating_duration_since(now).min(Duration::from_millis(5)));
    }
}

pub use crate::os::procs::CleanupState;

/// Outcome of retiring or force-terminating one `ChildTree`:
/// - `Verified`: confirmed exited, reaped, and all group/descendant workers verified gone.
/// - `Pending`: still terminating/reaping in the background orphan reaper (`CleanupTracker.pending`),
///   which gates automatic dispatch for its label until the tree exits.
/// - `Unverifiable`: exited or lost leader ownership without full worker verification; logged and
///   returned so the caller can keep that tree's own sessions cautious, without permanently
///   blocking unrelated sessions on the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupOutcome {
    Verified,
    Pending,
    Unverifiable,
}

/// Pending background-reaper state exported when a server upgrades (`exec`) while an orphan
/// `ChildTree` cleanup is still running (`take_pending_orphan_reapers`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrphanCleanup {
    pub label: String,
    pub state: CleanupState,
}

/// Ownership and verified-descendant snapshot of a direct child process captured BEFORE its pipes
/// are closed (e.g. an unreattached or retiring ACP adapter across a server `exec`), delegating
/// capture, signaling, non-reaping group checks, and recovery verification to `os::procs::ProcessTree`.
pub struct ChildTree {
    label: String,
    tree: crate::os::procs::ProcessTree,
    is_child: bool,
    #[cfg(any(test, feature = "in-tests"))]
    hold_reap: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    #[cfg(any(test, feature = "in-tests"))]
    trace: Option<std::sync::Arc<std::sync::Mutex<Vec<String>>>>,
}

impl ChildTree {
    /// Captures child ownership, process-group ownership, and verified live descendants (including
    /// workers in another process group or session) BEFORE the caller closes the child's pipes.
    pub fn snapshot(pid: u32, handed_own_group: bool) -> Self {
        Self::snapshot_with(pid, handed_own_group, &[], false)
    }

    /// As `snapshot`, seeding previously captured escaped descendant identities and incomplete
    /// verification state carried across a server `exec` handover (so escaped workers stay tracked
    /// even if the leader is already a zombie or relinquished as `pid == 0`).
    pub fn snapshot_with(pid: u32, handed_own_group: bool, escaped_procs: &[(u32, u64)], incomplete: bool) -> Self {
        let me = std::process::id();
        let is_child = pid > 1 && crate::os::procs::peek_child(pid) != crate::os::procs::ChildState::NotChild;
        let own_group = is_child && crate::os::procs::group_of(me) != Some(pid) && (handed_own_group || crate::os::procs::group_of(pid) == Some(pid));
        let mut tree = crate::os::procs::ProcessTree::new(pid, own_group);
        tree.seed_escaped(escaped_procs, incomplete);
        if is_child {
            tree.capture_once();
        } else if pid > 0 || !escaped_procs.is_empty() || incomplete {
            // Relinquish numeric leader ownership permanently so retries and handovers never
            // re-check or signal a recycled PID; keep only verified `escaped_procs`.
            tree.drop_leader();
        }
        Self {
            label: String::new(),
            tree,
            is_child,
            #[cfg(any(test, feature = "in-tests"))]
            hold_reap: None,
            #[cfg(any(test, feature = "in-tests"))]
            trace: None,
        }
    }

    /// Tags this `ChildTree` with a caller label (e.g. ACP account name) so pending orphan
    /// cleanups can be exported selectively across consecutive server handovers.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Takes on the watcher a server hand-over passed on with this child (`Lifeline::from_handed`),
    /// so it's told to go once the tree is seen out, and ends the group should this process go
    /// first.
    pub fn with_lifeline(mut self, lifeline: Option<crate::os::procs::Lifeline>) -> Self {
        if let Some(lifeline) = lifeline {
            self.tree.keep_lifeline(lifeline);
        }
        self
    }

    pub fn own_group(&self) -> bool {
        self.tree.own_group()
    }

    pub fn export_state(&self) -> CleanupState {
        self.tree.export_state()
    }

    #[cfg(any(test, feature = "in-tests"))]
    #[doc(hidden)]
    pub fn mark_incomplete(&mut self) {
        self.tree.mark_incomplete();
    }

    #[cfg(any(test, feature = "in-tests"))]
    #[doc(hidden)]
    pub fn with_reap_gate(mut self, hold: std::sync::Arc<std::sync::atomic::AtomicBool>, trace: std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> Self {
        self.hold_reap = Some(hold);
        self.trace = Some(trace);
        self
    }

    /// Polls once during graceful stdin-EOF disposal, refreshing newly spawned live descendants
    /// while the child is still running. Returns `Some(outcome)` once exited and reaped with no
    /// retained escaped workers remaining (logging `Unverifiable` if labeled without keeping the
    /// account blocked), or `None` while still retiring (keeping any tree with retained escaped
    /// workers alive for forced cleanup or orphan-reaper transfer).
    pub fn poll_graceful(&mut self) -> Option<CleanupOutcome> {
        let pid = self.tree.pid();
        let outcome = if pid == 0 {
            self.tree.prune_escaped();
            (!self.tree.has_retained_escaped()).then(|| if self.tree.is_incomplete() { CleanupOutcome::Unverifiable } else { CleanupOutcome::Verified })
        } else if !self.is_child {
            self.tree.drop_leader();
            self.tree.prune_escaped();
            (!self.tree.has_retained_escaped()).then_some(CleanupOutcome::Unverifiable)
        } else {
            self.tree.capture_refresh();
            if self.tree.pid() == 0 {
                self.tree.prune_escaped();
                (!self.tree.has_retained_escaped()).then_some(CleanupOutcome::Unverifiable)
            } else {
                match crate::os::procs::peek_child(pid) {
                    crate::os::procs::ChildState::NotChild => {
                        self.tree.drop_leader();
                        self.tree.prune_escaped();
                        (!self.tree.has_retained_escaped()).then_some(CleanupOutcome::Unverifiable)
                    }
                    crate::os::procs::ChildState::Running => {
                        self.tree.prune_escaped();
                        None
                    }
                    crate::os::procs::ChildState::Exited => {
                        if self.tree.try_reap_tree(|| crate::os::procs::try_reap(pid)) {
                            Some(if self.tree.workers_verified() { CleanupOutcome::Verified } else { CleanupOutcome::Unverifiable })
                        } else {
                            None
                        }
                    }
                }
            }
        };
        if outcome == Some(CleanupOutcome::Unverifiable) {
            log_unverifiable(&self.label, "graceful exit");
        }
        outcome
    }

    /// Waits up to `grace` after the caller closed stdin so an idle child can run EOF cleanup
    /// (`dispose()`) and exit cleanly, then force-terminates any survivors via `terminate`.
    pub fn retire_gracefully(mut self, grace: Duration) -> bool {
        let until = Instant::now() + grace;
        while Instant::now() < until {
            if let Some(outcome) = self.poll_graceful() {
                return outcome == CleanupOutcome::Verified;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        self.tree.capture_refresh();
        self.terminate()
    }

    /// Force-kills the child, its pinned owned process group, and every verified descendant,
    /// keeping the leader un-reaped until PGID `pid` is verified empty. Returns `true` only once
    /// the entire tree is confirmed gone and descendant verification was complete.
    pub fn terminate(self) -> bool {
        self.terminate_within(Duration::from_secs(2))
    }

    pub fn terminate_within(self, timeout: Duration) -> bool {
        Self::terminate_all_within(vec![self], timeout)[0] == CleanupOutcome::Verified
    }

    fn finish_unowned(mut self) -> CleanupOutcome {
        self.tree.drop_leader();
        let _ = self.tree.kill_escaped();
        if self.tree.has_retained_escaped() {
            enqueue_orphan_reaper(self.label, self.tree);
            CleanupOutcome::Pending
        } else {
            log_unverifiable(&self.label, "leader no longer a child");
            CleanupOutcome::Unverifiable
        }
    }

    fn finish_pidless(self) -> CleanupOutcome {
        if self.tree.is_incomplete() {
            log_unverifiable(&self.label, "carried without live processes");
            CleanupOutcome::Unverifiable
        } else {
            CleanupOutcome::Verified
        }
    }

    fn finish_reaped(self, kill_ok: bool) -> CleanupOutcome {
        if self.tree.workers_verified() && kill_ok {
            CleanupOutcome::Verified
        } else {
            log_unverifiable(&self.label, "reaped with unverified workers");
            CleanupOutcome::Unverifiable
        }
    }

    /// Force-kills every `ChildTree` in `trees` up front and polls all of them together against
    /// ONE shared `timeout` deadline so multiple stuck survivors never add serial waits. Any trees
    /// still alive at the deadline (or escaped-only cleanups with retained entries) are enqueued
    /// into the shared orphan reaper as `CleanupOutcome::Pending`; trees that finish without full
    /// verification log and return `CleanupOutcome::Unverifiable` without leaving the account blocked.
    pub fn terminate_all_within(trees: Vec<Self>, timeout: Duration) -> Vec<CleanupOutcome> {
        struct Pending {
            idx: usize,
            ct: ChildTree,
            kill_ok: bool,
        }
        let mut results = vec![CleanupOutcome::Unverifiable; trees.len()];
        let mut pending: Vec<Pending> = Vec::with_capacity(trees.len());
        for (idx, mut ct) in trees.into_iter().enumerate() {
            let pid = ct.tree.pid();
            if pid == 0 && !ct.tree.has_retained_escaped() {
                results[idx] = ct.finish_pidless();
                continue;
            }
            if !ct.is_child || pid == 0 {
                results[idx] = ct.finish_unowned();
                continue;
            }
            ct.tree.capture_refresh();
            if ct.tree.pid() == 0 || crate::os::procs::peek_child(pid) == crate::os::procs::ChildState::NotChild {
                results[idx] = ct.finish_unowned();
                continue;
            }
            let kill_ok = ct.tree.kill_tree(|| crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).is_ok() || !pid_alive(pid) || crate::os::procs::is_zombie(pid));
            #[cfg(any(test, feature = "in-tests"))]
            if let Some(trace) = &ct.trace {
                trace.lock().unwrap_or_else(|e| e.into_inner()).push(format!("signal:{}", ct.label));
            }
            pending.push(Pending { idx, ct, kill_ok });
        }
        if pending.is_empty() {
            return results;
        }
        let until = Instant::now() + timeout;
        loop {
            let mut i = 0;
            while i < pending.len() {
                #[cfg(any(test, feature = "in-tests"))]
                if pending[i].ct.hold_reap.as_ref().is_some_and(|h| h.load(std::sync::atomic::Ordering::SeqCst)) {
                    i += 1;
                    continue;
                }
                let pid = pending[i].ct.tree.pid();
                if crate::os::procs::peek_child(pid) == crate::os::procs::ChildState::NotChild {
                    let p = pending.swap_remove(i);
                    results[p.idx] = p.ct.finish_unowned();
                    continue;
                }
                if pending[i].ct.tree.try_reap_tree(|| crate::os::procs::try_reap(pid)) {
                    let p = pending.swap_remove(i);
                    results[p.idx] = p.ct.finish_reaped(p.kill_ok);
                    continue;
                }
                i += 1;
            }
            if pending.is_empty() || Instant::now() >= until {
                break;
            }
            for p in &mut pending {
                let pid = p.ct.tree.pid();
                let _ = p.ct.tree.kill_tree(|| crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).is_ok() || !pid_alive(pid) || crate::os::procs::is_zombie(pid));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        for p in pending {
            #[cfg(any(test, feature = "in-tests"))]
            if let Some(trace) = &p.ct.trace {
                trace.lock().unwrap_or_else(|e| e.into_inner()).push(format!("timeout:{}", p.ct.label));
            }
            enqueue_orphan_reaper(p.ct.label, p.ct.tree);
            results[p.idx] = CleanupOutcome::Pending;
        }
        results
    }
}

struct CleanupTracker {
    /// Process trees currently being killed/reaped in the background (`CleanupOutcome::Pending`).
    pending: Vec<(String, crate::os::procs::ProcessTree)>,
    #[cfg(any(test, feature = "in-tests"))]
    blocked_for_test: std::collections::HashSet<String>,
}

fn cleanup_tracker() -> &'static std::sync::Mutex<CleanupTracker> {
    static TRACKER: std::sync::OnceLock<std::sync::Mutex<CleanupTracker>> = std::sync::OnceLock::new();
    TRACKER.get_or_init(|| {
        std::sync::Mutex::new(CleanupTracker {
            pending: Vec::new(),
            #[cfg(any(test, feature = "in-tests"))]
            blocked_for_test: std::collections::HashSet::new(),
        })
    })
}

static ON_CLEANUP_SETTLED: std::sync::OnceLock<Box<dyn Fn(&str) + Send + Sync>> = std::sync::OnceLock::new();

/// Registers a callback invoked whenever the last pending background orphan reaper for a label
/// finishes so deferred automatic dispatches for that label can resume.
pub fn set_on_cleanup_settled(cb: impl Fn(&str) + Send + Sync + 'static) {
    let _ = ON_CLEANUP_SETTLED.set(Box::new(cb));
}

fn log_unverifiable(label: &str, why: &str) {
    if !label.is_empty() {
        eprintln!("Cleanup for {label} finished without verifying every worker exited ({why}); not keeping the account blocked.");
    }
}

#[cfg(any(test, feature = "in-tests"))]
#[doc(hidden)]
pub fn set_cleanup_blocked_for_test(label: &str, blocked: bool) {
    if label.is_empty() {
        return;
    }
    let mut t = cleanup_tracker().lock().unwrap_or_else(|e| e.into_inner());
    if blocked {
        t.blocked_for_test.insert(label.to_string());
    } else {
        t.blocked_for_test.remove(label);
    }
}

#[cfg(any(test, feature = "in-tests"))]
fn held_orphan_labels() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static HELD: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    HELD.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

#[cfg(any(test, feature = "in-tests"))]
#[doc(hidden)]
pub fn set_hold_orphan_reaper_for(label: &str, hold: bool) {
    let mut set = held_orphan_labels().lock().unwrap_or_else(|e| e.into_inner());
    if hold {
        set.insert(label.to_string());
    } else {
        set.remove(label);
    }
}

/// Whether any timed-out `ChildTree` cleanup is still pending in the background reaper (used by
/// server handover so consecutive upgrades do not treat the server as idle and drop cleanup
/// ownership).
pub fn has_pending_orphan_reapers() -> bool {
    !cleanup_tracker().lock().unwrap_or_else(|e| e.into_inner()).pending.is_empty()
}

/// Whether a timed-out `ChildTree` cleanup for `label` (e.g. an ACP account) is still pending in
/// the background orphan reaper.
pub fn has_pending_orphan_for(label: &str) -> bool {
    cleanup_tracker().lock().unwrap_or_else(|e| e.into_inner()).pending.iter().any(|(l, _)| l == label)
}

/// Whether automatic idle dispatch for `label` is currently gated by a pending `ChildTree`
/// cleanup for `label`.
pub fn is_cleanup_blocked(label: &str) -> bool {
    let t = cleanup_tracker().lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(any(test, feature = "in-tests"))]
    if t.blocked_for_test.contains(label) {
        return true;
    }
    t.pending.iter().any(|(l, _)| l == label)
}

/// Drains pending background `ChildTree` cleanups matching `pick(label)` atomically so a server
/// `exec` handover carries each pending tree's live PID/group/escaped state to the replacement.
pub fn take_pending_orphan_reapers(pick: impl Fn(&str) -> bool) -> Vec<OrphanCleanup> {
    let mut t = cleanup_tracker().lock().unwrap_or_else(|e| e.into_inner());
    let mut taken = Vec::new();
    let mut i = 0;
    while i < t.pending.len() {
        if pick(&t.pending[i].0) {
            let (label, tree) = t.pending.swap_remove(i);
            let state = tree.export_state();
            taken.push(OrphanCleanup { label, state });
        } else {
            i += 1;
        }
    }
    taken
}

/// Keeps timed-out `ChildTree`s in a shared retryable reaper queue so spawning at most one thread
/// covers all lingering children, triggers `ON_CLEANUP_SETTLED` once no pending trees remain for
/// the label (logging when verification was incomplete without keeping the account blocked), and
/// retains ownership for retry on a transient thread-spawn failure.
fn enqueue_orphan_reaper(label: String, tree: crate::os::procs::ProcessTree) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !label.is_empty() {
        let state = tree.export_state();
        eprintln!(
            "Cleanup for {label} is still pending (pid {}, {} escaped worker(s)); pausing automatic dispatch until it exits.",
            state.pid,
            state.escaped_procs.len()
        );
    }
    let tracker = cleanup_tracker();
    tracker.lock().unwrap_or_else(|e| e.into_inner()).pending.push((label, tree));
    if RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if std::thread::Builder::new()
        .name("child-tree-reaper".into())
        .spawn(move || loop {
            let (empty, unverifiable, settled) = {
                let mut t = tracker.lock().unwrap_or_else(|e| e.into_inner());
                let mut unverifiable = Vec::new();
                let mut settled = Vec::new();
                let mut i = 0;
                while i < t.pending.len() {
                    #[cfg(any(test, feature = "in-tests"))]
                    if held_orphan_labels().lock().unwrap_or_else(|e| e.into_inner()).contains(&t.pending[i].0) {
                        i += 1;
                        continue;
                    }
                    let pid = t.pending[i].1.pid();
                    let _ = t.pending[i].1.kill_tree(|| crate::os::procs::signal(pid, crate::os::procs::Signal::Kill).is_ok());
                    if t.pending[i].1.try_reap_tree(|| crate::os::procs::try_reap(pid)) {
                        let (label, tree) = t.pending.swap_remove(i);
                        if !label.is_empty() {
                            if !tree.workers_verified() {
                                unverifiable.push(label.clone());
                            }
                            if !settled.contains(&label) {
                                settled.push(label);
                            }
                        }
                    } else {
                        i += 1;
                    }
                }
                (t.pending.is_empty(), unverifiable, settled)
            };
            for label in unverifiable {
                log_unverifiable(&label, "orphan reaper");
            }
            for label in settled {
                if !is_cleanup_blocked(&label) {
                    eprintln!("Cleanup for {label} finished; resuming automatic dispatch.");
                    if let Some(cb) = ON_CLEANUP_SETTLED.get() {
                        cb(&label);
                    }
                }
            }
            if empty {
                RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
                if tracker.lock().unwrap_or_else(|e| e.into_inner()).pending.is_empty() || RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                continue;
            }
            std::thread::sleep(Duration::from_millis(50));
        })
        .is_err()
    {
        RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Drains whatever bytes are currently buffered in a nonblocking pipe without blocking, returning
/// `true` while the pipe may still produce more data (`false` on EOF or error).
pub fn drain_nonblocking(pipe: &mut std::fs::File) -> bool {
    use std::io::Read;
    let mut buf = [0u8; 4096];
    for _ in 0..64 {
        match pipe.read(&mut buf) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
            Err(_) => return false,
        }
    }
    true
}

/// Makes reads and writes on a pipe answer at once, with `WouldBlock` where they'd wait, where
/// the OS can (os/procs).
pub use crate::os::procs::nonblocking;

/// A test's stand-in for the programs `run` and `run_stdin` start: while one is set on a thread,
/// a program run there is handed to it (its arguments, what goes in on stdin, how long it would
/// get) and its answer is what comes back, with nothing started. launch.rs's tests see what the
/// terminal apps would be sent this way (`launch/stage.rs`).
#[cfg(any(test, feature = "in-tests"))]
pub mod stand_in {
    use std::cell::RefCell;
    use std::time::Duration;

    use anyhow::Result;

    pub type Runner = Box<dyn FnMut(&str, &[&str], Option<&str>, Duration) -> Result<String>>;

    thread_local! {
        static RUNNER: RefCell<Option<Runner>> = const { RefCell::new(None) };
    }

    pub fn set(runner: Option<Runner>) {
        RUNNER.with(|r| *r.borrow_mut() = runner);
    }

    pub(super) fn run(program: &str, args: &[&str], input: Option<&str>, timeout: Duration) -> Option<Result<String>> {
        RUNNER.with(|r| r.borrow_mut().as_mut().map(|run| run(program, args, input, timeout)))
    }
}

#[cfg(test)]
mod tests {
    /// What the OS says a process runs is the same file `this_binary` names for it, which is how
    /// the server knows a view is this build's app (views.rs `seen_as_app`).
    #[test]
    fn the_os_says_a_process_runs_the_file_it_names_for_itself() {
        assert_eq!(crate::os::procs::exe_of(std::process::id()), super::this_binary());
        assert!(super::this_binary().is_some());
        assert_eq!(crate::os::procs::exe_of(u32::MAX - 1), None, "no such process");
    }

    /// macOS's `ps` waits for any process in the middle of becoming another program, minutes on a
    /// busy Mac, and the board had no processes to go by meanwhile (2026-12-25): the listing
    /// doesn't run it there.
    #[test]
    fn the_processes_are_listed_without_ps_where_the_os_has_a_table() {
        if !crate::os::is_macos() && !crate::os::is_windows() {
            return;
        }
        super::stand_in::set(Some(Box::new(|program, _, _, _| Err(anyhow::anyhow!("{program} never came back")))));
        let listed = super::list(std::time::Duration::from_secs(1));
        super::stand_in::set(None);
        assert!(listed.lines.iter().any(|l| l.pid == std::process::id()), "{} listed", listed.lines.len());
    }

    #[test]
    fn reads_what_ps_lists_as_processes() {
        use super::{ps_lines, PsLine};
        let out = "  501   400 ttys004    0:01.50 /opt/homebrew/bin/codex resume 01a0e375 \n88123     1 ??       1:02:03.45 /Applications/Antigravity.app/Contents/Resources/bin/language_server --csrf x\n  700     1 ??       12-01:02:03 long  spaced   args\nnot a process\n";
        assert_eq!(
            ps_lines(out),
            vec![
                PsLine { pid: 501, ppid: 400, tty: "ttys004".into(), cpu: Some(150), command: "/opt/homebrew/bin/codex resume 01a0e375".into() },
                PsLine { pid: 88123, ppid: 1, tty: "??".into(), cpu: Some(372345), command: "/Applications/Antigravity.app/Contents/Resources/bin/language_server --csrf x".into() },
                // A time that doesn't read leaves the process listed, without its CPU.
                PsLine { pid: 700, ppid: 1, tty: "??".into(), cpu: None, command: "long  spaced   args".into() },
            ]
        );
    }

    #[test]
    fn a_command_tree_is_active_when_it_starts_processes_or_uses_cpu() {
        let tree = |cpu: &[(u32, u64)]| super::CommandTree { cpu: cpu.to_vec() };
        let before = tree(&[(300, 1), (301, 88)]);
        assert!(!tree(&[(300, 1), (301, 90)]).active_since(&before));
        assert!(!tree(&[(300, 1)]).active_since(&before));
        assert!(tree(&[(300, 1), (301, 98)]).active_since(&before));
        assert!(tree(&[(300, 1), (301, 88), (310, 0)]).active_since(&before));
    }

    #[test]
    fn reads_the_command_a_shell_runs() {
        use super::shell_script;
        assert_eq!(shell_script("/bin/zsh -c codealong session transcript claude:x --full"), "codealong session transcript claude:x --full");
        assert_eq!(shell_script("/bin/zsh -lc npm run dev"), "npm run dev");
        // A plain command its shell ran in its own place.
        assert_eq!(shell_script("sleep 8"), "sleep 8");
        assert_eq!(shell_script("node server.mjs -c x"), "node server.mjs -c x");
    }

    #[test]
    fn a_command_left_running_is_active_while_its_processes_do_something() {
        use super::{command_trees, LeftRunning, Listed, Listing, PsLine, LEFT_RUNNING_EVERY};
        const MIN: i64 = 60_000;
        const QUIET_MS: i64 = 5 * MIN;
        let now = 1_800_000_000_000;
        // Past any pid a system gives, so nothing here is asked what files it has open.
        let (agy, shell, node) = (4_200_041, 4_200_042, 4_200_043);
        let row = |pid: u32, ppid: u32, cpu: u64, command: &str| PsLine { pid, ppid, tty: "??".into(), cpu: Some(cpu), command: command.into() };
        let ps = |lines: Vec<PsLine>| Listing::of(std::sync::Arc::new(Listed { at: now, lines }));
        let running = |cpu: u64| vec![row(agy, 1, 500, "agy -i"), row(shell, agy, 2, "zsh -c npm test"), row(node, shell, cpu, "node vitest")];
        let trees = |listed: &[PsLine], pids: &[u32]| command_trees(listed, pids, |c| c.starts_with("zsh -c "));
        let ended = now - 30 * MIN;
        let mut left = LeftRunning::default();
        // Seen first long after its turn ended: it has a few looks to show it does something.
        let grace = now - QUIET_MS + 3 * LEFT_RUNNING_EVERY.as_millis() as i64;
        left.look(&ps(running(5)), &[(agy, ended)], trees, now, QUIET_MS);
        assert_eq!(left.active_at(agy, ended), Some(grace));
        assert_eq!((left.active_at(agy, ended + 1), left.active_at(shell, ended)), (None, None), "another turn's, another session's");
        // Using no CPU since the last look isn't doing something; using some is.
        left.look(&ps(running(5)), &[(agy, ended)], trees, now + MIN, QUIET_MS);
        assert_eq!(left.active_at(agy, ended), Some(grace));
        left.look(&ps(running(50)), &[(agy, ended)], trees, now + 2 * MIN, QUIET_MS);
        assert_eq!(left.active_at(agy, ended), Some(now + 2 * MIN));
        // A later turn that leaves a command running starts afresh, from when it ended.
        let next = now + 3 * MIN;
        left.look(&ps(running(50)), &[(agy, next)], trees, now + 4 * MIN, QUIET_MS);
        assert_eq!((left.active_at(agy, ended), left.active_at(agy, next)), (None, Some(next)));
        // A listing with nothing in it is a `ps` that failed, which says nothing; a session that
        // no longer leaves one running is forgotten.
        left.look(&ps(Vec::new()), &[(agy, next)], trees, now + 30 * MIN, QUIET_MS);
        assert_eq!(left.active_at(agy, next), Some(next));
        left.look(&ps(running(50)), &[], trees, now + 31 * MIN, QUIET_MS);
        assert_eq!(left.active_at(agy, next), None);
    }

    /// A build queued for a lock waits behind the build that holds it: the same program, the same
    /// lock file, held exclusively, and what that one runs. Not behind one with a build folder of
    /// its own that shares only the target folder's shared lock with it, nor one of another target
    /// folder, which shares only cargo's cache files, nor another program that has its lock open.
    #[test]
    fn a_quiet_command_waits_behind_a_build_holding_its_lock() {
        use std::path::{Path, PathBuf};
        let row = |pid: u32, ppid: u32, cpu: u64, command: &str| super::PsLine { pid, ppid, tty: "??".into(), cpu: Some(cpu), command: command.into() };
        let listed = [
            row(100, 1, 500, "claude"),
            row(300, 100, 1, "/bin/zsh -c eval 'scripts/checks.sh' < /dev/null"),
            row(301, 300, 1, "bash scripts/checks.sh"),
            row(302, 301, 62, "/home/me/.rustup/toolchains/stable/bin/cargo build --quiet --bin northwind"),
            row(500, 40, 102, "/home/me/.rustup/toolchains/stable/bin/cargo test --lib"),
            row(501, 500, 15000, "/home/me/.rustup/toolchains/stable/bin/rustc --crate-name northwind"),
            row(600, 41, 50, "/home/me/.rustup/toolchains/stable/bin/cargo build --release"),
            row(700, 42, 3, "vim .cargo-build-lock"),
            row(800, 43, 9000, "/home/me/.rustup/toolchains/stable/bin/cargo check"),
        ];
        let open = |pid: u32| -> Option<Vec<PathBuf>> {
            let cache = "/home/me/.cargo/.global-cache";
            let files: &[&str] = match pid {
                302 | 500 => &["/dev/null", cache, "/work/target/debug/.cargo-lock", "/work/target/debug/.cargo-build-lock"],
                600 => &["/dev/null", cache, "/work/target/release/.cargo-lock", "/work/target/release/.cargo-build-lock"],
                700 => &["/work/target/debug/.cargo-build-lock"],
                800 => &["/dev/null", cache, "/work/target/debug/.cargo-lock", "/work/atlas-build/debug/.cargo-build-lock"],
                _ => &["/dev/null"],
            };
            Some(files.iter().map(PathBuf::from).collect())
        };
        let held = |f: &Path| f.file_name().is_some_and(|n| n == ".cargo-build-lock");
        let tree = &super::command_trees(&listed, &[100], |c| c.contains("eval '"))[&100];
        assert_eq!(tree.cpu, vec![(300, 1), (301, 1), (302, 62)]);
        assert_eq!(tree.waits_behind(&listed, open, held).cpu, vec![(500, 102), (501, 15000)]);
        // Builds that share only locks taken shared don't wait on each other.
        assert!(tree.waits_behind(&listed, open, |_| false).cpu.is_empty());
        // One with no lock open waits behind nothing.
        let quiet = super::CommandTree { cpu: vec![(301, 1)] };
        assert!(quiet.waits_behind(&listed, open, held).cpu.is_empty());
    }

    /// A lock file is held exclusively while another open of it has the exclusive lock, not while
    /// it's held shared or not at all; and asking leaves it as it was, even if a concurrent `fork`
    /// duplicates the probe's open file description before `exec`.
    #[test]
    fn a_lock_held_exclusively_is_told_from_a_shared_one() {
        let dir = std::env::temp_dir().join(format!("codealong-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".cargo-build-lock");
        let file = std::fs::File::create(&path).unwrap();
        assert!(!super::held_exclusively(&path));
        file.lock().unwrap();
        assert!(super::held_exclusively(&path));
        assert!(super::held_exclusively(&path), "asking doesn't take it");
        file.unlock().unwrap();
        file.lock_shared().unwrap();
        assert!(!super::held_exclusively(&path));
        file.unlock().unwrap();
        // Codealong's own shared lock went with its look: the file can be had exclusively again.
        assert!(file.try_lock().is_ok());
        file.unlock().unwrap();
        // A duplicate of the probe's open file description (as a concurrent `fork` inherits until
        // `exec`) keeps it open past dropping `probe`; only an explicit unlock releases the lock.
        let probe = std::fs::File::open(&path).unwrap();
        let inherited = probe.try_clone().unwrap();
        assert!(!super::probe_exclusive_lock(&probe));
        drop(probe);
        assert!(file.try_lock().is_ok(), "shared lock must be unlocked even while a cloned fd lives");
        file.unlock().unwrap();
        drop(inherited);
        assert!(!super::held_exclusively(&dir.join("no-such.lock")));
        drop(file);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A named pipe called like a lock isn't one, and asking of it doesn't wait for a writer.
    #[test]
    #[cfg(unix)]
    fn a_named_pipe_called_a_lock_is_answered_at_once() {
        let dir = std::env::temp_dir().join(format!("codealong-fifo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pipe = dir.join("atlas-build.lock");
        assert!(Command::new(crate::procs::posix_tool("mkfifo")).arg(&pipe).status().unwrap().success());
        let (tx, rx) = std::sync::mpsc::channel();
        let asked = pipe.clone();
        std::thread::spawn(move || tx.send(super::held_exclusively(&asked)));
        let answer = rx.recv_timeout(Duration::from_secs(5));
        if answer.is_err() {
            // Let the asking thread go before failing: it waits for a writer.
            let _ = std::fs::OpenOptions::new().write(true).open(&pipe);
        }
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(answer, Ok(false));
    }

    /// A tree is the process and everything under it, with the CPU they've used; it's at rest
    /// while nothing starts or ends and next to no CPU is used.
    #[test]
    fn a_process_tree_lists_what_runs_under_it_and_counts_its_cpu() {
        let mut child = crate::os::procs::spawn(std::process::Command::new(crate::procs::posix_tool("sleep")).arg("30.25")).unwrap();
        let me = std::process::id();
        // On Windows, once the snapshot of its processes has the child.
        let listed = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut t = super::tree(me).expect("this test's own process");
        while !t.pids.contains(&child.id()) && std::time::Instant::now() < listed {
            std::thread::sleep(std::time::Duration::from_millis(20));
            t = super::tree(me).unwrap();
        }
        assert_eq!(t.pids[0], me);
        assert!(t.pids.contains(&child.id()), "{t:?} lists {}", child.id());
        // On Linux `/proc/<pid>/stat` ticks in 10 ms jiffies, so a fast standalone test binary can
        // reach here with 0 recorded CPU until it does a brief burst of work.
        let mut n: u64 = 0;
        let warm_until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while t.cpu_ns == 0 && std::time::Instant::now() < warm_until {
            for _ in 0..1_000_000 {
                n = std::hint::black_box(n.wrapping_add(1));
            }
            t = super::tree(me).unwrap();
        }
        assert!(t.cpu_ns > 0, "a test that has run has used CPU");
        // At work until the count shows a twentieth of a second of it, however long this machine
        // takes to give the test that much of a core: by the clock, a tenth of a second at work
        // was 15 ms of CPU on a Mac at a load of 900 (2026-11-19), and the test failed there
        // every time, alone too.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut after = super::tree(me).unwrap();
        while after.cpu_ns < t.cpu_ns + 50_000_000 && std::time::Instant::now() < until {
            for _ in 0..1_000_000 {
                n = std::hint::black_box(n.wrapping_add(1));
            }
            after = super::tree(me).unwrap();
        }
        assert!(after.cpu_ns >= t.cpu_ns + 50_000_000, "work counts as CPU used: {} then {}", t.cpu_ns, after.cpu_ns);
        assert!(!after.rested_since(&t));
        let _ = child.kill();
        let _ = child.wait();
        // Windows' list of processes is a snapshot up to a quarter of a second old.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while super::tree(me).unwrap().pids.contains(&child.id()) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!super::tree(me).unwrap().pids.contains(&child.id()), "an ended process leaves it");
        assert!(super::Tree { pids: vec![1, 2], cpu_ns: 5_000_000 }.rested_since(&super::Tree { pids: vec![1, 2], cpu_ns: 0 }));
        assert!(!super::Tree { pids: vec![1], cpu_ns: 0 }.rested_since(&super::Tree { pids: vec![1, 2], cpu_ns: 0 }));
    }

    use super::*;

    /// The kernel shows no one but root the environment of Apple's own programs (`/bin/sleep`
    /// gave the arguments alone; `ps` is setuid root), so the process read is this test run again,
    /// waiting to be read.
    #[test]
    fn reads_a_running_process_environment_as_it_was_started() {
        const NAME: &str = "procs::tests::reads_a_running_process_environment_as_it_was_started";
        if std::env::var_os("CODEALONG_TEST_VAR").is_some() {
            std::thread::sleep(Duration::from_secs(10));
            return;
        }
        let mut child = crate::os::procs::spawn(Command::new(std::env::current_exe().unwrap()).args([NAME, "--exact"]).env("CODEALONG_TEST_VAR", "from the parent").stdout(Stdio::null()).stderr(Stdio::null())).expect("this test");
        // Linux lets `spawn` return a moment before the kernel has said where the new program's
        // environment is, and reads none, or the starter's, meanwhile.
        let started = Instant::now();
        let mut env = environment(child.id());
        while env.as_ref().is_some_and(|e| !e.contains_key("CODEALONG_TEST_VAR")) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
            env = environment(child.id());
        }
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(env.unwrap().get("CODEALONG_TEST_VAR").map(String::as_str), Some("from the parent"));
    }

    /// A process made the leader of a new session on a terminal of its own is that terminal's
    /// foreground group, as a shell in a tab is at its prompt.
    #[test]
    #[cfg(unix)]
    fn reads_the_foreground_group_of_a_process_terminal() {
        use std::os::unix::process::CommandExt;
        let (mut master, mut slave) = (0, 0);
        // SAFETY: openpty fills the two descriptors; the name, settings and size may be null.
        let opened = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
        assert_eq!(opened, 0, "a pseudo-terminal");
        let mut cmd = Command::new(crate::procs::posix_tool("sleep"));
        cmd.arg("10").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            cmd.pre_exec(move || {
                libc::setsid();
                libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let mut child = crate::os::procs::spawn(&mut cmd).expect("sleep");
        let started = Instant::now();
        let mut group = None;
        while started.elapsed() < Duration::from_secs(5) && group != Some(child.id()) {
            group = foreground_group(child.id());
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        // SAFETY: closing the descriptors openpty gave.
        unsafe {
            libc::close(master);
            libc::close(slave);
        }
        assert_eq!(group, Some(child.id()));
        assert_eq!(foreground_group(u32::MAX - 1), None, "no such process");
    }

    #[test]
    fn own_process_is_alive_and_has_a_start_time() {
        let pid = std::process::id();
        assert!(pid_alive(pid));
        let start = proc_start_ms(pid).expect("start time");
        assert!(start > 1_700_000_000_000);
        assert!(!pid_alive(0));
    }

    #[test]
    fn listeners_are_found() {
        let v4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let v6 = std::net::TcpListener::bind("[::1]:0").unwrap();
        let any = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let found = listeners();
        let mine = |port: u16| found.iter().find(|l| l.pid == std::process::id() && l.port == port).cloned();
        let l = mine(v4.local_addr().unwrap().port()).expect("the IPv4 port");
        assert_eq!(l.addr, std::net::IpAddr::from([127, 0, 0, 1]));
        assert_eq!(l.cwd, std::env::current_dir().unwrap());
        assert!(!l.name.is_empty());
        assert!(l.started_ms > 1_700_000_000_000);
        assert_eq!(mine(v6.local_addr().unwrap().port()).expect("the IPv6 port").addr, std::net::IpAddr::from(std::net::Ipv6Addr::LOCALHOST));
        // Every address is reached through loopback.
        assert_eq!(mine(any.local_addr().unwrap().port()).expect("the port on every address").addr, std::net::IpAddr::from([127, 0, 0, 1]));
    }

    #[test]
    #[cfg(unix)]
    fn open_files_are_found() {
        let dir = std::env::temp_dir().join(format!("codealong-open-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rollout-test.jsonl");
        let held = std::fs::File::create(&path).unwrap();
        // The kernel names a file by its real path: /private/var/folders/… for $TMPDIR.
        let real = dunce::canonicalize(&path).unwrap();
        assert!(open_files(std::process::id()).unwrap().contains(&real));
        drop(held);
        assert!(!open_files(std::process::id()).unwrap().contains(&real));
        let _ = std::fs::remove_dir_all(&dir);
        // Launchd's files aren't yours to read.
        assert_eq!(open_files(1), None);
    }

    /// A `cat` reading a pipe and writing another holds those two and /dev/null for its errors.
    #[test]
    #[cfg(unix)]
    fn a_processes_descriptors_are_counted_by_kind() {
        let mut cat = crate::os::procs::spawn(std::process::Command::new(crate::procs::posix_tool("cat")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())).unwrap();
        let kinds = open_kinds(cat.id());
        let _ = cat.kill();
        let _ = cat.wait();
        let kinds = kinds.unwrap();
        assert!(kinds.pipes >= 2 && kinds.files >= 1, "{kinds:?}");
        assert_eq!(open_kinds(1), None);
    }

    #[test]
    fn runs_commands_with_timeouts() {
        assert_eq!(run(&crate::procs::posix_tool("echo"), &["hi"], None, Duration::from_secs(2)).unwrap(), "hi\n");
        assert!(run(&crate::procs::posix_tool("sleep"), &["3"], None, Duration::from_millis(200)).is_err());
        assert!(run("/usr/bin/false", &[], None, Duration::from_secs(2)).is_err());
    }

    thread_local! {
        static FORKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// How many times this thread forks while `f` runs. `pthread_atfork`'s first handler runs in
    /// the thread that forks, before it does, so other tests' forks aren't counted.
    #[cfg(unix)]
    fn forks_in(f: impl FnOnce()) -> u32 {
        static COUNTING: std::sync::Once = std::sync::Once::new();
        extern "C" fn forking() {
            FORKS.with(|n| n.set(n.get() + 1));
        }
        // SAFETY: registers a handler that only counts, once for the test run.
        COUNTING.call_once(|| unsafe {
            libc::pthread_atfork(Some(forking as unsafe extern "C" fn()), None, None);
        });
        let before = FORKS.with(|n| n.get());
        f();
        FORKS.with(|n| n.get()) - before
    }

    #[test]
    #[cfg(unix)]
    fn starts_programs_without_forking() {
        let forks = forks_in(|| {
            // Named without a folder, found in the user's PATH, and still called by its name.
            assert_eq!(run("sh", &["-c", "echo $0"], None, Duration::from_secs(5)).unwrap(), "sh\n");
            assert_eq!(run_in("sh", &["-c", "echo $0 $X; cat"], Path::new("/"), &[("X".into(), "x".into())], "typed", Duration::from_secs(5)).unwrap().out, "sh x\ntyped");
            // In the background, at the lower priority it's given once it has started.
            assert_eq!(run_background("sh", &["-c", "sleep 0.3; ps -o nice= -p $$"], None, Duration::from_secs(5)).unwrap().trim(), "10");
            // A program that isn't there fails to start as before, which the GitHub view reads.
            let e = run("codealong-no-such-program", &[], None, Duration::from_secs(5)).unwrap_err().to_string();
            assert!(e.starts_with("couldn't start codealong-no-such-program: No such file or directory"), "{e}");
        });
        assert_eq!(forks, 0);
        // As a command that does fork is counted.
        let forked = forks_in(|| {
            use std::os::unix::process::CommandExt;
            let mut cmd = Command::new("/usr/bin/true");
            // SAFETY: nothing runs between the fork and the exec.
            unsafe {
                cmd.pre_exec(|| Ok(()));
            }
            assert!(cmd.status().unwrap().success());
        });
        assert_eq!(forked, 1);
    }

    #[test]
    #[cfg(unix)]
    fn finds_a_program_where_exec_would() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("codealong-found-in-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tool = |folder: &str, text: &str, mode: u32| {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            std::fs::write(dir.join(folder).join("tool"), text).unwrap();
            std::fs::set_permissions(dir.join(folder).join("tool"), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        tool("plain", "#!/bin/sh\necho plain\n", 0o644);
        std::fs::create_dir_all(dir.join("folder/tool")).unwrap();
        // Others may run it, but not its owner, who runs Codealong.
        tool("others", "#!/bin/sh\necho others\n", 0o055);
        tool("stale", "#!/nowhere/python3\nprint('stale')\n", 0o755);
        // The kernel takes the carriage return for a part of the interpreter's name.
        tool("crlf", "#!/bin/sh\r\necho crlf\n", 0o755);
        tool("bare", "/bin/ps -o command= -p $$\n", 0o755);
        tool("named", "#!sh\necho named\n", 0o755);
        tool("here/bin", "#!/bin/sh\necho here\n", 0o755);
        let at = |folder: &str| dir.join(folder).join("tool");
        let path = |folders: &[&str]| folders.iter().map(|f| if f.starts_with("/") || f.is_empty() { f.to_string() } else { dir.join(f).display().to_string() }).collect::<Vec<_>>().join(":");
        let tool = OsStr::new("tool");
        // A file it may not run, a folder, and a script whose interpreter is gone are passed over.
        let passed = path(&["/nowhere", "plain", "folder", "others", "stale", "crlf"]);
        assert_eq!(found_in(tool, &format!("{passed}:{}", path(&["here/bin"])), &dir), Some(Found::Runs(at("here/bin"))));
        // A relative folder is the folder it runs in's, as is the empty one.
        assert_eq!(found_in(tool, &format!("{passed}:bin"), &dir.join("here")), Some(Found::Runs(at("here/bin"))));
        assert_eq!(found_in(tool, &format!("{passed}::bin"), &dir.join("here/bin")), Some(Found::Runs(at("here/bin"))));
        // A file without a `#!` is the shell's to run.
        assert_eq!(found_in(tool, &format!("{passed}:{}", path(&["bare"])), &dir), Some(Found::Script(at("bare"))));
        assert_eq!(found_in(tool, &passed, &dir), None);
        // An interpreter named without a folder is the one where it runs.
        assert_eq!(found_in(tool, &path(&["named"]), Path::new("/bin")), Some(Found::Runs(at("named"))));
        assert_eq!(found_in(tool, &path(&["named"]), &dir), None);
        // And each starts as it was found, without a fork.
        let ran = |path: &str, cwd: &Path| command("tool", path, Some(cwd)).map(|mut c| String::from_utf8(c.output().unwrap().stdout).unwrap());
        let forks = forks_in(|| {
            assert_eq!(ran(&format!("{passed}:bin"), &dir.join("here")).unwrap(), "here\n");
            // A folder to run in given from Codealong's own.
            let up = "../".repeat(std::env::current_dir().unwrap().components().count() - 1);
            let relative = format!("{up}{}", dir.join("here").display().to_string().trim_start_matches('/'));
            assert_eq!(ran(&format!("{passed}:bin"), Path::new(&relative)).unwrap(), "here\n");
            // The shell, under the name macOS's `exec` gives it.
            let shell = if crate::os::current() == crate::os::Os::MacOs { "tool" } else { "/bin/sh" };
            assert_eq!(ran(&format!("{passed}:{}", path(&["bare"])), &dir).unwrap(), format!("{shell} {}\n", at("bare").display()));
            let e = ran(&passed, &dir).unwrap_err();
            assert_eq!((e.kind(), e.raw_os_error()), (std::io::ErrorKind::NotFound, Some(libc::ENOENT)));
        });
        assert_eq!(forks, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stdin_child_does_not_inherit_removed_variables() {
        let sh = posix_tool("sh");
        let args = ["-c", "if test -n \"$CARGO_MANIFEST_DIR\"; then echo inherited; else echo cleared; fi"];
        let timeout = Duration::from_secs(10);
        assert_eq!(run_stdin(&sh, &args, "", timeout).unwrap().trim(), "inherited");
        assert_eq!(run_stdin_without(&sh, &args, "", &["CARGO_MANIFEST_DIR".into()], timeout).unwrap().trim(), "cleared");
    }

    #[test]
    fn output_and_input_bigger_than_a_pipe_go_through_at_once() {
        // The shell prints 200 KB before it reads a byte of its 200 KB of input: neither fits
        // in a pipe, so the input has to go in while the output is read.
        let input = "x".repeat(200_000);
        let out = run_stdin(&crate::procs::posix_tool("sh"), &["-c", "head -c 200000 /dev/zero | tr '\\0' a; wc -c"], &input, Duration::from_secs(10)).unwrap();
        assert_eq!(out.len() - out.trim_start_matches('a').len(), 200_000);
        assert_eq!(out.trim_start_matches('a').trim(), "200000");
    }

    #[test]
    fn input_nobody_reads_is_cut_off_by_the_deadline() {
        let started = Instant::now();
        let e = run_stdin(&crate::procs::posix_tool("sleep"), &["10"], &"x".repeat(1 << 20), Duration::from_millis(300)).unwrap_err();
        assert!(e.to_string().contains("timed out"), "{e}");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[test]
    fn something_left_running_with_the_output_doesnt_hold_the_answer() {
        // The background sleep keeps the shell's stdout and stderr open after the shell exits.
        let started = Instant::now();
        assert_eq!(run(&crate::procs::posix_tool("sh"), &["-c", "echo hi; sleep 10 &"], None, Duration::from_secs(8)).unwrap(), "hi\n");
        assert_eq!(run_stdin(&crate::procs::posix_tool("sh"), &["-c", "cat; sleep 10 &"], "typed", Duration::from_secs(8)).unwrap(), "typed");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[test]
    fn parses_child_pid_and_command_lines() {
        let out = "  4571 /bin/zsh -c eval 'sleep 5'\n11102   /bin/zsh -c eval 'echo hi'\n\nbad line\n999 \n";
        assert_eq!(
            parse_pid_commands(out),
            vec![
                (4571, "/bin/zsh -c eval 'sleep 5'".to_string()),
                (11102, "/bin/zsh -c eval 'echo hi'".to_string()),
            ]
        );
    }

    #[test]
    fn bounded_run_caps_stdout_head_and_stderr_tail_while_draining() {
        let tmp = std::env::temp_dir();
        let sh = crate::procs::posix_tool("sh");
        // Emit 100 KB on both stdout and stderr with a 1 KB cap: child exits cleanly without
        // blocking, stdout keeps the head, and stderr keeps the final error line.
        let script = "printf 'HEAD'; head -c 100000 /dev/zero | tr '\\0' a; printf 'TAIL'; \
                      head -c 100000 /dev/zero | tr '\\0' b >&2; printf '\\nFINAL_ERR\\n' >&2";
        let out = run_in_bounded(&sh, &["-c", script], &tmp, &[], "", Duration::from_secs(15), 1024).unwrap();
        assert!(out.ok);
        assert_eq!(out.out.len(), 1024);
        assert!(out.out.starts_with("HEAD"), "{}", &out.out[..20.min(out.out.len())]);
        assert!(out.out_tail.as_deref().is_some_and(|t| t.ends_with("TAIL")), "{:?}", out.out_tail);
        assert!(out.err.len() <= 1024);
        assert!(out.err.ends_with("FINAL_ERR\n"), "{}", out.err);
    }

    #[test]
    fn bounded_buffer_trims_split_utf8_and_preserves_stdout_tail_across_boundary() {
        // 4-byte emoji straddling stdout head cap (bytes 3..7 with cap 5 -> must trim to "abc").
        let mut head = crate::os::procs::Buffer::new(Some(5), false);
        head.push("abc😀tail".as_bytes());
        let (out, tail) = head.into_head_and_tail_strings();
        assert_eq!(out, "abc");
        assert!(!out.contains('\u{FFFD}'));
        assert!(tail.as_deref().is_some_and(|t| t.ends_with("tail") && !t.contains('\u{FFFD}')), "{tail:?}");

        // 3-byte em-dash straddling head cap (bytes 1..4 with cap 3 -> trims to "a").
        let mut dash = crate::os::procs::Buffer::new(Some(3), false);
        dash.push("a—b".as_bytes());
        let (out, _) = dash.into_head_and_tail_strings();
        assert_eq!(out, "a");

        // Exact multibyte character at the cap followed by more output stays intact.
        let mut exact = crate::os::procs::Buffer::new(Some(7), false);
        exact.push("abc😀more".as_bytes());
        let (out, _) = exact.into_head_and_tail_strings();
        assert_eq!(out, "abc😀");

        // Multibyte character straddling stderr tail cap drops leading continuation bytes cleanly.
        let mut err = crate::os::procs::Buffer::new(Some(5), true);
        err.push("😀xyz".as_bytes());
        let err_s = err.into_tail_string();
        assert_eq!(err_s, "xyz");
        assert!(!err_s.contains('\u{FFFD}'));

        // A final stdout line that starts before `max` and finishes after `max` stays whole in `out_tail`.
        let mut crossed = crate::os::procs::Buffer::new(Some(20), false);
        crossed.push(b"0123456789012345FINA");
        crossed.push(b"L_DIAG\n");
        let (_, tail) = crossed.into_head_and_tail_strings();
        assert!(tail.as_deref().is_some_and(|t| t.ends_with("FINAL_DIAG\n")), "{tail:?}");
    }

    #[test]
    fn bounded_run_kills_descendants_on_timeout() {
        let dir = std::env::temp_dir().join(format!("codealong-group-kill-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pidfile = dir.join("child.pid");
        let sh = crate::procs::posix_tool("sh");
        // Subshell launcher immediately spawns a background descendant and exits, leaving an
        // orphaned grandchild while the outer command stays alive until timeout.
        let script = format!("(sleep 30 & echo {} > '{}'); sleep 30", LAST_PID, pidfile.display());
        let err = run_in_bounded(&sh, &["-c", &script], &dir, &[], "", Duration::from_millis(1500), 4096).unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
        let pid: u32 = std::fs::read_to_string(&pidfile).ok().and_then(|s| s.trim().parse().ok()).expect("child pid recorded");
        // Give the kernel a brief moment to reap the killed descendant.
        let deadline = Instant::now() + Duration::from_secs(5);
        while crate::os::procs::alive(pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(25));
        }
        let still_alive = crate::os::procs::alive(pid);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!still_alive, "descendant process {pid} survived timeout");
    }

    #[test]
    fn unverifiable_cleanup_does_not_permanently_block_account() {
        static SETTLED: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();
        let settled = SETTLED.get_or_init(|| std::sync::Mutex::new(Vec::new()));
        set_on_cleanup_settled(|label| {
            if let Some(list) = SETTLED.get() {
                list.lock().unwrap_or_else(|e| e.into_inner()).push(label.to_string());
            }
        });

        // 1. A pid-less incomplete tree carried across exec logs and returns Unverifiable,
        // without blocking the account or re-exporting an immortal tombstone.
        let pidless_acct = "test-procs-pidless-unverifiable";
        let ct = ChildTree::snapshot_with(0, false, &[], true).with_label(pidless_acct);
        assert_eq!(ChildTree::terminate_all_within(vec![ct], Duration::from_millis(50)), vec![CleanupOutcome::Unverifiable]);
        assert!(!is_cleanup_blocked(pidless_acct));
        assert!(take_pending_orphan_reapers(|l| l == pidless_acct).is_empty());

        // 2. A Pending tree marked incomplete blocks while alive, then clears the block and fires
        // ON_CLEANUP_SETTLED once the orphan reaper finishes reaping it.
        let pending_acct = "test-procs-pending-unverifiable-settles";
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sleep"));
        crate::os::procs::own_group(&mut cmd);
        cmd.arg("30");
        let mut child = crate::os::procs::spawn(&mut cmd).unwrap();
        let _group = crate::os::procs::Group::attach(&mut child).unwrap();
        let pid = child.id();
        refresh_snapshot();

        let hold = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let trace = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut ct = ChildTree::snapshot(pid, true).with_label(pending_acct).with_reap_gate(hold, trace);
        ct.mark_incomplete();
        set_hold_orphan_reaper_for(pending_acct, true);
        assert_eq!(ChildTree::terminate_all_within(vec![ct], Duration::from_millis(40)), vec![CleanupOutcome::Pending]);
        assert!(is_cleanup_blocked(pending_acct));
        assert!(has_pending_orphan_for(pending_acct));

        set_hold_orphan_reaper_for(pending_acct, false);
        let deadline = Instant::now() + Duration::from_secs(5);
        while (is_cleanup_blocked(pending_acct) || pid_alive(pid) || !settled.lock().unwrap().iter().any(|l| l == pending_acct))
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(child);
        assert!(!is_cleanup_blocked(pending_acct), "reaped incomplete tree must not keep account blocked");
        assert!(!has_pending_orphan_for(pending_acct));
        assert!(!pid_alive(pid));
        assert!(settled.lock().unwrap().iter().any(|l| l == pending_acct), "ON_CLEANUP_SETTLED must fire after incomplete tree finishes");
    }

    #[test]
    fn cloned_listing_initializes_once_across_threads() {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Barrier;

        let shared = Listing::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(4));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let listing = shared.clone();
            let calls = calls.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                let pids: Vec<u32> = listing
                    .all_with(|| {
                        calls.fetch_add(1, Ordering::SeqCst);
                        Listed { at: 42, lines: vec![PsLine { pid: 99, ppid: 1, tty: "??".into(), cpu: None, command: "agent".into() }] }
                    })
                    .iter()
                    .map(|p| p.pid)
                    .collect();
                (pids, listing.at())
            }));
        }
        for h in handles {
            assert_eq!(h.join().unwrap(), (vec![99], Some(42)));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "cloned Listing must share its OnceLock");
        assert_eq!(shared.made().as_deref().map(|l| l.at), Some(42));
    }

    #[test]
    fn login_vars_parser_extracts_requested_keys_between_sentinels() {
        use super::*;
        let out = format!(
            "Welcome to zsh!\nDISABLE_TELEMETRY=ignored-banner\n{LOGIN_VARS_START}\nDISABLE_TELEMETRY=1\nOTHER_SECRET=nope\nEMPTY_VAR=\nAGY_CLI_DISABLE_AUTO_UPDATE=true\n{LOGIN_VARS_END}\nDISABLE_ERROR_REPORTING=after-end\n"
        );
        let got = parse_login_vars(&out, &["DISABLE_TELEMETRY", "EMPTY_VAR", "AGY_CLI_DISABLE_AUTO_UPDATE", "DISABLE_ERROR_REPORTING"]);
        assert_eq!(got.get("DISABLE_TELEMETRY").map(String::as_str), Some("1"));
        assert_eq!(got.get("AGY_CLI_DISABLE_AUTO_UPDATE").map(String::as_str), Some("true"));
        assert!(!got.contains_key("OTHER_SECRET"));
        assert!(!got.contains_key("EMPTY_VAR"));
        assert!(!got.contains_key("DISABLE_ERROR_REPORTING"));
    }
}
