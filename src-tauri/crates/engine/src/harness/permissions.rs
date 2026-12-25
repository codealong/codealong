//! Whether a session skips permission prompts, or one started would. Asked by send.rs,
//! agentmove.rs, engine/handover.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::Path;

use super::{Base, Ctx};
use crate::config::AccountCfg;
use crate::model::Session;

/// Whether a session skips permission prompts, or one started would.
pub trait Permissions: Base {
    /// Whether the live session skips permission prompts, as its own files say. A message it
    /// sends another session through Codealong may then claim that, as Claude Code's own
    /// messages between sessions claim their sender's permission class (send.rs). False when
    /// Codealong can't tell.
    fn skips_permission_prompts(&self, _ctx: &Ctx, session: &Session) -> bool {
        session.accept_all
    }

    /// Whether a new session started on `account` in `cwd` at `place` would start skipping
    /// permission prompts by default (via its configured wrapper command flags or account/repo
    /// settings), used to require user confirmation when an agent asks to move from a non-bypass
    /// session (agentmove.rs).
    fn starts_skipping_permissions(&self, _account: &AccountCfg, _cwd: &Path, _place: crate::start::Place) -> bool {
        false
    }

    /// Whether the adapter's configured launcher command (`account.command`) unconditionally
    /// bypasses permissions regardless of destination-worktree settings or config files — never
    /// reads relative paths or account defaults that a destination worktree could override.
    fn unconditionally_skips_permissions(&self, _account: &AccountCfg, _place: crate::start::Place) -> bool {
        false
    }

    /// Effective permission-bypass classification of a published session for handover fencing:
    /// `Some(true)` = confirmed skipping permissions / full access,
    /// `Some(false)` = confirmed not skipping permissions,
    /// `None` = unknown (unconfirmed predicted mode, unrecognized custom mode, or missing record).
    /// Harnesses whose display `SessionMode` can mask underlying permissions (such as Codex `Plan`
    /// over `danger-full-access` or `workspace-write` + `never` shown as `Other`) override this.
    fn effective_skips_permissions(&self, ctx: &Ctx, session: &Session) -> Option<bool> {
        if session.accept_all || self.skips_permission_prompts(ctx, session) {
            return Some(true);
        }
        self.effective_skips_permissions_without_account(session)
    }

    /// Fallback effective permission classification when the session's account has been removed
    /// from `config.toml`: inspects ONLY fields on `session` itself and never touches disk or
    /// relative paths. Harnesses whose display `SessionMode` can mask underlying bypass behavior
    /// (Codex `Plan`, hosted Antigravity `default`) return `None` when account files are absent.
    fn effective_skips_permissions_without_account(&self, session: &Session) -> Option<bool> {
        if session.accept_all {
            return Some(true);
        }
        let mode = session.mode.as_ref().filter(|m| !m.expected)?;
        match mode.kind {
            crate::model::ModeKind::Skips => Some(true),
            crate::model::ModeKind::Plan
            | crate::model::ModeKind::ReadOnly
            | crate::model::ModeKind::Asks
            | crate::model::ModeKind::Edits
            | crate::model::ModeKind::Auto => Some(false),
            crate::model::ModeKind::Other => None,
        }
    }
}
