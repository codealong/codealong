//! A harness's background service of its own (Claude Code's `claude --bg`), which runs a session
//! with no terminal and keeps a record of each job after it ends. Asked by start.rs (Background,
//! and going on with a session there), autoreview/execute.rs, cleanup.rs and job_sweep.rs.
//!
//! A capability an adapter has or hasn't: `Adapter::background` gives it where the harness has
//! such a service, and Background starts a harness without one in its terminal, behind your
//! windows (start.rs).

use std::path::Path;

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
    fn forget_worktree(&self, ctx: &Ctx, path: &Path) -> Vec<crate::cleanup::AccountCommand>;

    /// The account's jobs that aren't at work, by their records, each with the command that drops
    /// its own (job_sweep.rs).
    fn finished_jobs(&self, ctx: &Ctx) -> Vec<crate::job_sweep::Finished>;
}
