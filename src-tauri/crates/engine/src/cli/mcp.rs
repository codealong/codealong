//! `codealong bot mcp <id> --n <n>`: Codealong's own MCP server for a bot's session, over stdio,
//! which the session's harness is handed as it starts or resumes (`harness::BotTools`). Its tools
//! are `codealong bot say` and `bot status` (bots/mod.rs `Op::Say`, `Op::Status`), spoken for the
//! bot by its session numbered `n` while that's the bot's session now: one taken over from can't
//! speak for it. A session that's just started may not be on the board yet when it first speaks,
//! so a call waits a moment for it.
//!
//! The protocol is what a harness asks of a server that has tools and nothing else: `initialize`,
//! `tools/list`, `tools/call` and `ping`, one JSON-RPC message a line; stdout is the harness's
//! connection, so nothing else is written there.

use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::client::Client;
use crate::bots::{self, Op, OpResult};
use crate::bots::tools::BotTools;
use crate::model::Board;
use crate::util::now_ms;

/// The protocol version answered when the harness asks for none.
const PROTOCOL: &str = "2025-06-18";
/// How long a call waits for the session it's from to show on the board.
const SHOWS: Duration = Duration::from_secs(15);

/// What the server tells the harness its tools are for.
const INSTRUCTIONS: &str = "Your conversation with your user, as Codealong's bot: say what finished, failed or changed the plan, or ask what none of your helpers is already asking, and keep your status line current.";

/// Runs the server until the harness lets go of it (its stdin ends). The exit code is 0.
pub(super) fn bot_mcp(bot: &str, n: u32) -> i32 {
    let tools = BotTools { bot: bot.to_string(), n };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        // A line that isn't a message (a harness's blank keep-alive) is passed over.
        let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let Some(reply) = answer(&msg, &|tool, args| call(&tools, tool, args)) else { continue };
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    0
}

/// The answer to one message: none for a notification (no `id`) or for what isn't a request.
/// `call` runs a tool: its words, or why it couldn't.
fn answer(msg: &Value, call: &dyn Fn(&str, &Value) -> Result<String, String>) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method")?.as_str()?;
    let result = match method {
        "initialize" => json!({
            "protocolVersion": msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": BotTools::SERVER, "version": crate::APP_VERSION },
            "instructions": INSTRUCTIONS,
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or_default();
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
            match call(name, &args) {
                Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                Err(why) => json!({ "content": [{ "type": "text", "text": why }], "isError": true }),
            }
        }
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("There's no method {method}.") } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Its tools, as `tools/list` lists them: what the bot's prompt says of `codealong bot say` and
/// `bot status` (bots/prompt.rs), for an agent that reads only this.
fn tools() -> Value {
    json!([
        {
            "name": "say",
            "description": "Say something to your user, in your conversation with them: what finished, failed or changed the plan, or a question none of your helpers is already asking. Never pass on a helper's question (your user sees it on the helper), nor say you're still at work. Your last words in a turn your user started are your reply already: don't say them again.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "What to say, in Markdown." },
                    "about": { "type": "array", "items": { "type": "string" }, "description": "What it's about, shown as links under it: sessions by key, todos and schedules by id, PRs by address." },
                },
                "required": ["text"],
            },
        },
        {
            "name": "ask",
            "description": "Ask your user something none of your helpers is already asking, with the choices you'd offer; they can write their own answer too. It doesn't stop you: go on with what doesn't wait on it. You're in their Needs you until they answer, and their answer comes to you as a message from them, with your question.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "question": { "type": "string", "description": "The question, in Markdown." },
                    "choices": { "type": "array", "items": { "type": "string" }, "description": "The choices to offer, a few words each." },
                },
                "required": ["question"],
            },
        },
        {
            "name": "status",
            "description": "Set your one-line status, which your user sees under your name and on your row in their list: what's at work, what waits on them, what's next (\"2 at work · 1 asks you · next sweep 9:00\"). Keep it current as that changes.",
            "inputSchema": {
                "type": "object",
                "properties": { "line": { "type": "string", "description": "The line." } },
                "required": ["line"],
            },
        },
    ])
}

/// Runs tool `tool` for the bot's session `tools.n`: what it said, or why it didn't.
fn call(tools: &BotTools, tool: &str, args: &Value) -> Result<String, String> {
    let op = op_of(tool, args)?;
    let (key, board, cfg) = speaker(tools)?;
    match bots::apply_op(op, Some(&key), Some(&board), &cfg, now_ms()).map_err(crate::util::words)? {
        OpResult::Said(e) if e.kind == bots::voice::Kind::Ask => Ok("Asked, in your conversation with your user: their answer comes to you as a message.".into()),
        OpResult::Said(_) => Ok("Said, in your conversation with your user.".into()),
        OpResult::Status(s) => Ok(format!("Your status: {}", s.line)),
        _ => Ok("Done.".into()),
    }
}

/// What tool `tool` does with `args`.
fn op_of(tool: &str, args: &Value) -> Result<Op, String> {
    let text = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).ok_or_else(|| format!("Say what with `{name}`."));
    match tool {
        "say" => {
            let about = args.get("about").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            Ok(Op::Say { text: text("text")?, about })
        }
        "status" => Ok(Op::Status { line: text("line")? }),
        "ask" => {
            let choices = args.get("choices").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
            Ok(Op::Ask { question: text("question")?, choices })
        }
        _ => Err(format!("There's no tool {tool}.")),
    }
}

/// The bot's session numbered `n`, while it's the bot's now, as what's saved has it (bots.json and
/// the schedules' runs, which the board marks its sessions by), with the board and settings it
/// speaks by: Codealong's server's board, started as any command starts it when none answers.
/// Waited for a moment, as a session that's just started is the bot's once it shows, within
/// seconds of its first words.
fn speaker(tools: &BotTools) -> Result<(String, Board, crate::config::Config), String> {
    let deadline = Instant::now() + SHOWS;
    let key = loop {
        let owned = crate::bots::sessions(&crate::bots::load().map_err(crate::util::words)?, &crate::schedules::load_runs().map_err(crate::util::words)?);
        match speaker_in(&owned, tools) {
            Ok(key) => break key,
            Err(Wait::Gone(why)) => return Err(why),
            Err(Wait::NotYet(why)) if Instant::now() >= deadline => return Err(why),
            Err(Wait::NotYet(_)) => std::thread::sleep(Duration::from_millis(500)),
        }
    };
    let mut c = Client::new(false, super::may_start_server(), false);
    let cfg = c.cfg().map_err(crate::util::words)?.clone();
    let board = c.raw_board().map_err(crate::util::words)?.clone();
    Ok((key, board, cfg))
}

/// Why a call can't speak for the bot: for good, or until its session shows.
#[derive(Debug, PartialEq)]
enum Wait {
    Gone(String),
    NotYet(String),
}

/// The key of the bot's session numbered `tools.n` among the bots' sessions (`owned`, by key:
/// `bots::sessions`), while it's the bot's now.
fn speaker_in(owned: &std::collections::HashMap<String, crate::model::SessionBot>, tools: &BotTools) -> Result<String, Wait> {
    match owned.iter().find(|(_, b)| b.id == tools.bot && b.current) {
        Some((key, b)) if b.n.max(1) == tools.n => Ok(key.clone()),
        Some((_, b)) if b.n > tools.n => Err(Wait::Gone(format!("This session isn't {}'s any more: session {} took over, which speaks for it now.", b.name, b.n))),
        // Its session before this one is still the bot's until this one shows.
        _ => Err(Wait::NotYet("This session isn't its bot's yet, as Codealong has it, so it can't speak for it. Try again in a moment, or use `codealong bot say`.".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;
    use crate::model::{Session, SessionBot};

    fn bot_session(key: &str, n: u32, current: bool) -> Session {
        Session { bot: Some(SessionBot { id: "b-sec".into(), slug: "security".into(), name: "Security".into(), n, current, ..SessionBot::default() }), ..session(key) }
    }

    /// The protocol as a harness speaks it: the handshake, the tools listed, a call answered with
    /// its words or with why it couldn't, notifications and answers left unanswered, and a method
    /// it doesn't have turned down.
    #[test]
    fn it_answers_a_harness_as_an_mcp_server_with_tools() {
        let call = |tool: &str, args: &Value| if tool == "say" { Ok(format!("said {}", args["text"])) } else { Err(format!("no {tool}")) };
        let ask = |msg: Value| answer(&msg, &call);
        let init = ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).unwrap();
        assert_eq!((init["id"].clone(), init["result"]["protocolVersion"].clone(), init["result"]["serverInfo"]["name"].clone()), (json!(1), json!("2025-03-26"), json!("codealong-bot")));
        assert!(init["result"]["capabilities"]["tools"].is_object());
        assert_eq!(ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })), None, "a notification");
        assert_eq!(ask(json!({ "jsonrpc": "2.0", "id": 7, "result": {} })), None, "an answer");
        let listed = ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, BotTools::TOOLS);
        let said = ask(json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/call", "params": { "name": "say", "arguments": { "text": "Done." } } })).unwrap();
        assert_eq!((said["id"].clone(), said["result"]["content"][0]["text"].clone(), said["result"].get("isError")), (json!("a"), json!("said \"Done.\""), None));
        let failed = ask(json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "ask", "arguments": {} } })).unwrap();
        assert_eq!((failed["result"]["isError"].clone(), failed["result"]["content"][0]["text"].clone()), (json!(true), json!("no ask")));
        assert_eq!(ask(json!({ "jsonrpc": "2.0", "id": 4, "method": "ping" })).unwrap()["result"], json!({}));
        assert_eq!(ask(json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" })).unwrap()["error"]["code"], json!(-32601));
    }

    #[test]
    fn its_tools_are_the_bots_say_and_status() {
        assert_eq!(op_of("say", &json!({ "text": " Rotated. ", "about": ["claude:claude:k", 3] })).unwrap(), Op::Say { text: "Rotated.".into(), about: vec!["claude:claude:k".into()] });
        assert_eq!(op_of("status", &json!({ "line": "2 at work" })).unwrap(), Op::Status { line: "2 at work".into() });
        assert!(op_of("say", &json!({ "text": "  " })).is_err());
        assert!(op_of("status", &json!({})).is_err());
        assert_eq!(op_of("ask", &json!({ "question": "Upgrade now?", "choices": ["Upgrade", "Wait"] })).unwrap(), Op::Ask { question: "Upgrade now?".into(), choices: vec!["Upgrade".into(), "Wait".into()] });
        assert!(op_of("ask", &json!({})).is_err());
        assert!(op_of("rm", &json!({})).is_err());
    }

    /// It speaks for the bot by its session numbered `n` while that's the bot's now, as what's
    /// saved has it; one that took over from it speaks instead, and one that hasn't shown yet is
    /// waited for.
    #[test]
    fn it_speaks_for_the_bot_by_its_session_now_only() {
        let tools = BotTools { bot: "b-sec".into(), n: 14 };
        let owned = |sessions: Vec<Session>| sessions.into_iter().filter_map(|s| Some((s.key.clone(), s.bot?))).collect::<std::collections::HashMap<_, _>>();
        assert_eq!(speaker_in(&owned(vec![bot_session("before", 13, false), bot_session("now", 14, true)]), &tools), Ok("now".into()));
        assert!(matches!(speaker_in(&owned(vec![bot_session("later", 15, true)]), &tools), Err(Wait::Gone(_))));
        assert!(matches!(speaker_in(&owned(vec![bot_session("before", 13, true)]), &tools), Err(Wait::NotYet(_))), "not shown yet: 13 is still the bot's");
        assert!(matches!(speaker_in(&owned(vec![session("plain")]), &tools), Err(Wait::NotYet(_))));
        // A bot's first session, numbered 1, is the one it marks 0 before it's counted.
        assert_eq!(speaker_in(&owned(vec![bot_session("first", 0, true)]), &BotTools { bot: "b-sec".into(), n: 1 }), Ok("first".into()));
    }
}
