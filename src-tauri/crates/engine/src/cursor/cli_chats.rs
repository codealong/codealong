//! Cursor CLI (`cursor-agent`) chats from `store.db` metadata, sidecars, and JSONL transcripts.

use super::*;

/* ---- The command line's chats ---- */

/// What a chat's `store.db` says of it: its `meta` row's value is JSON written as hex.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meta {
    pub name: Option<String>,
    pub created_at: Option<i64>,
    pub model: Option<String>,
    pub mode: Option<String>,
    /// `approvalMode`, else `unrestricted` where `isRunEverything` says so, as the command line
    /// reads them (2026.08.11's code).
    pub approval: Option<String>,
    /// It's a subagent's chat (`subagentInfo`, naming the chat that started it), which the
    /// command line's own list of chats leaves out. 2026.10.16 writes no `meta.json` for one.
    pub subagent: bool,
}

pub(super) fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// A `meta` value: hex for JSON, or the JSON itself.
pub fn parse_meta(value: &str) -> Meta {
    let json = decode_hex(value).and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| value.to_string());
    let v: Value = serde_json::from_str(&json).unwrap_or(Value::Null);
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let approval = text("approvalMode").or_else(|| (v.get("isRunEverything").and_then(Value::as_bool) == Some(true)).then(|| "unrestricted".to_string()));
    let subagent = v.get("subagentInfo").is_some_and(|i| !i.is_null());
    Meta { name: text("name"), created_at: v.get("createdAt").and_then(Value::as_i64), model: text("lastUsedModel"), mode: text("mode"), approval, subagent }
}

/// None when the database can't be opened or has no meta row yet.
pub(super) fn read_meta(store: &Path) -> Option<Meta> {
    let db = crate::harness::open_database(store)?;
    db.query_row("SELECT value FROM meta WHERE key = '0'", [], |r| r.get::<_, String>(0)).map(|v| parse_meta(&v)).ok()
}

/// What the command line writes beside a chat's database as it makes it, `meta.json`
/// (`{schemaVersion, createdAtMs, updatedAtMs, hasConversation, title, cwd, isSubagent}`,
/// 2026.08.11 on): the folder it works in, which the database doesn't say, and whether it's a
/// subagent's, which its own list of chats leaves out.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Sidecar {
    pub cwd: Option<String>,
    pub subagent: bool,
    pub has_conversation: Option<bool>,
}

pub fn parse_sidecar(text: &str) -> Sidecar {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    Sidecar {
        cwd: v.get("cwd").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string),
        subagent: v.get("isSubagent").and_then(Value::as_bool) == Some(true),
        has_conversation: v.get("hasConversation").and_then(Value::as_bool),
    }
}

/// A folder's path as Cursor names the folder of its records for it under `projects`: each run
/// of characters that aren't letters or digits one `-`.
pub fn slug(path: &str) -> String {
    let mut out = String::new();
    for c in path.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The folder whose slug `name` is, found by walking down from `root` through the folders whose
/// own slugs lead it. Many paths make one slug; the first folder that's there wins.
pub fn unslug(root: &Path, name: &str) -> Option<PathBuf> {
    fn walk(dir: &Path, rest: &str, depth: usize) -> Option<PathBuf> {
        if depth > 24 {
            return None;
        }
        let entries = std::fs::read_dir(dir).ok()?;
        let mut kids: Vec<(String, PathBuf)> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| (slug(&e.file_name().to_string_lossy()), e.path())).filter(|(s, _)| !s.is_empty()).collect();
        // Longer names first, so `app-two` is tried before `app`.
        kids.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        for (s, path) in kids {
            if rest == s {
                return Some(path);
            }
            if let Some(found) = rest.strip_prefix(s.as_str()).and_then(|r| r.strip_prefix('-')).and_then(|more| walk(&path, more, depth + 1)) {
                return Some(found);
            }
        }
        None
    }
    walk(root, name, 0)
}

/// Where a chat's transcript is, under the account's `projects`, whichever folder's it is.
pub(super) fn find_transcript(home: &Path, id: &str) -> Option<PathBuf> {
    let projects = std::fs::read_dir(home.join("projects")).ok()?;
    projects.flatten().map(|p| p.path().join("agent-transcripts").join(id).join(format!("{id}.jsonl"))).find(|p| p.is_file())
}

/// A command line chat's transcript: under the folder its copy's `meta.json` says it works in,
/// by Cursor's name for it (`slug`, its `workspace-paths.js`), and none until that's written,
/// since another copy's (`cli_chat_dir`) is of another conversation. One without a folder (from
/// before 2026.08.11) has whichever there is.
pub(super) fn cli_transcript(home: &Path, id: &str, side: &Sidecar) -> Option<PathBuf> {
    match side.cwd.as_deref() {
        Some(cwd) => Some(home.join("projects").join(slug(cwd)).join("agent-transcripts").join(id).join(format!("{id}.jsonl"))).filter(|p| p.is_file()),
        None => find_transcript(home, id),
    }
}

pub(super) fn read_sidecar(dir: &Path) -> Sidecar {
    std::fs::read_to_string(dir.join("meta.json")).map(|t| parse_sidecar(&t)).unwrap_or_default()
}

/// When a command line chat's database was last written, its write-ahead log included; None
/// while it has none.
pub(super) fn store_written(dir: &Path) -> Option<i64> {
    let store = dir.join(STORE_DB);
    let wal = PathBuf::from(format!("{}-wal", store.display()));
    store.is_file().then(|| [&store, &wal].into_iter().filter_map(|p| crate::util::mtime_ms(p)).max()).flatten()
}

/// The command line's chats under `home`, written to since `since_ms` or in `keep`, newest
/// first, but not subagents': each in the folder its `meta.json` says, which an older one has
/// none of (`cli_cwd`). One a chat, however many folders have a copy (`cli_chat_dir`). A
/// database not written since `metas` read it isn't opened again, nor its records looked for,
/// and `metas` is left with the chats read this time.
pub fn read_cli_chats(home: &Path, since_ms: i64, keep: &HashSet<String>, metas: &mut Metas) -> Vec<Chat> {
    let Ok(folders) = std::fs::read_dir(home.join("chats")) else { return Vec::new() };
    let mut latest: HashMap<String, (i64, PathBuf)> = HashMap::new();
    for dir in folders.flatten().filter_map(|f| std::fs::read_dir(f.path()).ok()).flatten().flatten().map(|c| c.path()) {
        let Some(at) = store_written(&dir) else { continue };
        let id = file_name(&dir);
        // The copy `cli_chat_dir` takes: `max` on the pair.
        if latest.get(&id).map_or(true, |was| *was < (at, dir.clone())) {
            latest.insert(id, (at, dir));
        }
    }
    let mut out = Vec::new();
    let mut read = Metas::new();
    for (id, (at, dir)) in latest {
        let store = dir.join(STORE_DB);
        let (side, transcript, located) = locate(home, &id, &dir, at, metas.located.remove(&dir));
        read.located.insert(dir.clone(), located);
        let files = [Some(store.clone()), Some(PathBuf::from(format!("{}-wal", store.display()))), transcript.clone()];
        let written = files.into_iter().flatten().filter_map(|p| crate::util::mtime_ms(&p)).max().unwrap_or(0);
        if written < since_ms && !keep.contains(&id) {
            continue;
        }
        if side.subagent {
            continue;
        }
        let meta = match metas.read.remove(&dir) {
            Some((was, meta)) if was == at => Some(meta),
            _ => read_meta(&store),
        };
        // A read that failed is tried again next time, written since or not.
        if let Some(meta) = &meta {
            read.read.insert(dir.clone(), (at, meta.clone()));
        }
        let meta = meta.unwrap_or_default();
        if meta.subagent {
            continue;
        }
        let transcript_at = transcript.as_deref().and_then(crate::util::mtime_ms);
        out.push(Chat { id, title: meta.name, cwd: side.cwd, created_at: meta.created_at.unwrap_or(written), last_updated: written, model: meta.model, mode: meta.mode, approval: meta.approval, cli: true, has_conversation: side.has_conversation, dir: Some(dir), transcript, transcript_at, ..Chat::default() });
    }
    *metas = read;
    out.sort_by(|a, b| b.last_updated.cmp(&a.last_updated));
    out
}

/// A command line chat's folder under `home`, `chats/<hash>/<id>`, once its database is there.
/// The command line keeps a folder's chats under an MD5 of its path and takes `--resume <id>` in
/// another folder for a new chat there under the same id, with nothing of what was said before:
/// a review resumed after its worktree had gone left two (2026-10-27). Of those, the one written
/// last is the chat that goes on, and the others are no longer read.
pub(super) fn cli_chat_dir(home: &Path, id: &str) -> Option<PathBuf> {
    let chats = std::fs::read_dir(home.join("chats")).ok()?;
    chats.flatten().map(|f| f.path().join(id)).filter_map(|d| Some((store_written(&d)?, d))).max().map(|(_, d)| d)
}

/// The folder a command line chat works in, from where its transcript is kept: its database's
/// folder is named for a hash of it, which can't be read back.
pub(super) fn cli_cwd(c: &Chat) -> Option<String> {
    let project = c.transcript.as_deref()?.parent()?.parent()?.parent()?;
    unslug(Path::new("/"), &file_name(project)).map(|p| p.to_string_lossy().into_owned())
}

/// What you asked, and when, out of a prompt as a transcript writes it: the time as a sentence
/// in `<timestamp>`, the words in `<user_query>`.
pub(super) fn prompt_of(text: &str) -> (String, Option<i64>) {
    let inner = |tag: &str| text.split_once(&format!("<{tag}>")).and_then(|(_, rest)| rest.split_once(&format!("</{tag}>"))).map(|(x, _)| x.trim());
    let asked = inner("user_query").unwrap_or(text).trim().to_string();
    (asked, inner("timestamp").and_then(prompt_time))
}

/// Whether a line written as a prompt of yours is Cursor's own, which nobody typed. In this Mac's
/// transcripts (2026-11-29, some 1,000 such lines in 355 chats) every prompt typed or sent had its
/// words in `<user_query>`, and the 28 without were Cursor's: its list of subagents and tools
/// (`<available_subagent_types>`…`</dynamic_tools>`), written just before a prompt, and a
/// `<timestamp>` alone, written just before it tells its agent a background task ended
/// (`TASK_ENDED`). Read as yours, they showed in the conversation as prompts of yours made of tags
/// and counted as yours in the analytics. Neither has a time the prompt after it lacks. A line
/// with no text (a prompt of only an image, say) is read as before.
pub(super) fn cursors_own(text: &str) -> bool {
    if text.is_empty() || text.contains("<user_query>") {
        return false;
    }
    let rest = match text.split_once("<timestamp>").and_then(|(before, rest)| Some((before, rest.split_once("</timestamp>")?.1))) {
        Some((before, after)) => format!("{before}{after}"),
        None => text.to_string(),
    };
    let rest = rest.trim();
    rest.is_empty() || rest.starts_with('<')
}

/// "Wednesday, Sep 2, 2026, 4:21 PM (UTC-7)" as epoch milliseconds.
pub(super) fn prompt_time(s: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (when, zone) = s.split_once('(').map(|(w, z)| (w.trim(), z.trim_end_matches(')').trim())).unwrap_or((s.trim(), "UTC"));
    let parts: Vec<&str> = when.split(',').map(str::trim).collect();
    // [weekday,] "Sep 2", "2026", "4:21 PM"
    let parts = if parts.len() == 4 { &parts[1..] } else { &parts[..] };
    let [md, year, time] = parts else { return None };
    let (month, day) = md.split_once(' ')?;
    let month = MONTHS.iter().position(|m| month.starts_with(m))? + 1;
    let (clock, half) = time.split_once(' ').unwrap_or((time, ""));
    let (h, m) = clock.split_once(':')?;
    let mut hour: i64 = h.parse().ok()?;
    match half {
        "PM" if hour < 12 => hour += 12,
        "AM" if hour == 12 => hour = 0,
        _ => {}
    }
    let offset = zone.strip_prefix("UTC").or_else(|| zone.strip_prefix("GMT")).unwrap_or("");
    let sign = if offset.starts_with('-') { '-' } else { '+' };
    let unsigned = offset.trim_start_matches(['+', '-']);
    let offset = match unsigned.split_once(':') {
        _ if unsigned.is_empty() => "Z".to_string(),
        Some((h, m)) => format!("{sign}{:02}:{:02}", h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        None => format!("{sign}{:02}:00", unsigned.parse::<i64>().ok()?),
    };
    parse_rfc3339_ms(&format!("{year}-{month:02}-{:02}T{hour:02}:{:02}:00{offset}", day.parse::<i64>().ok()?, m.parse::<i64>().ok()?))
}

/// A transcript line: yours, the agent's words and calls, or the end of a turn.
pub(super) enum Line {
    You { text: String, at: Option<i64> },
    Agent { text: String, calls: Vec<Call> },
    /// `error` says why, when the turn ended on one.
    TurnEnded { error: Option<String> },
}

pub(super) fn line(v: &Value) -> Option<Line> {
    if v.get("type").and_then(Value::as_str) == Some("turn_ended") {
        return Some(Line::TurnEnded { error: (v.get("status").and_then(Value::as_str) == Some("error")).then(|| turn_error(v)) });
    }
    let parts = v.pointer("/message/content").and_then(Value::as_array)?;
    let text: Vec<&str> = parts.iter().filter(|p| p.get("type").and_then(Value::as_str) == Some("text")).filter_map(|p| p.get("text").and_then(Value::as_str)).collect();
    let text = text.join("\n").trim().to_string();
    match v.get("role").and_then(Value::as_str)? {
        "user" if cursors_own(&text) => None,
        "user" => {
            let (asked, at) = prompt_of(&text);
            Some(Line::You { text: asked, at })
        }
        "assistant" => {
            let uses = parts.iter().filter(|p| p.get("type").and_then(Value::as_str) == Some("tool_use"));
            let calls = uses
                .map(|p| {
                    // The transcript names its tools as Claude Code does.
                    let name = match p.get("name").and_then(Value::as_str).unwrap_or("tool") {
                        "Shell" | "Bash" => "run_terminal_command",
                        "Read" => "read_file",
                        "Write" | "StrReplace" | "Edit" => "edit_file",
                        "Delete" => "delete_file",
                        "Grep" => "grep",
                        "Glob" => "glob_file_search",
                        "SemanticSearch" => "codebase_search",
                        "WebSearch" => "web_search",
                        "WebFetch" => "web_fetch",
                        "TodoWrite" => "todo_write",
                        "Task" => "task",
                        other => other,
                    };
                    call(&serde_json::json!({ "name": name, "params": p.get("input").cloned().unwrap_or(Value::Null), "status": "completed" }))
                })
                .collect();
            Some(Line::Agent { text, calls })
        }
        _ => None,
    }
}

/// Why a turn stopped, in the words of its `turn_ended` line's `error`: "[resource_exhausted]
/// Error" when Cursor's servers turned a request away (2026-10-22), while the plan had room.
pub(super) fn turn_error(v: &Value) -> String {
    match v.get("error").and_then(Value::as_str).map(str::trim).filter(|e| !e.is_empty()) {
        Some(why) => format!("The turn stopped with an error: {why}"),
        None => "The turn stopped with an error".to_string(),
    }
}

/// A transcript line's items (transcript.rs). The lines carry no times of their own, only your
/// prompts say when.
pub(super) fn transcript_items(v: &Value, at: i64) -> Vec<Item> {
    match line(v) {
        Some(Line::You { text, at: asked }) if !text.is_empty() => vec![item(asked.unwrap_or(at), "you", text)],
        Some(Line::Agent { text, calls }) => {
            let mut out = Vec::new();
            if !text.is_empty() {
                out.push(item(at, "agent", text));
            }
            for c in calls {
                let shell = c.command.as_deref().is_some_and(|cmd| !cmd.trim().is_empty() && kept_whole(cmd));
                out.push(Item { input: Some(clip_input(&c.input)).filter(|i| !i.is_empty()), shell, cwd: c.cwd.clone().filter(|_| shell), file: c.file, ..item(at, "tool", c.label) });
            }
            out
        }
        Some(Line::TurnEnded { error: Some(why) }) => vec![item(at, "note", why)],
        _ => Vec::new(),
    }
}

/// When a command line chat's items (`transcript_items`) happened, as near as its record says: it
/// keeps a time only for each prompt, the minute it was written in (`prompt_time`). What came
/// after a prompt takes that prompt's time, so a reply from a minute that also had a later prompt
/// isn't taken for that prompt's (`session wait`), and one dated so is known by it as dated by its
/// prompt (`autoreview::reply_after`). What came before the page's first prompt takes that
/// prompt's time; with no prompt in the page, the session's last prompt's where the page ends the
/// record (`to_end`), as what came after that prompt, else the session's start. In a page that
/// ends the record, its last item takes the time the record was last written (`written`) where
/// that's later: a turn can end on an error hours after anything else in it was written (a review
/// whose turn gave up after five hours of resuming, 2026-10-28).
pub(super) fn timed(mut page: Page, s: &Session, to_end: bool, written: Option<i64>) -> Page {
    let mut known = match page.items.iter().map(|i| i.at).find(|t| *t > 0) {
        Some(t) => t,
        None if to_end => s.last_prompt_at,
        None => s.started_at.unwrap_or(s.last_prompt_at),
    };
    let mut last_untimed = false;
    for it in page.items.iter_mut() {
        last_untimed = it.at <= 0;
        if last_untimed {
            it.at = known;
        } else {
            known = it.at;
        }
    }
    if let (true, true, Some(at), Some(last)) = (to_end, last_untimed, written, page.items.last_mut()) {
        last.at = last.at.max(at);
    }
    page
}

/// What the end of a transcript says, in the chat's folder `own`.
pub(super) fn transcript_tail(path: &Path, own: Option<&str>) -> Tail {
    let Ok(end) = crate::util::read_last(path, TAIL_BYTES) else { return Tail::default() };
    let mut bubbles = Vec::new();
    let mut ended = true;
    let mut errored = None;
    for v in end.text().lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        match line(&v) {
            Some(Line::You { text, at }) => {
                bubbles.push(Bubble { you: true, at: at.unwrap_or(0), text, call: None, error: None });
                ended = false;
                errored = None;
            }
            Some(Line::Agent { text, calls }) => {
                if !text.is_empty() {
                    bubbles.push(Bubble { you: false, at: 0, text, call: None, error: None });
                }
                bubbles.extend(calls.into_iter().map(|c| Bubble { you: false, at: 0, text: String::new(), call: Some(c), error: None }));
            }
            Some(Line::TurnEnded { error }) => {
                ended = true;
                errored = error;
            }
            None => {}
        }
    }
    let mut tail = tail_of(&bubbles, own);
    tail.turn_open = !ended;
    tail.error = errored;
    if tail.first_prompt.is_none() {
        tail.first_prompt = crate::util::read_head(path, TAIL_BYTES as usize).and_then(|head| {
            head.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find_map(|v| match line(&v) {
                Some(Line::You { text, .. }) => Some(one_line(&text, 140)).filter(|t| !t.is_empty()),
                _ => None,
            })
        });
    }
    tail
}

