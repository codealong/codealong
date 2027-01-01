//! A harness's background service of its own (Claude Code's `claude --bg`), which runs a session
//! with no terminal and keeps a record of each job after it ends. Asked by start.rs (Background,
//! and going on with a session there), autoreview/execute.rs, cleanup.rs and job_sweep.rs.
//!
//! A capability an adapter has or hasn't: `Adapter::background` gives it where the harness has
//! such a service, and Background starts a harness without one in its terminal, behind your
//! windows (start.rs).

use std::path::{Path, PathBuf};

use anyhow::Result;

use super::{Ctx, StartAsk};
use crate::config::AccountCfg;
use crate::model::Session;
use crate::start::Started;

/// A harness's background service of its own, which runs sessions with no terminal and keeps a
/// record of each job after it ends: what starts them, and what drops their records. Their
/// conversations stay.
pub trait Background: Sync {
    /// The command the login shell runs to start a session with no window (`Place::Background`
    /// where `background`), everything in it quoted for the shell.
    fn background_command(&self, account: &AccountCfg, ask: &StartAsk) -> String;

    /// Runs `background_command`'s command in `cwd` and says what started.
    fn start_in_background(&self, account: &AccountCfg, cwd: &Path, command: &str) -> Result<Started>;

    /// Goes on with a session that isn't running under the harness's background service, in
    /// `cwd`, as `ask` says (`resumes_in(Background)` where `background`). Returns the
    /// key it goes on under, when the service has said: a copy's, where it copied the session.
    fn resume_in_background(&self, ctx: &Ctx, session: &Session, cwd: &Path, ask: &StartAsk) -> Result<Option<String>>;

    /// The commands that drop the records of the jobs that held the worktree at `path`, to run once
    /// it's gone (cleanup.rs).
    fn forget_worktree(&self, ctx: &Ctx, path: &Path) -> Vec<AccountCommand>;

    /// The account's jobs that aren't at work, by their records, each with the command that drops
    /// its own (job_sweep.rs).
    fn finished_jobs(&self, ctx: &Ctx) -> Vec<Finished>;
}

/// A harness's own command on one of your accounts (Claude Code's `claude rm <job>`), run through
/// a login shell as a start is: the account's command can be an alias. `env` and `unset` say
/// which account it reaches, whatever the process asking was started with: an agent's shell names
/// its own account's folder (`CLAUDE_CONFIG_DIR`), and a plain `claude` would take it for another
/// account's job.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountCommand {
    pub command: String,
    pub env: Vec<(String, String)>,
    pub unset: Vec<&'static str>,
}

/// A background job that isn't at work, by its harness's record of it
/// (`Background::finished_jobs`).
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    /// Its short id, as its harness names it.
    pub job: String,
    /// The folder its record and its scratch files are in.
    pub folder: PathBuf,
    /// The id of the session it ran.
    pub session: String,
    /// When its record last changed.
    pub changed: i64,
    /// The worktree its record says it holds, whether or not that's still there.
    pub worktree: Option<PathBuf>,
    /// A process still runs it, waiting for its next message, or it's the one this process runs in.
    pub running: bool,
    /// Why its harness wouldn't let it go as things are, known without asking it. It isn't asked,
    /// so the job doesn't wait out the day that a refusal costs.
    pub held: Option<String>,
    /// What drops it, and its scratch files with it.
    pub forget: AccountCommand,
}
