//! The shell commands a schedule runs: a watch's look, a run's check (*Only if*) and a command-only
//! schedule's own command (`To::Command`). Which folder each runs in (`shell_cwd`), what it's told
//! (`CODEALONG_SINCE` and the rest), how long it may take, and what's said of one that fails: the
//! last line it printed. runner.rs says when each runs and what comes of it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::model::Board;

use super::{board_problem, place, Schedule, To};

/// How long a watch's command or a run's check may take.
pub(super) const CHECK_WAIT: Duration = Duration::from_secs(60);
/// How long a command-only schedule's command (`To::Command`) may take.
pub(super) const COMMAND_WAIT: Duration = Duration::from_secs(30 * 60);
/// The most of a command's output a run reads.
const MOST_OUTPUT: usize = 256 * 1024;
/// What's said of a command that exited with an error and printed nothing, on either stream.
pub(super) const WORDLESS: &str = "It exited with an error.";

/// The folder a session schedule's commands run in: where it runs on this machine (`place`), else
/// its folder as written, else home.
fn command_dir_in(s: &Schedule, board: &Board, home: &Path) -> PathBuf {
    if let Some(l) = place(s, board).filter(|l| std::path::Path::new(&l.path).is_dir()) {
        return PathBuf::from(&l.path);
    }
    let dir = crate::util::expand(s.run.folder.trim());
    if !s.run.folder.trim().is_empty() && dir.is_dir() {
        dir
    } else {
        home.to_path_buf()
    }
}

/// The working directory for a command-only schedule (`To::Command`): `$HOME` only when no folder
/// was saved; otherwise the resolved worktree on disk, failing rather than falling back to `$HOME`
/// if a worktree the board still lists has vanished from disk.
pub(super) fn command_cwd(s: &Schedule, board: &Board, home: &Path) -> Result<PathBuf, String> {
    if s.run.folder.trim().is_empty() {
        return Ok(home.to_path_buf());
    }
    let Some(lane) = place(s, board) else {
        return Err(board_problem(s, board).unwrap_or_else(|| format!("{} isn't a worktree Codealong knows.", s.run.folder.trim())));
    };
    let dir = PathBuf::from(&lane.path);
    if !dir.is_dir() {
        return Err(format!("{} doesn't exist on disk.", dir.display()));
    }
    Ok(dir)
}

/// Working directory for a schedule's shell commands (`watch`, `only_if`, `check_now`, and
/// `To::Command` actions): command-only schedules fail strictly when a saved checkout is missing
/// rather than falling back to `$HOME`, while session schedules keep `command_dir_in`.
pub(super) fn shell_cwd(s: &Schedule, board: &Board, home: &Path) -> Result<PathBuf, String> {
    if s.run.to == To::Command {
        command_cwd(s, board, home)
    } else {
        Ok(command_dir_in(s, board, home))
    }
}

/// Runs a schedule command with an optional findings file (`CODEALONG_FINDINGS`) and timeout,
/// storing its state directory under `support/schedules/<id>`. When `shell_override` is `None`,
/// runs via the user's login shell (`-lc`) on Unix or Git Bash on Windows; tests can pass a clean
/// non-login shell (`-c`) so local startup files never affect command output.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_command_at(support: &Path, s: &Schedule, command: &str, since: Option<i64>, cwd: &Path, findings: Option<&str>, timeout: Duration, shell_override: Option<&str>) -> Result<String, String> {
    match shell_override {
        Some(sh) => run_command_with_shell(support, sh, &["-c", command], s, since, cwd, findings, timeout),
        None => {
            let shell = crate::launch::command_shell()?;
            run_command_with_shell(support, &shell, &["-lc", command], s, since, cwd, findings, timeout)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_command_with_shell(support: &Path, shell: &str, args: &[&str], s: &Schedule, since: Option<i64>, cwd: &Path, findings: Option<&str>, timeout: Duration) -> Result<String, String> {
    let dir = support.join("schedules").join(&s.id);
    let _ = std::fs::create_dir_all(&dir);
    let mut env = vec![
        ("CODEALONG_SCHEDULE".to_string(), s.id.clone()),
        ("CODEALONG_STATE_DIR".to_string(), dir.to_string_lossy().into_owned()),
        ("CODEALONG_SINCE".to_string(), since.map(crate::util::iso_utc).unwrap_or_default()),
    ];
    if let Some(path) = findings {
        env.push(("CODEALONG_FINDINGS".to_string(), path.to_string()));
    }
    if let Some(bot) = crate::bots::dir_of_wake(support, s) {
        let _ = std::fs::create_dir_all(&bot);
        env.push(("CODEALONG_BOT_DIR".to_string(), bot.to_string_lossy().into_owned()));
    }
    match crate::procs::run_in_bounded(shell, args, cwd, &env, "", timeout, MOST_OUTPUT) {
        Ok(o) if o.ok => Ok(o.out),
        Ok(o) => {
            let last = |text: &str| text.lines().map(str::trim).filter(|l| !l.is_empty()).last().map(|l| crate::util::one_line(l, 200));
            let out_end = o.out_tail.as_deref().unwrap_or(&o.out);
            Err(last(&o.err).or_else(|| last(out_end)).or_else(|| last(&o.out)).unwrap_or_else(|| WORDLESS.to_string()))
        }
        Err(e) => Err(crate::util::one_line(&crate::util::words(e), 200)),
    }
}

pub(super) fn watch_look_in(support: &Path, s: &Schedule, command: &str, last_ok: Option<i64>, board: &Board, home: &Path) -> Result<String, String> {
    let dir = shell_cwd(s, board, home)?;
    run_command_at(support, s, command, last_ok, &dir, None, CHECK_WAIT, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedules::Run;

    /// A schedule that wakes a bot has its shell checks told the bot's own folder, wherever the
    /// bot lives now, so a watch finds what the bot keeps there without a path of this machine's.
    #[test]
    fn a_wakes_shell_checks_are_told_its_bots_folder_and_no_other_schedules_are() {
        let support = crate::fixtures::scratch("runner-bot-dir");
        let sh = crate::procs::posix_tool("sh");
        let look = |s: &Schedule| run_command_with_shell(&support, &sh, &["-c", "printf %s \"${CODEALONG_BOT_DIR-unset}\""], s, None, &support, None, Duration::from_secs(10)).unwrap();
        let wake = Schedule { id: "s-wake".into(), run: Run { to: To::Bot, bot: "b-1".into(), prompt: "Look".into(), ..Run::default() }, ..Schedule::default() };
        let bot = support.join("bots").join("b-1");
        assert_eq!(look(&wake), bot.to_string_lossy());
        assert!(bot.is_dir(), "made for it, as its own folder is");
        let thread = Schedule { run: Run { to: To::Thread, prompt: "Look".into(), ..Run::default() }, ..wake.clone() };
        assert_eq!(look(&thread), "unset");
        let named = Schedule { run: Run { bot: "../b-1".into(), ..wake.run.clone() }, ..wake };
        assert_eq!(look(&named), "unset", "only a bot's id names a folder");
    }

    #[test]
    fn stdout_only_failure_keeps_final_diagnostic_after_long_log() {
        let support = crate::store::test_dir("schedule-cmd-long-stdout");
        let s = Schedule {
            id: "s-long".into(),
            name: "Long log".into(),
            run: Run { to: To::Command, command: String::new(), ..Run::default() },
            ..Schedule::default()
        };
        // Emit >256 KiB (MOST_OUTPUT) strictly to stdout using a clean non-login shell so user
        // startup files cannot write to stderr, then print the final diagnostic and exit 1.
        let sh = crate::procs::posix_tool("sh");
        let cmd = format!("head -c {} /dev/zero | tr '\\0' 'x'; printf '\\nFINAL_STDOUT_ERROR\\n'; exit 1", MOST_OUTPUT + 16 * 1024);
        let err = run_command_with_shell(&support, &sh, &["-c", &cmd], &s, None, &support, None, Duration::from_secs(15)).unwrap_err();
        assert_eq!(err, "FINAL_STDOUT_ERROR");
        let _ = std::fs::remove_dir_all(&support);
    }

    #[test]
    fn schedule_shell_uses_windows_sh_not_unix_login_shell_on_windows() {
        crate::os::as_if(crate::os::Os::Windows, || match crate::launch::command_shell() {
            Ok(sh) => assert_ne!(sh, "/bin/zsh", "Windows must not fall back to /bin/zsh"),
            Err(why) => assert!(why.contains("Git Bash"), "{why}"),
        });
    }
}
