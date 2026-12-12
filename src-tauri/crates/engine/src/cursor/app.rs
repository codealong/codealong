//! Cursor desktop app chats from global `state.vscdb` (`composerHeaders` and `cursorDiskKV`).

use super::*;

/* ---- The app's chats ---- */

pub(super) fn flag(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().is_some_and(|n| n != 0),
        _ => false,
    }
}

/// The app's chats changed since `since_ms`, plus any in `keep` (pinned ones), newest first,
/// without what their messages say (`read_state`, `app_tail`). Subagents' chats are left out,
/// and so are the empty ones every new window makes (no name, nothing written) and drafts.
pub fn read_app_chats(db: &Connection, since_ms: i64, keep: &HashSet<String>) -> rusqlite::Result<Vec<Chat>> {
    let mut stmt = db.prepare("SELECT composerId, createdAt, lastUpdatedAt, isArchived, CAST(value AS TEXT), checkpointAt FROM composerHeaders WHERE isSubagent = 0")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, Option<i64>>(5)?)))?;
    let mut out = Vec::new();
    for (id, created, updated, archived, value, checkpoint) in rows.flatten() {
        let v: Value = value.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null);
        let name = v.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
        if flag(&v, "isDraft") || (name.is_none() && updated.is_none()) {
            continue;
        }
        let created_at = created.unwrap_or(0);
        // `lastUpdatedAt` is when you last sent it something; a checkpoint is written as a turn
        // goes on, and the latest message's time comes with its tail (`Tail::last_at`).
        let last_updated = updated.unwrap_or(created_at).max(checkpoint.unwrap_or(0));
        if last_updated < since_ms && !keep.contains(&id) {
            continue;
        }
        let cwd = v.pointer("/workspaceIdentifier/uri/fsPath").and_then(Value::as_str).map(|p| p.trim_end_matches('/').to_string()).filter(|p| !p.is_empty());
        // The branch it last worked on, of the repos it tracked.
        let branches = v.get("trackedGitRepos").and_then(Value::as_array).into_iter().flatten().flat_map(|r| r.get("branches").and_then(Value::as_array).into_iter().flatten());
        let branch = branches.max_by_key(|b| b.get("lastInteractionAt").and_then(Value::as_i64).unwrap_or(0)).and_then(|b| b.get("branchName")?.as_str()).map(str::to_string);
        let header_mode = v.get("unifiedMode").and_then(Value::as_str).filter(|m| !m.is_empty()).map(str::to_string);
        out.push(Chat { id, title: name, cwd, created_at, last_updated, archived: archived.unwrap_or(0) != 0, blocking: flag(&v, "hasBlockingPendingActions"), branch, header_mode, ..Chat::default() });
    }
    out.sort_by(|a, b| b.last_updated.cmp(&a.last_updated));
    Ok(out)
}

/// What a chat's composerData says now. The app writes it with each message, where its header
/// can lag a minute behind; it's read only once it has been written since (`written`).
pub(super) fn read_state(db: &Connection, c: &mut Chat) {
    let got = db.query_row(
        "SELECT json_extract(t, '$.status'), json_extract(t, '$.lastUpdatedAt'), json_extract(t, '$.name'), json_extract(t, '$.hasBlockingPendingActions'), \
         json_extract(t, '$.gitWorktree.worktreePath'), json_extract(t, '$.gitWorktree.branchName'), \
         json_array_length(t, '$.fullConversationHeadersOnly'), length(t), json_extract(t, '$.unifiedMode'), json_extract(t, '$.agentApprovalModeOverride') \
         FROM (SELECT CAST(value AS TEXT) AS t FROM cursorDiskKV WHERE key = ?1)",
        [format!("composerData:{}", c.id)],
        |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<i64>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
            ))
        },
    );
    let Ok((status, updated, name, blocking, worktree, branch, messages, written, mode, approval)) = got else { return };
    c.status = status.unwrap_or_default();
    c.last_updated = c.last_updated.max(updated.unwrap_or(0));
    if let Some(name) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
        c.title = Some(name);
    }
    // The header's word may be a minute old, and an aborted chat's is often left set.
    c.blocking = blocking.is_some_and(|b| b != 0) || (c.blocking && c.generating());
    if let Some(w) = worktree.filter(|w| !w.is_empty()) {
        c.cwd = Some(w.trim_end_matches('/').to_string());
    }
    c.branch = branch.or(c.branch.take());
    c.messages = messages.unwrap_or(0);
    c.written = written.unwrap_or(0);
    c.mode = mode.filter(|m| !m.is_empty());
    c.approval = approval.filter(|a| !a.is_empty());
}

/// What a model's effort is among its parameters, by model: `reasoning_effort`, `effort`, or
/// `reasoning` (with `none` and `extra-high` among its levels). A `thinking` switch is no level.
pub(super) const EFFORT_PARAMETERS: [&str; 3] = ["reasoning_effort", "effort", "reasoning"];

/// The model a chat's picker set and its effort, from composerData's `modelConfig`, as the app
/// reads it: the first of `selectedModels` (`{modelId, parameters: [{id, value}]}`), else the
/// `modelName` older chats keep alone (which can be a legacy one beside a newer pick). The effort
/// is that model's effort parameter, None where the picker left the model's own.
pub(super) fn model_of(config: &Value) -> (Option<String>, Option<String>) {
    let selected = config.pointer("/selectedModels/0").unwrap_or(&Value::Null);
    let model = selected.get("modelId").or(config.get("modelName")).and_then(Value::as_str).filter(|m| !m.is_empty()).map(str::to_string);
    (model, effort_of(selected))
}

pub(super) fn effort_of(selected: &Value) -> Option<String> {
    let parameters = selected.get("parameters")?.as_array()?;
    let value = |id: &str| parameters.iter().find(|p| p.get("id").and_then(Value::as_str) == Some(id))?.get("value")?.as_str().filter(|v| !v.is_empty()).map(str::to_string);
    EFFORT_PARAMETERS.iter().find_map(|id| value(id))
}

/// The app's settings for the signed-in user, one JSON row of the ItemTable (half a megabyte,
/// so SQLite walks it): the models it offers, and how it shows the account's usage.
pub(super) const APPLICATION_USER: &str = "src.vs.platform.reactivestorage.browser.reactiveStorageServiceImpl.persistentStorage.applicationUser";

/// A model Cursor offers: its id (`grok-4.7`, `default` for Auto), which the command line's
/// `--model` takes too, the name its picker shows (Grok 4.7, Auto), and whether the picker shows
/// it at all.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Offered {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) shown: bool,
}

/// The models Cursor offers, in the order of the list it keeps, `availableDefaultModels2` in its
/// settings (`APPLICATION_USER`). Its picker shows one that's on by default (`defaultOn`, on when
/// missing) or turned on in its Settings (`aiSettings.modelOverrideEnabled`), unless it's turned
/// off there (`modelOverrideDisabled`), as 3.22.7's `autoEnableSelectedModels` reads them. About
/// 7 ms here (2026-10-14).
pub(super) fn offered_models(db: &Connection) -> Vec<Offered> {
    let read = || -> rusqlite::Result<Vec<Offered>> {
        let mut stmt = db.prepare(
            "SELECT json_extract(m.value, '$.name'), json_extract(m.value, '$.clientDisplayName'), json_extract(m.value, '$.defaultOn'), \
             json_extract(u.t, '$.aiSettings.modelOverrideEnabled'), json_extract(u.t, '$.aiSettings.modelOverrideDisabled') \
             FROM (SELECT CAST(value AS TEXT) AS t FROM ItemTable WHERE key = ?1) AS u, json_each(u.t, '$.availableDefaultModels2') AS m",
        )?;
        let rows = stmt.query_map([APPLICATION_USER], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?)))?;
        let listed = |ids: Option<String>| ids.and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok()).unwrap_or_default();
        Ok(rows
            .flatten()
            .filter_map(|(id, name, default_on, on, off)| {
                let (id, name) = (id.filter(|i| !i.is_empty())?, name.filter(|n| !n.trim().is_empty())?);
                let shown = !listed(off).contains(&id) && (default_on.map_or(true, |d| d != 0) || listed(on).contains(&id));
                Some(Offered { id, name, shown })
            })
            .collect())
    };
    read().unwrap_or_default()
}

/// Cursor's names for its models by id, the ones its picker hides included.
pub(super) fn model_names(db: &Connection) -> HashMap<String, String> {
    offered_models(db).into_iter().map(|m| (m.id, m.name)).collect()
}

/// The models a start or a resume can ask the command line for: the ones Cursor's picker shows,
/// by the id `--model` takes, which gives a model its default settings (the command line's
/// `handleInitialModel`, 2026.08.11). Auto is one of them, `auto` to the command line where the
/// app says `default`: the command line keeps the last model it was started on as its default
/// (`cli-config.json`), and a resume goes on with the chat's own, so the account's own line isn't
/// always Auto. Read from the app's list, so an account without the app offers none.
pub(super) fn start_models(home: &Path) -> Vec<crate::start::ModelOption> {
    let Some(db) = app_db(home).and_then(|p| crate::harness::open_database(&p)) else { return Vec::new() };
    let id = |m: &Offered| if m.id == "default" { "auto".to_string() } else { m.id.clone() };
    offered_models(&db).into_iter().filter(|m| m.shown && crate::start::valid_model(&m.id)).map(|m| crate::start::ModelOption::new(id(&m), m.name)).collect()
}

/// A model as a session says it: by Cursor's name for it, else by its id, Auto's included.
pub(super) fn model_name(id: &str, names: &HashMap<String, String>) -> String {
    match names.get(id) {
        Some(name) => name.clone(),
        None if id == "default" => "Auto".to_string(),
        None => id.to_string(),
    }
}

/// The app's auto-run setting, which every chat runs by unless it has its own (`Chat::approval`):
/// the `agent` entry of `composerState.modes4` in its settings, whatever mode the chat is in, and
/// the name each mode has there (3.22.7's code). Run Everything is `autoRun` with `fullAutoRun`,
/// Auto-review `autoRun` with `smartModeAutoRun`, Allowlist `autoRun` alone, and Ask Every Time
/// no `autoRun`. `approvalMode` in the account's `permissions.json` overrides it and a chat's own
/// (`enforced`); a team's settings, a policy, or a project's `.cursor/permissions.json` can too,
/// and none of them is read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AutoRun {
    /// None when the app's settings say nothing of it.
    pub agent: Option<&'static str>,
    pub names: HashMap<String, String>,
    /// What `permissions.json` sets for every chat: `manual` (as Ask Every Time),
    /// `allowlist` or `unrestricted`.
    pub enforced: Option<&'static str>,
}

/// The account's `permissions.json` `approvalMode`, which the app applies over its auto-run
/// settings (3.22.7's code). None when there's no such file or it sets none.
pub(super) fn enforced_approval(home: &Path) -> Option<&'static str> {
    let text = std::fs::read_to_string(home.join("permissions.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    match v.get("approvalMode")?.as_str()? {
        "manual" => Some("ask-every-time"),
        "allowlist" => Some("allowlist"),
        "unrestricted" => Some("unrestricted"),
        _ => None,
    }
}

/// The ItemTable key that holds the app's settings for its chats.
pub(super) const APP_SETTINGS: &str = "src.vs.platform.reactivestorage.browser.reactiveStorageServiceImpl.persistentStorage.applicationUser";

pub(super) fn read_auto_run(db: &Connection) -> AutoRun {
    let mut out = AutoRun::default();
    let Ok(mut stmt) = db.prepare(
        "SELECT json_extract(m.value, '$.id'), json_extract(m.value, '$.name'), json_extract(m.value, '$.autoRun'), json_extract(m.value, '$.fullAutoRun'), json_extract(m.value, '$.smartModeAutoRun') \
         FROM ItemTable, json_each(CAST(ItemTable.value AS TEXT), '$.composerState.modes4') AS m WHERE ItemTable.key = ?1",
    ) else {
        return out;
    };
    let on = |v: Option<i64>| v.is_some_and(|v| v != 0);
    let rows = stmt.query_map([APP_SETTINGS], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?, r.get::<_, Option<i64>>(4)?)));
    for (id, name, auto, full, smart) in rows.into_iter().flatten().flatten() {
        let Some(id) = id else { continue };
        if id == "agent" {
            out.agent = Some(match (on(auto), on(full), on(smart)) {
                (false, _, _) => "ask-every-time",
                (true, true, _) => "unrestricted",
                (true, false, true) => "auto-review",
                (true, false, false) => "allowlist",
            });
        }
        if let Some(name) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
            out.names.insert(id, name);
        }
    }
    out
}

/// A chat's mode, as the app or the command line has it. Ask and Plan change nothing (the
/// command line calls Ask `search`, and once called Run Everything a mode, `auto-run`); in every
/// other mode its auto-run setting says what it does without asking: its own, else the app's.
pub fn chat_mode(c: &Chat, app: &AutoRun) -> Option<SessionMode> {
    let mode = c.mode.as_deref().unwrap_or(if c.cli { "default" } else { "agent" });
    let named = |id: &str, plain: &str| app.names.get(id).cloned().unwrap_or_else(|| plain.to_string());
    match mode {
        "chat" | "search" => return Some(SessionMode::new(ModeKind::ReadOnly, &named("chat", "Ask"), "Cursor's Ask mode: it reads and answers, and changes nothing.")),
        "plan" => return Some(SessionMode::new(ModeKind::Plan, &named("plan", "Plan"), "Cursor's Plan mode: it plans without changing anything, until you build the plan.")),
        "edit" => return Some(SessionMode::new(ModeKind::Other, &named("edit", "Manual"), "Cursor's Manual mode: it edits only the files you give it, with no tools.")),
        _ => {}
    }
    let approval = match (c.cli, c.approval.as_deref()) {
        (false, _) if app.enforced.is_some() => app.enforced,
        (_, Some(a)) => Some(a),
        (true, None) if mode == "auto-run" => Some("unrestricted"),
        (true, None) => Some("allowlist"),
        (false, None) => app.agent,
    }?;
    let (kind, run, detail) = match approval {
        "unrestricted" => (ModeKind::Skips, "Run Everything", "runs every command without asking"),
        "auto-review" => (ModeKind::Auto, "Auto-review", "a reviewer decides which commands run without asking you"),
        "allowlist" => (ModeKind::Edits, "Allowlist", "runs the commands on its allowlist without asking, and asks before the rest"),
        "ask-every-time" => (ModeKind::Asks, "Ask Every Time", "asks before it runs any command"),
        _ => return None,
    };
    // Agent is the usual mode, so its auto-run is what's said; another names itself first.
    let label = match mode {
        "agent" | "default" | "auto-run" | "background" => run.to_string(),
        "debug" => named("debug", "Debug"),
        other => named(other, other),
    };
    let detail = format!("Auto-run is {run}: it {detail}.");
    Some(SessionMode::new(kind, &label, &detail))
}

/// What each chat's composerData is now, asked of every listed chat at each read: how long it
/// is, which says whether to read the rest again without parsing it, and the model and effort its
/// picker set (`model_of`), as a switch between two of one length (`grok-4.6` to `grok-4.7`, `low`
/// to `max`) leaves the length as it was. Only `modelConfig` is pulled out, about 3 ms for all 124
/// chats here (2026-10-14).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Written {
    pub(super) length: i64,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
}

pub(super) fn written(db: &Connection, ids: &[&str]) -> HashMap<String, Written> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let keys: Vec<String> = ids.iter().map(|id| format!("composerData:{id}")).collect();
    let marks = vec!["?"; keys.len()].join(",");
    let Ok(mut stmt) = db.prepare(&format!("SELECT key, length(t), json_extract(t, '$.modelConfig') FROM (SELECT key, CAST(value AS TEXT) AS t FROM cursorDiskKV WHERE key IN ({marks}))")) else { return HashMap::new() };
    let rows = stmt.query_map(rusqlite::params_from_iter(keys.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)));
    let written = |(key, length, config): (String, i64, Option<String>)| {
        let config: Value = config.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or(Value::Null);
        let (model, effort) = model_of(&config);
        Some((key.strip_prefix("composerData:")?.to_string(), Written { length, model, effort }))
    };
    rows.map(|rows| rows.flatten().filter_map(written).collect()).unwrap_or_default()
}

/// The ids of a chat's messages, in order, with whether each is yours.
pub(super) fn message_ids(db: &Connection, chat: &str) -> Vec<(String, bool)> {
    let Ok(mut stmt) = db.prepare(
        "SELECT json_extract(j.value, '$.bubbleId'), json_extract(j.value, '$.type') FROM cursorDiskKV, json_each(CAST(cursorDiskKV.value AS TEXT), '$.fullConversationHeadersOnly') AS j \
         WHERE cursorDiskKV.key = ?1 ORDER BY j.key",
    ) else {
        return Vec::new();
    };
    let rows = stmt.query_map([format!("composerData:{chat}")], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?)));
    rows.map(|rows| rows.flatten().filter_map(|(id, kind)| Some((id?, kind == Some(1)))).collect()).unwrap_or_default()
}

/// A chat's messages by their ids, as JSON. One that isn't there is left out.
pub(super) fn messages(db: &Connection, chat: &str, ids: &[(String, bool)]) -> HashMap<String, Value> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let prefix = format!("bubbleId:{chat}:");
    let keys: Vec<String> = ids.iter().map(|(id, _)| format!("{prefix}{id}")).collect();
    let marks = vec!["?"; keys.len()].join(",");
    let Ok(mut stmt) = db.prepare(&format!("SELECT key, CAST(value AS TEXT) FROM cursorDiskKV WHERE key IN ({marks})")) else { return HashMap::new() };
    let rows = stmt.query_map(rusqlite::params_from_iter(keys.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)));
    rows.map(|rows| rows.flatten().filter_map(|(k, v)| Some((k.strip_prefix(&prefix)?.to_string(), serde_json::from_str(&v?).ok()?))).collect()).unwrap_or_default()
}

/// Those messages in the order asked.
pub(super) fn in_order(db: &Connection, chat: &str, ids: &[(String, bool)]) -> Vec<Value> {
    let mut found = messages(db, chat, ids);
    ids.iter().filter_map(|(id, _)| found.remove(id)).collect()
}

/// What the end of an app chat's messages says, in its folder, where a command that only looks
/// still counts as work.
pub(super) fn app_tail(db: &Connection, c: &Chat) -> Tail {
    let ids = message_ids(db, &c.id);
    let first = ids.iter().find(|(_, you)| *you).cloned();
    let latest = &ids[ids.len().saturating_sub(TAIL_MESSAGES)..];
    let mut tail = tail_of(&in_order(db, &c.id, latest).iter().filter_map(bubble).collect::<Vec<_>>(), c.cwd.as_deref());
    // The first prompt is long gone from the end of a long chat.
    if let Some(f) = first.filter(|f| !latest.contains(f)) {
        tail.first_prompt = in_order(db, &c.id, &[f]).iter().filter_map(bubble).find(|b| b.you).map(|b| one_line(&b.text, 140)).filter(|t| !t.is_empty());
    }
    tail
}

/// Reads an app chat's composerData and the end of its messages again, and when it last wrote.
pub(super) fn refresh(db: &Connection, c: &mut Chat) {
    read_state(db, c);
    c.tail = app_tail(db, c);
    c.last_updated = c.last_updated.max(c.tail.last_at.unwrap_or(0));
}

/// One of a chat's messages: yours, the agent's words, or one of its tool calls, each a message
/// of its own.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Bubble {
    pub(super) you: bool,
    pub(super) at: i64,
    pub(super) text: String,
    pub(super) call: Option<Call>,
    /// The turn ended on an error, in its words.
    pub(super) error: Option<String>,
}

pub(super) fn bubble(v: &Value) -> Option<Bubble> {
    let kind = v.get("type").and_then(Value::as_i64)?;
    let at = v.get("createdAt").and_then(|t| t.as_str().and_then(parse_rfc3339_ms).or_else(|| t.as_i64())).unwrap_or(0);
    let text = v.get("text").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let error = v.get("errorDetails").filter(|e| e.is_object()).map(|e| {
        let said = |k: &str| e.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
        match (said("title"), said("message")) {
            (Some(t), Some(m)) => format!("{t}: {m}"),
            (Some(t), None) => t.to_string(),
            (None, Some(m)) => m.to_string(),
            (None, None) => "The turn stopped with an error".to_string(),
        }
    });
    Some(Bubble { you: kind == 1, at, text, call: v.get("toolFormerData").filter(|t| t.is_object()).map(call), error })
}

/// A tool call of the agent's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Call {
    pub id: String,
    /// The call as a line, e.g. "Run · `cargo test`".
    pub label: String,
    /// All of it: the command, or the arguments.
    pub input: String,
    pub command: Option<String>,
    pub cwd: Option<String>,
    /// Where it works: a command's folder, or the file it writes. A read or a search works
    /// nowhere, as an agent's reads of a repo it isn't working in don't.
    pub work: Option<String>,
    /// Its command only looks (`util::only_looks`), which is work only in the chat's own folder.
    pub looks: bool,
    /// It hasn't finished: it runs, or waits on you.
    pub open: bool,
    /// It waits on you to allow it, or to answer it.
    pub waits: bool,
    pub output: Option<String>,
    pub failed: bool,
    /// The file it reads or edits as recorded, for its line to open once transcript.rs has it in
    /// full (`files_from`).
    pub file: Option<String>,
}

/// Arguments the app keeps as a string of JSON, or as they are.
pub(super) fn args_of(t: &Value, key: &str) -> Value {
    match t.get(key) {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(v) => v.clone(),
        None => Value::Null,
    }
}

/// A tool's name as a line says it: `run_terminal_command_v2` is "Run", and one it has no word
/// for is its own name in words.
pub(super) fn tool_word(name: &str) -> String {
    let base = name.strip_suffix("_v2").unwrap_or(name);
    let word = match base {
        "run_terminal_command" => "Run",
        "edit_file" | "search_replace" | "write" => "Edit",
        "read_file" => "Read",
        "delete_file" => "Delete",
        "ripgrep_raw_search" | "grep" | "grep_search" => "Search",
        "glob_file_search" | "file_search" => "Find files",
        "semantic_search_full" | "codebase_search" => "Search the codebase",
        "list_dir" => "List",
        "web_search" => "Search the web",
        "web_fetch" => "Fetch",
        "read_lints" => "Read lints",
        "todo_write" => "Update todos",
        "task" => "Subagent",
        "ask_question" => "Ask",
        "create_plan" => "Plan",
        "switch_mode" => "Switch mode",
        other => {
            let said = other.replace('_', " ");
            let mut chars = said.chars();
            return chars.next().map(|f| f.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_else(|| "Tool".into());
        }
    };
    word.to_string()
}

/// A call as the app keeps it (`toolFormerData`): its `params` and `result` strings of JSON, its
/// `status`, your `userDecision`, and `additionalData`, which says when it waits on you.
pub(super) fn call(t: &Value) -> Call {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let name = t.get("name").and_then(Value::as_str).unwrap_or("tool");
    let base = name.strip_suffix("_v2").unwrap_or(name);
    let raw = args_of(t, "rawArgs");
    let params = match args_of(t, "params") {
        Value::Null => raw.clone(),
        p => p,
    };
    let result = args_of(t, "result");
    let status = t.get("status").and_then(Value::as_str).unwrap_or("");
    let review = t.pointer("/additionalData/reviewData/status").and_then(Value::as_str).unwrap_or("");
    let asking = t.pointer("/additionalData/status").and_then(Value::as_str) == Some("pending");
    let command = (base == "run_terminal_command").then(|| text(&params, "command")).flatten();
    let cwd = text(&params, "cwd").filter(|c| c.starts_with('/'));
    // As recorded, untrimmed, for the label and the link to name the same file: a name can end
    // in a space.
    let named = ["targetFile", "relativeWorkspacePath", "path", "targetDirectory"].iter().find_map(|k| params.get(*k).and_then(Value::as_str).filter(|p| !p.trim().is_empty()));
    let file = named.filter(|p| p.starts_with('/')).map(String::from);
    // An MCP server's tool is `mcp-<server>-<tool>`, and both may have dashes in them.
    let word = match (name.strip_prefix("mcp-"), text(&raw, "providerIdentifier"), text(&raw, "toolName")) {
        (Some(_), Some(server), Some(tool)) => format!("{server} · {tool}"),
        (Some(rest), _, _) if rest.trim_matches('-').is_empty() => "MCP tool".to_string(),
        (Some(rest), _, _) => rest.to_string(),
        (None, _, _) => tool_word(name),
    };
    let label = match (&command, base) {
        (Some(c), _) => format!("{word} · {}", code(&one_line(c, 80))),
        (None, "ask_question" | "create_plan") => match text(&params, "title") {
            Some(title) => format!("{word} · {}", one_line(&title, 80)),
            None => word,
        },
        (None, _) => {
            let what = ["pattern", "globPattern", "query", "searchTerm", "url", "description", "toModeId"].iter().find_map(|k| text(&params, k));
            match (&file, what) {
                (Some(f), _) if matches!(base, "edit_file" | "read_file" | "delete_file" | "search_replace" | "write") => format!("{word} · {}", code(&file_name(Path::new(f)))),
                (_, Some(w)) => format!("{word} · {}", one_line(&w, 80)),
                (Some(f), None) => format!("{word} · {}", code(&file_name(Path::new(f)))),
                (None, None) => word,
            }
        }
    };
    let input = command.clone().unwrap_or_else(|| match &params {
        Value::Null => String::new(),
        p => serde_json::to_string_pretty(p).unwrap_or_default(),
    });
    let output = match base {
        "run_terminal_command" => text(&result, "output"),
        "read_file" => text(&result, "contents"),
        "web_fetch" => text(&result, "markdown"),
        _ => None,
    };
    let rejected = t.get("userDecision").and_then(Value::as_str) == Some("rejected") || result.get("rejected").and_then(Value::as_bool) == Some(true);
    let work = match (&command, &cwd) {
        (Some(c), Some(dir)) => command_dir(c, dir),
        _ => file.clone().filter(|_| matches!(base, "edit_file" | "delete_file" | "search_replace" | "write")),
    };
    let open = matches!(status, "loading" | "pending" | "running");
    Call {
        id: text(t, "toolCallId").unwrap_or_default(),
        label,
        input,
        looks: command.as_deref().is_some_and(only_looks),
        command,
        cwd,
        work,
        open,
        waits: open && (review == "Requested" || asking),
        output,
        failed: matches!(status, "error" | "cancelled") || rejected,
        // A Windows path too; one named from the chat's folder is taken from there by
        // transcript.rs (`files_from`).
        file: named.filter(|_| matches!(base, "read_file" | "edit_file" | "search_replace" | "write")).map(String::from),
    }
}

/// What a run of messages, oldest first, says of where the chat stands, in its folder `own`.
pub(super) fn tail_of(bubbles: &[Bubble], own: Option<&str>) -> Tail {
    let mut out = Tail::default();
    for b in bubbles {
        out.last_at = out.last_at.max(Some(b.at).filter(|t| *t > 0));
        if b.you {
            out.last_prompt_at = Some(b.at).filter(|t| *t > 0).or(out.last_prompt_at);
            if out.first_prompt.is_none() {
                out.first_prompt = Some(one_line(&b.text, 140)).filter(|t| !t.is_empty());
            }
            // Calls left before a prompt of yours aren't waiting any more.
            out.open.clear();
            out.error = None;
            continue;
        }
        if let Some(c) = &b.call {
            out.last_tool = Some(c.label.clone());
            // The agent picks each command's folder: one run somewhere else only to look isn't
            // work there.
            if let Some(w) = c.work.as_ref().filter(|w| !c.looks || own.is_some_and(|own| Path::new(w).starts_with(own))) {
                note_work(&mut out.work, w.clone());
            }
            if c.open {
                out.open.push(c.clone());
            }
        } else if !b.text.is_empty() {
            out.last_text = Some(one_line(&b.text, 140)).filter(|t| !t.is_empty());
            let chars: Vec<char> = b.text.chars().collect();
            out.last_text_tail = Some(chars[chars.len().saturating_sub(600)..].iter().collect());
        }
        out.error = b.error.clone();
    }
    out
}

/// A message's items (transcript.rs): your prompt, the agent's words, or one of its calls with
/// what it gave back, which the app keeps on the call itself.
pub(super) fn bubble_items(v: &Value) -> Vec<Item> {
    bubble_items_capped(v, OUTPUT_MAX)
}

fn bubble_items_capped(v: &Value, output_max: usize) -> Vec<Item> {
    let Some(b) = bubble(v) else { return Vec::new() };
    let mut out = Vec::new();
    if b.you {
        if !b.text.is_empty() {
            out.push(item(b.at, "you", b.text));
        }
        return out;
    }
    if let Some(c) = &b.call {
        let shell = c.command.as_deref().is_some_and(|cmd| !cmd.trim().is_empty() && kept_whole(cmd));
        let (output, output_clipped) = match c.output.as_deref() {
            Some(o) => {
                let (clipped_out, clipped) = clip_output_to(o, output_max);
                (Some(clipped_out), clipped)
            }
            None => (None, false),
        };
        out.push(Item {
            id: Some(c.id.clone()).filter(|id| !id.is_empty()),
            input: Some(clip_input(&c.input)).filter(|i| !i.is_empty()),
            output,
            output_clipped,
            failed: c.failed,
            shell,
            cwd: c.cwd.clone().filter(|_| shell),
            file: c.file.clone(),
            ..item(b.at, "tool", c.label.clone())
        });
    } else if !b.text.is_empty() {
        out.push(item(b.at, "agent", b.text.clone()));
    }
    if let Some(e) = &b.error {
        out.push(item(b.at, "note", e.clone()));
    }
    out
}

/// Full tool output for item `(cursor, n)` of an app chat (`cursor` is 1-based message index).
pub(super) fn app_tool_output(db: &Connection, chat: &str, cursor: u64, n: u32) -> Option<codealong_peer::api::ToolOutput> {
    let idx = cursor.checked_sub(1)? as usize;
    let ids = message_ids(db, chat);
    let entry = ids.get(idx)?;
    let found = messages(db, chat, std::slice::from_ref(entry));
    let v = found.get(&entry.0)?;
    bubble_items_capped(v, FULL_OUTPUT_MAX).into_iter().nth(n as usize).and_then(|it| {
        it.output.map(|output| codealong_peer::api::ToolOutput { output, clipped: it.output_clipped })
    })
}

pub(super) fn app_items_at(db: &Connection, chat: &str, cursor: u64) -> Vec<Item> {
    let Some(idx) = cursor.checked_sub(1).map(|c| c as usize) else { return Vec::new() };
    let ids = message_ids(db, chat);
    let Some(entry) = ids.get(idx) else { return Vec::new() };
    let found = messages(db, chat, std::slice::from_ref(entry));
    found.get(&entry.0).map(|v| placed(bubble_items(v), cursor)).unwrap_or_default()
}

/// A page of an app chat's conversation, back from `before` (from the newest when none). A
/// message's place is one more than its index among the chat's messages, and `before` and
/// `after` count messages; a chat still generating has its last message read again by the next
/// read on, as it may still be written.
pub(super) fn app_page(db: &Connection, chat: &str, generating: bool, before: Option<u64>, limit: usize) -> Page {
    let ids = message_ids(db, chat);
    let mut lo = before.map_or(ids.len(), |b| (b as usize).min(ids.len()));
    let mut newest_first: Vec<Vec<Item>> = Vec::new();
    let mut count = 0;
    // Fifty messages at a time, newest first, until there are enough items.
    while lo > 0 && count < limit {
        let from = lo.saturating_sub(50);
        let found = messages(db, chat, &ids[from..lo]);
        for i in (from..lo).rev() {
            let its = found.get(&ids[i].0).map(|v| placed(bubble_items(v), (i + 1) as u64)).unwrap_or_default();
            count += its.len();
            newest_first.push(its);
            lo = i;
            if count >= limit {
                break;
            }
        }
    }
    let items = newest_first.into_iter().rev().flatten().collect();
    let after = if generating { ids.len().saturating_sub(1) } else { ids.len() } as u64;
    Page { items, before: (lo > 0).then_some(lo as u64), after }
}

/// What an app chat said and did after `after`.
pub(super) fn app_newer(db: &Connection, chat: &str, generating: bool, after: u64) -> Page {
    let ids = message_ids(db, chat);
    let from = (after as usize).min(ids.len());
    let found = messages(db, chat, &ids[from..]);
    let items = (from..ids.len()).flat_map(|i| found.get(&ids[i].0).map(|v| placed(bubble_items(v), (i + 1) as u64)).unwrap_or_default()).collect();
    let last = if generating { ids.len().saturating_sub(1) } else { ids.len() };
    Page { items, before: None, after: (last as u64).max(after) }
}

