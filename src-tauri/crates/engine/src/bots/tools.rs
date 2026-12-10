//! A bot's session's own tools: Codealong's MCP server for it (`codealong bot mcp <id> --n <n>`,
//! cli/mcp.rs), whose tools say something in the bot's conversation and set its status line, as
//! `codealong bot say` and `bot status` do. Handed to the session as it starts or resumes, where its
//! harness takes a server for one session (Claude Code's `--mcp-config`, claude/start.rs
//! `tools_args`; an ACP agent's `session/new` and `session/load`, acp.rs `session_params`), never in
//! an account's settings, where every session would have it. It speaks for the bot only while the
//! session numbered `n` is the bot's.

use serde_json::{json, Value};

use crate::model::Session;
use crate::schedules::Runs;

/// A bot's session's tools: the bot's, by its id, and the session's number among the bot's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotTools {
    pub bot: String,
    pub n: u32,
}

impl BotTools {
    /// The server's name, which its tools go by (`mcp__codealong-bot__say` in Claude Code).
    pub const SERVER: &'static str = "codealong-bot";
    /// Its tools.
    pub const TOOLS: [&'static str; 5] = ["say", "ask", "asks", "dismiss_ask", "status"];

    /// The tools of a bot's session now (`Session::bot`), as it resumes; none for any other.
    pub fn of(s: &Session) -> Option<BotTools> {
        s.bot.as_ref().filter(|b| b.current).map(|b| BotTools { bot: b.id.clone(), n: b.n.max(1) })
    }

    /// The command that runs the server: this binary, as its path reads once links are followed,
    /// which a relaunched Codealong keeps.
    pub fn command(&self) -> (String, Vec<String>) {
        let exe = crate::serve::this_binary().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "codealong".into());
        (exe, vec!["bot".into(), "mcp".into(), self.bot.clone(), "--n".into(), self.n.to_string()])
    }

    /// The server as MCP's clients name one run over stdio (an ACP agent's `mcpServers` entry).
    pub fn stdio_server(&self) -> Value {
        let (command, args) = self.command();
        json!({ "name": Self::SERVER, "command": command, "args": args, "env": [] })
    }
}

/// The tools of session `key` while it's a bot's session now, as what's saved has it: for its agent
/// to run again as it reads the session again (acp.rs).
pub fn tools_for(key: &str) -> Option<BotTools> {
    tools_in(&super::load().ok()?, &crate::schedules::load_runs().ok()?, key)
}

pub(super) fn tools_in(bots: &super::File, runs: &Runs, key: &str) -> Option<BotTools> {
    super::sessions(bots, runs).remove(key).filter(|b| b.current).map(|b| BotTools { bot: b.id, n: b.n })
}
