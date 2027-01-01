//! The skills an account reads, where Codealong's goes, and how a prompt runs one. Asked by
//! skills.rs, install.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use super::Base;
use crate::config::AccountCfg;

/// The skills an account reads, where Codealong's goes, and how a prompt runs one.
pub trait Skills: Base {
    /// Where an account reads personal skills, where install.rs puts Codealong's.
    fn skills_dir(&self, _account: &AccountCfg) -> Option<PathBuf> {
        None
    }

    /// The folders it reads skills from when a session runs in a folder of a worktree: `folders`
    /// are that folder and those above it up to the worktree's root, nearest first (skills.rs),
    /// and it reads skills folders in the ones it looks in.
    fn worktree_skills(&self, _folders: &[PathBuf]) -> Vec<Root> {
        Vec::new()
    }

    /// The folders an account reads its own skills from, whatever folder a session runs in:
    /// its personal ones, and those of what's installed in it.
    fn account_skills(&self, _account: &AccountCfg) -> Vec<Root> {
        Vec::new()
    }

    /// The skills and commands an account's harness holds in its program, which no folder
    /// shows, waiting up to `wait` for a list it hasn't read yet. One that takes long to list
    /// keeps what it read, and reads it again in the background.
    fn builtin_skills(&self, _account: &AccountCfg, _wait: Duration) -> Vec<Builtin> {
        Vec::new()
    }

    /// What a prompt says to run the skill `name`, in place of `/name` as the windows write it.
    /// None when a prompt's text can't name one: the skill isn't offered on its accounts.
    fn skill_mention(&self, _name: &str) -> Option<String> {
        None
    }

    /// How often an account ran each skill, and when last (ms), where the harness keeps count.
    fn skill_uses(&self, _account: &AccountCfg) -> HashMap<String, (u32, i64)> {
        HashMap::new()
    }
}

/// What a folder of skills holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// A folder a skill, each with a `SKILL.md`, at most `depth` folders down.
    Skills { depth: usize },
    /// Claude Code's commands: a Markdown file each, named by its path (`a/b.md` is `a:b`).
    Commands,
}

/// A folder a harness reads skills from.
#[derive(Clone, PartialEq, Debug)]
pub struct Root {
    pub dir: PathBuf,
    pub kind: Kind,
    /// What its skills' names start with: a plugin's name, for `plugin:skill`.
    pub prefix: Option<String>,
    /// Its harness makes a command of each skill in it (`command_skills`); None for one that
    /// takes a skill as its file says.
    pub as_commands: Option<AsCommands>,
}

/// How a harness that makes a command of each skill in a folder reads it (Cursor's command
/// line): by the folder each is in, whatever its file's `name` says, and only the ones meant to
/// be typed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct AsCommands {
    /// The harness's program, which a skill's `metadata.surfaces` can leave out (Cursor's say
    /// `cli`, `ide` or `cloud`): one that lists only others isn't read.
    pub surface: &'static str,
    /// Only skills really in the folder: one a link takes out of it isn't read.
    pub contained: bool,
}

impl Root {
    pub fn skills(dir: PathBuf, depth: usize) -> Root {
        Root { dir, kind: Kind::Skills { depth }, prefix: None, as_commands: None }
    }
    pub fn commands(dir: PathBuf) -> Root {
        Root { dir, kind: Kind::Commands, prefix: None, as_commands: None }
    }
    pub fn of_plugin(mut self, plugin: &str) -> Root {
        self.prefix = Some(plugin.to_string());
        self
    }
    pub fn as_commands(mut self, how: AsCommands) -> Root {
        self.as_commands = Some(how);
        self
    }
}

/// A skill or command a harness holds in its program, as it lists them.
#[derive(Clone, Debug, PartialEq)]
pub struct Builtin {
    pub name: String,
    pub description: String,
    pub hint: Option<String>,
}
