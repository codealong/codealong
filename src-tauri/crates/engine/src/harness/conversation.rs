//! A session's panel: its conversation page by page, what it's writing ahead of its record, and the
//! calls of its turn. Asked by transcript.rs, actions/prompts.rs, cli/whoami.rs, cycle.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::{Base, Ctx};
use crate::model::Session;
use crate::transcript::Page;

/// A session's panel: its conversation page by page, what it's writing ahead of its record, and the
/// calls of its turn.
pub trait Conversation: Base {
    /// The session's conversation, a page back from `before` (from the newest when none).
    fn conversation(&self, _ctx: &Ctx, _session: &Session, _before: Option<u64>, _limit: usize) -> Result<Page> {
        bail!("Codealong can't read {} conversations yet.", self.harness().word())
    }

    /// What the session said and did after `after`.
    fn conversation_after(&self, _ctx: &Ctx, _session: &Session, _after: u64) -> Result<Page> {
        bail!("Codealong can't read {} conversations yet.", self.harness().word())
    }

    /// Full output of the clipped tool item at `(cursor, n)` in the session's record, loaded on
    /// demand when the call is expanded (`api::SESSION_TOOL_OUTPUT`).
    fn tool_output(&self, _ctx: &Ctx, _session: &Session, _cursor: u64, _n: u32) -> Result<Option<codealong_peer::api::ToolOutput>> {
        Ok(None)
    }

    /// What the session said and did at `cursor`, a place one of its items has: for the files a
    /// call there handed you or an agent reply linked in Markdown (`transcript::cited_at`).
    fn conversation_at(&self, _ctx: &Ctx, _session: &Session, _cursor: u64) -> Result<Vec<crate::transcript::Item>> {
        Ok(Vec::new())
    }

    /// What the session is writing that its record doesn't have yet, where the harness hands
    /// Codealong a reply as it's written: the panel shows it at the end of the conversation until
    /// the record catches up. Asked as a panel opens and as the record grows, so it only looks.
    fn writing(&self, _session: &Session) -> Option<String> {
        None
    }

    /// The whole input of each tool call the session made that has no result yet: the command
    /// it's running now, or the call waiting on you. The `codealong` command finds the session
    /// that runs it from these when no process above it is a session (caller.rs). The harness
    /// must have written the call before running it, which Claude Code doesn't always do
    /// (`.claude/rules/claude-code.md`).
    fn open_calls(&self, _ctx: &Ctx, _session: &Session) -> Vec<String> {
        Vec::new()
    }

    /// The whole input of each tool call of the session's turn, answered or not:
    /// `codealong browser mcp` finds the session that made a browser call among these when no
    /// process above it is the session's (devtools.rs `browser_pages_on`), and the call may be
    /// answered by the time it asks. The open ones where a harness says no more.
    fn turn_calls(&self, ctx: &Ctx, session: &Session) -> Vec<String> {
        self.open_calls(ctx, session)
    }
}
