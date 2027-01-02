//! Its accounts: finding them on this Mac, whether it's installed and signed in, and setting up a
//! new one. Asked by detect.rs, usage.rs, signin.rs, signinrun.rs, setup.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use super::{Base, CommandLine, FolderUse};
use crate::config::{AccountCfg, Config};
use crate::model::{DefaultModeOption, SecondaryMode};

/// What a harness reports about an account's default permission mode (`Accounts::default_mode_info`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DefaultModeInfo {
    /// Active default mode id (matches one of `options`), or `None` when unreadable/unsupported/custom.
    pub current: Option<String>,
    /// True when the account's native config skips sandbox/permission guardrails even if its
    /// exact fields don't match one of `options` (e.g. Codex `danger-full-access` with a custom
    /// `approval_policy`).
    pub skips: bool,
    /// Selectable permission modes for this account, in display order; empty when not editable.
    pub options: Vec<DefaultModeOption>,
    /// Native config file where default mode is read/written (e.g. `<home>/settings.json`).
    pub source: Option<PathBuf>,
    /// Optional read-only secondary mode kept by another program (Cursor desktop app).
    pub secondary: Option<SecondaryMode>,
}

/// Its accounts: finding them on this Mac, whether it's installed and signed in, and setting up a
/// new one.
pub trait Accounts: Base {
    /// Additional account folders besides `spec().default_dir` and `spec().siblings`, each with
    /// an optional suggested account name, for harnesses that keep several accounts under one
    /// root (Aside's `~/.aside/accounts.json` → `~/.aside/u/<id>`).
    fn extra_dirs(&self, _home: &Path) -> Vec<(PathBuf, Option<String>)> {
        Vec::new()
    }

    /// Whether an account kept in `home` is signed in, and the email it's for when its files say
    /// (Settings › Accounts). Reads no secret.
    fn signed_in(&self, _home: &Path) -> (bool, Option<String>) {
        (false, None)
    }

    /// What Settings says of an account's sign-in in place of an email, for a harness that's
    /// signed in to other providers rather than to an account of its own: which ones, or that it
    /// runs only models that need none. None says the email, or "Signed in".
    fn sign_in_note(&self, _home: &Path) -> Option<String> {
        None
    }

    /// What signs an account in, typed into a new terminal.
    fn sign_in_command(&self, account: &AccountCfg) -> String {
        account.command().to_string()
    }

    /// How an account is signed in for you at another device (signinrun.rs): a command that
    /// prints a page for a browser anywhere, and how to read it. None where its sign-in can't be.
    fn remote_sign_in(&self) -> Option<Remote> {
        None
    }

    /// Accounts synthesized from a non-subscription integration's own config and profile registry
    /// (e.g., `[aside]` + `~/.aside/accounts.json`), appended for session readers, transcript
    /// search, helper linking, and the token ledger without showing in Settings › Accounts.
    fn managed_accounts(&self, _cfg: &Config, _home: &Path) -> Vec<AccountCfg> {
        Vec::new()
    }

    /// Whether it's on this Mac: `on_path` says whether a command is on the PATH, and `home` is
    /// yours, where installers put their own copies.
    fn installed(&self, _home: &Path, _on_path: &dyn Fn(&str) -> bool) -> bool {
        false
    }

    /// Its command line as a program on this machine, for whether it's the newest there is and
    /// what updates it (cliversion.rs). None where it has none of its own.
    fn cli(&self) -> Option<&dyn CommandLine> {
        None
    }

    /// Its command line's program, when `account` starts sessions with it and it isn't on this
    /// Mac (`missing_program`; `home` is yours): `places` offers nothing that needs it, and
    /// Settings › Accounts says so and offers a session that installs it (src/agentTasks.ts).
    /// None when it's there, or the account runs a command of your own.
    fn missing_cli(&self, _account: &AccountCfg, _home: &Path) -> Option<&'static str> {
        None
    }

    /// Why `account`'s command line is installed on this Mac (`home` is yours) but can't start
    /// sessions Codealong reads right now: `start::places_of` leaves out places that run it,
    /// `engine/open.rs` refuses to resume in a terminal, `usage::describe_in` marks the account
    /// not signed in, and `start::cli_unavailable_notices` surfaces the reason on the board until
    /// the CLI works again. Must be a fast filesystem check (never spawn a shell, as board publish
    /// calls it) and return `None` when the command line isn't installed.
    fn cli_unavailable(&self, _account: &AccountCfg, _home: &Path) -> Option<String> {
        None
    }

    /// What its folder `dir` holds, for finding its accounts on this Mac (detect.rs).
    fn folder_use(&self, _dir: &Path) -> FolderUse {
        FolderUse::default()
    }

    /// Whether a new account can take another's settings (`copy_settings`): Settings › Accounts
    /// offers it only then.
    fn copies_settings(&self) -> bool {
        false
    }

    /// Copies what you made yourself in `from`'s folder (its settings, instructions, skills…)
    /// into `to`'s, a new account of the same harness, as Settings › Accounts adds it, replacing
    /// nothing that's there. Its sign-in, sessions and history stay where they are.
    fn copy_settings(&self, _from: &AccountCfg, to: &AccountCfg) -> Result<()> {
        bail!("{} can't take another account's settings.", to.name)
    }

    /// The harness's native settings file (or folder, where the harness has no single settings
    /// file) for this account, opened by Settings › Accounts' Open settings button.
    fn settings_path(&self, _account: &AccountCfg) -> Option<PathBuf> {
        None
    }

    /// Selectable default permission modes supported by this harness (used by fixture/test data
    /// without naming harness modules directly).
    fn default_mode_options(&self) -> Vec<DefaultModeOption> {
        Vec::new()
    }

    /// Default permission mode state and selectable options for `account` (`account_defaults.rs`).
    fn default_mode_info(&self, _account: &AccountCfg, _home: &Path) -> DefaultModeInfo {
        DefaultModeInfo::default()
    }

    /// Writes `mode` as the default permission mode in the harness's native settings file and
    /// returns the path written.
    fn set_default_mode(&self, account: &AccountCfg, _mode: &str) -> Result<PathBuf> {
        bail!("{} doesn’t support changing its default mode from Codealong.", account.name)
    }

    /// Native settings file where `account`'s default model is written when editable, else `None`.
    fn default_model_source(&self, _account: &AccountCfg) -> Option<PathBuf> {
        None
    }

    /// Writes `model` (or clears it when `None`) as the default model in the harness's native
    /// settings file and returns the path written.
    fn set_default_model(&self, account: &AccountCfg, _model: Option<&str>) -> Result<PathBuf> {
        bail!("{} doesn’t support changing its default model from Codealong.", account.name)
    }

    /// Optional extra note beside one model option in the default-model picker (e.g. `"Takes no
    /// effort"` for Haiku).
    fn default_model_detail(&self, _account: &AccountCfg, _model: &codealong_peer::api::ModelOption) -> Option<String> {
        None
    }

    /// Optional friendly label for a saved default model id when `models()` doesn't list it
    /// (for example Cursor CLI's saved `displayNameShort` without Cursor desktop installed).
    fn default_model_label(&self, _account: &AccountCfg, _id: &str) -> Option<String> {
        None
    }

    /// Local config files whose changes alter `account`'s defaults reading (used for cheap
    /// mtime/size stamp invalidation).
    fn defaults_watch_paths(&self, account: &AccountCfg) -> Vec<PathBuf> {
        self.settings_path(account).into_iter().collect()
    }

    /// The folders an account's sessions worked in since `since`, for the projects a first run
    /// sets up.
    fn session_cwds(&self, _home: &Path, _since: i64) -> Vec<String> {
        Vec::new()
    }

    /// Who the account is signed in as and on what plan, from its own files alone (signin.rs):
    /// fast, asked before every command a guard hook checks. None where Codealong can't read it
    /// cheaply from local files (never touch the OS keychain here).
    fn local_sign_in(&self, _account: &AccountCfg) -> Option<Local> {
        None
    }

    /// The same, asked of its provider with the account's own sign-in. It can take seconds.
    fn verify_sign_in(&self, account: &AccountCfg) -> std::result::Result<Said, NotSaid> {
        Err(NotSaid::Refused(format!("Codealong can't ask {}'s provider about its sign-in", account.name)))
    }
}

/// What an account's sign-in is, as its files or its provider say it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub email: Option<String>,
    /// The provider's organization or workspace id.
    pub organization: Option<String>,
    pub organization_name: Option<String>,
    /// The provider's own name for the plan: team, enterprise, max, pro, business…
    pub plan: Option<String>,
    /// The plan is under the provider's commercial terms.
    pub commercial: bool,
}

/// What an account's files say, with what tells one sign-in from another: a sign-in to another
/// organization or as another person in the same folder has another `identity`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub said: Said,
    pub identity: String,
}

/// Why a provider didn't say what an account's sign-in is.
#[derive(Clone, Debug, PartialEq)]
pub enum NotSaid {
    /// It turned the sign-in down (expired, signed out, the account not among its own): an
    /// earlier answer for it no longer stands.
    Refused(String),
    /// It couldn't be asked (offline, rate limited, a server error): an earlier answer for the
    /// same sign-in stands a while (`KEEP_MS`).
    Unreached(String),
}

impl NotSaid {
    pub fn why(&self) -> &str {
        match self {
            NotSaid::Refused(w) | NotSaid::Unreached(w) => w,
        }
    }
}

/// How a harness's accounts are signed in from another device (`Adapter::remote_sign_in`).
#[derive(Clone, Copy)]
pub struct Remote {
    /// The command that signs the account in, as typed into a shell, printing a page for a
    /// browser anywhere rather than opening one here.
    pub command: fn(&AccountCfg) -> String,
    /// Set in its environment.
    pub env: &'static [(&'static str, &'static str)],
    /// The page, and a code, in what it has printed (`plain`), once it has.
    pub read: fn(&str) -> Option<Link>,
}

/// What a sign-in printed for a browser elsewhere.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Link {
    pub url: String,
    /// A code to enter on the page.
    pub code: Option<String>,
    /// The page gives a code to hand back.
    pub paste: bool,
}

/// What finds a harness's accounts on this Mac: its files and commands (`Adapter::spec`).
pub struct Spec {
    pub harness: &'static str,
    /// The command a terminal runs it with, when wrappers and aliases of it run other accounts.
    pub program: Option<&'static str>,
    /// The command a config.toml account gets for the harness's own folder.
    pub default_command: Option<&'static str>,
    /// The variable that moves its folder, and the folder's name under it when it's a parent.
    pub var: Option<(&'static str, Option<&'static str>)>,
    /// Its own folder.
    pub default_dir: &'static str,
    /// The name its own folder and siblings share: `~/.claude`, `~/.claude2`, `~/.claude-work`.
    pub siblings: Option<&'static str>,
}
