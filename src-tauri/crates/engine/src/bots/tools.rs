//! A bot's session's own tools: Codealong's MCP server for it (`codealong bot mcp <id> --n <n>`,
//! cli/mcp.rs), whose tools say something in the bot's conversation and set its status line, as
//! `codealong bot say` and `bot status` do. Handed to the session as it starts or resumes, where its
//! harness takes a server for one session (Claude Code's `--mcp-config`, claude/start.rs
//! `tools_args`; an ACP agent's `session/new` and `session/load`, acp.rs `session_params`), never in
//! an account's settings, where every session would have it. It speaks for the bot only while the
//! session numbered `n` is the bot's.

use crate::schedules::Runs;

/// A bot's session's tools, and the server that serves them, need nothing above them:
/// codealong-model's bots.rs, with the rest of what a bot is.
pub use codealong_model::bots::BotTools;

/// The tools of session `key` while it's a bot's session now, as what's saved has it: for its agent
/// to run again as it reads the session again (acp.rs).
pub fn tools_for(key: &str) -> Option<BotTools> {
    tools_in(&super::load().ok()?, &crate::schedules::load_runs().ok()?, key)
}

pub(super) fn tools_in(bots: &super::File, runs: &Runs, key: &str) -> Option<BotTools> {
    super::sessions(bots, runs).remove(key).filter(|b| b.current).map(|b| BotTools { bot: b.id, n: b.n, asks_first: b.asks_first })
}
