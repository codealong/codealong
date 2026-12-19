//! Aside's SQLite state database (`~/.aside/u/<id>/state.db`, WAL mode) and account registry
//! (`~/.aside/accounts.json`).
//!
//! Aside stores timestamps in `state.db` as Unix seconds (`unixepoch()`), whereas `tool_state`
//! (`execution.startedAt`) and `messages.jsonl` use Unix milliseconds. `to_ms` normalizes both.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::Value;

use crate::util::{one_line, truncate};

/// Where an Aside session is anchored in the Aside browser.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BrowserBinding {
    pub profile_id: Option<String>,
    pub window_id: Option<i64>,
    pub anchor_target_id: Option<String>,
}

/// Why an Aside session is paused waiting on the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuspensionKind {
    Approval,
    Question,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suspension {
    pub kind: SuspensionKind,
    pub label: String,
}

/// One Aside session as `state.db` records it, enriched with its project workspace, latest turn,
/// and active tab URL.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionRow {
    pub id: String,
    pub project_id: Option<String>,
    pub parent_id: Option<String>,
    pub branched_from: Option<String>,
    pub title: Option<String>,
    pub status: String,
    pub trigger_source: Option<String>,
    pub cwd: String,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub effort: Option<String>,
    pub context: Option<(u64, u64)>,
    pub browser: Option<BrowserBinding>,
    pub active_tab_url: Option<String>,
    pub suspension: Option<Suspension>,
    pub permission_mode: Option<String>,
    pub ephemeral: bool,
    pub incognito: bool,
    pub archived_at: Option<i64>,
    pub read_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub run_started_at: Option<i64>,
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
    pub last_prompt_at: Option<i64>,
    pub last_text: Option<String>,
    pub last_text_tail: Option<String>,
    pub last_finished_at: Option<i64>,
    pub last_aborted_at: Option<i64>,
    pub last_abort_reason: Option<String>,
    pub queued: Vec<String>,
    pub last_tool: Option<String>,
}

impl SessionRow {
    /// Whether the session has any recorded turn, prompt, reply, queued prompt, or suspension.
    pub fn has_turns(&self) -> bool {
        self.first_prompt.is_some()
            || self.last_prompt.is_some()
            || self.last_prompt_at.is_some()
            || self.last_text.is_some()
            || self.last_tool.is_some()
            || self.last_finished_at.is_some()
            || self.last_aborted_at.is_some()
            || !self.queued.is_empty()
            || self.context.is_some_and(|(used, _)| used > 0)
            || self.suspension.is_some()
    }
}

/// One turn from `session_turns`, used both for status summaries and as a transcript fallback
/// when an ephemeral session's `messages.jsonl` isn't on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnRow {
    pub id: i64,
    pub user_message: String,
    pub final_assistant_message: Option<String>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub aborted_at: Option<i64>,
    pub abort_reason: Option<String>,
}

/// One account entry from `~/.aside/accounts.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountMeta {
    pub id: u64,
    pub name: String,
    pub email: Option<String>,
    pub auth_status: String,
    pub has_session: bool,
    pub mode: Option<String>,
    /// `(profileId, profilePath)` pairs bound to this Aside account.
    pub profiles: Vec<(String, PathBuf)>,
}

impl AccountMeta {
    /// Whether this account is signed in / active in Aside. Real `accounts.json` omits
    /// `hasSession` for cloud accounts (leaving only `authStatus: "active"` and `email`),
    /// whereas local-only accounts have neither `email` nor `hasSession`.
    pub fn is_signed_in(&self) -> bool {
        self.auth_status == "active" && (self.email.is_some() || self.has_session)
    }
}

/// Normalizes Unix seconds or milliseconds into milliseconds.
pub fn to_ms(ts: i64) -> i64 {
    if ts > 0 && ts < 10_000_000_000 { ts * 1000 } else { ts }
}

/// Extracts the numeric account id from `~/.aside/u/<id>`.
pub fn account_id(home: &Path) -> Option<u64> {
    let parent = home.parent()?.file_name()?.to_str()?;
    if parent != "u" {
        return None;
    }
    home.file_name()?.to_str()?.parse().ok()
}

/// The `~/.aside` root folder containing `accounts.json` and `u/<id>`.
pub fn aside_root(home: &Path) -> Option<PathBuf> {
    if home.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("u") {
        home.parent()?.parent().map(Path::to_path_buf)
    } else {
        Some(home.to_path_buf())
    }
}

/// Reads `~/.aside/accounts.json`. Returns empty when missing or unreadable.
pub fn read_accounts(root: &Path) -> Vec<AccountMeta> {
    let Ok(text) = std::fs::read_to_string(root.join("accounts.json")) else { return Vec::new() };
    parse_accounts(&text)
}

pub fn parse_accounts(text: &str) -> Vec<AccountMeta> {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let Some(list) = v.get("accounts").and_then(Value::as_array) else { return Vec::new() };
    list.iter()
        .filter_map(|a| {
            let id = a.get("id")?.as_u64()?;
            let name = a.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let email = a.get("email").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
            let auth_status = a.get("authStatus").and_then(Value::as_str).unwrap_or("").to_string();
            let has_session = a.get("hasSession").and_then(Value::as_bool).unwrap_or(false);
            let mode = a.get("mode").and_then(Value::as_str).map(String::from);
            let profiles = a
                .get("profileBindings")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|b| {
                            let pid = b.get("profileId")?.as_str()?.to_string();
                            let path = PathBuf::from(b.get("profilePath")?.as_str()?);
                            Some((pid, path))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(AccountMeta { id, name, email, auth_status, has_session, mode, profiles })
        })
        .collect()
}

/// The Chromium profile folder name (`Default`, `Profile 1`) bound to this Aside account,
/// preferring `profile_id` when given, then falling back to matching Aside's Chromium `Local State`
/// profiles by email.
pub fn profile_dir(home: &Path, profile_id: Option<&str>) -> Option<String> {
    let id = account_id(home)?;
    let root = aside_root(home)?;
    let acct = read_accounts(&root).into_iter().find(|a| a.id == id)?;
    if let Some(chosen) = profile_id
        .and_then(|pid| acct.profiles.iter().find(|(id, _)| id == pid))
        .or_else(|| acct.profiles.first())
    {
        return chosen.1.file_name().map(|n| n.to_string_lossy().into_owned());
    }
    let email = acct.email.as_deref()?;
    crate::chrome::profiles_of(crate::chrome::Browser::Aside)
        .into_iter()
        .find(|p| p.email.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(email)))
        .map(|p| p.dir)
}

/// Reads an account's sessions from `<home>/state.db` (WAL-aware), updated since `since_ms`
/// plus any pinned ids in `keep`.
pub fn read_sessions(home: &Path, since_ms: i64, keep: &HashSet<String>) -> Vec<SessionRow> {
    let Some(db) = crate::harness::open_database(&home.join("state.db")) else { return Vec::new() };
    read_sessions_from(&db, since_ms, keep).unwrap_or_default()
}

/// Reads one session's browser binding and active tab URL directly from `state.db`, for opening.
pub fn read_open_target(home: &Path, id: &str) -> Option<(Option<BrowserBinding>, Option<String>)> {
    let db = crate::harness::open_database(&home.join("state.db"))?;
    let (binding_raw, active_tab): (Option<String>, Option<String>) = db
        .query_row("SELECT browser_binding, active_tab_target_id FROM sessions WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok()?;
    let browser = binding_raw.as_deref().and_then(parse_browser_binding);
    let target = active_tab.or_else(|| browser.as_ref().and_then(|b| b.anchor_target_id.clone()));
    let url = target.and_then(|tid| {
        db.query_row("SELECT url FROM session_tabs WHERE session_id = ?1 AND target_id = ?2 LIMIT 1", rusqlite::params![id, tid], |r| r.get::<_, String>(0)).ok()
    });
    Some((browser, url))
}

/// Reads a session's turns from `state.db` in chronological order.
pub fn read_turns(home: &Path, id: &str) -> Vec<TurnRow> {
    let Some(db) = crate::harness::open_database(&home.join("state.db")) else { return Vec::new() };
    let Ok(mut stmt) = db.prepare(
        "SELECT id, user_message, final_assistant_message, started_at, finished_at, aborted_at, abort_reason \
         FROM session_turns WHERE session_id = ?1 ORDER BY id ASC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([id], |r| {
        Ok(TurnRow {
            id: r.get(0)?,
            user_message: r.get(1)?,
            final_assistant_message: r.get(2)?,
            started_at: to_ms(r.get::<_, i64>(3)?),
            finished_at: r.get::<_, Option<i64>>(4)?.map(to_ms),
            aborted_at: r.get::<_, Option<i64>>(5)?.map(to_ms),
            abort_reason: r.get(6)?,
        })
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

/// What started a session, from its row's `trigger`: `sidepanel`, `cli`.
fn trigger_source_of(trigger: &str) -> Option<String> {
    serde_json::from_str::<Value>(trigger).ok()?.get("source")?.as_str().map(String::from)
}

/// Which of `ids` Aside's command line started.
pub fn started_by_cli(home: &Path, ids: &[&str]) -> HashSet<String> {
    let Some(db) = crate::harness::open_database(&home.join("state.db")) else { return HashSet::new() };
    started_by_cli_in(&db, ids)
}

fn started_by_cli_in(db: &Connection, ids: &[&str]) -> HashSet<String> {
    ids.iter()
        .filter(|id| {
            let trigger = db.query_row("SELECT trigger FROM sessions WHERE id = ?1", [id], |r| r.get::<_, Option<String>>(0));
            trigger.ok().flatten().as_deref().and_then(trigger_source_of).as_deref() == Some("cli")
        })
        .map(|id| id.to_string())
        .collect()
}

/// Whether `state.db` has any rows in `sessions` (for `Adapter::folder_use`).
pub fn has_sessions(home: &Path) -> bool {
    let Some(db) = crate::harness::open_database(&home.join("state.db")) else { return false };
    db.query_row("SELECT 1 FROM sessions LIMIT 1", [], |_| Ok(true)).unwrap_or(false)
}

/// How `state.db` currently records a session's archived state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveState {
    Missing,
    Active,
    Archived,
}

/// Checks whether a session exists in `state.db` and whether Aside has archived it.
pub fn archive_state(home: &Path, id: &str) -> ArchiveState {
    let Some(db) = crate::harness::open_database(&home.join("state.db")) else { return ArchiveState::Missing };
    match db.query_row("SELECT archived_at FROM sessions WHERE id = ?1", [id], |r| r.get::<_, Option<i64>>(0)) {
        Ok(Some(_)) => ArchiveState::Archived,
        Ok(None) => ArchiveState::Active,
        Err(_) => ArchiveState::Missing,
    }
}

/// Maps every session id in `state.db` to `(resolved_cwd, parent_id)` so the token ledger can
/// seed each `messages.jsonl` file's folder and subagent parent without a recency cutoff.
pub fn token_meta(home: &Path) -> HashMap<String, (String, String)> {
    let Some(db) = crate::harness::open_database(&home.join("state.db")) else { return HashMap::new() };
    let Ok(mut stmt) = db.prepare(
        "SELECT s.id, s.parent_id, s.cwd, p.workspace_path FROM sessions s LEFT JOIN projects p ON p.id = s.project_id",
    ) else {
        return HashMap::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        let id: String = r.get(0)?;
        let parent: Option<String> = r.get(1)?;
        let raw_cwd: String = r.get(2)?;
        let workspace: Option<String> = r.get(3)?;
        let cwd = workspace.as_deref().map(str::trim).filter(|p| !p.is_empty()).unwrap_or(raw_cwd.trim()).to_string();
        Ok((id, (cwd, parent.unwrap_or_default())))
    }) else {
        return HashMap::new();
    };
    rows.flatten().collect()
}

const SESSION_COLS: &str = "s.id, s.project_id, s.parent_id, s.branched_from, s.title, s.trigger, s.status, \
    s.model, s.permission_mode, s.context_window, s.queued_messages, s.cwd, s.suspension, \
    s.tool_state, s.active_tab_target_id, s.browser_binding, s.incognito, s.ephemeral, \
    s.read_at, s.archived_at, s.created_at, s.updated_at, p.workspace_path";

fn decode_session(r: &rusqlite::Row) -> rusqlite::Result<SessionRow> {
    let id: String = r.get(0)?;
    let project_id: Option<String> = r.get(1)?;
    let parent_id: Option<String> = r.get(2)?;
    let branched_from: Option<String> = r.get(3)?;
    let title: Option<String> = r.get::<_, Option<String>>(4)?.map(|t| t.trim().to_string()).filter(|t| !t.is_empty() && t != "New Session");
    let trigger_raw: Option<String> = r.get(5)?;
    let status: String = r.get(6)?;
    let model_raw: Option<String> = r.get(7)?;
    let permission_mode: Option<String> = r.get(8)?;
    let ctx_raw: Option<String> = r.get(9)?;
    let queued_raw: Option<String> = r.get(10)?;
    let raw_cwd: String = r.get(11)?;
    let suspension_raw: Option<String> = r.get(12)?;
    let tool_state_raw: Option<String> = r.get(13)?;
    let active_tab_id: Option<String> = r.get(14)?;
    let browser_raw: Option<String> = r.get(15)?;
    let incognito = r.get::<_, i64>(16).unwrap_or(0) != 0;
    let ephemeral = r.get::<_, i64>(17).unwrap_or(0) != 0;
    let read_at = r.get::<_, Option<i64>>(18)?.map(to_ms);
    let archived_at = r.get::<_, Option<i64>>(19)?.map(to_ms);
    let created_at = to_ms(r.get::<_, i64>(20)?);
    let updated_at = to_ms(r.get::<_, i64>(21)?);
    let workspace_path: Option<String> = r.get(22)?;

    let cwd = workspace_path.as_deref().map(str::trim).filter(|p| !p.is_empty()).unwrap_or(raw_cwd.trim()).to_string();
    let trigger_source = trigger_raw.as_deref().and_then(trigger_source_of);
    let (provider, model, effort) = parse_model(model_raw.as_deref());
    let context = parse_context(ctx_raw.as_deref());
    let browser = browser_raw.as_deref().and_then(parse_browser_binding).map(|mut b| {
        if b.anchor_target_id.is_none() {
            b.anchor_target_id = active_tab_id.clone();
        }
        b
    });
    let tool_state = tool_state_raw.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok());
    let run_started_at = tool_state.as_ref().and_then(|v| v.pointer("/execution/startedAt").and_then(Value::as_i64)).map(to_ms);
    let suspension = parse_suspension(&status, suspension_raw.as_deref(), tool_state.as_ref());
    let queued = parse_queued(queued_raw.as_deref());

    Ok(SessionRow {
        id,
        project_id,
        parent_id,
        branched_from,
        title,
        status,
        trigger_source,
        cwd,
        model,
        provider,
        effort,
        context,
        browser,
        active_tab_url: None,
        suspension,
        permission_mode,
        ephemeral,
        incognito,
        archived_at,
        read_at,
        created_at,
        updated_at,
        run_started_at,
        queued,
        ..Default::default()
    })
}

pub fn read_sessions_from(db: &Connection, since_ms: i64, keep: &HashSet<String>) -> rusqlite::Result<Vec<SessionRow>> {
    // Compare against Unix seconds (state.db stores unixepoch()), also catching ms rows.
    let since_s = since_ms / 1000;
    let mut by_id: HashMap<String, SessionRow> = HashMap::new();
    let mut stmt = db.prepare(&format!(
        "SELECT {SESSION_COLS} FROM sessions s LEFT JOIN projects p ON p.id = s.project_id \
         WHERE s.updated_at >= ?1 OR s.created_at >= ?1"
    ))?;
    for row in stmt.query_map([since_s], decode_session)?.flatten() {
        by_id.insert(row.id.clone(), row);
    }
    if !keep.is_empty() {
        let mut stmt = db.prepare(&format!(
            "SELECT {SESSION_COLS} FROM sessions s LEFT JOIN projects p ON p.id = s.project_id WHERE s.id = ?1"
        ))?;
        for id in keep {
            if !by_id.contains_key(id) {
                if let Ok(row) = stmt.query_row([id], decode_session) {
                    by_id.insert(row.id.clone(), row);
                }
            }
        }
    }
    if by_id.is_empty() {
        return Ok(Vec::new());
    }

    // Attach first/latest turn summaries.
    if let Ok(mut stmt) = db.prepare(
        "SELECT session_id, user_message, final_assistant_message, started_at, finished_at, aborted_at, abort_reason \
         FROM session_turns ORDER BY id ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                to_ms(r.get::<_, i64>(3)?),
                r.get::<_, Option<i64>>(4)?.map(to_ms),
                r.get::<_, Option<i64>>(5)?.map(to_ms),
                r.get::<_, Option<String>>(6)?,
            ))
        }) {
            for (sid, user, assistant, started, finished, aborted, abort_reason) in rows.flatten() {
                let Some(s) = by_id.get_mut(&sid) else { continue };
                let prompt = one_line(&user, 140);
                if !prompt.is_empty() {
                    if s.first_prompt.is_none() {
                        s.first_prompt = Some(prompt.clone());
                    }
                    s.last_prompt = Some(prompt);
                }
                s.last_prompt_at = Some(started);
                s.last_finished_at = finished;
                s.last_aborted_at = aborted;
                s.last_abort_reason = abort_reason.filter(|r| !r.trim().is_empty());
                if let Some(text) = assistant.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                    s.last_text = Some(one_line(text, 140));
                    s.last_text_tail = Some(tail_excerpt(text, 600));
                }
            }
        }
    }

    // Attach active tab URLs from session_tabs.
    if let Ok(mut stmt) = db.prepare("SELECT session_id, target_id, url FROM session_tabs ORDER BY updated_at DESC") {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
            for (sid, tid, url) in rows.flatten() {
                let Some(s) = by_id.get_mut(&sid) else { continue };
                let matches_anchor = s.browser.as_ref().and_then(|b| b.anchor_target_id.as_deref()) == Some(tid.as_str());
                if matches_anchor || s.active_tab_url.is_none() {
                    s.active_tab_url = Some(url);
                }
            }
        }
    }

    let mut out: Vec<SessionRow> = by_id.into_values().collect();
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

fn tail_excerpt(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max {
        return trimmed.to_string();
    }
    let start = trimmed.len().saturating_sub(max);
    let cut = trimmed.char_indices().find(|(i, _)| *i >= start).map(|(i, _)| i).unwrap_or(trimmed.len());
    format!("…{}", trimmed[cut..].trim_start())
}

fn parse_model(raw: Option<&str>) -> (Option<String>, Option<String>, Option<String>) {
    let Some(v) = raw.and_then(|s| serde_json::from_str::<Value>(s).ok()) else { return (None, None, None) };
    let str_key = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    (str_key("provider"), str_key("modelId"), str_key("thinkingLevel"))
}

fn parse_context(raw: Option<&str>) -> Option<(u64, u64)> {
    let v: Value = serde_json::from_str(raw?).ok()?;
    let used = v.get("usedTokens").and_then(Value::as_u64)?;
    let total = v.get("totalTokens").and_then(Value::as_u64).filter(|&t| t > 0)?;
    Some((used, total))
}

fn parse_browser_binding(raw: &str) -> Option<BrowserBinding> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let profile_id = v.get("profileId").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let window_id = v.get("windowId").and_then(Value::as_i64);
    let anchor_target_id = v.get("anchorTargetId").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    (profile_id.is_some() || window_id.is_some() || anchor_target_id.is_some()).then_some(BrowserBinding { profile_id, window_id, anchor_target_id })
}

fn parse_queued(raw: Option<&str>) -> Vec<String> {
    let Some(Value::Array(arr)) = raw.and_then(|s| serde_json::from_str::<Value>(s).ok()) else { return Vec::new() };
    arr.iter()
        .filter_map(|item| {
            item.as_str()
                .or_else(|| item.get("text").and_then(Value::as_str))
                .or_else(|| item.get("content").and_then(Value::as_str))
                .or_else(|| item.get("message").and_then(Value::as_str))
                .map(|s| one_line(s, 140))
                .filter(|s| !s.is_empty())
        })
        .collect()
}

/// Detects Guard approvals, permission suspensions, and `ask_user_question` prompts from
/// `sessions.status`, `sessions.suspension`, and `sessions.tool_state.question`.
pub fn parse_suspension(status: &str, suspension_raw: Option<&str>, tool_state: Option<&Value>) -> Option<Suspension> {
    if let Some(raw) = suspension_raw.map(str::trim).filter(|s| !s.is_empty() && *s != "null" && *s != "{}" && *s != "[]") {
        if let Ok(v) = serde_json::from_str::<Value>(raw) {
            if let Some(s) = suspension_from_value(&v) {
                return Some(s);
            }
        } else {
            return Some(Suspension { kind: SuspensionKind::Approval, label: truncate(raw, 140) });
        }
    }
    if let Some(q) = tool_state.and_then(|ts| ts.get("question")).and_then(question_from_value) {
        return Some(Suspension { kind: SuspensionKind::Question, label: q });
    }
    let st = status.trim().to_ascii_lowercase();
    if matches!(st.as_str(), "waiting" | "suspended" | "awaiting_approval" | "waiting_for_approval" | "paused" | "blocked") {
        return Some(Suspension { kind: SuspensionKind::Approval, label: "Waiting for approval in Aside".to_string() });
    }
    None
}

fn suspension_from_value(v: &Value) -> Option<Suspension> {
    match v {
        Value::Null => None,
        Value::String(s) => {
            let t = s.trim();
            (!t.is_empty()).then(|| Suspension { kind: SuspensionKind::Approval, label: truncate(t, 140) })
        }
        Value::Object(map) if map.is_empty() => None,
        Value::Object(map) => {
            let kind_str = ["kind", "type", "reason", "category"]
                .iter()
                .filter_map(|k| map.get(*k).and_then(Value::as_str))
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            // Passive external event waits (notifications, timers) don't need user approval.
            if matches!(kind_str.as_str(), "notification" | "timer" | "sleep" | "schedule" | "event") {
                return None;
            }
            let is_question = kind_str.contains("question") || map.contains_key("questions");
            let detail = ["question", "prompt", "message", "description", "summary", "title", "command", "path", "toolName", "tool"]
                .iter()
                .filter_map(|k| map.get(*k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()))
                .next()
                .or_else(|| map.get("questions").and_then(Value::as_array).and_then(|a| a.first()).and_then(|q| q.get("question").or_else(|| q.get("text"))).and_then(Value::as_str))
                .map(|s| one_line(s, 140));
            let kind = if is_question { SuspensionKind::Question } else { SuspensionKind::Approval };
            let label = detail.unwrap_or_else(|| {
                if is_question {
                    "Aside asks you something".to_string()
                } else {
                    "Waiting for approval in Aside".to_string()
                }
            });
            Some(Suspension { kind, label })
        }
        _ => None,
    }
}

fn question_from_value(v: &Value) -> Option<String> {
    let map = v.as_object()?;
    if map.is_empty() {
        return None;
    }
    // Check pending question object, questions array, or direct prompt/question fields.
    let active = map.get("pending").unwrap_or(v);
    if active.is_null() || active.as_bool() == Some(false) {
        return None;
    }
    let text = active
        .get("question")
        .or_else(|| active.get("prompt"))
        .or_else(|| active.get("title"))
        .and_then(Value::as_str)
        .or_else(|| {
            active
                .get("questions")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|q| q.get("question").or_else(|| q.get("text")).and_then(Value::as_str))
        })
        .map(|s| one_line(s, 140))
        .filter(|s| !s.is_empty());
    text.or_else(|| {
        // Non-empty pending question structure with unknown key shape still indicates a wait.
        let has_pending = map.get("pending").is_some_and(|p| !p.is_null() && p.as_bool() != Some(false) && p.as_object().is_none_or(|o| !o.is_empty()));
        has_pending.then(|| "Aside asks you something".to_string())
    })
}

#[cfg(test)]
pub(super) const SCHEMA: &str = "
    CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT, workspace_path TEXT);
    CREATE TABLE sessions (
        id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, branched_from TEXT,
        title TEXT, trigger TEXT, status TEXT, model TEXT, permission_mode TEXT,
        context_window TEXT, queued_messages TEXT, cwd TEXT, suspension TEXT,
        tool_state TEXT, active_tab_target_id TEXT, browser_binding TEXT,
        incognito INTEGER DEFAULT 0, ephemeral INTEGER DEFAULT 0,
        read_at INTEGER, archived_at INTEGER, created_at INTEGER, updated_at INTEGER
    );
    CREATE TABLE session_turns (
        id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT, user_message TEXT,
        final_assistant_message TEXT, started_at INTEGER, finished_at INTEGER,
        aborted_at INTEGER, abort_reason TEXT
    );
    CREATE TABLE session_tabs (
        id TEXT PRIMARY KEY, session_id TEXT, target_id TEXT, url TEXT, updated_at INTEGER
    );
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sessions_projects_turns_and_suspensions() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute("INSERT INTO projects VALUES ('p1', 'App', '/code/app')", []).unwrap();
        db.execute(
            "INSERT INTO sessions VALUES (
                's1', 'p1', NULL, NULL, 'Check login', '{\"type\":\"user\",\"source\":\"sidepanel\"}', 'running',
                '{\"provider\":\"claude-code\",\"modelId\":\"claude-opus-5-5\",\"thinkingLevel\":\"high\"}', 'guard',
                '{\"usedTokens\":24115,\"totalTokens\":1000000}', '[\"Then screenshot it\"]', '/Users/me/.aside/u/0',
                '{\"kind\":\"guard\",\"message\":\"Allow writing to ~/Desktop/out.txt\"}',
                '{\"execution\":{\"startedAt\":1796086602000},\"question\":{}}',
                'TAB1', '{\"profileId\":\"prof-0\",\"windowId\":1806223978,\"anchorTargetId\":\"TAB1\"}',
                0, 0, 1796086600, NULL, 1796086500, 1796086611
            )",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO session_turns (session_id, user_message, final_assistant_message, started_at, finished_at) \
             VALUES ('s1', 'Check staging login', 'Reached sign-in page.', 1796086602, 1796086611)",
            [],
        )
        .unwrap();
        db.execute("INSERT INTO session_tabs VALUES ('t1', 's1', 'TAB1', 'https://staging.example.com', 1796086611)", []).unwrap();

        let rows = read_sessions_from(&db, 1_796_086_000_000, &HashSet::new()).unwrap();
        assert_eq!(rows.len(), 1);
        let s = &rows[0];
        assert_eq!(s.cwd, "/code/app");
        assert_eq!(s.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(s.effort.as_deref(), Some("high"));
        assert_eq!(s.context, Some((24115, 1_000_000)));
        assert_eq!(s.browser.as_ref().and_then(|b| b.window_id), Some(1806223978));
        assert_eq!(s.active_tab_url.as_deref(), Some("https://staging.example.com"));
        assert_eq!(s.queued, vec!["Then screenshot it"]);
        assert_eq!(s.suspension, Some(Suspension { kind: SuspensionKind::Approval, label: "Allow writing to ~/Desktop/out.txt".into() }));
        assert_eq!(s.updated_at, 1_796_086_611_000);
        assert_eq!(s.first_prompt.as_deref(), Some("Check staging login"));
        assert_eq!(s.last_text.as_deref(), Some("Reached sign-in page."));

        // Only one the command line started is said to be, not one from the side panel, nor one
        // that's gone or says nothing of what started it.
        db.execute("INSERT INTO sessions (id, trigger) VALUES ('s2', '{\"type\":\"user\",\"source\":\"cli\"}'), ('s3', NULL)", []).unwrap();
        assert_eq!(started_by_cli_in(&db, &["s1", "s2", "s3", "gone"]), HashSet::from(["s2".to_string()]));
    }

    #[test]
    fn distinguishes_guard_question_and_passive_wait_suspensions() {
        let q = serde_json::json!({"question": {"pending": {"questions": [{"question": "Use Work or Personal?"}]}}});
        assert_eq!(
            parse_suspension("running", None, Some(&q)),
            Some(Suspension { kind: SuspensionKind::Question, label: "Use Work or Personal?".into() })
        );
        assert_eq!(parse_suspension("idle", Some(r#"{"type":"notification","origin":"https://slack.com"}"#), None), None);
        assert_eq!(
            parse_suspension("suspended", None, None),
            Some(Suspension { kind: SuspensionKind::Approval, label: "Waiting for approval in Aside".into() })
        );
        assert_eq!(parse_suspension("idle", Some("{}"), Some(&serde_json::json!({"question": {}}))), None);
    }

    #[test]
    fn parses_accounts_json_and_account_id() {
        let raw = r#"{"currentAccountId":0,"accounts":[
            {"id":0,"name":"gordon","email":"gordon@example.com","authStatus":"active","hasSession":true,
             "profileBindings":[{"profileId":"p0","profilePath":"/Users/me/Library/Application Support/Aside/Default"}]},
            {"id":1,"name":"personal","email":"me@gmail.com","authStatus":"active","hasSession":true,
             "profileBindings":[{"profileId":"p1","profilePath":"/Users/me/Library/Application Support/Aside/Profile 1"}]}
        ]}"#;
        let accts = parse_accounts(raw);
        assert_eq!(accts.len(), 2);
        assert_eq!(accts[0].email.as_deref(), Some("gordon@example.com"));
        assert_eq!(accts[1].profiles[0].1.file_name().unwrap(), "Profile 1");
        assert_eq!(account_id(Path::new("/Users/me/.aside/u/1")), Some(1));
        assert_eq!(account_id(Path::new("/Users/me/.aside")), None);
        assert_eq!(aside_root(Path::new("/Users/me/.aside/u/1")).as_deref(), Some(Path::new("/Users/me/.aside")));
    }
}
