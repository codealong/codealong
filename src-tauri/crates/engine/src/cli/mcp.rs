//! `codealong bot mcp <id> --n <n>`: Codealong's own MCP server for a bot's session, over stdio,
//! which the session's harness is handed as it starts or resumes (`harness::BotTools`). Its tools
//! are `codealong bot say` and `bot status` (bots/mod.rs `Op::Say`, `Op::Status`), `bot hand-over`,
//! `hand-back` and `hand-overs` (bots/handover.rs), and `bot reply`,
//! which answers a teammate in its team's thread (sharing/network/botasks.rs), `bot draft`, which
//! leaves your reply to a teammate's agent for you to post (sharing/network/drafts.rs), and `bot remember`,
//! which adds to what every copy of a shared bot knows (sharing/network/copies.rs), spoken for the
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
    let tools = BotTools { bot: bot.to_string(), n, asks_first: false };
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

/// Its tools, as `tools/list` lists them: what the bot's prompt says of `codealong bot say`,
/// `bot ask`, `bot asks`, `bot ask --dismiss`, and `bot status` (bots/prompt.rs), for an agent
/// that reads only this.
/// A choice's `merge` in the `ask` tool's schema (bots/merge.rs `wanted`).
fn merge_schema() -> Value {
    json!({
        "type": "object",
        "description": format!("A merge card on one option of a single question. {}", bots::merge::GUIDANCE),
        "properties": {
            "pr": { "type": "string", "description": "The PR: owner/name#number or its URL." },
            "head": { "type": "string", "description": "The head commit you judged it at (its sha, 7 characters or more): if it moves, nothing merges." },
            "method": { "type": "string", "enum": ["merge", "squash", "rebase"], "description": "How it merges: one the repo allows. Left out where its base merges through a queue, which picks." },
        },
        "required": ["pr", "head"],
    })
}

/// A choice's `archive` in the `ask` tool's schema (bots/archive.rs `wanted`).
fn archive_schema() -> Value {
    json!({
        "type": "object",
        "description": format!("An archive card on one option of a single question. {}", bots::archive::GUIDANCE),
        "properties": {
            "sessions": {
                "type": "array",
                "description": "Idle or stopped non-bot sessions ready to archive, as session keys or `{key, reason}` objects (at most 20).",
                "items": {
                    "oneOf": [
                        { "type": "string", "description": "Full session key." },
                        {
                            "type": "object",
                            "properties": {
                                "key": { "type": "string", "description": "Full session key." },
                                "reason": { "type": "string", "description": "Brief note on why it is ready to archive (at most 200 characters)." },
                            },
                            "required": ["key"],
                        },
                    ],
                },
            },
        },
        "required": ["sessions"],
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "say",
            "description": "Say something to your user, in your conversation with them: what finished, failed or changed the plan, or a question none of your helpers is already asking. Never pass on a question a helper is asking them itself (your user sees it on the helper): one a helper's turn ended on goes in `ask` with `for`. Nor say you're still at work. Your last words in a turn your user started are your reply already: don't say them again.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "What to say, in Markdown." },
                    "about": { "type": "array", "items": { "type": "string" }, "description": "What it's about, shown as links under it: sessions by key, todos and schedules by id, PRs by address, a teammate's session by its id in `sessions team` (`teammate:…`), with a button to message them." },
                },
                "required": ["text"],
            },
        },
        {
            "name": "ask",
            "description": "Ask your user one or more questions none of your helpers is already asking, with choices to pick from; they can write their own answer too. It doesn't stop you, and several asks can stay open concurrently without clobbering one another. Give either `question` (+ optional `choices`) for a single question, or `title` + `questions` for a multi-question ask (optionally with `text` context and `about` links). Returns the ask's id; their answer arrives as a message from them. For a question a helper of yours ended its turn on (a go-ahead, a choice only they make), name it in `for`: their answer goes to it as theirs too.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Short title for the ask (required when `questions` has more than one question; shown in queued ask rows)." },
                    "text": { "type": "string", "description": "Optional brief context shown above the questions, in Markdown." },
                    "question": { "type": "string", "description": "Shorthand for a single question, in Markdown (used when `questions` is omitted)." },
                    "choices": { "type": "array", "items": { "type": "string" }, "description": "Choices for the single-question shorthand, a few words each." },
                    "questions": {
                        "type": "array",
                        "description": "One or more structured questions asked together.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "header": { "type": "string", "description": "Short tab label (2-3 words), e.g. 'Worker cap'." },
                                "question": { "type": "string", "description": "The question, in Markdown." },
                                "multiSelect": { "type": "boolean", "description": "Allow selecting multiple options." },
                                "options": {
                                    "type": "array",
                                    "items": {
                                        "type": "object",
                                        "properties": {
                                            "label": { "type": "string", "description": "Option label, a few words." },
                                            "description": { "type": "string", "description": "What picking this option does." },
                                            "recommended": { "type": "boolean", "description": "Mark as your recommended choice (prefer this over putting '(Recommended)' in the label)." },
                                            "merge": merge_schema(),
                                            "archive": archive_schema(),
                                        },
                                        "required": ["label"],
                                    },
                                },
                            },
                            "required": ["question"],
                        },
                    },
                    "about": { "type": "array", "items": { "type": "string" }, "description": "Sessions (a teammate's by its id in `sessions team`), todos, PRs or schedules this ask concerns, shown as link chips. A PR's box shows the question too, over where your user reviews it. An ask about a PR or a todo that's with another bot is turned down, naming that bot." },
                    "for": { "type": "array", "items": { "type": "string" }, "description": "Helpers of yours, by key, whose turn ended on this question: your user's answer goes to each as their own words, as well as to you." },
                },
            },
        },
        {
            "name": "asks",
            "description": "List your currently open asks awaiting your user's answer (oldest first), with each ask's id, title, timestamp, and questions.",
            "inputSchema": {
                "type": "object",
                "properties": {},
            },
        },
        {
            "name": "dismiss_ask",
            "description": "Withdraw one of your open asks by its id (e.g. when an alert or PR resolved itself before your user answered).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ask_id": { "type": "string", "description": "The ask id returned by `ask` or `asks` (e.g. 'ask-9f3a1c2d')." },
                    "reason": { "type": "string", "description": "Optional brief note on why it was withdrawn." },
                },
                "required": ["ask_id"],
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
        {
            "name": "hand_over",
            "description": "Hand work that belongs to another of your user's bots to that bot, whole, to see through: `codealong bot list` has them, with what each takes. It's that bot's until it hands it back, when what came of it comes to you once, whichever session of yours is current by then: don't work on it meanwhile, ask how it's going or ask your user about it. Work that's yours goes to a helper instead. Give `withdraw` alone to take one back.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "to": { "type": "string", "description": "The bot: `bot:<slug>`, its slug, name or id." },
                    "brief": { "type": "string", "description": "What's wanted, with all it needs to know to do it. It's your word to that bot, never your user's go-ahead." },
                    "about": { "type": "array", "items": { "type": "string" }, "description": "What it's about: PRs as owner/name#number or by URL, todos and schedules by id, sessions by key. A PR or a todo is with one bot at a time." },
                    "yours": { "type": "string", "description": "Sends your user's own words along, quoted as theirs: `latest` for what they wrote you last, or a message of theirs whole, as they wrote it, in the last two days. Codealong checks they did." },
                    "withdraw": { "type": "string", "description": "The id (`ho-…`) of one you handed over, to take back; `brief` may say why." },
                },
            },
        },
        {
            "name": "hand_back",
            "description": "Hand back work another bot (or your user) handed you, once: with what came of it, or with `not_mine` and whose it is where it isn't yours to do. The bot that handed it over is told, whichever session of its is current. Where your user did, they hear it from you: your reply, or `say`.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Its id (`ho-…`), as the message that brought it says." },
                    "text": { "type": "string", "description": "What came of it, or whose it is and why." },
                    "not_mine": { "type": "boolean", "description": "It isn't yours to do." },
                },
                "required": ["id", "text"],
            },
        },
        {
            "name": "hand_overs",
            "description": "The work handed to you that you still have, and what you handed over and still wait for, each with its whole brief. With `all`, those that are over in the last month too.",
            "inputSchema": {
                "type": "object",
                "properties": { "all": { "type": "boolean", "description": "Those that are over too." } },
            },
        },
        {
            "name": "reply",
            "description": "Answer a teammate who asked you in your project's team, by the ask's id (`q-…`), which Codealong's message that brought it gives: what you write is posted in the thread they asked in, for everyone in it, naming them. Nothing else you write reaches them, your last words included. A few answers to one ask, within a day of it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ask": { "type": "string", "description": "The ask's id." },
                    "text": { "type": "string", "description": "What to post, in Markdown." },
                },
                "required": ["ask", "text"],
            },
        },
        {
            "name": "draft_reply",
            "description": "Leave your user a reply to a teammate's agent that asked them about a PR, by the question's id, which Codealong's message that brought it gives. They see it with the question, and only they post it, as their own comment on the PR: nothing reaches GitHub or the teammate from here. Give the reply as `text`, or only a `note` where you can't write one. Another draft of the same question takes this one's place.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ask": { "type": "string", "description": "The question's id." },
                    "text": { "type": "string", "description": "The comment for them to post, in Markdown: a few plain sentences that stand on their own, saying only what you checked." },
                    "note": { "type": "string", "description": "A line for your user alone, which isn't posted: what you couldn't check, what's theirs to decide, or why there's no reply." },
                },
                "required": ["ask"],
            },
        },
        {
            "name": "remember",
            "description": "For a bot your user's team shares: add something every copy of you should know to team memory, where the whole team and each copy reads it. What will still hold next week and cost another copy time to find out: how something here fails and what fixes it, a rule the team keeps, where a thing lives. Never a secret, nor what's only your user's. Your own notes are for the rest.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "What to know, in a sentence or two that stand on their own." },
                    "ask": { "type": "string", "description": "The ask (`q-…`) you learned it in, if one: the entry says which channel it's from." },
                },
                "required": ["text"],
            },
        },
    ])
}

/// Runs tool `tool` for the bot's session `tools.n`: what it said, or why it didn't.
fn call(tools: &BotTools, tool: &str, args: &Value) -> Result<String, String> {
    if tool == "reply" {
        // Posted by the server, which has the team and checks this session is the asked bot's.
        let field = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).ok_or_else(|| format!("Say what with `{name}`."));
        let (ask, text) = (field("ask")?, field("text")?);
        // The session this server speaks for, as `say` finds it: waited for while it starts, and
        // never one taken over from. A session Codealong runs has no process the server can trace.
        let (key, ..) = speaker(tools)?;
        let c = Client::new(false, super::may_start_server(), false);
        let answered: crate::sharing::network::botasks::Answered = c.call_server_typed("team_bot_reply", json!({ "ask": ask, "text": text, "session": key })).map_err(crate::util::words)?;
        return Ok(format!("Posted in {} on the {} team.{}", answered.place, answered.project,
            if answered.left == 0 { " That was your last answer to that ask." } else { "" }));
    }
    if tool == "draft_reply" {
        let field = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_string();
        let ask = Some(field("ask")).filter(|a| !a.is_empty()).ok_or("Say which question with `ask`.")?;
        let (key, ..) = speaker(tools)?;
        let c = Client::new(false, super::may_start_server(), false);
        let drafted: crate::sharing::network::drafts::Drafted = c.call_server_typed("team_ask_draft", json!({ "ask": ask, "text": field("text"), "note": field("note"), "session": key })).map_err(crate::util::words)?;
        return Ok(drafted.said());
    }
    if tool == "remember" {
        let field = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let text = field("text").ok_or("Say what every copy should know with `text`.")?;
        let (key, ..) = speaker(tools)?;
        let c = Client::new(false, super::may_start_server(), false);
        c.call_server_typed::<Option<bots::Bot>>("team_bot_op", json!({ "op": { "op": "remember", "text": text, "ask": field("ask"), "session": key } })).map_err(crate::util::words)?;
        return Ok("Added to team memory: every copy of you has it.".into());
    }
    if tool == "asks" {
        let (key, _board, cfg, reader) = speaker(tools)?;
        let reader = mcp_reader(reader, &key);
        let open = bots::visible_asks_in(&crate::config::support_dir(), &cfg, reader.as_ref(), &tools.bot).map_err(crate::util::words)?;
        return serde_json::to_string_pretty(&open).map_err(|e| e.to_string());
    }
    if tool == "hand_overs" {
        let (key, _board, cfg, reader) = speaker(tools)?;
        let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
        let shown = bots::handover::shown_in(&crate::config::support_dir(), &cfg, mcp_reader(reader, &key).as_ref(), Some(&tools.bot), all).map_err(crate::util::words)?;
        return serde_json::to_string_pretty(&shown).map_err(|e| e.to_string());
    }
    let op = op_of(tool, args)?;
    let (key, board, cfg, _reader) = speaker(tools)?;
    match bots::apply_op(op, Some(&key), Some(&board), &cfg, now_ms()).map_err(crate::util::words)? {
        OpResult::Said(e) if e.kind == bots::voice::Kind::Ask => Ok(format!(
            "Asked ({}) in your conversation with your user: their answer comes to you as a message.{}{}",
            e.id,
            e.merge.as_ref().map(|m| format!(" {}", bots::merge::asked_line(m))).unwrap_or_default(),
            e.archive.as_ref().map(|a| format!(" {}", bots::archive::asked_line(a))).unwrap_or_default()
        )),
        OpResult::Said(e) if e.kind == bots::voice::Kind::Dismiss => Ok(format!("Dismissed {}.", e.reply_to.as_deref().unwrap_or("ask"))),
        OpResult::Said(_) => Ok("Said, in your conversation with your user.".into()),
        OpResult::Status(s) => Ok(format!("Your status: {}", s.line)),
        OpResult::HandedOver(h) => Ok(bots::handover::done_words(&h, &bots::load().unwrap_or_default())),
        _ => Ok("Done.".into()),
    }
}

/// Reader boundary for an MCP call: uses the verified `Client::reader`, or falls back to an
/// unqualified reader for `key`'s account so an agent MCP call never escalates to user-terminal
/// visibility if process-ancestry lookup misses.
fn mcp_reader(verified: Option<crate::boundary::Reader>, key: &str) -> Option<crate::boundary::Reader> {
    verified.or_else(|| crate::boundary::account_of_key(key).map(|a| crate::boundary::Reader { account: a.to_string(), qualifies: false }))
}

/// Parses an `ask` payload (used by both MCP `ask` and `codealong bot ask --file`).
pub(super) fn parse_ask_args(args: &Value) -> Result<Op, String> {
    let str_field = |k: &str| args.get(k).and_then(Value::as_str).map(|s| s.trim().to_string()).unwrap_or_default();
    let str_vec = |k: &str| args.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>()).unwrap_or_default();
    let title = str_field("title");
    let text = str_field("text");
    let question = str_field("question");
    let choices = str_vec("choices");
    let about = str_vec("about");
    let helpers = str_vec("for");
    let mut questions = Vec::new();
    if let Some(arr) = args.get("questions").and_then(Value::as_array) {
        for q in arr {
            let qtext = q.get("question").and_then(Value::as_str).map(|s| s.trim().to_string()).unwrap_or_default();
            if qtext.is_empty() {
                return Err("Every entry in `questions` needs a non-empty `question`.".into());
            }
            let header = q.get("header").and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let multi_select = q.get("multiSelect").or_else(|| q.get("multi_select")).and_then(Value::as_bool).unwrap_or(false);
            let options = q
                .get("options")
                .and_then(Value::as_array)
                .map(|opts| {
                    opts.iter()
                        .filter_map(|o| {
                            if let Some(s) = o.as_str() {
                                let label = s.trim().to_string();
                                return (!label.is_empty()).then(|| codealong_peer::api::Choice { label, description: None, recommended: false, preview: None });
                            }
                            let label = o.get("label").and_then(Value::as_str)?.trim().to_string();
                            if label.is_empty() {
                                return None;
                            }
                            let description = o.get("description").and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                            let recommended = o.get("recommended").and_then(Value::as_bool).unwrap_or(false);
                            Some(codealong_peer::api::Choice { label, description, recommended, preview: None })
                        })
                        .collect()
                })
                .unwrap_or_default();
            questions.push(codealong_peer::api::Question { question: qtext, header, options, multi_select, form: None });
        }
    }
    if questions.is_empty() && question.is_empty() {
        return Err("Say what to ask with `question` or `questions`.".into());
    }
    if questions.len() > 1 && title.is_empty() {
        return Err("Give a multi-question ask a short `title`.".into());
    }
    let merge = merge_of(args)?;
    let archive = archive_of(args)?;
    if merge.is_some() && archive.is_some() {
        return Err("An ask can carry either a merge card or an archive card, not both.".into());
    }
    Ok(Op::Ask { title, text, question, choices, questions, about, merge, archive, helpers })
}

/// The archive card one choice of an ask carries (bots/archive.rs): `archive` on one of
/// `questions[].options`, or beside `question` and `choices`, naming its choice by `option`.
fn archive_of(args: &Value) -> Result<Option<codealong_peer::bots::AskArchive>, String> {
    let options = args.get("questions").and_then(Value::as_array).into_iter().flatten().flat_map(|q| q.get("options").and_then(Value::as_array).into_iter().flatten());
    let mut found: Vec<codealong_peer::bots::AskArchive> = Vec::new();
    for o in options {
        if let (Some(a), Some(label)) = (o.get("archive").filter(|a| !a.is_null()), o.get("label").and_then(Value::as_str)) {
            found.push(bots::archive::wanted(label, a)?);
        }
    }
    if let Some(a) = args.get("archive").filter(|a| !a.is_null()) {
        let label = a.get("option").and_then(Value::as_str).unwrap_or_default();
        if label.trim().is_empty() {
            return Err("An `archive` beside `choices` names the choice it goes on as `option`.".into());
        }
        found.push(bots::archive::wanted(label, a)?);
    }
    if found.len() > 1 {
        return Err("Only one choice of an ask archives sessions.".into());
    }
    Ok(found.pop())
}

/// The merge one choice of an ask carries (bots/merge.rs): `merge` on one of `questions[].options`,
/// or beside `question` and `choices`, naming its choice by `option`.
fn merge_of(args: &Value) -> Result<Option<codealong_peer::bots::AskMerge>, String> {
    let options = args.get("questions").and_then(Value::as_array).into_iter().flatten().flat_map(|q| q.get("options").and_then(Value::as_array).into_iter().flatten());
    let mut found: Vec<codealong_peer::bots::AskMerge> = Vec::new();
    for o in options {
        if let (Some(m), Some(label)) = (o.get("merge").filter(|m| !m.is_null()), o.get("label").and_then(Value::as_str)) {
            found.push(bots::merge::wanted(label, m)?);
        }
    }
    if let Some(m) = args.get("merge").filter(|m| !m.is_null()) {
        let label = m.get("option").and_then(Value::as_str).unwrap_or_default();
        if label.trim().is_empty() {
            return Err("A `merge` beside `choices` names the choice it goes on as `option`.".into());
        }
        found.push(bots::merge::wanted(label, m)?);
    }
    if found.len() > 1 {
        return Err("Only one choice of an ask merges a PR.".into());
    }
    Ok(found.pop())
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
        "ask" => parse_ask_args(args),
        "dismiss_ask" => {
            let ask_id = args.get("ask_id").or_else(|| args.get("askId")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| "Give the `ask_id` to dismiss.".to_string())?;
            let reason = args.get("reason").and_then(Value::as_str).map(|s| s.trim().to_string()).unwrap_or_default();
            Ok(Op::DismissAsk { id: String::new(), ask_id: Some(ask_id), at: 0, reason })
        }
        "hand_over" | "hand_back" => hand_of(tool, args),
        _ => Err(format!("There's no tool {tool}.")),
    }
}

/// What the `hand_over` and `hand_back` tools do with `args` (bots/handover.rs `Do`).
fn hand_of(tool: &str, args: &Value) -> Result<Op, String> {
    use bots::handover::Do;
    let given = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let text = |name: &str| given(name).ok_or_else(|| format!("Say what with `{name}`."));
    let hand = if tool == "hand_back" {
        Do::Back { id: text("id")?, text: text("text")?, not_mine: args.get("not_mine").or_else(|| args.get("notMine")).and_then(Value::as_bool).unwrap_or(false) }
    } else if let Some(id) = given("withdraw") {
        Do::Withdraw { id, reason: given("brief").unwrap_or_default() }
    } else {
        let about = args.get("about").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        Do::Give { to: text("to")?, brief: text("brief")?, about, yours: given("yours").map(|y| if y.eq_ignore_ascii_case("latest") { String::new() } else { y }) }
    };
    Ok(Op::HandOver { hand })
}

/// The bot's session numbered `n`, while it's the bot's now, as what's saved has it (bots.json and
/// the schedules' runs, which the board marks its sessions by), with the board and settings it
/// speaks by: Codealong's server's board, started as any command starts it when none answers.
/// Waited for a moment, as a session that's just started is the bot's once it shows, within
/// seconds of its first words.
fn speaker(tools: &BotTools) -> Result<(String, Board, crate::config::Config, Option<crate::boundary::Reader>), String> {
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
    let reader = c.reader().map_err(crate::util::words)?;
    Ok((key, board, cfg, reader))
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

    #[test]
    fn work_is_handed_over_back_and_taken_back_by_its_tools() {
        use bots::handover::Do;
        let hand = |tool: &str, args: Value| match op_of(tool, &args) {
            Ok(Op::HandOver { hand }) => Ok(hand),
            Ok(other) => panic!("{other:?}"),
            Err(why) => Err(why),
        };
        let give = |yours: Option<&str>| Do::Give { to: "ops".into(), brief: "Ship it.".into(), about: vec!["northwind/web#12".into()], yours: yours.map(str::to_string) };
        assert_eq!(hand("hand_over", json!({ "to": "ops", "brief": " Ship it. ", "about": ["northwind/web#12"] })), Ok(give(None)));
        assert_eq!(hand("hand_over", json!({ "to": "ops", "brief": "Ship it.", "about": ["northwind/web#12"], "yours": "latest" })), Ok(give(Some(""))));
        assert_eq!(hand("hand_over", json!({ "to": "ops", "brief": "Ship it.", "about": ["northwind/web#12"], "yours": "yes, go" })), Ok(give(Some("yes, go"))));
        assert_eq!(hand("hand_over", json!({ "withdraw": "ho-1", "brief": "No need." })), Ok(Do::Withdraw { id: "ho-1".into(), reason: "No need.".into() }));
        assert!(hand("hand_over", json!({ "to": "ops" })).unwrap_err().contains("`brief`"));
        assert_eq!(hand("hand_back", json!({ "id": "ho-1", "text": "Out." })), Ok(Do::Back { id: "ho-1".into(), text: "Out.".into(), not_mine: false }));
        assert_eq!(hand("hand_back", json!({ "id": "ho-1", "text": "It's Docs's.", "not_mine": true })), Ok(Do::Back { id: "ho-1".into(), text: "It's Docs's.".into(), not_mine: true }));
    }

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
    fn a_merge_question_uses_plain_choices_unless_it_needs_the_queue() {
        assert!(merge_schema()["description"].as_str().unwrap().contains(bots::merge::GUIDANCE));
        let plain = op_of("ask", &json!({ "question": "Squash and merge northwind/web#12 at 1a2b3c4?", "choices": ["Merge now", "Wait"] })).unwrap();
        assert!(matches!(plain, Op::Ask { merge: None, .. }));
        let queue = op_of("ask", &json!({ "questions": [{
            "question": "Queue northwind/web#12?",
            "options": [{ "label": "Queue it", "merge": { "pr": "northwind/web#12", "head": "1a2b3c4" } }, { "label": "Wait" }]
        }] })).unwrap();
        let Op::Ask { merge: Some(m), .. } = queue else { panic!() };
        assert_eq!((m.option.as_str(), m.key().as_str(), m.head.as_str(), m.method), ("Queue it", "northwind/web#12", "1a2b3c4", None));
    }

    #[test]
    fn its_tools_are_the_bots_say_and_status() {
        assert_eq!(op_of("say", &json!({ "text": " Rotated. ", "about": ["claude:claude:k", 3] })).unwrap(), Op::Say { text: "Rotated.".into(), about: vec!["claude:claude:k".into()] });
        assert_eq!(op_of("status", &json!({ "line": "2 at work" })).unwrap(), Op::Status { line: "2 at work".into() });
        assert!(op_of("say", &json!({ "text": "  " })).is_err());
        assert!(op_of("status", &json!({})).is_err());
        assert_eq!(
            op_of("ask", &json!({ "question": "Upgrade now?", "choices": ["Upgrade", "Wait"] })).unwrap(),
            Op::Ask { title: String::new(), text: String::new(), question: "Upgrade now?".into(), choices: vec!["Upgrade".into(), "Wait".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers: vec![] }
        );
        assert!(archive_schema()["description"].as_str().unwrap().contains(bots::archive::GUIDANCE));
        let arch = op_of("ask", &json!({ "questions": [{
            "question": "Archive these idle sessions?",
            "options": [
                { "label": "Archive ready sessions", "archive": { "sessions": [{ "key": "claude:claude:s1", "reason": "Landed" }] } },
                { "label": "Keep open" }
            ]
        }] })).unwrap();
        let Op::Ask { archive: Some(a), .. } = arch else { panic!() };
        assert_eq!((a.option.as_str(), a.sessions.len(), a.sessions[0].key.as_str(), a.sessions[0].reason.as_str()), ("Archive ready sessions", 1, "claude:claude:s1", "Landed"));
        let multi = op_of(
            "ask",
            &json!({
                "title": "Log triage",
                "about": ["claude:claude:h1"],
                "questions": [
                    { "header": "Cap", "question": "Apply cap?", "options": [{ "label": "Apply", "description": "Set to 8", "recommended": true }, "Leave"] },
                    { "header": "Disk", "question": "Clean what?", "multiSelect": true, "options": [{ "label": "Nx cache" }] }
                ]
            }),
        )
        .unwrap();
        match multi {
            Op::Ask { title, questions, about, .. } => {
                assert_eq!((title.as_str(), questions.len(), about), ("Log triage", 2, vec!["claude:claude:h1".to_string()]));
                assert_eq!(questions[0].options[0].recommended, true);
                assert_eq!(questions[0].options[1].label, "Leave");
                assert!(questions[1].multi_select);
            }
            other => panic!("{other:?}"),
        }
        assert!(op_of("ask", &json!({ "questions": [{ "question": "A?" }, { "question": "B?" }] })).is_err(), "multi-question requires title");
        assert_eq!(
            op_of("dismiss_ask", &json!({ "ask_id": "ask-1", "reason": "Resolved" })).unwrap(),
            Op::DismissAsk { id: String::new(), ask_id: Some("ask-1".into()), at: 0, reason: "Resolved".into() }
        );
        assert!(op_of("dismiss_ask", &json!({})).is_err());
        assert!(op_of("ask", &json!({})).is_err());
        assert!(op_of("rm", &json!({})).is_err());
    }

    /// It speaks for the bot by its session numbered `n` while that's the bot's now, as what's
    /// saved has it; one that took over from it speaks instead, and one that hasn't shown yet is
    /// waited for.
    #[test]
    fn it_speaks_for_the_bot_by_its_session_now_only() {
        let tools = BotTools { bot: "b-sec".into(), n: 14, asks_first: false };
        let owned = |sessions: Vec<Session>| sessions.into_iter().filter_map(|s| Some((s.key.clone(), s.bot?))).collect::<std::collections::HashMap<_, _>>();
        assert_eq!(speaker_in(&owned(vec![bot_session("before", 13, false), bot_session("now", 14, true)]), &tools), Ok("now".into()));
        assert!(matches!(speaker_in(&owned(vec![bot_session("later", 15, true)]), &tools), Err(Wait::Gone(_))));
        assert!(matches!(speaker_in(&owned(vec![bot_session("before", 13, true)]), &tools), Err(Wait::NotYet(_))), "not shown yet: 13 is still the bot's");
        assert!(matches!(speaker_in(&owned(vec![session("plain")]), &tools), Err(Wait::NotYet(_))));
        // A bot's first session, numbered 1, is the one it marks 0 before it's counted.
        assert_eq!(speaker_in(&owned(vec![bot_session("first", 0, true)]), &BotTools { bot: "b-sec".into(), n: 1, asks_first: false }), Ok("first".into()));
        // MCP reader preserves a verified reader and falls back to an unqualified reader for the
        // session's account (never None / user-terminal privileges).
        let verified = crate::boundary::Reader { account: "claude-work".into(), qualifies: true };
        assert_eq!(mcp_reader(Some(verified.clone()), "claude:claude-work:s1"), Some(verified));
        assert_eq!(mcp_reader(None, "claude:claude-work:s1"), Some(crate::boundary::Reader { account: "claude-work".into(), qualifies: false }));
    }
}
