//! Starting a session: where it can, what a terminal types, its app, and the worktree around it.
//! Asked by start.rs, worktree.rs, cleanup.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Result};
use codealong_peer::api::Started;

use super::{Base, Ctx, StartAsk, Typed};
use crate::config::AccountCfg;

/// Starting a session: where it can, what a terminal types, its app, and the worktree around it.
pub trait Starting: Base {
    /// Where an account can start a session, the usual place first, or why it can't (start.rs).
    /// `home` is yours: an app runs the account in the harness's default folder.
    fn places(&self, account: &AccountCfg, _home: &Path) -> std::result::Result<Vec<crate::start::Place>, String> {
        Err(format!("{} can't start sessions from Codealong.", account.name))
    }

    /// Whether its command line makes a new worktree for a session when asked.
    fn makes_worktrees(&self) -> bool {
        false
    }

    /// Whether a session it starts at `place` goes by the name it's asked to (`StartAsk::name`)
    /// from its first line, on its command line or in its app. In Codealong it's its agent's to
    /// take as a title, whatever this says (acp/start_mode.rs `entitle`). One that doesn't is named
    /// half a minute after its first prompt (schedules/runner.rs `run_name`).
    fn names_at_start(&self, _place: crate::start::Place) -> bool {
        false
    }

    /// Whether a bot's session that asks before it changes anything (`Bot::asks_first`) can be told
    /// to at `place`, or why it can't. In Codealong a harness that has a mode that asks is put in it
    /// (acp/start_mode.rs `asking_mode`); on a command line, only by a flag that outranks its settings.
    fn asks_first(&self, _account: &AccountCfg, _place: crate::start::Place) -> std::result::Result<(), String> {
        Err(format!("{} can’t be told to ask first", self.harness().word()))
    }

    /// Whether a session of `account` started at `place` in the checkout `folder` moves into a
    /// worktree of its own before it changes anything there (Claude Code's background jobs), so
    /// it can start in a checkout that holds other work without joining that work
    /// (`start::note_board`).
    fn isolates(&self, _account: &AccountCfg, _place: crate::start::Place, _folder: &Path) -> bool {
        false
    }

    /// The repo's own worktree creation hook, as the harness's settings in the repo's main
    /// checkout `main` declare it (Claude Code's `WorktreeCreate` hooks), run as the harness
    /// would run it there (worktree.rs): none when the repo declares none, Err with why when it
    /// declares some the account wouldn't run.
    fn setup_worktree(&self, _ctx: &Ctx, _main: &Path, _name: &str) -> std::result::Result<Vec<Hook>, String> {
        Ok(Vec::new())
    }

    /// The repo's own teardown for its worktree `worktree`, as the harness's settings in the
    /// repo's main checkout `main` declare it (Claude Code's `WorktreeRemove` hooks), run as the
    /// harness would run it there (cleanup.rs): none when the repo declares none, Err with why
    /// when it declares some the account wouldn't run.
    fn teardown(&self, _ctx: &Ctx, _main: &Path, _worktree: &Path) -> std::result::Result<Vec<Hook>, String> {
        Ok(Vec::new())
    }

    /// Gets a folder ready for a session of the account to start in, where the harness would
    /// otherwise stop to ask about it: the folder it runs in, a chat's own folder for a chat.
    fn before_start(&self, _account: &AccountCfg, _folder: &Path) {}

    /// What a new terminal types to start a session (`Place::Terminal`).
    fn start_in_terminal(&self, account: &AccountCfg, _ask: &StartAsk) -> Typed {
        Typed { input: format!("{}\n", account.command()), env: Vec::new(), key: None }
    }

    /// The link its app opens for a new session in `folder` with the prompt filled in
    /// (`Place::ClaudeApp`, `Place::CodexApp`).
    fn app_link(&self, _folder: &Path, _ask: &StartAsk) -> Option<String> {
        None
    }

    /// Starts a session in its app from `app_link`'s link, in the worktree the board calls
    /// `lane`, and says what happened: on the model and effort asked for where
    /// `app_takes_model`.
    fn start_in_app(&self, _account: &AccountCfg, _lane: &str, _folder: &Path, _ask: &StartAsk, _link: &str) -> Result<Started> {
        bail!("{} has no app Codealong can start a session in.", self.harness().word())
    }

    /// Whether a start in its app takes a model and an effort level (`models`, `efforts`), as
    /// one that makes the app's session itself can: a link to the app's new-session page takes
    /// none. A resume there goes as the app's own box sends it, which takes none either.
    fn app_takes_model(&self) -> bool {
        false
    }

    /// The folders its app has as projects, for an account the app runs: a session started
    /// anywhere else adds one there.
    fn app_projects(&self, _account: &AccountCfg) -> Vec<String> {
        Vec::new()
    }

    /// Which app `place` is, by its bundle ID, where it's this harness's own app
    /// (`Place::ClaudeApp`, `Place::CodexApp`), so the app a start went to can be asked to come
    /// forward (the app's quick.rs `start_app`). None for any other place, which by default is
    /// every place.
    fn place_bundle(&self, _place: crate::start::Place) -> Option<&'static str> {
        None
    }
}

/// A command a repo declares to run as one of its worktrees goes (`Adapter::teardown`): run
/// through `/bin/sh -c` in `cwd`, with `env` added and `input` on stdin, for up to `timeout`.
#[derive(Debug, Clone, PartialEq)]
pub struct Hook {
    pub command: String,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    pub input: String,
    pub timeout: Duration,
}
