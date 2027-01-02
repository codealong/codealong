//! A session's processes and the commands they run: which session a process is, what it left
//! running in the background, and what keeps its process. Asked by cli/whoami.rs, cli/hygiene.rs,
//! hygiene.rs, actions/session.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use anyhow::{anyhow, bail, Result};

use super::{names_only, task_shell, Base, Ctx, TASK_OUTPUT_BYTES};
use crate::model::{BackgroundTask, Session};

/// A session's processes and the commands they run: which session a process is, what it left
/// running in the background, and what keeps its process.
pub trait Processes: Base {
    /// Whether a process found with no parent left (launchd's) is one the harness keeps in the
    /// background for its sessions, of no use once what started it has gone: `codealong hygiene`
    /// ends it, unless a live session runs under it.
    fn leftover(&self, _command: &str) -> bool {
        false
    }

    /// Whether `path` is in the folder the harness gave its session `id` for its own temporary
    /// files (`Adapter::scratch_owner`), the folder still there or deleted since: a process goes on
    /// running a script of it, and naming it, after that. `codealong hygiene` asks it of what a
    /// process runs whose environment names the session too (`session_var`).
    fn in_scratch(&self, _path: &Path, _id: &str) -> bool {
        false
    }

    /// The next time after `now` the session wakes itself, by something it scheduled inside its
    /// own process, which started at `since` (a loop's next tick, a check at a time), that ending
    /// the process would lose: `codealong hygiene` keeps the process until then. None where
    /// nothing such is to come, or the harness has no such thing.
    fn wakes_at(&self, _ctx: &Ctx, _session: &Session, _since: i64, _now: i64) -> Option<i64> {
        None
    }

    /// The last of what a command the session left running in the background printed
    /// (`Session::tasks`), as a terminal would show it: by default from the file its harness
    /// writes it to (`BackgroundTask::output`).
    fn task_output(&self, _ctx: &Ctx, _session: &Session, task: &BackgroundTask) -> Result<String> {
        let path = task.output.as_deref().ok_or_else(|| anyhow!("{} keeps no output for that command.", self.harness().word()))?;
        let len = std::fs::metadata(path).map_err(|_| anyhow!("Its output is gone: {} kept it in {}.", self.harness().word(), crate::util::tilde(Path::new(path))))?.len();
        // To the very end: a prompt, or a progress bar redrawn with carriage returns, has no
        // newline yet. A start partway through a line leaves that line out.
        let from = len.saturating_sub(TASK_OUTPUT_BYTES);
        let read = crate::util::read_range(Path::new(path), from, len).ok_or_else(|| anyhow!("Its output couldn't be read."))?;
        let whole = if from == 0 { read.as_str() } else { read.split_once('\n').map_or("", |(_, rest)| rest) };
        Ok(crate::util::terminal_text(whole))
    }

    /// Stops a command the session left running in the background (`Session::tasks`): the process
    /// running it (`shell_script`) that's a child of the session's own process, or one whose
    /// environment names the session and no other (`session_var`; macOS doesn't give another process the
    /// environment of its own programs, `/bin/zsh` among them, so that finds only a command a
    /// shell handed on to a program of its own, `node`, say), and what that started, for its
    /// harness to tell the agent it ended. Only one may run it: two running the same command
    /// can't be told apart, and neither is guessed at. Returns what happened, in a sentence.
    fn stop_task(&self, _ctx: &Ctx, session: &Session, task: &BackgroundTask) -> Result<String> {
        if task.ended_at.is_some() {
            bail!("That command has already ended.");
        }
        let command = task.command.trim();
        if command.is_empty() {
            bail!("{} didn't record that command, so Codealong can't tell which process runs it.", self.harness().word());
        }
        let table = crate::proctable::processes()?;
        let named = |pid: u32| crate::procs::environment(pid).is_some_and(|env| names_only(&env, self.harness(), &session.id));
        let shell = task_shell(&table, session.pid, command, |c| self.shell_script(c), named)?;
        Ok(stopped(&crate::proctable::end_tree(&table, shell)))
    }

    /// The command a shell the harness runs a command in is running, by the shell's command line
    /// as `ps` gives it; None for any other process. What `stop_task` finds a command by.
    fn shell_script(&self, _cmdline: &str) -> Option<String> {
        None
    }

    /// Whether the commands a session runs are children of its process (`Session.pid`), so
    /// that a command without that process above it isn't the session's. Not so where tools
    /// run in a service that serves every session.
    fn runs_its_commands(&self) -> bool {
        false
    }

    /// The ID of the session an agent's own process runs, by its command line: how one Codealong
    /// runs itself is known for its session's, as the board gives those no process. None for any
    /// other process, and for a copy, whose command line names what it was copied from.
    fn session_named(&self, _command: &str) -> Option<String> {
        None
    }

    /// The environment variable its sessions give the commands they run, set to the session's
    /// ID, which whatever those start inherits: a process that has left the session's tree
    /// still says which session started it (`started_under`).
    fn session_var(&self) -> Option<&'static str> {
        None
    }
}

/// What Stop on a background command says once `end_tree` has ended it, or failed to, under the
/// command its list already names.
pub fn stopped(left: &[u32]) -> String {
    match left {
        [] => "Stopped: it and what it started have ended, and its agent is told so.".to_string(),
        [one] => format!("Asked it to stop, but one of its processes still runs ({one})."),
        _ => format!("Asked it to stop, but {} of its processes still run ({}).", left.len(), left.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")),
    }
}
