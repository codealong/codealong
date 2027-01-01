//! A harness's command line as a program on this machine: which it is, who says what its newest
//! version is, and what brings it up to date. Asked by cliversion.rs.
//!
//! An adapter's to have or not (`Accounts::cli`): one with no command line of its own has none.

use std::path::{Path, PathBuf};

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

/// How a copy of a program got on this machine, by where its file really is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// Homebrew's, by its cask's name.
    Cask(String),
    /// Homebrew's, by its formula's name.
    Formula(String),
    /// An npm package, whichever of npm, pnpm, bun and the like put it there.
    Npm(String),
    /// The harness's own installer's (`CommandLine::own_folders`).
    Own,
}

impl Install {
    /// How the program at `file`, its links followed, was installed, where its harness goes by
    /// `packages` in Homebrew and npm and its own installer's files are in `own`; none for a copy
    /// from anywhere else (one you built, another package manager's), which Codealong neither
    /// asks about nor updates.
    pub fn of(file: &Path, packages: &[&str], own: &[PathBuf]) -> Option<Install> {
        let parts: Vec<&str> = file.components().filter_map(|c| c.as_os_str().to_str()).collect();
        let under = |folder: &str| parts.iter().rposition(|p| *p == folder).map(|at| &parts[at + 1..]);
        let known = |name: String| packages.contains(&name.as_str()).then_some(name);
        if let Some(rest) = under("node_modules") {
            let scoped = rest.first().is_some_and(|p| p.starts_with('@'));
            return known(rest.iter().take(if scoped { 2 } else { 1 }).copied().collect::<Vec<_>>().join("/")).map(Install::Npm);
        }
        for (folder, install) in [("Caskroom", Install::Cask as fn(String) -> Install), ("Cellar", Install::Formula)] {
            if let Some(rest) = under(folder) {
                return rest.first().and_then(|name| known(name.to_string())).map(install);
            }
        }
        own.iter().any(|folder| file.starts_with(dunce::canonicalize(folder).as_ref().unwrap_or(folder))).then_some(Install::Own)
    }

    /// Where Homebrew or npm says its newest version is, npm's by `tag` (`latest`); none for the
    /// harness's own installer, which the harness knows of.
    pub fn listed(&self, tag: &str) -> Option<Newest> {
        match self {
            Install::Cask(name) => Some(Newest::Json(format!("https://formulae.brew.sh/api/cask/{name}.json"), "/version")),
            Install::Formula(name) => Some(Newest::Json(format!("https://formulae.brew.sh/api/formula/{name}.json"), "/versions/stable")),
            Install::Npm(name) => Some(Newest::Json(format!("https://registry.npmjs.org/{name}/{tag}"), "/version")),
            Install::Own => None,
        }
    }
}

/// Who says what a program's newest version is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Newest {
    /// A page of JSON, with the version at this pointer.
    Json(String, &'static str),
    /// A page that's the version and nothing else.
    Text(String),
    /// The program itself, run with these arguments: it prints JSON with the version at this
    /// pointer.
    Program(&'static [&'static str], &'static str),
}
