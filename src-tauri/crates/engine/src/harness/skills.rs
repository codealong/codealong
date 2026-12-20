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
    fn worktree_skills(&self, _folders: &[PathBuf]) -> Vec<crate::skills::Root> {
        Vec::new()
    }

    /// The folders an account reads its own skills from, whatever folder a session runs in:
    /// its personal ones, and those of what's installed in it.
    fn account_skills(&self, _account: &AccountCfg) -> Vec<crate::skills::Root> {
        Vec::new()
    }

    /// The skills and commands an account's harness holds in its program, which no folder
    /// shows, waiting up to `wait` for a list it hasn't read yet. One that takes long to list
    /// keeps what it read, and reads it again in the background.
    fn builtin_skills(&self, _account: &AccountCfg, _wait: Duration) -> Vec<crate::skills::Builtin> {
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
