//! Aside's conversation transcripts (`~/.aside/u/<id>/sessions/<date>_<sid>/messages.jsonl`) and
//! `session_turns` fallback when an ephemeral session has no JSONL file on disk.
//!
//! Each JSONL line carries a Unix millisecond `timestamp` and a `role`:
//! - `user`: string or content array of text/image parts
//! - `assistant`: content array of `thinking`, `text`, and `toolCall` (`id`, `name`, `arguments`)
//! - `toolResult`: `toolCallId`, `toolName`, `isError`, and `content` array of text parts
//! - `turn-lifecycle`: `event` (`started`, `finished`, `aborted`, ...)

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use serde_json::Value;

use crate::transcript::{clip_input, clip_output_to, file_at, file_newer, file_page, file_tool_output, item, Item, Page, FULL_OUTPUT_MAX, OUTPUT_MAX};
use crate::util::{code, one_line, truncate};

use super::db;
use super::Aside;
use crate::harness::Ctx;
use crate::model::Session;

/// Finds `<home>/sessions/*_<id>/messages.jsonl` (or `<home>/sessions/<id>/messages.jsonl`).
pub fn find(home: &Path, id: &str) -> Option<PathBuf> {
    let dir = home.join("sessions");
    let direct = dir.join(id).join("messages.jsonl");
    if direct.is_file() {
        return Some(direct);
    }
    let suffix = format!("_{id}");
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let name = e.file_name();
        let s = name.to_string_lossy();
        if s == id || s.ends_with(&suffix) {
            let p = e.path().join("messages.jsonl");
            p.is_file().then_some(p)
        } else {
            None
        }
    })
}

/// Extracts the Aside session id from a `sessions/2026-11-30_<id>/messages.jsonl` path.
pub fn id_from_path(path: &Path) -> Option<String> {
    if path.file_name().and_then(|n| n.to_str()) != Some("messages.jsonl") {
        return None;
    }
    let folder = path.parent()?.file_name()?.to_str()?;
    let id = folder.rsplit_once('_').map(|(_, id)| id).unwrap_or(folder);
    (!id.is_empty()).then(|| id.to_string())
}

/// Reads a page of a session's conversation from `messages.jsonl`, falling back to `state.db`'s
/// `session_turns` or the in-memory retained cache (for recently purged ephemeral CLI helpers).
pub fn page(home: &Path, key: &str, id: &str, before: Option<u64>, limit: usize) -> Result<Page> {
    if let Some(path) = find(home, id) {
        return file_page(&path, line_items, before, limit);
    }
    let turns = db::read_turns(home, id);
    let turns = if turns.is_empty() { super::retained_turns(key) } else { turns };
    if turns.is_empty() {
        bail!("No transcript found for Aside session {id}.");
    }
    Ok(turns_page(&turns, before, limit))
}

/// Reads items at `cursor` from `messages.jsonl`, or matching `cursor` in `session_turns` /
/// retained turns when an ephemeral session has no JSONL file on disk.
pub fn items_at(home: &Path, key: &str, id: &str, cursor: u64) -> Result<Vec<Item>> {
    if let Some(path) = find(home, id) {
        return file_at(&path, line_items, cursor);
    }
    let turns = db::read_turns(home, id);
    let turns = if turns.is_empty() { super::retained_turns(key) } else { turns };
    Ok(turns_items(&turns).into_iter().filter(|i| i.cursor == cursor).collect())
}

/// Reads items written after `after`.
pub fn newer(home: &Path, key: &str, id: &str, after: u64) -> Result<Page> {
    if let Some(path) = find(home, id) {
        return file_newer(&path, line_items, after);
    }
    let turns = db::read_turns(home, id);
    let turns = if turns.is_empty() { super::retained_turns(key) } else { turns };
    let mut items = turns_items(&turns);
    let end = items.last().map(|i| i.cursor + 1).unwrap_or(0);
    items.retain(|i| i.cursor >= after);
    Ok(Page { items, before: None, after: end })
}

fn turns_items(turns: &[db::TurnRow]) -> Vec<Item> {
    let mut out = Vec::new();
    for t in turns {
        let base = (t.id.max(0) as u64) * 2;
        if !t.user_message.trim().is_empty() {
            out.push(Item { cursor: base, n: 0, ..item(t.started_at, "you", t.user_message.trim()) });
        }
        if let Some(ans) = t.final_assistant_message.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let at = t.finished_at.or(t.aborted_at).unwrap_or(t.started_at);
            out.push(Item { cursor: base + 1, n: 0, ..item(at, "agent", ans) });
        }
    }
    out
}

fn turns_page(turns: &[db::TurnRow], before: Option<u64>, limit: usize) -> Page {
    let mut items = turns_items(turns);
    let end = items.last().map(|i| i.cursor + 1).unwrap_or(0);
    if let Some(b) = before {
        items.retain(|i| i.cursor < b);
    }
    let drop = items.len().saturating_sub(limit);
    let next_before = (drop > 0).then(|| items[drop].cursor);
    items.drain(..drop);
    Page { items, before: next_before, after: end }
}

/// Reads full tool output for item `(cursor, n)` from `messages.jsonl`.
pub fn tool_output(home: &Path, id: &str, cursor: u64, n: u32) -> Result<Option<codealong_peer::api::ToolOutput>> {
    let Some(path) = find(home, id) else { return Ok(None) };
    file_tool_output(&path, line_items_full, cursor, n)
}

/// Parses one line of `messages.jsonl` into transcript items.
pub fn line_items(v: &Value, fallback_at: i64) -> Vec<Item> {
    line_items_capped(v, fallback_at, OUTPUT_MAX)
}

fn line_items_full(v: &Value, fallback_at: i64) -> Vec<Item> {
    line_items_capped(v, fallback_at, FULL_OUTPUT_MAX)
}

fn line_items_capped(v: &Value, fallback_at: i64, output_max: usize) -> Vec<Item> {
    let at = v.get("timestamp").and_then(Value::as_i64).map(db::to_ms).unwrap_or(fallback_at);
    match v.get("role").and_then(Value::as_str) {
        Some("user") => {
            let text = extract_text(v.get("content"));
            if text.is_empty() { Vec::new() } else { vec![item(at, "you", text)] }
        }
        Some("assistant") => {
            let mut out = Vec::new();
            let Some(parts) = v.get("content").and_then(Value::as_array) else {
                let text = extract_text(v.get("content"));
                return if text.is_empty() { Vec::new() } else { vec![item(at, "agent", text)] };
            };
            for p in parts {
                match p.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if let Some(t) = p.get("text").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                            out.push(item(at, "agent", t));
                        }
                    }
                    Some("toolCall") => {
                        let name = p.get("name").and_then(Value::as_str).unwrap_or("tool");
                        let args = p.get("arguments");
                        let (label, input, shell, file) = tool_summary(name, args);
                        out.push(Item {
                            id: p.get("id").and_then(Value::as_str).map(String::from),
                            input,
                            shell,
                            file,
                            ..item(at, "tool", label)
                        });
                    }
                    _ => {}
                }
            }
            out
        }
        Some("toolResult") => {
            let text = extract_text(v.get("content"));
            let failed = v.get("isError").and_then(Value::as_bool).unwrap_or(false);
            let (output, output_clipped) = if text.is_empty() {
                (None, false)
            } else {
                let (o, clipped) = clip_output_to(&text, output_max);
                (Some(o), clipped)
            };
            vec![Item {
                id: v.get("toolCallId").and_then(Value::as_str).map(String::from),
                output,
                output_clipped,
                failed,
                ..item(at, "result", "")
            }]
        }
        Some("turn-lifecycle") if v.get("event").and_then(Value::as_str) == Some("aborted") => {
            vec![crate::transcript::stopped(at)]
        }
        _ => Vec::new(),
    }
}

/// Prose for full-text search (`Adapter::prose`): only `user` and `assistant` text.
pub fn prose(raw: &[u8]) -> Option<(i64, bool, String)> {
    let is_user = memchr::memmem::find(raw, br#""role":"user""#).is_some();
    let is_asst = !is_user && memchr::memmem::find(raw, br#""role":"assistant""#).is_some();
    if !is_user && !is_asst {
        return None;
    }
    let v: Value = serde_json::from_slice(raw).ok()?;
    let role = v.get("role").and_then(Value::as_str)?;
    let you = match role {
        "user" => true,
        "assistant" => false,
        _ => return None,
    };
    let text = extract_text(v.get("content"));
    if text.is_empty() {
        return None;
    }
    let at = v.get("timestamp").and_then(Value::as_i64).map(db::to_ms).unwrap_or(0);
    Some((at, you, text))
}

/// Reads the last tool label from the end of `messages.jsonl`, for a running session's excerpt.
pub fn last_tool(path: &Path) -> Option<String> {
    let text = crate::util::read_last(path, 32 * 1024).ok()?.text();
    for line in text.lines().rev() {
        if memchr::memmem::find(line.as_bytes(), br#""toolCall""#).is_none() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(parts) = v.get("content").and_then(Value::as_array) else { continue };
        for p in parts.iter().rev() {
            if p.get("type").and_then(Value::as_str) == Some("toolCall") {
                let name = p.get("name").and_then(Value::as_str).unwrap_or("tool");
                return Some(tool_summary(name, p.get("arguments")).0);
            }
        }
    }
    None
}

fn extract_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn tool_summary(name: &str, args: Option<&Value>) -> (String, Option<String>, bool, Option<String>) {
    let str_arg = |keys: &[&str]| {
        keys.iter()
            .filter_map(|k| args?.get(*k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()))
            .next()
    };
    match name {
        "bash" | "shell" => {
            let cmd = str_arg(&["command", "cmd"]);
            let label = match cmd {
                Some(c) => format!("bash · {}", code(&one_line(c, 80))),
                None => "bash".to_string(),
            };
            (label, cmd.map(clip_input), cmd.is_some(), None)
        }
        "read_file" | "write_file" | "edit_file" => {
            let path = str_arg(&["path", "file_path", "filePath"]);
            let label = match path {
                Some(p) => format!("{name} · {}", code(&truncate(p, 80))),
                None => name.to_string(),
            };
            let input = args.map(|a| clip_input(&a.to_string()));
            (label, input, false, path.map(String::from))
        }
        "repl" => {
            let snippet = str_arg(&["code", "script"]);
            let label = match snippet {
                Some(c) => format!("repl · {}", code(&one_line(c, 80))),
                None => "repl".to_string(),
            };
            (label, snippet.map(clip_input), false, None)
        }
        _ => {
            let detail = str_arg(&["url", "query", "path", "command", "prompt", "name"]);
            let label = match detail {
                Some(d) => format!("{name} · {}", code(&one_line(d, 80))),
                None => name.to_string(),
            };
            let input = args.filter(|a| !a.is_null()).map(|a| clip_input(&a.to_string()));
            (label, input, false, None)
        }
    }
}

impl crate::harness::Conversation for Aside {
    fn conversation(&self, ctx: &Ctx, session: &Session, before: Option<u64>, limit: usize) -> Result<Page> {
        page(&ctx.account.home_path(), &session.key, &session.id, before, limit)
    }

    fn conversation_after(&self, ctx: &Ctx, session: &Session, after: u64) -> Result<Page> {
        newer(&ctx.account.home_path(), &session.key, &session.id, after)
    }

    fn tool_output(&self, ctx: &Ctx, session: &Session, cursor: u64, n: u32) -> Result<Option<codealong_peer::api::ToolOutput>> {
        crate::aside::transcript::tool_output(&ctx.account.home_path(), &session.id, cursor, n)
    }

    fn conversation_at(&self, ctx: &Ctx, session: &Session, cursor: u64) -> Result<Vec<crate::transcript::Item>> {
        items_at(&ctx.account.home_path(), &session.key, &session.id, cursor)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_aside_jsonl_lines() {
        let user: Value = serde_json::json!({"role": "user", "content": "Check my inbox", "timestamp": 1796086602396_i64});
        let asst: Value = serde_json::json!({
            "role": "assistant",
            "timestamp": 1796086602596_i64,
            "content": [
                {"type": "thinking", "thinking": "hidden"},
                {"type": "toolCall", "id": "tc1", "name": "repl", "arguments": {"code": "await openTab('https://mail.google.com')"}},
                {"type": "text", "text": "You have 2 unread emails."}
            ]
        });
        let res: Value = serde_json::json!({
            "role": "toolResult",
            "toolCallId": "tc1",
            "toolName": "repl",
            "isError": false,
            "timestamp": 1796086604707_i64,
            "content": [{"type": "text", "text": "Opened Gmail"}]
        });
        let u = line_items(&user, 0);
        assert_eq!(u.len(), 1);
        assert_eq!((u[0].kind, u[0].text.as_str(), u[0].at), ("you", "Check my inbox", 1796086602396));

        let a = line_items(&asst, 0);
        assert_eq!(a.len(), 2);
        assert_eq!((a[0].kind, a[0].id.as_deref()), ("tool", Some("tc1")));
        assert!(a[0].text.contains("repl"));
        assert_eq!((a[1].kind, a[1].text.as_str()), ("agent", "You have 2 unread emails."));

        let r = line_items(&res, 0);
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].kind, r[0].id.as_deref(), r[0].output.as_deref(), r[0].failed), ("result", Some("tc1"), Some("Opened Gmail"), false));
    }

    #[test]
    fn prose_extracts_only_user_and_assistant_text() {
        let u = br#"{"role":"user","content":"Find my flights","timestamp":1796086602396}"#;
        let a = br#"{"role":"assistant","content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"Found 1 flight."}],"timestamp":1796086606453}"#;
        let t = br#"{"role":"toolResult","toolCallId":"1","content":[{"type":"text","text":"noisy html"}],"timestamp":1796086604000}"#;
        assert_eq!(prose(u), Some((1796086602396, true, "Find my flights".into())));
        assert_eq!(prose(a), Some((1796086606453, false, "Found 1 flight.".into())));
        assert_eq!(prose(t), None);
    }

    #[test]
    fn extracts_session_id_from_transcript_path() {
        assert_eq!(id_from_path(Path::new("/Users/me/.aside/u/0/sessions/2026-11-30_B8pSr9eKgXpPL3Z4/messages.jsonl")).as_deref(), Some("B8pSr9eKgXpPL3Z4"));
        assert_eq!(id_from_path(Path::new("/Users/me/.aside/u/0/memory/.history.jsonl")), None);
    }
}
