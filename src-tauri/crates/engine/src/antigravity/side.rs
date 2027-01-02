//! Antigravity side conversations (`Adapter::side`): a throwaway `agy acp` process seeded with
//! the session's transcript, since `agy` has no native `session/fork`. Speaking ACP gives side
//! conversations native `session/cancel` (stop without killing the copy) and concurrent
//! `session/prompt` mid-turn steering (Send now). Each throwaway run writes a row to
//! `conversation_summaries.db`, so its `sessionId` (from `session/new`) is recorded here and
//! persisted to `antigravity-sides.json` to keep it off the board, out of search, out of
//! workspace CWDs and out of the token ledger, while `side::runs(pid)` hides its process.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::{json, Value};

use crate::config::AccountCfg;
use crate::model::{ModeKind, Session, SessionMode};
use crate::side::{Dialect, Event, Recipe, Steer};
use crate::util::truncate;
use super::{folder_of, turn_mode, turn_model, Antigravity};
use crate::harness::Ctx;

/// How much of the end of a session's transcript to read when seeding a side copy.
const TRANSCRIPT_READ_BYTES: u64 = 512 * 1024;

/// Maximum bytes of inline transcript context sent with the side copy's first question.
/// Longer conversations keep their newest turns inline and point the copy at the full file.
const CONTEXT_BUDGET: usize = 48 * 1024;

/// Maximum throwaway conversation IDs kept in `antigravity-sides.json`.
const MAX_HIDDEN: usize = 2000;

/// What `antigravity-sides.json` holds, for store errors.
const HIDDEN_WHAT: &str = "a list of hidden Antigravity side conversations";

#[derive(Default)]
pub(super) struct HiddenStore {
    loaded: bool,
    ids: Vec<String>,
    set: HashSet<String>,
}

pub(super) fn hidden_state() -> std::sync::MutexGuard<'static, HiddenStore> {
    static HIDDEN: OnceLock<Mutex<HiddenStore>> = OnceLock::new();
    HIDDEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn hidden_path() -> PathBuf {
    crate::config::support_dir().join("antigravity-sides.json")
}

/// Loads `antigravity-sides.json` once in non-test builds so `--snapshot`, `CODEALONG_NO_SERVER=1`,
/// `scripts/preview.sh` and early server scans all see hidden IDs without depending on `side::init`.
fn ensure_loaded(st: &mut HiddenStore) {
    if st.loaded {
        return;
    }
    #[cfg(not(test))]
    {
        let ids: Vec<String> = crate::store::read_or_default(&hidden_path());
        st.set = ids.iter().cloned().collect();
        st.ids = ids;
    }
    st.loaded = true;
}

/// Whether `id` is a throwaway Antigravity conversation created for a Codealong side copy.
pub(crate) fn is_hidden(id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    let mut st = hidden_state();
    ensure_loaded(&mut st);
    st.set.contains(id)
}

/// Marks `id` as a throwaway side conversation immediately in memory and persists it off-thread
/// when the server is keeping side conversations (`side::keeps()`).
pub(crate) fn hide(id: &str) {
    let id = id.trim();
    if id.is_empty() {
        return;
    }
    let is_new = {
        let mut st = hidden_state();
        ensure_loaded(&mut st);
        insert_capped(&mut st, id, MAX_HIDDEN)
    };
    if is_new && crate::side::keeps() {
        let id = id.to_string();
        std::thread::spawn(move || {
            let path = hidden_path();
            let _ = crate::store::noted(&path, hide_in_cap(&path, &id, MAX_HIDDEN));
        });
    }
}

fn insert_capped(st: &mut HiddenStore, id: &str, cap: usize) -> bool {
    if !st.set.insert(id.to_string()) {
        return false;
    }
    st.ids.push(id.to_string());
    if st.ids.len() > cap {
        let extra = st.ids.len() - cap;
        let removed: Vec<String> = st.ids.drain(..extra).collect();
        for old in removed {
            st.set.remove(&old);
        }
    }
    true
}

fn hide_in_cap(path: &Path, id: &str, cap: usize) -> anyhow::Result<()> {
    crate::store::change(path, HIDDEN_WHAT, |all: &mut Vec<String>| {
        if all.iter().any(|existing| existing == id) {
            return false;
        }
        all.push(id.to_string());
        let extra = all.len().saturating_sub(cap);
        all.drain(..extra);
        true
    })?;
    Ok(())
}

/// Where `agy acp` side copies write their log so they don't fill `~/.gemini/antigravity-cli/log/`.
fn side_log() -> PathBuf {
    crate::config::logs_dir().join("agy-side.log")
}

/// ACP mode value for a side copy matching what the session itself may do without asking
/// (and preserving restrictive `plan` mode so a Plan parent's copy never runs in `default`).
pub(super) fn acp_mode(mode: Option<&SessionMode>) -> Option<&'static str> {
    match mode.map(|m| &m.kind) {
        Some(ModeKind::Auto) => Some("auto"),
        Some(ModeKind::Edits) => Some("accept-edits"),
        Some(ModeKind::Plan) => Some("plan"),
        _ => None,
    }
}

/// Extra directories passed to `session/new` (`additionalDirectories`): always the parent's own
/// `brain/<id>` when present, plus Codealong's attachments folders only when the parent itself is
/// hosted (`s.hosted`, matching `acp::session_params`), so a terminal parent's side copy never
/// gains access to other sessions' attachments without approval.
pub(super) fn extra_dirs_for(s: &Session, dir: &Path, images: &Path, files: &Path) -> Vec<PathBuf> {
    let mut extra = Vec::new();
    let brain = dir.join("brain").join(&s.id);
    if brain.is_dir() {
        extra.push(brain);
    }
    if s.hosted {
        if images.is_dir() {
            extra.push(images.to_path_buf());
        }
        if files.is_dir() {
            extra.push(files.to_path_buf());
        }
    }
    extra
}

/// Builds `(program, args)` for `cli`: direct invocation for a plain binary name/path (resolved
/// by `side::spawn` via `procs::user_path()`, which already includes `~/.local/bin`), or via
/// `sh -c 'exec <cmd> "$@"' _` when the account's `command` sets env vars or shell words.
fn cli_launch(cli: &str, args: Vec<String>) -> anyhow::Result<(PathBuf, Vec<String>)> {
    if cli.chars().any(|c| c.is_whitespace() || matches!(c, '=' | ';' | '|' | '&' | '\'' | '"')) {
        let sh = crate::procs::sh()?;
        let mut sh_args = vec!["-c".into(), format!("exec {cli} \"$@\""), "_".into()];
        sh_args.extend(args);
        Ok((sh.into(), sh_args))
    } else {
        Ok((PathBuf::from(cli), args))
    }
}

/// Rules for an Antigravity side copy: `side::rules` without the `/fork` suggestion, since
/// Antigravity has no `/fork` command in Codealong.
fn side_rules(key: &str) -> String {
    const FORK_NOTE: &str = "say in a line that /fork, then what to do, typed in this box, has another copy of the conversation do it in the background, told what was said here, or that you can tell the main conversation to.";
    const NO_FORK: &str = "say in a line that you can tell the main conversation to do it, or that the user can ask it there.";
    crate::side::rules(key).replace(FORK_NOTE, NO_FORK)
}

/// How a side copy decides whether to auto-approve an ACP `session/request_permission`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Approval {
    /// Parent is in a mode that asks for confirmation (or restricts tools, e.g. Plan).
    Deny,
    /// Parent explicitly skipped permissions (`ModeKind::Skips`).
    Always,
    /// Hosted parent in ACP `default` mode: re-check `settings.json` (and live parent ACP mode)
    /// on every permission request instead of launching with `--dangerously-skip-permissions`.
    DefaultSettings { home: PathBuf, parent_key: String },
}

impl Approval {
    fn allows_now(&self) -> bool {
        match self {
            Approval::Deny => false,
            Approval::Always => true,
            Approval::DefaultSettings { home, parent_key } => {
                let in_default = match crate::acp::mode_state(parent_key) {
                    Some((true, Some(m))) => m == "default",
                    // One its agent doesn't hold is picked up in the mode it was last switched to,
                    // else in the one the copy was made in.
                    Some((false, back_in)) => back_in.is_none_or(|m| m == "default"),
                    Some((true, None)) => false,
                    None => true,
                };
                in_default && super::acp::default_mode_skips(home) == Some(true)
            }
        }
    }
}

/// Builds the `Recipe` for an Antigravity side copy of session `s` in workspace `cwd` (data in `dir`).
pub(super) fn recipe(account: &AccountCfg, s: &Session, cwd: &Path, dir: &Path, model: Option<String>, mode: Option<SessionMode>, approval: Approval) -> anyhow::Result<Recipe> {
    if let Some(missing) = super::missing_cli(account, &crate::util::home()) {
        anyhow::bail!("Antigravity's command line, {missing}, isn't installed.");
    }
    let log = side_log();
    if let Some(parent) = log.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut args = vec![
        "acp".into(),
        "--log-file".into(),
        log.to_string_lossy().into_owned(),
    ];
    let extra_dirs = extra_dirs_for(s, dir, &crate::attachments::images_dir(), &crate::attachments::files_dir());
    if approval == Approval::Always {
        args.push("--dangerously-skip-permissions".into());
    }

    let (program, args) = cli_launch(super::cli_command(account), args)?;
    let transcript = super::transcript_file(dir, &s.id);
    let context = transcript.as_deref().and_then(transcript_context);
    let valid_model = model.filter(|m| crate::start::valid_model(m));
    let dialect = SideCopy::new(
        cwd.to_string_lossy().into_owned(),
        extra_dirs.into_iter().map(|p| p.to_string_lossy().into_owned()).collect(),
        side_rules(&s.key),
        context,
        valid_model,
        acp_mode(mode.as_ref()).map(String::from),
        approval,
    );
    Ok(Recipe {
        program,
        args,
        env: Vec::new(),
        unset: vec!["CODEALONG_SESSION"],
        dialect: Box::new(dialect),
    })
}

/// Reads the end of `path` and formats recent turns for the side copy's initial context.
fn transcript_context(path: &Path) -> Option<String> {
    let end = crate::util::read_last(path, TRANSCRIPT_READ_BYTES).ok()?;
    format_transcript(&end.text(), path, CONTEXT_BUDGET)
}

/// Formats an Antigravity JSONL transcript into a compact chronological excerpt up to `budget`
/// bytes, keeping the most recent turns and pointing to `path` for anything earlier.
pub(super) fn format_transcript(jsonl: &str, path: &Path, budget: usize) -> Option<String> {
    let mut steps: Vec<(i64, Vec<String>)> = Vec::new();
    for line in jsonl.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(index) = v.get("step_index").and_then(Value::as_i64) else { continue };
        let mut lines = Vec::new();
        for item in super::conversation_items(&v, 0) {
            match item.kind {
                "you" if !item.text.trim().is_empty() => lines.push(format!("User: {}", item.text.trim())),
                "agent" if !item.text.trim().is_empty() => lines.push(format!("Assistant: {}", item.text.trim())),
                "tool" if !item.text.trim().is_empty() => lines.push(format!("[Tool] {}", item.text.trim())),
                _ => {}
            }
        }
        if !lines.is_empty() {
            steps.push((index, lines));
        }
    }
    if steps.is_empty() {
        return None;
    }
    steps.sort_by_key(|(idx, _)| *idx);
    let entries: Vec<String> = steps.into_iter().flat_map(|(_, lines)| lines).collect();
    let total = entries.len();
    let mut kept = Vec::new();
    let mut used = 0usize;
    for entry in entries.into_iter().rev() {
        let add = entry.len() + 2;
        if kept.is_empty() && entry.len() > budget {
            kept.push(truncate(&entry, budget));
            break;
        }
        if !kept.is_empty() && used + add > budget {
            break;
        }
        used += add;
        kept.push(entry);
    }
    kept.reverse();
    let omitted = total.saturating_sub(kept.len());
    let mut header = format!("Transcript of the main conversation (full file: {}):", path.display());
    if omitted > 0 {
        header.push_str(&format!(" [{omitted} earlier entries omitted; read the full file if needed]"));
    }
    Some(format!("{header}\n\n{}", kept.join("\n\n")))
}

/// Finds the config option id in `configOptions` whose `category` or `id` matches `category` and
/// whose offered `options` contain `value`.
fn offered_option(options: &Value, category: &str, value: &str) -> Option<String> {
    let arr = options.as_array()?;
    let opt = arr.iter().find(|o| o.get("category").and_then(Value::as_str) == Some(category) || o.get("id").and_then(Value::as_str) == Some(category))?;
    let id = opt.get("id").and_then(Value::as_str)?;
    let has = opt.get("options").and_then(Value::as_array)?.iter().any(|entry| entry.get("value").and_then(Value::as_str) == Some(value));
    has.then(|| id.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TuneStep {
    Model,
    Effort,
    Mode,
}

/// How Codealong talks to a throwaway `agy acp` side copy over JSON-RPC 2.0 stdio:
/// `initialize` -> `session/new` (hiding its `sessionId`) -> optional `session/set_config_option`
/// (`model`, `thought_level`, `mode`) -> `session/prompt`, with `session/cancel` to stop and
/// concurrent `session/prompt` to steer mid-turn.
pub struct SideCopy {
    cwd: String,
    extra_dirs: Vec<String>,
    rules: String,
    context: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
    /// True when `mode` is restrictive (`plan`) and must take effect before any prompt is sent.
    require_mode: bool,
    approval: Approval,
    can_extra_dirs: bool,
    session_id: Option<String>,
    ready: bool,
    told: bool,
    said: bool,
    after_tool: bool,
    seen_tools: HashSet<String>,
    waiting: Option<String>,
    next: i64,
    tuning: Option<(i64, TuneStep)>,
    active_prompt: Option<i64>,
    pending_steer: Option<i64>,
    ignored_ids: Vec<i64>,
    on_id: fn(&str),
}

impl SideCopy {
    const INITIALIZE: i64 = 1;
    const SESSION_NEW: i64 = 2;

    pub(super) fn new(
        cwd: String,
        extra_dirs: Vec<String>,
        rules: String,
        context: Option<String>,
        model: Option<String>,
        mode: Option<String>,
        approval: Approval,
    ) -> SideCopy {
        let require_mode = mode.as_deref() == Some("plan");
        SideCopy {
            cwd,
            extra_dirs,
            rules,
            context,
            model,
            effort: None,
            mode,
            require_mode,
            approval,
            can_extra_dirs: false,
            session_id: None,
            ready: false,
            told: false,
            said: false,
            after_tool: false,
            seen_tools: HashSet::new(),
            waiting: None,
            next: Self::SESSION_NEW,
            tuning: None,
            active_prompt: None,
            pending_steer: None,
            ignored_ids: Vec::new(),
            on_id: hide,
        }
    }

    #[cfg(test)]
    fn with_on_id(mut self, on_id: fn(&str)) -> SideCopy {
        self.on_id = on_id;
        self
    }

    fn req(&mut self, method: &str, params: Value) -> (i64, Value) {
        self.next += 1;
        let id = self.next;
        (id, json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
    }

    fn prompt_req(&mut self, text: &str) -> (i64, Value) {
        let sid = self.session_id.clone().unwrap_or_default();
        self.req("session/prompt", json!({ "sessionId": sid, "prompt": [{ "type": "text", "text": text }] }))
    }

    fn cancel_note(&self) -> Option<Value> {
        let sid = self.session_id.as_ref()?;
        Some(json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": sid } }))
    }

    fn seed_prompt(&mut self, text: &str) -> String {
        let prompt = if self.told {
            text.to_string()
        } else {
            match &self.context {
                Some(ctx) => format!("<system-reminder>\n{}\n\n{ctx}\n</system-reminder>\n\n{text}", self.rules),
                None => format!("<system-reminder>\n{}\n</system-reminder>\n\n{text}", self.rules),
            }
        };
        self.told = true;
        prompt
    }

    fn start_prompt(&mut self, raw_text: &str) -> Value {
        let prompt = self.seed_prompt(raw_text);
        self.said = false;
        self.after_tool = false;
        self.seen_tools.clear();
        let (id, line) = self.prompt_req(&prompt);
        self.active_prompt = Some(id);
        line
    }

    /// Advances sequential config tuning (`model` -> `thought_level` -> `mode`) from `options`.
    /// When a restrictive mode (`plan`) is required and not offered, fails closed instead of
    /// prompting in `default`. Otherwise marks the session ready and sends any buffered question.
    fn next_tune(&mut self, options: &Value) -> (Vec<Event>, Vec<Value>) {
        let sid = self.session_id.clone().unwrap_or_default();
        if let Some(m) = self.model.take() {
            if let Some(cid) = offered_option(options, "model", &m) {
                let (id, line) = self.req("session/set_config_option", json!({ "sessionId": sid, "configId": cid, "value": m }));
                self.tuning = Some((id, TuneStep::Model));
                return (Vec::new(), vec![line]);
            }
            if let Some((base, level)) = m.rsplit_once('-') {
                if let Some(cid) = offered_option(options, "model", base) {
                    self.effort = Some(level.to_string());
                    let (id, line) = self.req("session/set_config_option", json!({ "sessionId": sid, "configId": cid, "value": base }));
                    self.tuning = Some((id, TuneStep::Model));
                    return (Vec::new(), vec![line]);
                }
            }
        }
        if let Some(level) = self.effort.take() {
            if let Some(cid) = offered_option(options, "thought_level", &level) {
                let (id, line) = self.req("session/set_config_option", json!({ "sessionId": sid, "configId": cid, "value": level }));
                self.tuning = Some((id, TuneStep::Effort));
                return (Vec::new(), vec![line]);
            }
        }
        if let Some(mode) = self.mode.take() {
            if let Some(cid) = offered_option(options, "mode", &mode) {
                let (id, line) = self.req("session/set_config_option", json!({ "sessionId": sid, "configId": cid, "value": mode }));
                self.tuning = Some((id, TuneStep::Mode));
                return (Vec::new(), vec![line]);
            }
            if self.require_mode {
                self.tuning = None;
                self.waiting = None;
                return (vec![Event::Done(Some("Antigravity didn't offer Plan mode for this side conversation.".into()))], Vec::new());
            }
        }
        self.tuning = None;
        self.ready = true;
        (Vec::new(), self.waiting.take().map(|raw| self.start_prompt(&raw)).into_iter().collect())
    }

    fn done_error(line: &Value) -> Option<String> {
        if let Some(err) = line.get("error") {
            let msg = err.get("message").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            return Some(msg.unwrap_or("It ended without an answer.").to_string());
        }
        match line.pointer("/result/stopReason").and_then(Value::as_str) {
            Some("cancelled") => Some("Stopped.".into()),
            Some("refusal") => Some("It ended without an answer.".into()),
            _ => None,
        }
    }

    fn hear_request(&self, id: &Value, method: &str, p: &Value) -> Vec<Value> {
        let reply = match method {
            "session/request_permission" => {
                let call = p.get("toolCall").unwrap_or(&Value::Null);
                let name = call
                    .get("name")
                    .or_else(|| call.pointer("/rawInput/name"))
                    .or_else(|| call.get("title"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let is_plan = call.get("kind").and_then(Value::as_str) == Some("switch_mode");
                let opts = p.get("options").and_then(Value::as_array);
                let pick = |kind: &str| {
                    opts.and_then(|opts| {
                        opts.iter()
                            .find(|o| o.get("kind").and_then(Value::as_str) == Some(kind))
                            .and_then(|o| o.get("optionId").and_then(Value::as_str))
                    })
                };
                // Auto-approve only with `allow_once` (never `allow_always`, `ask_question`, or
                // plans, matching `acp/permissions.rs`). Denying selects `reject_once` rather than
                // `cancelled`, because `agy acp` treats `cancelled` as cancelling the whole turn.
                let chosen = if self.approval.allows_now() && name != "ask_question" && !is_plan {
                    pick("allow_once").or_else(|| pick("reject_once")).or_else(|| pick("reject_always"))
                } else {
                    pick("reject_once").or_else(|| pick("reject_always"))
                };
                match chosen {
                    Some(opt) => json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": { "outcome": "selected", "optionId": opt } } }),
                    None => json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": { "outcome": "cancelled" } } }),
                }
            }
            "elicitation/create" => json!({ "jsonrpc": "2.0", "id": id, "result": { "action": "cancel" } }),
            _ => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "A side conversation doesn't take this." } }),
        };
        vec![reply]
    }

    fn hear_response(&mut self, rid: Option<i64>, line: &Value) -> (Vec<Event>, Vec<Value>) {
        if let Some(pos) = rid.and_then(|n| self.ignored_ids.iter().position(|x| *x == n)) {
            self.ignored_ids.remove(pos);
            return (Vec::new(), Vec::new());
        }
        if rid.is_some() && rid == self.pending_steer {
            self.pending_steer = None;
            if line.get("error").is_some() {
                return (Vec::new(), self.cancel_note().into_iter().collect());
            }
            if let Some(prev) = self.active_prompt.take() {
                self.ignored_ids.push(prev);
            }
            return (vec![Event::Steered, Event::Done(Self::done_error(line))], Vec::new());
        }
        if rid.is_some() && rid == self.active_prompt {
            if let Some(steer_id) = self.pending_steer.take() {
                self.active_prompt = Some(steer_id);
                self.said = false;
                self.after_tool = false;
                self.seen_tools.clear();
                return (vec![Event::Steered], Vec::new());
            }
            self.active_prompt = None;
            let err = Self::done_error(line).or_else(|| (!self.said).then(|| "It ended without an answer.".into()));
            return (vec![Event::Done(err)], Vec::new());
        }
        if let Some((tune_id, step)) = self.tuning {
            if rid == Some(tune_id) {
                if step == TuneStep::Mode && self.require_mode && line.get("error").is_some() {
                    self.tuning = None;
                    self.waiting = None;
                    let why = line.pointer("/error/message").and_then(Value::as_str).unwrap_or("Plan mode was rejected");
                    return (vec![Event::Done(Some(format!("Antigravity: couldn't set Plan mode ({why}).")))], Vec::new());
                }
                let opts = line.pointer("/result/configOptions").cloned().unwrap_or(Value::Null);
                return self.next_tune(&opts);
            }
        }
        if let Some(e) = line.get("error") {
            let why = e.get("message").and_then(Value::as_str).unwrap_or("it wouldn't say why");
            return (vec![Event::Done(Some(format!("Antigravity: {why}")))], Vec::new());
        }
        match rid {
            Some(Self::INITIALIZE) => {
                self.can_extra_dirs = line.pointer("/result/agentCapabilities/sessionCapabilities/additionalDirectories").is_some();
                let mut params = json!({ "cwd": self.cwd, "mcpServers": [] });
                if self.can_extra_dirs && !self.extra_dirs.is_empty() {
                    params["additionalDirectories"] = json!(self.extra_dirs);
                }
                (Vec::new(), vec![json!({ "jsonrpc": "2.0", "id": Self::SESSION_NEW, "method": "session/new", "params": params })])
            }
            Some(Self::SESSION_NEW) => {
                let sid = line.pointer("/result/sessionId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                let Some(sid) = sid else {
                    return (vec![Event::Done(Some("Antigravity made no session.".into()))], Vec::new());
                };
                self.session_id = Some(sid.to_string());
                (self.on_id)(sid);
                let opts = line.pointer("/result/configOptions").cloned().unwrap_or(Value::Null);
                self.next_tune(&opts)
            }
            _ => (Vec::new(), Vec::new()),
        }
    }

    fn hear_update(&mut self, p: &Value) -> Vec<Event> {
        if p.get("sessionId").and_then(Value::as_str).is_some_and(|s| Some(s) != self.session_id.as_deref()) {
            return Vec::new();
        }
        let u = p.get("update").unwrap_or(&Value::Null);
        match u.get("sessionUpdate").and_then(Value::as_str).unwrap_or("") {
            "agent_message_chunk" => {
                let Some(t) = u.pointer("/content/text").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
                    return Vec::new();
                };
                if !self.said && t.trim().is_empty() {
                    return Vec::new();
                }
                let mut out = Vec::new();
                if self.said && self.after_tool {
                    out.push(Event::Said("\n\n".into()));
                }
                self.said = true;
                self.after_tool = false;
                out.push(Event::Said(t.to_string()));
                out
            }
            "tool_call" | "tool_call_update" => {
                if matches!(u.get("status").and_then(Value::as_str), Some("completed" | "failed")) {
                    return Vec::new();
                }
                let call_id = u.get("toolCallId").and_then(Value::as_str).unwrap_or("");
                let fresh = call_id.is_empty() || self.seen_tools.insert(call_id.to_string());
                let title = u.get("title").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                match (fresh, title) {
                    (true, Some(title)) => {
                        self.after_tool = true;
                        vec![Event::Tool(title.split_whitespace().collect::<Vec<_>>().join(" "))]
                    }
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        }
    }
}

impl Dialect for SideCopy {
    fn open(&mut self) -> Vec<Value> {
        vec![json!({
            "jsonrpc": "2.0",
            "id": Self::INITIALIZE,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientInfo": crate::rpc::client_info(),
                "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false }
            }
        })]
    }

    fn ask(&mut self, text: &str) -> Vec<Value> {
        if !self.ready {
            // Buffer the raw question; only seed rules/transcript when actually emitting `session/prompt`.
            self.waiting = Some(text.to_string());
            return Vec::new();
        }
        vec![self.start_prompt(text)]
    }

    fn interrupt(&mut self) -> (Vec<Event>, Vec<Value>) {
        if !self.ready && self.waiting.take().is_some() {
            return (vec![Event::Done(Some("Stopped.".into()))], Vec::new());
        }
        if let Some(steer_id) = self.pending_steer.take() {
            self.ignored_ids.push(steer_id);
        }
        (Vec::new(), self.cancel_note().into_iter().collect())
    }

    fn steer(&mut self, text: &str) -> Steer {
        if self.ready && self.pending_steer.is_none() && self.active_prompt.is_some() && self.session_id.is_some() {
            let prompt = self.seed_prompt(text);
            let (id, line) = self.prompt_req(&prompt);
            self.pending_steer = Some(id);
            return Steer::Pending(vec![line]);
        }
        let (events, lines) = self.interrupt();
        Steer::InterruptFirst(events, lines)
    }

    fn hear(&mut self, line: &Value) -> (Vec<Event>, Vec<Value>) {
        let id = line.get("id");
        let method = line.get("method").and_then(Value::as_str);
        match (id, method) {
            (Some(id), Some(method)) => (Vec::new(), self.hear_request(id, method, line.get("params").unwrap_or(&Value::Null))),
            (Some(id), None) => self.hear_response(id.as_i64(), line),
            (None, Some("session/update")) => (self.hear_update(line.get("params").unwrap_or(&Value::Null)), Vec::new()),
            _ => (Vec::new(), Vec::new()),
        }
    }
}

// Its voice mode is its own app's and command's, for one conversation (docs read 2026-12-25).
impl crate::harness::Voices for Antigravity {}

impl crate::harness::Sides for Antigravity {
    /// A headless `agy acp` run seeded with the session's transcript (`antigravity/side.rs`),
    /// supporting native `session/cancel` and concurrent `session/prompt` steering while hiding
    /// its throwaway conversation id from the board.
    fn side(&self, ctx: &Ctx, s: &Session, cwd: &Path) -> anyhow::Result<crate::side::Recipe> {
        let dir = folder_of(ctx.account, s);
        let model = s.model.clone().or_else(|| turn_model(&dir, &s.id));
        let mode = s.mode.clone().or_else(|| turn_mode(&dir, &s.id));
        let hosted_default = s.hosted && mode.as_ref().is_some_and(|m| !m.expected && m.id == "default");
        // A bot's session set to ask before it changes anything asks whatever mode it's in.
        let asks_first = crate::bots::tools::BotTools::of(s).is_some_and(|t| t.asks_first);
        let approval = if asks_first {
            Approval::Deny
        } else if hosted_default {
            if super::acp::default_mode_skips(&ctx.account.home_path()) == Some(true) {
                Approval::DefaultSettings { home: ctx.account.home_path(), parent_key: s.key.clone() }
            } else {
                Approval::Deny
            }
        } else if matches!(mode.as_ref().filter(|m| !m.expected).map(|m| &m.kind), Some(ModeKind::Skips)) {
            Approval::Always
        } else {
            Approval::Deny
        };
        recipe(ctx.account, s, cwd, &dir, model, mode, approval)
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn recorded() -> &'static Mutex<Vec<String>> {
        static REC: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
        REC.get_or_init(Default::default)
    }

    fn record_id(id: &str) {
        recorded().lock().unwrap().push(id.to_string());
    }

    fn init_and_new(copy: &mut SideCopy, opts: Value) -> Vec<Value> {
        let open = copy.open();
        assert_eq!(open[0]["method"], "initialize");
        let (_, replies) = copy.hear(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": { "agentCapabilities": { "sessionCapabilities": { "additionalDirectories": {} } } }
        }));
        assert_eq!(replies[0]["method"], "session/new");
        copy.hear(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "result": { "sessionId": "conv-123", "configOptions": opts }
        }))
        .1
    }

    #[test]
    fn acp_side_copy_handshakes_tunes_hides_id_and_streams_events() {
        recorded().lock().unwrap().clear();
        let mut copy = SideCopy::new(
            "/repo".into(),
            vec!["/brain/s1".into()],
            "RULES".into(),
            Some("Transcript:\n\nUser: hi".into()),
            Some("gemini-4-neon-xhigh".into()),
            Some("auto".into()),
            Approval::Deny,
        )
        .with_on_id(record_id);

        // Prompt asked before handshake finishes waits until tuning completes.
        assert!(copy.ask("what is a skiff?").is_empty());

        let opts = json!([
            { "id": "model", "category": "model", "options": [{ "value": "gemini-4-neon" }] },
            { "id": "thought_level", "category": "thought_level", "options": [{ "value": "xhigh" }] },
            { "id": "mode", "category": "mode", "options": [{ "value": "default" }, { "value": "auto" }] }
        ]);
        let r1 = init_and_new(&mut copy, opts.clone());
        assert_eq!(*recorded().lock().unwrap(), vec!["conv-123"]);
        assert_eq!((&r1[0]["method"], &r1[0]["params"]["configId"], &r1[0]["params"]["value"]), (&json!("session/set_config_option"), &json!("model"), &json!("gemini-4-neon")));

        let (_, r2) = copy.hear(&json!({ "jsonrpc": "2.0", "id": r1[0]["id"], "result": { "configOptions": opts } }));
        assert_eq!((&r2[0]["params"]["configId"], &r2[0]["params"]["value"]), (&json!("thought_level"), &json!("xhigh")));

        let (_, r3) = copy.hear(&json!({ "jsonrpc": "2.0", "id": r2[0]["id"], "result": { "configOptions": opts } }));
        assert_eq!((&r3[0]["params"]["configId"], &r3[0]["params"]["value"]), (&json!("mode"), &json!("auto")));

        let (_, r4) = copy.hear(&json!({ "jsonrpc": "2.0", "id": r3[0]["id"], "result": { "configOptions": opts } }));
        assert_eq!(r4[0]["method"], "session/prompt");
        let first_text = r4[0].pointer("/params/prompt/0/text").and_then(Value::as_str).unwrap();
        assert!(first_text.contains("RULES") && first_text.contains("User: hi") && first_text.ends_with("what is a skiff?"));
        let p1_id = r4[0]["id"].as_i64().unwrap();

        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Checking" } } } }));
        assert_eq!(ev, vec![Event::Said("Checking".into())]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "tool_call", "toolCallId": "tc1", "title": "Run command · ls -la" } } }));
        assert_eq!(ev, vec![Event::Tool("Run command · ls -la".into())]);
        // Duplicate update for the same tool call isn't emitted twice.
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "tool_call_update", "toolCallId": "tc1", "title": "Run command · ls -la" } } }));
        assert!(ev.is_empty());
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "It is a SCIF." } } } }));
        assert_eq!(ev, vec![Event::Said("\n\n".into()), Event::Said("It is a SCIF.".into())]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": p1_id, "result": { "stopReason": "end_turn" } }));
        assert_eq!(ev, vec![Event::Done(None)]);

        // Follow-up prompt sends only the user text.
        let second = copy.ask("follow up");
        assert_eq!(second[0].pointer("/params/prompt/0/text").and_then(Value::as_str), Some("follow up"));
    }

    #[test]
    fn acp_side_copy_cancels_and_steers_with_fallback() {
        let mut copy = SideCopy::new("/repo".into(), vec![], "RULES".into(), None, None, None, Approval::Deny).with_on_id(|_| {});
        init_and_new(&mut copy, json!([]));

        // Start turn 1, then interrupt via session/cancel.
        let p1 = copy.ask("first");
        let p1_id = p1[0]["id"].as_i64().unwrap();
        let (ev, cancel) = copy.interrupt();
        assert!(ev.is_empty());
        assert_eq!(cancel, vec![json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": "conv-123" } })]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": p1_id, "result": { "stopReason": "cancelled" } }));
        assert_eq!(ev, vec![Event::Done(Some("Stopped.".into()))]);

        // Start turn 2, then steer via concurrent session/prompt -> prior settles as superseded -> Event::Steered.
        let p2 = copy.ask("second");
        let p2_id = p2[0]["id"].as_i64().unwrap();
        let Steer::Pending(steer_lines) = copy.steer("actually wait") else { panic!("expected Pending steer") };
        assert_eq!(steer_lines[0]["method"], "session/prompt");
        let steer_id = steer_lines[0]["id"].as_i64().unwrap();
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": p2_id, "result": { "stopReason": "end_turn" } }));
        assert_eq!(ev, vec![Event::Steered]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Redirected." } } } }));
        assert_eq!(ev, vec![Event::Said("Redirected.".into())]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": steer_id, "result": { "stopReason": "end_turn" } }));
        assert_eq!(ev, vec![Event::Done(None)]);

        // Steer failure (-32603) sends session/cancel so the active prompt finishes and falls back to ask().
        let p3 = copy.ask("third");
        let p3_id = p3[0]["id"].as_i64().unwrap();
        let Steer::Pending(steer2) = copy.steer("redirect") else { panic!("expected Pending steer") };
        let steer2_id = steer2[0]["id"].as_i64().unwrap();
        let (ev, replies) = copy.hear(&json!({ "jsonrpc": "2.0", "id": steer2_id, "error": { "code": -32603, "message": "busy" } }));
        assert!(ev.is_empty());
        assert_eq!(replies[0]["method"], "session/cancel");
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": p3_id, "result": { "stopReason": "cancelled" } }));
        assert_eq!(ev, vec![Event::Done(Some("Stopped.".into()))]);
    }

    #[test]
    fn acp_side_copy_permission_handling_respects_skips_mode() {
        let opts = json!([{ "optionId": "allow", "kind": "allow_once" }, { "optionId": "deny", "kind": "reject_once" }]);
        let req = json!({
            "jsonrpc": "2.0",
            "id": "perm-1",
            "method": "session/request_permission",
            "params": { "toolCall": { "name": "run_command", "title": "find ." }, "options": opts }
        });
        // Non-skips mode denies via `reject_once` rather than `cancelled`, so `agy acp` lets the
        // model keep answering instead of cancelling the whole turn.
        let mut strict = SideCopy::new("/repo".into(), vec![], "RULES".into(), None, None, None, Approval::Deny).with_on_id(|_| {});
        let (_, r) = strict.hear(&req);
        assert_eq!(r[0]["result"]["outcome"], json!({ "outcome": "selected", "optionId": "deny" }));

        // Only falls back to `cancelled` when the request offers no reject option at all.
        let no_reject = json!({
            "jsonrpc": "2.0",
            "id": "perm-2",
            "method": "session/request_permission",
            "params": { "toolCall": { "name": "run_command", "title": "find ." }, "options": [{ "optionId": "allow", "kind": "allow_once" }] }
        });
        let (_, r) = strict.hear(&no_reject);
        assert_eq!(r[0]["result"]["outcome"]["outcome"], "cancelled");

        let mut skips = SideCopy::new("/repo".into(), vec![], "RULES".into(), None, None, None, Approval::Always).with_on_id(|_| {});
        let (_, r) = skips.hear(&req);
        assert_eq!(r[0]["result"]["outcome"], json!({ "outcome": "selected", "optionId": "allow" }));

        // `ask_question`, plans (`switch_mode`), and requests without `allow_once` are never
        // auto-approved even in skips mode.
        let ask_q = json!({
            "jsonrpc": "2.0",
            "id": "perm-3",
            "method": "session/request_permission",
            "params": { "toolCall": { "name": "ask_question", "title": "Clarify" }, "options": opts }
        });
        let (_, r) = skips.hear(&ask_q);
        assert_eq!(r[0]["result"]["outcome"], json!({ "outcome": "selected", "optionId": "deny" }));

        let plan_req = json!({
            "jsonrpc": "2.0",
            "id": "perm-4",
            "method": "session/request_permission",
            "params": { "toolCall": { "name": "ExitPlanMode", "kind": "switch_mode", "title": "Approve Plan" }, "options": opts }
        });
        let (_, r) = skips.hear(&plan_req);
        assert_eq!(r[0]["result"]["outcome"], json!({ "outcome": "selected", "optionId": "deny" }));

        let always_only = json!({
            "jsonrpc": "2.0",
            "id": "perm-5",
            "method": "session/request_permission",
            "params": { "toolCall": { "name": "run_command", "title": "find ." }, "options": [{ "optionId": "always", "kind": "allow_always" }, { "optionId": "deny", "kind": "reject_once" }] }
        });
        let (_, r) = skips.hear(&always_only);
        assert_eq!(r[0]["result"]["outcome"], json!({ "outcome": "selected", "optionId": "deny" }));
    }

    #[test]
    fn empty_end_turn_reports_no_answer_error() {
        let mut copy = SideCopy::new("/repo".into(), vec![], "RULES".into(), None, None, None, Approval::Deny).with_on_id(|_| {});
        init_and_new(&mut copy, json!([]));
        let p = copy.ask("what is the split?");
        let p_id = p[0]["id"].as_i64().unwrap();
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "tool_call", "toolCallId": "tc1", "title": "find ." } } }));
        assert_eq!(ev, vec![Event::Tool("find .".into())]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": p_id, "result": { "stopReason": "end_turn" } }));
        assert_eq!(ev, vec![Event::Done(Some("It ended without an answer.".into()))]);

        // A whitespace/newline-only reply is also discarded before any real text arrives, so it
        // still reports no answer rather than succeeding silently; once text starts, spacing holds.
        let p2 = copy.ask("newline only?");
        let p2_id = p2[0]["id"].as_i64().unwrap();
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "\n\n" } } } }));
        assert!(ev.is_empty());
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": p2_id, "result": { "stopReason": "end_turn" } }));
        assert_eq!(ev, vec![Event::Done(Some("It ended without an answer.".into()))]);

        let p3 = copy.ask("spaced reply?");
        let p3_id = p3[0]["id"].as_i64().unwrap();
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "   \n" } } } }));
        assert!(ev.is_empty());
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "Hello" } } } }));
        assert_eq!(ev, vec![Event::Said("Hello".into())]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "\n\n" } } } }));
        assert_eq!(ev, vec![Event::Said("\n\n".into())]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "conv-123", "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "world." } } } }));
        assert_eq!(ev, vec![Event::Said("world.".into())]);
        let (ev, _) = copy.hear(&json!({ "jsonrpc": "2.0", "id": p3_id, "result": { "stopReason": "end_turn" } }));
        assert_eq!(ev, vec![Event::Done(None)]);
    }

    #[test]
    fn format_transcript_orders_steps_and_respects_budget() {
        let jsonl = [
            json!({"step_index": 2, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-11-20T10:00:02Z", "content": "Second answer"}).to_string(),
            json!({"step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE", "created_at": "2026-11-20T10:00:00Z", "content": "<USER_REQUEST>\nFirst question\n</USER_REQUEST>"}).to_string(),
            json!({"step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-11-20T10:00:01Z", "content": "First answer"}).to_string(),
        ]
        .join("\n");
        let path = Path::new("/tmp/transcript_full.jsonl");
        let full = format_transcript(&jsonl, path, 4096).unwrap();
        let u0 = full.find("User: First question").unwrap();
        let a1 = full.find("Assistant: First answer").unwrap();
        let a2 = full.find("Assistant: Second answer").unwrap();
        assert!(u0 < a1 && a1 < a2);

        let tight = format_transcript(&jsonl, path, 30).unwrap();
        assert!(tight.contains("2 earlier entries omitted"));
        assert!(tight.contains("Assistant: Second answer"));
        assert!(!tight.contains("First question"));

        // A single entry longer than the budget is truncated rather than blowing past it.
        let huge = json!({"step_index": 0, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-11-20T10:00:00Z", "content": "x".repeat(200)}).to_string();
        let clipped = format_transcript(&huge, path, 40).unwrap();
        let body = clipped.split_once("\n\n").unwrap().1;
        assert!(body.chars().count() <= 40);
    }

    #[test]
    fn hide_store_and_file_dedupe_and_evict_past_cap() {
        let mut st = HiddenStore::default();
        assert!(insert_capped(&mut st, "c1", 2));
        assert!(!insert_capped(&mut st, "c1", 2));
        assert!(insert_capped(&mut st, "c2", 2));
        assert!(insert_capped(&mut st, "c3", 2));
        assert_eq!(st.ids, vec!["c2", "c3"]);
        assert!(!st.set.contains("c1"));
        assert!(st.set.contains("c2") && st.set.contains("c3"));

        let dir = crate::fixtures::scratch("agy-side-hide");
        let path = dir.join("antigravity-sides.json");
        hide_in_cap(&path, "c1", 2).unwrap();
        hide_in_cap(&path, "c1", 2).unwrap();
        hide_in_cap(&path, "c2", 2).unwrap();
        hide_in_cap(&path, "c3", 2).unwrap();
        let saved: Vec<String> = crate::store::read_or_default(&path);
        assert_eq!(saved, vec!["c2", "c3"]);
    }

    #[test]
    fn acp_mode_maps_session_modes() {
        assert_eq!(acp_mode(Some(&SessionMode::new(ModeKind::Auto, "Auto", ""))), Some("auto"));
        assert_eq!(acp_mode(Some(&SessionMode::new(ModeKind::Edits, "Accept edits", ""))), Some("accept-edits"));
        assert_eq!(acp_mode(Some(&SessionMode::new(ModeKind::Plan, "Plan", ""))), Some("plan"));
        assert_eq!(acp_mode(Some(&SessionMode::new(ModeKind::Skips, "Always proceed", ""))), None);
        assert_eq!(acp_mode(Some(&SessionMode::new(ModeKind::Asks, "Request review", ""))), None);
        assert_eq!(acp_mode(None), None);
    }

    #[test]
    fn extra_dirs_restricts_attachments_to_hosted_parents() {
        let root = crate::fixtures::scratch("agy-side-extra-dirs");
        let dir = root.join("agy");
        let brain = dir.join("brain").join("s1");
        let images = root.join("images");
        let files = root.join("files");
        std::fs::create_dir_all(&brain).unwrap();
        std::fs::create_dir_all(&images).unwrap();
        std::fs::create_dir_all(&files).unwrap();

        let term = Session::new(crate::model::Harness::Antigravity, "agy", "s1");
        assert_eq!(extra_dirs_for(&term, &dir, &images, &files), vec![brain.clone()]);

        let hosted = Session { hosted: true, ..term };
        assert_eq!(extra_dirs_for(&hosted, &dir, &images, &files), vec![brain, images, files]);
    }

    #[test]
    fn plan_mode_must_take_effect_before_prompting_and_fails_closed() {
        let mut ok_copy = SideCopy::new("/repo".into(), vec![], "RULES".into(), None, None, Some("plan".into()), Approval::Deny).with_on_id(|_| {});
        ok_copy.ask("check this");
        let opts = json!([{ "id": "mode", "category": "mode", "options": [{ "value": "default" }, { "value": "plan" }] }]);
        let r1 = init_and_new(&mut ok_copy, opts.clone());
        assert_eq!((&r1[0]["method"], &r1[0]["params"]["configId"], &r1[0]["params"]["value"]), (&json!("session/set_config_option"), &json!("mode"), &json!("plan")));
        let (ev, r2) = ok_copy.hear(&json!({ "jsonrpc": "2.0", "id": r1[0]["id"], "result": { "configOptions": opts } }));
        assert!(ev.is_empty() && r2[0]["method"] == "session/prompt");

        // Unoffered plan mode fails closed without sending any prompt.
        let mut missing = SideCopy::new("/repo".into(), vec![], "RULES".into(), None, None, Some("plan".into()), Approval::Deny).with_on_id(|_| {});
        missing.ask("check this");
        missing.open();
        missing.hear(&json!({ "jsonrpc": "2.0", "id": 1, "result": {} }));
        let (ev, replies) = missing.hear(&json!({ "jsonrpc": "2.0", "id": 2, "result": { "sessionId": "c-plan-miss", "configOptions": [{ "id": "mode", "category": "mode", "options": [{ "value": "default" }] }] } }));
        assert!(replies.is_empty());
        assert!(matches!(ev.as_slice(), [Event::Done(Some(msg))] if msg.contains("Plan mode")));

        // Rejected plan mode fails closed without sending any prompt.
        let mut rejected = SideCopy::new("/repo".into(), vec![], "RULES".into(), None, None, Some("plan".into()), Approval::Deny).with_on_id(|_| {});
        rejected.ask("check this");
        let r = init_and_new(&mut rejected, json!([{ "id": "mode", "category": "mode", "options": [{ "value": "plan" }] }]));
        let (ev, replies) = rejected.hear(&json!({ "jsonrpc": "2.0", "id": r[0]["id"], "error": { "code": -32000, "message": "denied" } }));
        assert!(replies.is_empty());
        assert!(matches!(ev.as_slice(), [Event::Done(Some(msg))] if msg.contains("Plan mode")));
    }

    #[test]
    fn interrupting_during_handshake_preserves_rules_and_transcript_for_replacement() {
        let mut copy = SideCopy::new("/repo".into(), vec![], "RULES".into(), Some("Transcript:\n\nUser: hi".into()), None, None, Approval::Deny).with_on_id(|_| {});
        copy.open();
        assert!(copy.ask("first").is_empty());
        // Stop during handshake discards buffered "first" without consuming `told`.
        let (ev, lines) = copy.interrupt();
        assert_eq!(ev, vec![Event::Done(Some("Stopped.".into()))]);
        assert!(lines.is_empty());

        // Replacement question arrives before handshake finishes, then handshake completes: must include rules + transcript!
        assert!(copy.ask("replacement").is_empty());
        let (_, r1) = copy.hear(&json!({ "jsonrpc": "2.0", "id": 1, "result": {} }));
        assert_eq!(r1[0]["method"], "session/new");
        let (_, r2) = copy.hear(&json!({ "jsonrpc": "2.0", "id": 2, "result": { "sessionId": "c-seed", "configOptions": [] } }));
        assert_eq!(r2[0]["method"], "session/prompt");
        let text = r2[0].pointer("/params/prompt/0/text").and_then(Value::as_str).unwrap();
        assert!(text.contains("RULES") && text.contains("User: hi") && text.ends_with("replacement"), "{text}");
    }

    #[test]
    fn cli_launch_uses_shell_for_env_prefixed_command() {
        let (prog, args) = cli_launch("agy", vec!["acp".into()]).unwrap();
        assert_eq!(prog, PathBuf::from("agy"));
        assert_eq!(args, vec!["acp"]);

        let (prog, args) = cli_launch("FOO=1 agy", vec!["acp".into()]).unwrap();
        assert!(prog.to_string_lossy().ends_with("sh"));
        assert_eq!(&args[..3], &["-c", "exec FOO=1 agy \"$@\"", "_"]);
        assert_eq!(&args[3..], &["acp"]);
    }

    #[test]
    fn side_rules_omits_fork_hint_for_antigravity() {
        let r = side_rules("antigravity:a:1");
        assert!(!r.contains("/fork"));
        assert!(r.contains("antigravity:a:1"));
    }
}
