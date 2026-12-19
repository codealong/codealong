//! Moving a session: to another of its harness's accounts (`MovesAccounts`), or to another folder
//! as itself (`MovesFolders`). Asked by start.rs (Move to), handoff.rs and limits.rs.
//!
//! Capabilities an adapter has or hasn't: `Adapter::moves_accounts` and `Adapter::moves_folders`
//! give them where its sessions move, and a harness without one can't.

use std::path::Path;

use anyhow::Result;

use super::{Ctx, Typed};
use crate::config::AccountCfg;
use crate::model::Session;

/// Moving a session to another of its harness's accounts.
pub trait MovesAccounts {
    /// A copy of the session's conversation as far as it's written that goes on under `to`,
    /// another account of the same harness, in a new terminal: what to type there. It starts on
    /// `prompt` when that isn't empty (on `model` and `effort` when asked), and otherwise waits
    /// for one. The session itself is left as it is; moving it (start.rs) closes it after unless
    /// `keep` is set. A harness whose accounts can't read each other's conversations, or would
    /// refuse what another account's model wrote, can't.
    fn move_to(&self, ctx: &Ctx, session: &Session, to: &AccountCfg, prompt: &str, model: Option<&str>, effort: Option<&str>) -> Result<Typed>;

    /// The same, for a session that runs with no window: the copy goes on under `to` the same
    /// way, in `cwd`. Returns the copy's key, when the harness has said it.
    fn move_to_background(&self, ctx: &Ctx, session: &Session, to: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>) -> Result<Option<String>>;

    /// The same, for a session hosted in Codealong (ACP): copies the full native transcript under
    /// `to` and adopts it into `to`'s ACP adapter on `model`, `effort`, and `prompt`. Returns the
    /// copy's key.
    fn move_to_codealong(&self, ctx: &Ctx, session: &Session, to: &AccountCfg, cwd: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, author: Option<crate::acp::QueueAuthor>) -> Result<String>;
}

/// Moving a session to another folder, as itself.
pub trait MovesFolders {
    /// What a new terminal in another folder types to go on with the session there as itself,
    /// keeping its ID and its conversation, on `prompt`, which tells it where it is now. `keep`
    /// is a folder it may still read without asking: the chat it came from. Moving it
    /// (start.rs) closes the session's own process first: one conversation runs in one place.
    fn move_folder(&self, ctx: &Ctx, session: &Session, keep: Option<&Path>, prompt: &str) -> Result<Typed>;

    /// The same, for a session that runs with no window: it goes on in `cwd`, still with none.
    /// Returns the key it goes on under, when the harness has said it: its own, or a copy's
    /// where the harness copies rather than moves.
    fn move_folder_background(&self, ctx: &Ctx, session: &Session, cwd: &Path, keep: Option<&Path>, prompt: &str) -> Result<Option<String>>;
}
