//! A harness's command line as a program on this machine: which it is, who says what its newest
//! version is, and what brings it up to date. Asked by cliversion.rs.
//!
//! An adapter's to have or not (`Accounts::cli`): one with no command line of its own has none.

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

    /// What says its newest version for `account`, given how it was installed (`Install::listed`
    /// for Homebrew's and npm's).
    fn newest(&self, account: &AccountCfg, install: &Install) -> Newest;

    /// What it's run with to update itself, where Homebrew doesn't do that. It mustn't ask
    /// anything: there's no terminal.
    fn update(&self, _install: &Install) -> &'static [&'static str] {
        &["update"]
    }
}
