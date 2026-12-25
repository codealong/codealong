//! A harness's command line as a program on this machine: which it is, who says what its newest
//! version is, and what brings it up to date. Asked by cliversion.rs.
//!
//! An adapter's to have or not (`Accounts::cli`): one with no command line of its own has none.

use std::path::{Path, PathBuf};

use crate::cliversion::{Install, Newest};
use crate::config::AccountCfg;

/// A harness's command line, as a program on this machine.
pub trait CommandLine: Sync {
    /// What a terminal runs it as: `codex`.
    fn program(&self) -> &'static str;

    /// The names it goes by in Homebrew and npm. Only one of these is ever asked about there: a
    /// copy installed under another name is a build of somebody's own.
    fn packages(&self) -> &'static [&'static str];

    /// The folders in your home its installer puts it in that may be on no PATH.
    fn folders(&self) -> &'static [&'static str] {
        &[]
    }

    /// The folders its own installer keeps the program's files in, in your home (`home`) or the
    /// account's. A copy anywhere else that isn't Homebrew's or npm's is one you built, or another
    /// package manager's, which Codealong says nothing of and doesn't update.
    fn own_folders(&self, account: &AccountCfg, home: &Path) -> Vec<PathBuf>;

    /// Whether an account's folder says which versions it updates to (its channel), so what's
    /// asked of the program, and its update, are run as the account.
    fn channel_by_account(&self) -> bool {
        false
    }

    /// What says its newest version for `account`, given how it was installed (`Install::listed`
    /// for Homebrew's and npm's).
    fn newest(&self, account: &AccountCfg, install: &Install) -> Newest;

    /// What it's run with to update itself, where Homebrew doesn't do that. It mustn't ask
    /// anything: there's no terminal.
    fn update(&self, _install: &Install) -> &'static [&'static str] {
        &["update"]
    }
}
