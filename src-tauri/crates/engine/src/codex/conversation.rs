//! A rollout as the session panel's conversation, and the calls at its end with no output
//! yet.

use std::path::Path;

use serde_json::Value;

use super::rollout::{error_message, event_payload, file_path_of, format_sleep_duration, is_turn_event, prose_of};
use crate::transcript::{clip_input, clip_output_to, item, kept_whole, stopped, text_of, Image, Item, Page, FULL_OUTPUT_MAX, IMAGES, OUTPUT_MAX};
use crate::util::{code, one_line, read_line_at, without_cd, without_set};
use super::{record, Codex};

/// One rollout line as conversation items (transcript.rs): prompts and replies, and completed
/// commands, file changes, MCP calls and searches with what they gave back.
pub fn conversation_items(v: &Value, at: i64) -> Vec<Item> {
    conversation_items_capped(v, at, OUTPUT_MAX)
}

/// Like `conversation_items`, keeping full tool output up to `FULL_OUTPUT_MAX` for on-demand loads.
pub fn conversation_items_full(v: &Value, at: i64) -> Vec<Item> {
    conversation_items_capped(v, at, FULL_OUTPUT_MAX)
}

fn conversation_items_capped(v: &Value, at: i64, output_max: usize) -> Vec<Item> {
    if let Some((you, t)) = prose_of(v) {
        let images = if you { prompt_images(v) } else { Vec::new() };
        // An asynchronous question can itself say final_answer while the turn runs on.
        // Older agent_message events have no id for the adapter to find the turn by.
        let id = v.pointer("/payload/item/id").and_then(Value::as_str).filter(|id| !you && !id.is_empty()).map(String::from);
        let fork_after_turn = !you && (id.is_none() || v.pointer("/payload/item/phase").and_then(Value::as_str) != Some("final_answer")
            || v.pointer("/payload/item/delivery").and_then(Value::as_str) == Some("async"));
        return vec![Item { images, id, fork_after_turn, ..item(at, if you { "you" } else { "agent" }, t) }];
    }
    let sent = sent_images(v);
    if !sent.is_empty() {
        return vec![Item { images: sent, ..item(at, IMAGES, "") }];
    }
    let Some(p) = (v.get("type").and_then(Value::as_str) == Some("event_msg")).then(|| v.get("payload")).flatten() else { return Vec::new() };
    match p.get("type").and_then(Value::as_str) {
        Some("turn_aborted") => vec![stopped(at)],
        Some("error" | "task_complete") => error_message(v).map(|e| vec![Item { failed: true, ..item(at, "note", e) }]).unwrap_or_default(),
        Some("item_completed") => {
            let Some(it) = p.get("item") else { return Vec::new() };
            let at = p.get("completed_at_ms").and_then(Value::as_i64).unwrap_or(at);
            let s = |k: &str| it.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let items = match it.get("type").and_then(Value::as_str) {
                Some("CommandExecution") => {
                    // Usually `[shell, "-lc", script]`.
                    let script = match it.get("command") {
                        Some(Value::Array(a)) if a.len() >= 3 => a[2].as_str().unwrap_or("").to_string(),
                        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
                        Some(Value::String(c)) => c.clone(),
                        _ => String::new(),
                    };
                    // A script a shell ran, not words joined from some other program's arguments.
                    let scripted = match it.get("command") {
                        Some(Value::Array(a)) => a.len() >= 3 && matches!(a[1].as_str(), Some("-c" | "-lc")),
                        Some(Value::String(_)) => true,
                        _ => false,
                    };
                    let shell = scripted && !script.trim().is_empty() && kept_whole(&script);
                    let exit = it.get("exit_code").and_then(Value::as_i64);
                    // One you ran with `!` in its box.
                    if s("source") == "user_shell" {
                        return user_shell(it, at, &script, shell, exit, output_max);
                    }
                    let (output, output_clipped) = clip_output_to(&s("aggregated_output"), output_max);
                    vec![Item {
                        input: Some(clip_input(&script)),
                        output: Some(output),
                        output_clipped,
                        failed: exit.is_some_and(|c| c != 0),
                        shell,
                        // The folder the agent chose for it, often another worktree than the thread's.
                        cwd: shell.then(|| it.get("cwd").and_then(Value::as_str).map(file_path_of)).flatten(),
                        ..item(at, "tool", format!("Shell · {}", code(&one_line(without_cd(without_set(&script)), 80))))
                    }]
                }
                Some("FileChange") => {
                    let changes = it.get("changes").and_then(Value::as_object);
                    let paths: Vec<String> = changes.map(|m| m.keys().cloned().collect()).unwrap_or_default();
                    // One file changed is named on its line, where it went when the change moved it
                    // (an update's `move_path`), unless the change failed or you declined it.
                    let failed = s("status") == "failed";
                    let moved = !matches!(s("status").as_str(), "failed" | "declined");
                    let changed = match changes.map(|m| m.iter().collect::<Vec<_>>()).as_deref() {
                        Some([(path, change)]) => Some(change.get("move_path").and_then(Value::as_str).filter(|_| moved).unwrap_or(path).to_string()),
                        _ => None,
                    };
                    let label = match &changed {
                        Some(f) => format!("Edit · {}", code(&crate::util::file_name(Path::new(f)))),
                        None => format!("Edit · {} files", paths.len()),
                    };
                    // It opens from there when the rollout names it in full, as every change here
                    // did. One named from the folder the turn worked in, which isn't always the
                    // session's (a thread resumed in another worktree), opens nothing rather than
                    // perhaps another worktree's copy.
                    let file = changed.and_then(|f| crate::transcript::call_file(&f, ""));
                    vec![Item { input: Some(paths.join("\n")), failed, file, ..item(at, "tool", label) }]
                }
                Some("McpToolCall") => {
                    let result = it.get("result");
                    let (output, output_clipped) = match result.and_then(|r| r.get("content")) {
                        Some(c) => {
                            let (o, clipped) = clip_output_to(&text_of(c), output_max);
                            (Some(o), clipped)
                        }
                        None => (None, false),
                    };
                    vec![Item {
                        input: it.get("arguments").map(|a| clip_input(&serde_json::to_string_pretty(a).unwrap_or_default())),
                        output,
                        output_clipped,
                        failed: result.and_then(|r| r.get("isError")).and_then(Value::as_bool) == Some(true),
                        ..item(at, "tool", format!("{} · {}", s("server"), s("tool")))
                    }]
                }
                Some("Extension") => {
                    let kind = s("kind");
                    let label = match kind.as_str() {
                        "web.search" => format!("Web search · {}", one_line(&s("query"), 80)),
                        "clock.sleep" => sleep_label(it, p),
                        _ => kind,
                    };
                    vec![item(at, "tool", label)]
                }
                // A prompt with no words (`prose_of` has the others): only its images, when it
                // came with any.
                Some("UserMessage") => {
                    let parts = it.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                    let pictured = parts.iter().any(|p| matches!(p.get("type").and_then(Value::as_str), Some("image" | "local_image")));
                    if pictured && text_of(it.get("content").unwrap_or(&Value::Null)).trim().is_empty() {
                        vec![Item { images: prompt_images(v), ..item(at, "you", "") }]
                    } else {
                        Vec::new()
                    }
                }
                // Its path is a `file://` URL.
                Some("ImageView") => {
                    let path = it.get("path").and_then(Value::as_str).map(file_path_of);
                    let label = format!("Viewed an image{}", path.as_deref().map(|p| format!(" · {}", code(&crate::util::file_name(Path::new(p))))).unwrap_or_default());
                    vec![Item { file: path.and_then(|p| crate::transcript::call_file(&p, "")), ..item(at, "tool", label) }]
                }
                Some("ContextCompaction") => vec![item(at, "note", "Compacted")],
                _ => Vec::new(),
            };
            finished(items, it.get("id").and_then(Value::as_str))
        }
        _ => Vec::new(),
    }
}

/// The id in an AgentMessage is the one the adapter looks up in the thread. Never
/// substitute the end of the session for a stale cursor or a record without ids.
pub(super) fn reply_id(rollout: &Path, cursor: u64) -> anyhow::Result<String> {
    let line = read_line_at(rollout, cursor, crate::tailer::MAX_LINE_BYTES as u64 + 1)
        .ok_or_else(|| anyhow::anyhow!("Codealong couldn't read that reply."))?;
    let v: Value = serde_json::from_str(&line)?;
    event_payload(&v).filter(|p| p["type"] == "item_completed" && p["item"]["type"] == "AgentMessage")
        .and_then(|p| p.pointer("/item/id")?.as_str()).filter(|id| !id.is_empty()).map(String::from)
        .ok_or_else(|| anyhow::anyhow!("Codex didn't record a message ID for that reply. Choose another reply."))
}

/// A completed item's calls as finished ones. A call the panel shows with no output and no
/// result is one still running, or waiting on you while its session does (SessionThread.tsx
/// `callState`), but Codex records a call only once it's done: an image it looked at, a change, a
/// search or a rest gave back nothing to show. So each such call gets an empty result, by the
/// item's id, as Claude Code's calls get theirs. Without one, an image an agent looked at after
/// asking you something aside said "Waiting for you" (2026-12-16).
fn finished(mut items: Vec<Item>, id: Option<&str>) -> Vec<Item> {
    let Some(id) = id.filter(|id| !id.is_empty()) else { return items };
    let Some(call) = items.iter_mut().find(|i| i.kind == "tool" && i.output.is_none() && i.id.is_none()) else { return items };
    call.id = Some(id.to_string());
    let done = Item { id: Some(id.to_string()), ..item(call.at, "result", "") };
    items.push(done);
    items
}

/// Formats a completed `Extension` `clock.sleep` item: requested duration when it ran full term,
/// or elapsed time beside the requested duration when interrupted early (e.g. by a mid-turn steer).
fn sleep_label(it: &Value, payload: &Value) -> String {
    let requested = it.get("durationMs").and_then(Value::as_i64).filter(|&d| d > 0);
    let elapsed = payload
        .get("started_at_ms")
        .and_then(Value::as_i64)
        .and_then(|start| payload.get("completed_at_ms").and_then(Value::as_i64).map(|end| end - start))
        .filter(|&d| d >= 0);
    match (elapsed, requested) {
        (Some(el), Some(req)) if el + 1_000 < req => format!("Rested · {} (of {})", format_sleep_duration(el), format_sleep_duration(req)),
        (_, Some(req)) => format!("Rested · {}", format_sleep_duration(req)),
        (Some(el), None) => format!("Rested · {}", format_sleep_duration(el)),
        (None, None) => "Rested".to_string(),
    }
}

/// A command you ran with `!` in the thread's terminal UI, which runs it as itself and records
/// it as a turn with no reply (0.162.1, 2026-11-03): this `CommandExecution` item with `source:
/// "user_shell"`, then a user `response_item` `<user_shell_command>` holding the command and
/// what it printed, which the model reads and the panel doesn't. The command is yours and its
/// output its result, as Claude Code's bash mode shows (claude/conversation.rs `shell_items`).
fn user_shell(it: &Value, at: i64, script: &str, shell: bool, exit: Option<i64>, output_max: usize) -> Vec<Item> {
    let id = it.get("id").and_then(Value::as_str).map(String::from);
    let command = script.trim();
    let you = Item {
        id: id.clone(),
        input: Some(clip_input(command)),
        shell,
        cwd: shell.then(|| it.get("cwd").and_then(Value::as_str).map(file_path_of)).flatten(),
        ..item(at, "you", format!("! {command}"))
    };
    let printed = it.get("aggregated_output").and_then(Value::as_str).unwrap_or("");
    let (output, output_clipped) = clip_output_to(printed, output_max);
    vec![you, Item { id, output: Some(output), output_clipped, failed: exit.is_some_and(|c| c != 0), ..item(at, "result", "") }]
}

// A prompt's images are in the rollout twice. The `UserMessage` item names each as you gave it:
// an `image` part with the image itself (a `data:` URL), or a `local_image` part with a path,
// which for one pasted in is a temporary file that's gone within days (none of 232 here were
// still there). The line before it (a `response_item` `message` with role `user`, at most one
// line between them, none that's part of the conversation) has what the model got: an
// `input_image` part for each, always the image itself. So a prompt takes its images from the
// line before it (transcript.rs, `shown`), and from its own `image` parts without one. The
// same kind of line carries an image a tool hands the model; what follows that isn't a prompt,
// and it's dropped. Checked on 2,900 rollouts here, 2026-10-02.

/// The images in a prompt's own `UserMessage` item.
fn prompt_images(v: &Value) -> Vec<Image> {
    let parts = v.pointer("/payload/item/content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    parts.iter().filter(|p| p.get("type").and_then(Value::as_str) == Some("image")).filter_map(|p| Image::from_data_url(p.get("image_url")?.as_str()?)).collect()
}

/// The images on a line that hands the model a user message, which a prompt's are.
fn sent_images(v: &Value) -> Vec<Image> {
    let Some(p) = v.get("payload").filter(|_| v.get("type").and_then(Value::as_str) == Some("response_item")) else { return Vec::new() };
    if p.get("type").and_then(Value::as_str) != Some("message") || p.get("role").and_then(Value::as_str) != Some("user") {
        return Vec::new();
    }
    let parts = p.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    parts.iter().filter(|p| p.get("type").and_then(Value::as_str) == Some("input_image")).filter_map(|p| Image::from_data_url(p.get("image_url")?.as_str()?)).collect()
}

/// What `is_duplicate_task_complete_error` looks for before a `task_complete.error`: a turn
/// boundary (`failed: false`) or a standalone `error` (`failed: true`, with its optional
/// `turn_id` in `id`). Parsed through `transcript::file_page` so records over `MAX_LINE_BYTES`
/// (16 MiB) are skipped the same way the transcript pager skips them.
fn error_or_boundary(v: &Value, at: i64) -> Vec<Item> {
    if is_turn_event(v) {
        return vec![item(at, "note", "")];
    }
    if event_payload(v).and_then(|p| p.get("type")).and_then(Value::as_str) == Some("error") {
        if let Some(msg) = error_message(v) {
            let turn_id = event_payload(v).and_then(|p| p.get("turn_id")).and_then(Value::as_str).map(String::from);
            return vec![Item { id: turn_id, failed: true, ..item(at, "note", msg) }];
        }
    }
    Vec::new()
}

/// Whether `it` is a `task_complete.error` note whose own turn already emitted a matching,
/// readable standalone `error` event earlier in `rollout`: suppressing it avoids showing the
/// same failure twice across live `file_newer` polls or split `file_page` reads (even when a
/// mid-turn user steer lands in between), while preserving distinct turns that failed with
/// identical text and never suppressing a readable completion when the standalone `error` was
/// skipped for exceeding `MAX_LINE_BYTES`.
fn is_duplicate_task_complete_error(rollout: &Path, it: &Item) -> bool {
    let Some(line) = read_line_at(rollout, it.cursor, crate::tailer::MAX_LINE_BYTES as u64 + 1) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&line) else { return false };
    let Some(p) = event_payload(&v).filter(|p| p.get("type").and_then(Value::as_str) == Some("task_complete")) else { return false };
    let tc_turn_id = p.get("turn_id").and_then(Value::as_str);
    let mut before = Some(it.cursor);
    while let Some(pos) = before {
        // Request one marker at a time so we stop immediately at the first match or turn
        // boundary instead of scanning across prior turns back to the start of the file.
        let Ok(page) = crate::transcript::file_page(rollout, error_or_boundary, Some(pos), 1) else { break };
        let Some(prev) = page.items.into_iter().last() else { break };
        if !prev.failed {
            return false;
        }
        let turn_matches = match (tc_turn_id, prev.id.as_deref()) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        if turn_matches && prev.text == it.text {
            return true;
        }
        before = page.before;
    }
    false
}

/// A page with the images of the prompt it starts with: they're on the line before the prompt,
/// which the page before this one has, or the read before this one took. Also suppresses
/// `task_complete.error` notes whose own turn already recorded the same standalone `error`
/// earlier in the rollout, including across `file_newer` and `file_page` boundaries.
pub fn with_images_before(rollout: &Path, mut page: Page) -> Page {
    let before_len = page.items.len();
    page.items.retain(|it| !(it.kind == "note" && it.failed && is_duplicate_task_complete_error(rollout, it)));
    // A small `file_page` read (e.g. `limit = 1`) that landed solely on suppressed duplicates
    // steps back so the caller still receives an item while earlier history remains.
    if page.items.is_empty() && before_len > 0 {
        if let Some(before) = page.before {
            if let Ok(earlier) = crate::transcript::file_page(rollout, conversation_items, Some(before), before_len) {
                let after = page.after;
                let mut filled = with_images_before(rollout, earlier);
                filled.after = after;
                return filled;
            }
        }
    }
    let Some(first) = page.items.first().filter(|it| it.kind == "you").map(|it| it.cursor) else { return page };
    let before = crate::transcript::file_page(rollout, conversation_items, Some(first), 1).ok().and_then(|p| p.items.into_iter().last());
    if let Some(images) = before.filter(|it| it.kind == IMAGES) {
        page.items.insert(0, images);
    }
    page
}

/// The inputs of the calls at the end of a rollout with no output yet: a call is written there
/// before it runs, and waits there while the app asks you to approve it.
pub(super) fn open_calls(path: &Path) -> Vec<String> {
    crate::transcript::open_tools(&last_turn(path)).into_iter().filter_map(|i| i.input.clone()).collect()
}

/// The inputs of the calls of the turn at the end of a rollout, answered or not.
pub(super) fn turn_calls(path: &Path) -> Vec<String> {
    last_turn(path).into_iter().filter(|i| i.kind == "tool").filter_map(|i| i.input).collect()
}

/// The calls and outputs at the end of a rollout since its last turn started: none once that
/// turn ended or was stopped, which leaves no call running.
fn last_turn(path: &Path) -> Vec<Item> {
    let Ok(mut page) = crate::transcript::file_page(path, call_items, None, 30) else { return Vec::new() };
    let turn = page.items.iter().rposition(|i| i.kind == "note").map_or(0, |i| i + 1);
    page.items.split_off(turn)
}

/// A rollout line as the tool calls in it: a call (`tool`, its code or arguments whole as the
/// input), its output (`result`), or a turn starting or ending (`note`).
fn call_items(v: &Value, at: i64) -> Vec<Item> {
    if is_turn_event(v) {
        return vec![item(at, "note", "")];
    }
    let Some(p) = (v.get("type").and_then(Value::as_str) == Some("response_item")).then(|| v.get("payload")).flatten() else { return Vec::new() };
    let id = p.get("call_id").and_then(Value::as_str).map(String::from);
    match p.get("type").and_then(Value::as_str) {
        Some("function_call" | "custom_tool_call") => {
            let input = p.get("input").or_else(|| p.get("arguments")).and_then(Value::as_str).map(String::from);
            vec![Item { id, input, ..item(at, "tool", "") }]
        }
        Some("function_call_output" | "custom_tool_call_output") => vec![Item { id, ..item(at, "result", "") }],
        _ => Vec::new(),
    }
}

impl crate::harness::Conversation for Codex {
    fn conversation(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, before: Option<u64>, limit: usize) -> anyhow::Result<Page> {
        let rollout = record(self, ctx, s)?;
        Ok(with_images_before(&rollout, crate::transcript::file_page(&rollout, conversation_items, before, limit)?))
    }

    fn conversation_after(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, after: u64) -> anyhow::Result<Page> {
        let rollout = record(self, ctx, s)?;
        Ok(with_images_before(&rollout, crate::transcript::file_newer(&rollout, conversation_items, after)?))
    }

    fn tool_output(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cursor: u64, n: u32) -> anyhow::Result<Option<codealong_peer::api::ToolOutput>> {
        let rollout = record(self, ctx, s)?;
        crate::transcript::file_tool_output(&rollout, conversation_items_full, cursor, n)
    }

    fn conversation_at(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cursor: u64) -> anyhow::Result<Vec<crate::transcript::Item>> {
        crate::transcript::file_at(&record(self, ctx, s)?, conversation_items, cursor)
    }

    fn open_calls(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Vec<String> {
        record(self, ctx, s).map(|p| open_calls(&p)).unwrap_or_default()
    }

    fn turn_calls(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session) -> Vec<String> {
        record(self, ctx, s).map(|p| crate::codex::conversation::turn_calls(&p)).unwrap_or_default()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fork_from_a_reply_keeps_its_turn_even_for_an_update_or_a_question() {
        let dir = crate::fixtures::scratch("codex-fork-reply");
        let path = dir.join("rollout.jsonl");
        let reply = |id: &str, phase: &str, delivery: &str| serde_json::json!({
            "type": "event_msg", "payload": {"type": "item_completed", "item": {
                "type": "AgentMessage", "id": id, "phase": phase, "delivery": delivery,
                "content": [{"type": "Text", "text": "Progress"}]
            }}
        });
        let update = reply("update", "commentary", "sync");
        let question = reply("question", "final_answer", "async");
        let answer = reply("answer", "final_answer", "sync");
        let old = serde_json::json!({"type": "event_msg", "payload": {"type": "agent_message", "message": "Done"}});
        let legacy = conversation_items(&old, 0).remove(0);
        assert!(legacy.fork_after_turn && legacy.id.is_none());
        assert_eq!(conversation_items(&update, 0)[0].id.as_deref(), Some("update"));
        assert!(conversation_items(&update, 0)[0].fork_after_turn);
        assert!(conversation_items(&question, 0)[0].fork_after_turn);
        assert!(!conversation_items(&answer, 0)[0].fork_after_turn);
        let other = serde_json::json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"prompt"}}});
        std::fs::write(&path, format!("{update}\n{answer}\n{other}\n")).unwrap();
        let next = update.to_string().len() as u64 + 1;
        assert_eq!(reply_id(&path, 0).unwrap(), "update");
        assert_eq!(reply_id(&path, next).unwrap(), "answer");
        assert!(reply_id(&path, next + answer.to_string().len() as u64 + 1).is_err());
        assert!(reply_id(&path, 100_000).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finds_the_calls_still_running_at_the_end_of_a_rollout() {
        let dir = crate::fixtures::scratch("codex-open-calls");
        let path = dir.join("rollout.jsonl");
        let line = |kind: &str, payload: &str| format!(r#"{{"timestamp":"2026-09-27T16:00:00.000Z","type":"{kind}","payload":{payload}}}"#);
        let exec = r#"text(await tools.exec_command({cmd:\"codealong whoami\"}));"#;
        let lines = [
            line("event_msg", r#"{"type":"task_started"}"#),
            line("response_item", &serde_json::json!({ "type": "custom_tool_call", "call_id": "a", "name": "exec", "input": exec }).to_string()),
            line("response_item", r#"{"type":"function_call","call_id":"b","name":"exec_command","arguments":"{\"cmd\":\"ls\"}"}"#),
            line("response_item", r#"{"type":"function_call_output","call_id":"b","output":"x"}"#),
        ];
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        assert_eq!(open_calls(&path), vec![exec.to_string()]);
        // The turn's calls, answered or not (`codealong browser mcp` looks for its call there).
        assert_eq!(turn_calls(&path), vec![exec.to_string(), r#"{"cmd":"ls"}"#.to_string()]);
        // Once the turn ends, nothing is running, whatever went unanswered.
        std::fs::write(&path, [lines.join("\n"), line("event_msg", r#"{"type":"turn_aborted"}"#)].join("\n") + "\n").unwrap();
        assert!(open_calls(&path).is_empty() && turn_calls(&path).is_empty());
    }

    /// Codex records a call only once it's done, so one with nothing to show for it comes with an
    /// empty result by its id: a call with neither shows as running, or as waiting on you while
    /// its session asks something aside (an image it looked at said "Waiting for you",
    /// 2026-12-16). One with its output on its line, or with no id to pair one by, is as it was.
    #[test]
    fn a_call_codex_finished_with_nothing_to_show_is_done() {
        let line = |it: Value| conversation_items(&serde_json::json!({ "timestamp": "2026-12-16T13:59:29.041Z", "type": "event_msg", "payload": { "type": "item_completed", "item": it } }), 0);
        for it in [
            serde_json::json!({ "type": "ImageView", "id": "exec-1", "path": "file:///Users/me/projects/kestrel/shots/plan.png" }),
            serde_json::json!({ "type": "FileChange", "id": "exec-1", "changes": { "/Users/me/projects/kestrel/src/a.ts": { "type": "update" } }, "status": "completed" }),
            serde_json::json!({ "type": "Extension", "id": "exec-1", "kind": "web.search", "query": "kestrel release notes" }),
            serde_json::json!({ "type": "McpToolCall", "id": "exec-1", "server": "figma", "tool": "get_metadata" }),
        ] {
            let items = line(it);
            assert_eq!(items.iter().map(|i| (i.kind, i.id.as_deref(), i.output.as_deref())).collect::<Vec<_>>(), [("tool", Some("exec-1"), None), ("result", Some("exec-1"), None)], "{}", items[0].text);
            assert!(crate::transcript::open_tools(&items).is_empty());
        }
        let ran = line(serde_json::json!({ "type": "CommandExecution", "id": "exec-2", "command": ["/bin/zsh", "-lc", "ls"], "aggregated_output": "a.ts\n", "exit_code": 0, "status": "completed" }));
        assert_eq!(ran.iter().map(|i| (i.kind, i.output.as_deref())).collect::<Vec<_>>(), [("tool", Some("a.ts"))]);
        let unnamed = line(serde_json::json!({ "type": "ImageView", "path": "file:///Users/me/projects/kestrel/shots/plan.png" }));
        assert_eq!(unnamed.iter().map(|i| (i.kind, i.id.as_deref())).collect::<Vec<_>>(), [("tool", None)]);
    }

    /// A command you ran with `!` in its terminal UI, as 0.162.1 records it (a scratch thread in
    /// tmux, 2026-11-03), shows as yours with what it printed; the agent's own commands as before.
    #[test]
    fn a_command_you_ran_with_bang_shows_as_yours() {
        let ran = |source: &str| {
            serde_json::json!({ "timestamp": "2026-11-04T00:34:18.843Z", "type": "event_msg", "payload": { "type": "item_completed", "completed_at_ms": 1793752458843_i64, "item": {
                "type": "CommandExecution", "id": "b6aa2297", "command": ["/bin/zsh", "-lc", "echo bang-$((6*7)) && pwd"], "cwd": "file:///Users/me/projects/kestrel",
                "source": source, "status": "completed", "aggregated_output": "bang-42\n/Users/me/projects/kestrel\n", "exit_code": 0 } } })
        };
        let items = conversation_items(&ran("user_shell"), 0);
        let said: Vec<(&str, &str, Option<&str>)> = items.iter().map(|i| (i.kind, i.text.as_str(), i.output.as_deref())).collect();
        assert_eq!(said, [("you", "! echo bang-$((6*7)) && pwd", None), ("result", "", Some("bang-42\n/Users/me/projects/kestrel"))]);
        assert_eq!((items[0].id.as_deref(), items[1].id.as_deref()), (Some("b6aa2297"), Some("b6aa2297")));
        assert_eq!((items[0].input.as_deref(), items[0].shell, items[0].cwd.as_deref()), (Some("echo bang-$((6*7)) && pwd"), true, Some("/Users/me/projects/kestrel")));
        let agents = conversation_items(&ran("agent"), 0);
        assert_eq!((agents.len(), agents[0].kind), (1, "tool"));
    }

    /// A script that starts by setting the shell's options is named by what it runs, with the
    /// script whole as its input; one that only sets them keeps that as its name.
    #[test]
    fn a_script_is_named_by_what_it_runs_not_its_set_lines() {
        let ran = |script: &str| {
            conversation_items(&serde_json::json!({ "timestamp": "2026-12-15T10:00:00.000Z", "type": "event_msg", "payload": { "type": "item_completed", "item": {
                "type": "CommandExecution", "command": ["/bin/zsh", "-lc", script], "status": "in_progress" } } }), 0).remove(0)
        };
        let script = "set -euo pipefail\ncd /Users/me/projects/kestrel && gh pr checks 12 --watch\ngh run view 7";
        let watch = ran(script);
        assert_eq!((watch.text.as_str(), watch.input.as_deref()), ("Shell · `gh pr checks 12 --watch`", Some(script)));
        assert_eq!(ran("set -e; npm test").text, "Shell · `npm test`");
        assert_eq!(ran("set -e").text, "Shell · `set -e`");
    }

    /// A change to one file, and an image it looked at, name the file on their line for the
    /// panel to open, where a move took it unless it failed or was declined; a change to
    /// several, none.
    #[test]
    fn a_file_a_call_changed_or_viewed_is_on_its_line() {
        let done = |it: Value| conversation_items(&serde_json::json!({ "timestamp": "2026-11-04T00:34:18.843Z", "type": "event_msg", "payload": { "type": "item_completed", "item": it } }), 0).remove(0);
        let one = done(serde_json::json!({ "type": "FileChange", "changes": { "/Users/me/projects/kestrel/src/a.ts": { "type": "update" } }, "status": "completed" }));
        assert_eq!((one.text.as_str(), one.file.as_deref()), ("Edit · `a.ts`", Some("/Users/me/projects/kestrel/src/a.ts")));
        let moved = done(serde_json::json!({ "type": "FileChange", "changes": { "/Users/me/projects/kestrel/src/a.ts": { "type": "update", "unified_diff": "", "move_path": "/Users/me/projects/kestrel/src/b.ts" } } }));
        assert_eq!((moved.text.as_str(), moved.file.as_deref()), ("Edit · `b.ts`", Some("/Users/me/projects/kestrel/src/b.ts")));
        let not_moved = done(serde_json::json!({ "type": "FileChange", "status": "failed", "changes": { "/Users/me/projects/kestrel/src/a.ts": { "type": "update", "move_path": "/Users/me/projects/kestrel/src/b.ts" } } }));
        assert_eq!((not_moved.text.as_str(), not_moved.file.as_deref(), not_moved.failed), ("Edit · `a.ts`", Some("/Users/me/projects/kestrel/src/a.ts"), true));
        let declined = done(serde_json::json!({ "type": "FileChange", "status": "declined", "changes": { "/Users/me/projects/kestrel/src/a.ts": { "type": "update", "move_path": "/Users/me/projects/kestrel/src/b.ts" } } }));
        assert_eq!((declined.text.as_str(), declined.file.as_deref()), ("Edit · `a.ts`", Some("/Users/me/projects/kestrel/src/a.ts")));
        let two = done(serde_json::json!({ "type": "FileChange", "changes": { "/Users/me/a.ts": {}, "/Users/me/b.ts": {} } }));
        assert_eq!((two.text.as_str(), two.file), ("Edit · 2 files", None));
        // Named from the folder its turn worked in, which may not be the session's: named, not opened.
        let relative = done(serde_json::json!({ "type": "FileChange", "changes": { "src/a.ts": {} } }));
        assert_eq!((relative.text.as_str(), relative.file), ("Edit · `a.ts`", None));
        let image = done(serde_json::json!({ "type": "ImageView", "id": "exec-1", "path": "file:///Users/me/projects/kestrel/shots/after%20fix.png" }));
        assert_eq!((image.text.as_str(), image.file.as_deref()), ("Viewed an image · `after fix.png`", Some("/Users/me/projects/kestrel/shots/after fix.png")));
    }

    #[test]
    fn turn_errors_show_as_failed_notes_and_deduplicate() {
        let api_err = serde_json::json!({
            "timestamp": "2026-12-03T00:47:10.606Z",
            "type": "event_msg",
            "payload": {
                "type": "task_complete",
                "last_agent_message": null,
                "error": {
                    "message": r#"{"type":"error","status":400,"error":{"type":"invalid_request_error","message":"The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account.","code":"model_not_found"}}"#,
                    "codex_error_info": "other"
                }
            }
        });
        let items = conversation_items(&api_err, 100);
        assert_eq!(items.len(), 1);
        assert_eq!(
            (items[0].kind, items[0].failed, items[0].text.as_str()),
            ("note", true, "The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account.")
        );
        // Normal task_complete (no error, or error: null) produces no note.
        let ok = serde_json::json!({"type":"event_msg","payload":{"type":"task_complete","last_agent_message":"Done","error":null}});
        assert!(conversation_items(&ok, 101).is_empty());
        // Standalone error event + repeated task_complete.error collapse to one note in a page,
        // across a live `file_newer` poll, and across 1-item `file_page` history loads, while a
        // second turn failing with the same error text is preserved.
        let dir = crate::fixtures::scratch("codex-turn-error-dedup");
        let path = dir.join("rollout.jsonl");
        let started = serde_json::json!({"timestamp":"2026-12-03T00:47:06.000Z","type":"event_msg","payload":{"type":"task_started"}});
        let prompt = serde_json::json!({"timestamp":"2026-12-03T00:47:08.938Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","content":[{"type":"text","text":"Update Codealong"}]}}});
        let standalone = serde_json::json!({"timestamp":"2026-12-03T00:47:10.500Z","type":"event_msg","payload":{"type":"error","message":"The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account."}});

        // 1. Live `file_newer` split: poll 1 sees standalone error, poll 2 sees task_complete.error.
        std::fs::write(&path, format!("{started}\n{prompt}\n{standalone}\n")).unwrap();
        let first = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, None, 20).unwrap());
        assert_eq!(first.items.len(), 2);
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "{api_err}").unwrap();
        }
        let newer = with_images_before(&path, crate::transcript::file_newer(&path, conversation_items, first.after).unwrap());
        assert!(newer.items.is_empty(), "matching task_complete.error across file_newer boundary is suppressed: {:?}", newer.items);

        // 2. Single-page read sees one note.
        let page = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, None, 20).unwrap());
        let rows: Vec<(&str, bool, &str)> = page.items.iter().map(|i| (i.kind, i.failed, i.text.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("you", false, "Update Codealong"),
                ("note", true, "The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account."),
            ]
        );

        // 3. Split history pagination (1 item at a time) yields each item once with no empty page.
        let p1 = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, None, 1).unwrap());
        assert_eq!(p1.items.len(), 1);
        assert_eq!((p1.items[0].kind, p1.items[0].failed), ("note", true));
        let p2 = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, p1.before, 1).unwrap());
        assert_eq!(p2.items.len(), 1);
        assert_eq!((p2.items[0].kind, p2.items[0].text.as_str()), ("you", "Update Codealong"));
        // Only the leading `task_started` metadata line remains before `prompt`.
        let p3 = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, p2.before, 1).unwrap());
        assert!(p3.items.is_empty() && p3.before.is_none());

        // 4. Distinct turns with identical error text are both preserved.
        let turn2_start = serde_json::json!({"timestamp":"2026-12-03T00:48:00.000Z","type":"event_msg","payload":{"type":"task_started"}});
        let turn2_err = serde_json::json!({
            "timestamp": "2026-12-03T00:48:01.000Z",
            "type": "event_msg",
            "payload": {
                "type": "task_complete",
                "last_agent_message": null,
                "error": { "message": "The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account." }
            }
        });
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "{turn2_start}\n{turn2_err}").unwrap();
        }
        let two_turns = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, None, 20).unwrap());
        let notes: Vec<&str> = two_turns.items.iter().filter(|i| i.kind == "note").map(|i| i.text.as_str()).collect();
        assert_eq!(
            notes,
            [
                "The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account.",
                "The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account.",
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();

        // 5. Local operation errors (failed rollback, rejected steer during compaction) still show in the transcript.
        let rollback = serde_json::json!({"timestamp":"2026-12-03T00:51:00.000Z","type":"event_msg","payload":{"type":"error","codex_error_info":"thread_rollback_failed","message":"Rollback failed"}});
        let rb_items = conversation_items(&rollback, 200);
        assert_eq!(rb_items.len(), 1);
        assert_eq!((rb_items[0].kind, rb_items[0].failed, rb_items[0].text.as_str()), ("note", true, "Rollback failed"));
        let not_steerable = serde_json::json!({"timestamp":"2026-12-03T00:51:05.000Z","type":"event_msg","payload":{"type":"error","codex_error_info":{"active_turn_not_steerable":{"turn_kind":"compact"}},"message":"Cannot steer during compaction"}});
        let ns_items = conversation_items(&not_steerable, 201);
        assert_eq!(ns_items.len(), 1);
        assert_eq!((ns_items[0].kind, ns_items[0].failed, ns_items[0].text.as_str()), ("note", true, "Cannot steer during compaction"));

        // 6. A mid-turn steer message between standalone error and matching completion still deduplicates.
        let dir = crate::fixtures::scratch("codex-turn-error-steer");
        let path = dir.join("rollout.jsonl");
        let steer = serde_json::json!({"timestamp":"2026-12-03T00:47:10.550Z","type":"event_msg","payload":{"type":"user_message","message":"Try checking brew instead"}});
        std::fs::write(&path, format!("{started}\n{prompt}\n{standalone}\n{steer}\n{api_err}\n")).unwrap();
        let steered = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, None, 20).unwrap());
        let steer_notes: Vec<&str> = steered.items.iter().filter(|i| i.kind == "note").map(|i| i.text.as_str()).collect();
        assert_eq!(steer_notes, ["The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account."]);
        std::fs::remove_dir_all(&dir).unwrap();

        // 7. A matching completion line over 1 MiB (under MAX_LINE_BYTES) still deduplicates.
        let dir = crate::fixtures::scratch("codex-turn-error-large-tc");
        let path = dir.join("rollout.jsonl");
        let large_tc = serde_json::json!({
            "timestamp": "2026-12-03T00:47:10.606Z",
            "type": "event_msg",
            "payload": {
                "type": "task_complete",
                "last_agent_message": null,
                "padding": "z".repeat(1_200_000),
                "error": { "message": "The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account." }
            }
        });
        std::fs::write(&path, format!("{started}\n{prompt}\n{standalone}\n{large_tc}\n")).unwrap();
        let large_page = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, None, 20).unwrap());
        let large_notes: Vec<&str> = large_page.items.iter().filter(|i| i.kind == "note").map(|i| i.text.as_str()).collect();
        assert_eq!(large_notes, ["The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account."]);
        std::fs::remove_dir_all(&dir).unwrap();

        // 8. An oversized (> 16 MiB) standalone error skipped by the pager does not suppress the readable completion.
        let dir = crate::fixtures::scratch("codex-turn-error-oversized-standalone");
        let path = dir.join("rollout.jsonl");
        let huge_standalone = format!(
            r#"{{"timestamp":"2026-12-03T00:47:10.500Z","type":"event_msg","payload":{{"type":"error","message":"The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account.","blob":"{}"}}}}"#,
            "x".repeat(crate::tailer::MAX_LINE_BYTES + 128)
        );
        std::fs::write(&path, format!("{started}\n{prompt}\n{huge_standalone}\n{api_err}\n")).unwrap();
        let oversized_page = with_images_before(&path, crate::transcript::file_page(&path, conversation_items, None, 20).unwrap());
        let oversized_notes: Vec<&str> = oversized_page.items.iter().filter(|i| i.kind == "note").map(|i| i.text.as_str()).collect();
        assert_eq!(oversized_notes, ["The 'gpt-6.2-astra' model is not supported when using Codex with a ChatGPT account."]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn formats_clock_sleep_extension_items() {
        let full = serde_json::json!({
            "timestamp": "2026-12-11T22:45:00.000Z",
            "type": "event_msg",
            "payload": {
                "type": "item_completed",
                "item": { "type": "Extension", "kind": "clock.sleep", "id": "call_1", "durationMs": 300_000 },
                "started_at_ms": 1_797_029_000_000_i64,
                "completed_at_ms": 1_797_029_300_000_i64
            }
        });
        assert_eq!(conversation_items(&full, 1).iter().map(|i| (i.kind, i.text.as_str())).collect::<Vec<_>>(), [("tool", "Rested · 5m"), ("result", "")]);

        // Interrupted early by new input: show both elapsed and requested duration.
        let early = serde_json::json!({
            "timestamp": "2026-12-11T22:44:01.185Z",
            "type": "event_msg",
            "payload": {
                "type": "item_completed",
                "item": { "type": "Extension", "kind": "clock.sleep", "id": "call_2", "durationMs": 45_000 },
                "started_at_ms": 1_797_029_030_203_i64,
                "completed_at_ms": 1_797_029_041_185_i64
            }
        });
        assert_eq!(conversation_items(&early, 2).iter().map(|i| (i.kind, i.text.as_str())).collect::<Vec<_>>(), [("tool", "Rested · 11s (of 45s)"), ("result", "")]);
    }
}
