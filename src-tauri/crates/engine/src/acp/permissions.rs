//! Permission requests and forms asked by ACP adapters (`session/request_permission`,
//! `elicitation/create`, `$/cancel_request`), and the user's answers (`pending`, `answer`,
//! `answer_form`, `reply_to`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};

use anyhow::{anyhow, bail, Result};
use codealong_peer::api::{Answer, Pending};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::rpc;
use crate::util::{now_ms, truncate};

use super::{check_not_handing_over, current, current_option, forms, mark_autonomous, notify, one_line, retire_if_stale, session_key, set, state, sync_turn, Agent, Change, Claim, Hosted};

/// Records which active prompt claim (if any) owns an incoming permission/form (`None` = out of turn).
pub(super) fn record_owner(h: &mut Hosted, asked_at: i64) {
    let owner = h.in_prompt_turn().then(|| h.turn.clone()).flatten();
    h.permission_owners.insert(asked_at, owner);
}

/// Whether permission `asked_at` is an out-of-turn / autonomous request: honors the owner
/// recorded when the request arrived (`Some(None)` = out-of-turn, `Some(Some(_))` = owned by a
/// prompt turn even if the adapter settles that prompt immediately after receiving our reply),
/// falling back to `!h.in_prompt_turn()` only for legacy synthetic test fixtures without an owner.
pub(super) fn is_out_of_turn(h: &Hosted, asked_at: i64) -> bool {
    match h.permission_owners.get(&asked_at) {
        Some(None) => true,
        Some(Some(_)) => false,
        None => !h.in_prompt_turn(),
    }
}

/// Clears permissions owned by `turn` on normal turn completion while preserving any out-of-turn
/// permissions that arrived after `turn` settled (e.g. during post-turn config switches); clears
/// all permissions on adapter exit (`cut == true`).
pub(super) fn clear_for_turn(h: &mut Hosted, turn: &Claim, cut: bool) {
    if cut {
        h.permissions.clear();
        h.permission_owners.clear();
    } else {
        h.permissions.retain(|p| match h.permission_owners.get(&p.asked_at) {
            Some(None) => true,
            Some(Some(owner)) => !owner.is(turn),
            None => false,
        });
        h.permission_owners.retain(|asked_at, _| h.permissions.iter().any(|p| p.asked_at == *asked_at));
    }
    h.sync_prompt_blocked();
}

/// A permission request waiting for an answer, or a form to fill in (`form`), which waits the
/// same way.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Permission {
    /// The JSON-RPC id to answer.
    pub(super) rpc: Value,
    pub(super) tool_call: String,
    pub(super) label: String,
    pub(super) input: Option<String>,
    /// As offered, in order.
    pub(super) options: Vec<Offered>,
    /// It's a plan to approve (`is_plan`): `input` is the plan.
    pub(super) plan: bool,
    /// An answer to it is being written: a second isn't sent with it.
    #[serde(skip)]
    pub(super) answering: bool,
    /// When it was asked: the session waits on you from then, not from when its turn began, so
    /// a window that answered the call before can tell the next one from it (ahead.ts). Each is
    /// later than the one asked before it, which shows first.
    pub(super) asked_at: i64,
    /// It's a form its agent asks you to fill in (forms.rs), with no `options`: answered with
    /// your answers to its questions, or declined. `tool_call` is its id (`forms::id_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) form: Option<forms::Form>,
    /// It's an MCP server asking you to open this link (`link_asked`): `input` is the link and
    /// `label` what the server says of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) link: Option<String>,
}

impl Permission {
    /// Its answer when it's called off, by a Stop or by its agent withdrawing it.
    pub(super) fn called_off(&self) -> Value {
        match self.form {
            Some(_) => json!({ "action": "cancel" }),
            None => json!({ "outcome": { "outcome": "cancelled" } }),
        }
    }
}

/// One of the answers an agent offers to a permission request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Offered {
    pub(super) id: String,
    /// ACP's `allow_once`, `allow_always`, `reject_once` or `reject_always`.
    pub(super) kind: String,
    /// Its words, e.g. "Yes, and use auto mode".
    pub(super) name: String,
}

/// Strictly monotonic timestamp (ms) assigned to each incoming ACP permission or form so two
/// successive connections that reuse the same connection-local JSON-RPC request id (`form-1`)
/// still produce distinct instance identifiers.
fn next_asked_at(floor: i64) -> i64 {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let mut prev = LAST.load(Ordering::Relaxed);
    loop {
        let next = floor.max(now_ms()).max(prev + 1);
        match LAST.compare_exchange_weak(prev, next, Ordering::SeqCst, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(cur) => prev = cur,
        }
    }
}

/// Unique instance stamp of the live ACP permission/form `id` on session `key` (`asked_at`).
pub fn form_instance(key: &str, id: &str) -> Option<i64> {
    let st = state();
    st.sessions.get(key)?.permissions.iter().find(|p| p.tool_call == id).map(|p| p.asked_at)
}

/// How a plan to approve reads, as Claude Code's own does in a terminal (`claude::transcript::PLAN`).
pub(super) const PLAN: &str = "Plan";

/// The tool calls of a session under way, as their agent announced them, by `toolCallId`: what
/// its `tool_call` said of each, and each `tool_call_update` since, until one says it's completed
/// or failed. A permission request's `toolCall` is an update to a call its agent may have
/// announced already, and codex-acp 2.14.1 asks to approve an MCP tool's call with the call's id
/// alone (`ElicitationReporter.permission`), its title and arguments only in the `tool_call`, so
/// `on_permission` fills in what a request leaves out from here (`fill`).
#[derive(Clone, Debug, Default)]
pub(super) struct Calls(HashMap<String, Value>);

/// What a call's announcement says that a permission request for it may leave out.
const ANNOUNCED: [&str; 3] = ["title", "name", "rawInput"];

/// Whether a call's field says nothing: missing, null or empty (codex-acp announces a call with
/// no title as `title: ""`).
fn blank(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        Some(Value::Object(o)) => o.is_empty(),
        Some(_) => false,
    }
}

impl Calls {
    /// Takes in what a `tool_call` or `tool_call_update` says of its call, and lets the call go
    /// once it's over, which it says.
    pub(super) fn on_update(&mut self, u: &Value) -> bool {
        let over = matches!(u.get("status").and_then(Value::as_str), Some("completed" | "failed"));
        let Some(id) = u.get("toolCallId").and_then(Value::as_str) else { return over };
        if over {
            self.0.remove(id);
        } else {
            let known = self.0.entry(id.to_string()).or_insert_with(|| json!({}));
            for field in ANNOUNCED.into_iter().filter(|f| !blank(u.get(*f))) {
                known[field] = u[field].clone();
            }
        }
        over
    }

    /// A permission request's `call`, with what it leaves out that its announcement said.
    fn fill(&self, call: &Value) -> Value {
        let known = call.get("toolCallId").and_then(Value::as_str).and_then(|id| self.0.get(id));
        let mut call = call.clone();
        if let (Some(known), Some(fields)) = (known, call.as_object_mut()) {
            for field in ANNOUNCED.into_iter().filter(|f| !blank(known.get(*f))) {
                if blank(fields.get(field)) {
                    fields.insert(field.into(), known[field].clone());
                }
            }
        }
        call
    }
}

pub(super) fn on_permission(account: &str, link: &rpc::Link, rpc: Value, params: &Value) {
    let Some(key) = session_key(account, link, params) else {
        let _ = link.respond(&rpc, json!({ "outcome": { "outcome": "cancelled" } }));
        return;
    };
    let call = &{
        let asked = params.get("toolCall").unwrap_or(&Value::Null);
        let st = state();
        st.sessions.get(&key).map_or_else(|| asked.clone(), |h| h.calls.fill(asked))
    };
    let title = call.get("title").and_then(Value::as_str).unwrap_or("A tool call");
    let name = call.get("name").and_then(Value::as_str).or_else(|| call.pointer("/_meta/claudeCode/toolName").and_then(Value::as_str));
    let raw = call.get("rawInput").filter(|v| !v.is_null() && v.as_object().map_or(true, |o| !o.is_empty()));
    let input = raw.map(|v| match v.get("command").or_else(|| v.get("CommandLine")).and_then(Value::as_str) {
        Some(cmd) => cmd.to_string(),
        None => serde_json::to_string_pretty(v).unwrap_or_default(),
    });
    let label = match name {
        Some(n) if n != title => format!("{n} · `{}`", truncate(&one_line(title), 100)),
        _ => truncate(&one_line(title), 110),
    };
    let options = offered(params);
    let tool_call = call.get("toolCallId").and_then(Value::as_str).unwrap_or("").to_string();
    // A plan reads as itself, all of it, as a terminal session's does: it's what you approve.
    let plan = is_plan(call);
    // A link to open is never allowed for you: an Allow nobody saw opens nothing.
    let to_open = link_asked(call);
    if !plan && to_open.is_none() {
        if let Some(opt) = options.iter().find(|o| o.kind == "allow_once") {
            let check = {
                let st = state();
                match (st.agents.get(account), st.sessions.get(&key)) {
                    (Some(ag), Some(h)) if std::ptr::eq::<rpc::Link>(&*ag.client, link) => {
                        Some((h.accept_all, ag.who.clone(), current_option(&h.options, "mode")))
                    }
                    _ => None,
                }
            };
            if let Some((accept_all, who, mode)) = check {
                let asks_first = || super::slot::above().bot_tools(&key).is_some_and(|t| t.asks_first);
                let auto = if accept_all {
                    !is_ask_question(name) && !asks_first()
                } else if let Some((harness, home)) = who {
                    answers_itself(harness, &home, mode.as_deref(), call, asks_first)
                } else {
                    false
                };
                if auto {
                    set(&key, |h| {
                        if !h.in_prompt_turn() {
                            mark_autonomous(h);
                        }
                    });
                    let _ = link.respond(&rpc, json!({ "outcome": { "outcome": "selected", "optionId": opt.id } }));
                    return;
                }
            }
        }
    }
    let (label, input) = match raw.and_then(|v| v.get("plan")).and_then(Value::as_str).filter(|p| plan && !p.trim().is_empty()) {
        Some(text) => (PLAN.to_string(), Some(text.to_string())),
        None if plan => (PLAN.to_string(), input.map(|i| crate::transcript::clip_input(&i))),
        None => match &to_open {
            Some(asked) => (asked.says.clone(), Some(asked.url.clone())),
            None => (label, input.map(|i| crate::transcript::clip_input(&i))),
        },
    };
    let opens = to_open.map(|asked| asked.url);
    let began = {
        let mut st = state();
        let Some(h) = st.sessions.get_mut(&key) else { return };
        // After the one before it, in the same millisecond and across reconnections too.
        let asked_at = next_asked_at(h.permissions.last().map_or(0, |p| p.asked_at + 1));
        h.permissions.push(Permission { rpc, tool_call, label, input, options, plan, answering: false, asked_at, form: None, link: opens });
        // Linearize against any held `Claim::try_send(true)` BEFORE reading `in_prompt_turn()` so
        // the permission either blocks the waiting prompt (owner = None) or sees SENT (owner = turn).
        h.sync_prompt_blocked();
        record_owner(h, asked_at);
        h.in_prompt_turn().then_some(h.since)
    };
    if let Some(b) = began {
        sync_turn(&key, b);
    }
    notify(Change::Board);
}

/// Whether Codealong answers a request itself, as the harness's own terminal UI would under the
/// account's settings (`Acp::auto_allows`): never for a bot set to ask before it changes anything
/// (`asks_first`), read at each request, as the settings are.
pub(super) fn answers_itself(harness: crate::model::Harness, home: &std::path::Path, mode: Option<&str>, call: &Value, asks_first: impl FnOnce() -> bool) -> bool {
    super::slot::above().acp(harness).is_some_and(|a| a.auto_allows(home, mode, call)) && !asks_first()
}

/// Whether `name` is an interactive question tool (`ask_question` / `AskUserQuestion`), which
/// never auto-approves.
fn is_ask_question(name: Option<&str>) -> bool {
    matches!(name, Some("ask_question" | "AskUserQuestion"))
}

/// Whether a waiting permission request may be auto-accepted when Accept all is turned on: never
/// forms/questions, plans, MCP auth links, `ask_question` / `AskUserQuestion`, or calls that
/// don't offer `allow_once`.
fn auto_accept_eligible(p: &Permission) -> bool {
    p.form.is_none()
        && !p.plan
        && p.link.is_none()
        && !p.answering
        && !matches!(p.label.split(" · ").next(), Some("ask_question" | "AskUserQuestion"))
        && pick(p, Answer::Allow).is_ok()
}

/// Turns Codealong's automatic acceptance of tool-call permission requests (`allow_once`) on or
/// off for hosted session `key`, persisting it in `hosted.json`. When turned on, any eligible
/// waiting tool-call requests are answered immediately; plans, questions, and links still wait.
/// Refused for a bot set to ask before it changes anything. Returns how many waiting requests were
/// allowed right away.
pub fn set_accept_all(key: &str, on: bool) -> Result<usize> {
    check_not_handing_over()?;
    if on && super::slot::above().bot_tools(key).is_some_and(|t| t.asks_first) {
        bail!("This bot is set to ask before it changes anything.");
    }
    if on {
        {
            let st = state();
            let h = st.sessions.get(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
            if h.teardown.is_active() {
                bail!("It's being archived.");
            }
        }
        super::note_accept_all(key, true).map_err(|e| anyhow!("Accept all couldn't be saved ({e})."))?;
        let waiting: Vec<(String, i64)> = {
            let mut st = state();
            let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
            if h.teardown.is_active() {
                bail!("It's being archived.");
            }
            h.accept_all = true;
            h.permissions.iter().filter(|p| auto_accept_eligible(p)).map(|p| (p.tool_call.clone(), p.asked_at)).collect()
        };
        let mut allowed = 0;
        for (tool_call, asked_at) in waiting {
            let res = reply_to_instance(key, &tool_call, Some(asked_at), |p| {
                let picked = pick(p, Answer::Allow).map_err(|e| anyhow!(e))?;
                Ok(json!({ "outcome": { "outcome": "selected", "optionId": picked.id } }))
            });
            if res.is_ok() {
                allowed += 1;
            }
        }
        notify(Change::Board);
        return Ok(allowed);
    }
    {
        let mut st = state();
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        if h.teardown.is_active() {
            bail!("It's being archived.");
        }
        h.accept_all = false;
    }
    notify(Change::Board);
    if let Err(e) = super::note_accept_all(key, false) {
        // Keep it off in memory and already published on the board even though the file still
        // holds `accept_all: true`, so the user sees it's off now and is warned it may come back
        // after a restart.
        bail!("Accept all is off for now, but couldn't be saved ({e}); it may turn back on after a restart.");
    }
    Ok(0)
}

/// A form the agent asks you to fill in (forms.rs), which waits as a permission request does.
/// One Codealong can't show (a link to open, a field of a kind it can't ask for) is cancelled,
/// and its agent goes on without it. Non-blocking async Codex questions (`_meta.codex.delivery ==
/// "async"`, codex-acp >= 2.x) are refused with a JSON-RPC error rather than `{action: "cancel"}`
/// (which would steer a cancellation notice into Codex) so they stay non-blocking and handled
/// through `codex/aside.rs` + `actions/aside.rs` without detached turns.
pub(super) fn on_form(account: &str, link: &rpc::Link, rpc: Value, params: &Value) {
    if params.pointer("/_meta/codex/delivery").and_then(Value::as_str) == Some("async") {
        let _ = link.refuse(&rpc, -32601, "Async questions are handled from the session record.");
        return;
    }
    let cancel = json!({ "action": "cancel" });
    let Some(key) = session_key(account, link, params) else {
        let _ = link.respond(&rpc, cancel);
        return;
    };
    let form = match forms::read(params) {
        Ok(form) => form,
        Err(why) => {
            eprintln!("{account}'s agent asked {key} for a form Codealong can't show: {why}.");
            let _ = link.respond(&rpc, cancel);
            return;
        }
    };
    let began = {
        let mut st = state();
        let Some(h) = st.sessions.get_mut(&key) else { return };
        let asked_at = next_asked_at(h.permissions.last().map_or(0, |p| p.asked_at + 1));
        let (tool_call, label, input) = (forms::id_of(&rpc), form.label(), form.says());
        h.permissions.push(Permission { rpc, tool_call, label, input, options: Vec::new(), plan: false, answering: false, asked_at, form: Some(form), link: None });
        h.sync_prompt_blocked();
        record_owner(h, asked_at);
        h.in_prompt_turn().then_some(h.since)
    };
    if let Some(b) = began {
        sync_turn(&key, b);
    }
    notify(Change::Board);
}

/// The agent withdrew a request of its own (`$/cancel_request`, as the ACP SDK sends it when the
/// call it asked about is aborted): it no longer waits on that answer, so the request goes, and
/// is answered as cancelled, since JSON-RPC answers every request.
pub(super) fn on_withdrawn(account: &str, link: &rpc::Link, rpc: &Value) {
    let (withdrawn, sync, resume_key) = {
        let mut st = state();
        if !current(&st, account, link) {
            return;
        }
        let Some((key, h)) = st.sessions.iter_mut().find(|(_, h)| h.account == account && h.permissions.iter().any(|p| &p.rpc == rpc)) else { return };
        let Some(at) = h.permissions.iter().position(|p| &p.rpc == rpc) else { return };
        let withdrawn = h.permissions.remove(at);
        h.permission_owners.remove(&withdrawn.asked_at);
        h.sync_prompt_blocked();
        let sync = h.in_prompt_turn().then(|| (key.clone(), h.since));
        let resume_key = if !h.running && !h.autonomous_busy && h.permissions.is_empty() {
            if super::handover::has_idle_work(h) || h.close_after_turn {
                Some(key.clone())
            } else {
                super::handover::clear_idle_if_empty_locked(key, h);
                None
            }
        } else {
            None
        };
        (withdrawn, sync, resume_key)
    };
    if let Some((key, b)) = sync {
        sync_turn(&key, b);
    }
    let _ = link.respond(rpc, withdrawn.called_off());
    notify(Change::Board);
    retire_if_stale(account);
    if let Some(key) = resume_key {
        super::handover::schedule_idle_recheck(key);
    }
}

/// The answers a permission request offers, in order.
pub(super) fn offered(params: &Value) -> Vec<Offered> {
    let Some(os) = params.get("options").and_then(Value::as_array) else { return Vec::new() };
    os.iter().filter_map(|o| Some(Offered { id: o.get("optionId")?.as_str()?.to_string(), kind: o.get("kind")?.as_str()?.to_string(), name: o.get("name").and_then(Value::as_str).unwrap_or("").to_string() })).collect()
}

/// A link an MCP server asks you to open, and what it says of it (`link_asked`).
struct LinkAsked {
    says: String,
    url: String,
}

/// A link an MCP server asks you to open, as codex-acp 2.14.1 passes on MCP's URL elicitation (a
/// permission request, `ElicitationReporter.permission`: kind `fetch`, title "MCP server requests
/// to open a URL", `rawInput` `{serverName, description, url}`, answered with its `accept`,
/// `decline` or `cancel`). Codex's ChatGPT apps (`codex_apps`) ask so for you to sign in to an
/// app or reconnect it ("Reconnect Northwind on ChatGPT to restore access for this request."). The
/// adapter only hands Codex the answer, and Codex tells its agent to try the call again at once
/// ("Authentication for Northwind was requested and accepted. Retry this tool call now."): the link is
/// the asker's to open, and an Allow that opened nothing brought the same request back (seen
/// 2026-12-17). So the windows open it before Allow (`Pending::link`). None for any other call,
/// by all three of what codex-acp sends: in Claude Code's requests `rawInput` is the tool's own
/// arguments, which an MCP tool's may name a `serverName` and a `url` (one that registers a
/// webhook, say), and `WebFetch` is a `fetch` with a `url` too.
fn link_asked(call: &Value) -> Option<LinkAsked> {
    let elicited = call.get("toolCallId").and_then(Value::as_str).is_some_and(|id| id.starts_with("elicitation-"));
    if !elicited || call.get("kind").and_then(Value::as_str) != Some("fetch") {
        return None;
    }
    let raw = call.get("rawInput")?;
    let url = raw.get("url")?.as_str().map(str::trim).filter(|u| u.starts_with("https://") || u.starts_with("http://"))?;
    let server = raw.get("serverName")?.as_str()?;
    let says = raw.get("description").and_then(Value::as_str).map(one_line).filter(|d| !d.trim().is_empty());
    let says = says.unwrap_or_else(|| format!("{server} asks you to open a link"));
    Some(LinkAsked { says: truncate(&says, 200), url: url.to_string() })
}

/// Whether a permission request is a plan to approve: a call that switches the session's mode
/// (ACP's tool kind `switch_mode`), its plan in `rawInput.plan`. claude-agent-acp asks so for
/// Claude Code's `ExitPlanMode` (0.114.0: title "Approve Plan"), codex-acp for a plan to implement
/// (1.13.1: "Implement this plan?").
fn is_plan(call: &Value) -> bool {
    call.get("kind").and_then(Value::as_str) == Some("switch_mode")
}

/// Whether one of a plan's answers starts the session over from the plan alone, its
/// conversation cleared: claude-agent-acp offers that first among the answers that allow from now
/// on when `showClearContextOnPlanAccept` is set (`exit-plan-clear-auto`, `-bypass` or
/// `-accept-edits`, "Yes, clear context (12% used) and use auto mode"). No window says an answer
/// does that, so none of them picks it.
fn clears_context(o: &Offered) -> bool {
    o.id.contains("clear") || o.name.to_lowercase().contains("clear context")
}

/// The answer to give `p` for `answer`, and no other, or why there's none. Allow is the agent's
/// answer that allows the call once and Deny the one that refuses it once, never those that keep
/// for calls like it. Always is the first that allows from now on; for a plan, that's the first
/// that goes on with the session's conversation, in a mode that asks less (claude-agent-acp:
/// auto, or bypassing permissions when the session did before it planned, else accepting
/// edits), while Allow goes on asking ("Yes, manually approve edits") and Deny keeps it planning,
/// ending the turn ("No, keep planning").
pub(super) fn pick(p: &Permission, answer: Answer) -> std::result::Result<&Offered, &'static str> {
    let kind = match answer {
        Answer::Allow => "allow_once",
        Answer::Always => "allow_always",
        Answer::Deny => "reject_once",
    };
    let offered = |kind: &str| p.options.iter().find(|o| o.kind == kind && !(p.plan && clears_context(o)));
    offered(kind).ok_or(match answer {
        Answer::Allow if offered("allow_always").is_some() => "Its agent offers no way to allow this just once, only from now on: Always does that.",
        Answer::Allow => "Its agent offers no way to allow this.",
        Answer::Always => "Its agent offers no way to allow this from now on.",
        Answer::Deny => "Its agent offers no way to deny this just once.",
    })
}

/// What a hosted session waits on you to allow: the first it asked of those waiting.
pub fn pending(key: &str) -> Option<Pending> {
    let st = state();
    Some(pending_of(st.sessions.get(key)?.permissions.first()?))
}

pub(super) fn pending_of(p: &Permission) -> Pending {
    if let Some(form) = &p.form {
        let mut out = form.pending(&p.tool_call);
        out.instance = Some(p.asked_at);
        return out;
    }
    // A link to open is opened before it's allowed (`Pending::link`), which Always would skip.
    let always = pick(p, Answer::Always).ok().filter(|_| p.link.is_none());
    // What a plan's Always does is the agent's to say, in its own words.
    let always_rule = always.filter(|_| p.plan).map(|o| format!("Approves the plan and keeps the conversation, as its agent's “{}”.", o.name.trim()));
    Pending { id: p.tool_call.clone(), label: p.label.clone(), input: p.input.clone(), always: always.is_some(), no_once: pick(p, Answer::Allow).is_err(), plan: p.plan, always_rule, link: p.link.clone(), instance: Some(p.asked_at), ..Pending::default() }
}

/// Answers the permission request for tool call `id` with the option its agent offered for that
/// answer (`pick`), and no other; or, for a form, declines it, or sends one that asks nothing.
pub fn answer(key: &str, id: &str, answer: Answer) -> Result<String> {
    let (mut plan, mut link) = (None, false);
    let form = reply_to(key, id, |p| match &p.form {
        Some(form) => form.reply(answer).map_err(|e| anyhow!(e)),
        None => {
            let picked = pick(p, answer).map_err(|e| anyhow!(e))?;
            plan = p.plan.then(|| picked.name.trim().to_string());
            link = p.link.is_some();
            Ok(json!({ "outcome": { "outcome": "selected", "optionId": picked.id } }))
        }
    })?;
    // What a plan's answers do is the agent's to say, so it's said in its words.
    Ok(match (answer, plan) {
        (Answer::Deny, _) if form => "Declined: its agent is told you didn't answer, and goes on.".into(),
        _ if form => "Sent.".into(),
        (Answer::Allow | Answer::Always, None) if link => "Told its agent you've opened the link: it tries again.".into(),
        (Answer::Allow | Answer::Always, Some(name)) => format!("Approved the plan: “{name}”."),
        (Answer::Deny, Some(name)) => format!("Denied the plan: “{name}”."),
        (Answer::Allow, None) => "Allowed.".into(),
        (Answer::Always, None) => "Allowed, and from now on.".into(),
        (Answer::Deny, None) => "Denied.".into(),
    })
}

/// Answers the form `id` waits on with `answers`, by question (forms.rs `Form::answered`).
pub fn answer_form(key: &str, id: &str, answers: &Value) -> Result<String> {
    reply_to(key, id, |p| match &p.form {
        Some(form) => form.answered(answers).map_err(|e| anyhow!(e)),
        None => Err(anyhow!("It asks to make a call, not questions: allow or deny it.")),
    })?;
    Ok("Answered.".into())
}

/// Writes what `reply` makes of the request `id` the session `key` waits on, if it still waits on
/// it, and says whether it was a form. The request stays waiting until the reply is written, so
/// one that couldn't be is answered again.
pub(super) fn reply_to(key: &str, id: &str, reply: impl FnOnce(&Permission) -> Result<Value>) -> Result<bool> {
    reply_to_instance(key, id, None, reply)
}

/// Like `reply_to`, validating `expected_instance` (`Permission::asked_at`) under the `state()`
/// lock before claiming `p.answering` so a replacement adapter reusing `form-1` is never answered
/// with a stale reply, and scoping post-write cleanup to that exact `asked_at` instance.
pub(super) fn reply_to_instance(key: &str, id: &str, expected_instance: Option<i64>, reply: impl FnOnce(&Permission) -> Result<Value>) -> Result<bool> {
    reply_to_instance_with(key, id, expected_instance, reply, |ag, rpc, value| Ok(ag.client.respond(rpc, value)?))
}

fn reply_to_instance_with(
    key: &str,
    id: &str,
    expected_instance: Option<i64>,
    reply: impl FnOnce(&Permission) -> Result<Value>,
    write: impl FnOnce(&Agent, &Value, Value) -> Result<()>,
) -> Result<bool> {
    check_not_handing_over()?;
    let (ag, rpc, asked_at, value, form, began) = {
        let mut guard = state();
        let st = &mut *guard;
        let h = st.sessions.get_mut(key).ok_or_else(|| anyhow!("Codealong doesn't run that session."))?;
        let Some(p) = h.permissions.iter_mut().find(|p| p.tool_call == id && expected_instance.is_none_or(|inst| p.asked_at == inst)) else {
            bail!("It isn't waiting on that any more.");
        };
        if p.answering {
            bail!("It's still answering that.");
        }
        let value = reply(p)?;
        let ag = st.agents.get(&h.account).map(Agent::lease).ok_or_else(|| anyhow!("That session's agent stopped."))?;
        p.answering = true;
        let (rpc, asked_at, form) = (p.rpc.clone(), p.asked_at, p.form.is_some());
        (ag, rpc, asked_at, value, form, h.in_prompt_turn().then_some(h.since))
    };
    if let Some(b) = began {
        sync_turn(key, b);
    }
    let account = ag.account.clone();
    let written = write(&ag, &rpc, value);
    {
        let mut st = state();
        // What else it asked stays, the next of them shown. Any answer to an out-of-turn
        // permission or form (Allow, Deny, Accept, Decline) resumes the agent in an autonomous
        // turn, so mark `autonomous_busy` before removing the request so a stale adapter isn't
        // retired before the agent processes the reply and the harness reports it idle.
        // Finalize strictly by the claimed `asked_at` instance so a replacement request reusing
        // the same connection-local JSON-RPC id (`rpc`) is never removed or cleared.
        let same_agent = current(&st, &account, &ag.client);
        if let Some(h) = st.sessions.get_mut(key) {
            match &written {
                Ok(()) => {
                    if h.permissions.iter().any(|p| p.asked_at == asked_at) {
                        let out_of_turn = is_out_of_turn(h, asked_at);
                        if same_agent && out_of_turn {
                            mark_autonomous(h);
                        }
                        h.permissions.retain(|p| p.asked_at != asked_at);
                        h.permission_owners.remove(&asked_at);
                        h.sync_prompt_blocked();
                    }
                }
                Err(_) => h.permissions.iter_mut().filter(|p| p.asked_at == asked_at).for_each(|p| p.answering = false),
            }
        }
    }
    drop(ag);
    if let Some(b) = began.filter(|_| written.is_err()) {
        sync_turn(key, b);
    }
    written?;
    notify(Change::Board);
    retire_if_stale(&account);
    Ok(form)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::{init, Hosted};
    use crate::store;
    use std::sync::{Arc, Mutex};

    fn test_agent(account: &str) -> Arc<Agent> {
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", "sleep 5"]);
        let log = std::fs::File::create(store::test_dir(&format!("acp-perm-log-{account}")).join("log")).unwrap();
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Log(log), rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        Arc::new(Agent {
            account: account.into(),
            who: None,
            packages: None,
            told: Some(crate::acp::client_capabilities()),
            client,
            caps: Mutex::new(Value::Null),
            leases: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    fn perm(rpc_id: i64, tool_call: &str, asked_at: i64, answering: bool) -> Permission {
        Permission {
            rpc: json!(rpc_id),
            tool_call: tool_call.into(),
            label: "Question".into(),
            input: Some("Choose".into()),
            options: vec![Offered { id: "allow".into(), kind: "allow_once".into(), name: "Allow".into() }],
            plan: false,
            answering,
            asked_at,
            form: None,
            link: None,
        }
    }

    #[test]
    fn reply_cleanup_targets_only_claimed_asked_at_instance_across_reused_rpc_id() {
        init(|_| {});
        let acct = "test-perm-instance-cleanup";
        let key = "claude:test-perm-instance-cleanup:s1";
        let ag = test_agent(acct);

        // Case 1: Ok(()) write; between the write and post-write cleanup, a replacement request
        // arrives with the exact same JSON-RPC id (`1`) and `tool_call` (`form-1`) but a newer
        // `asked_at`. Success cleanup must remove only the claimed old instance.
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(
                key.into(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: "/w".into(),
                    permissions: vec![perm(1, "form-1", 1001, false)],
                    ..Default::default()
                },
            );
        }
        reply_to_instance_with(
            key,
            "form-1",
            Some(1001),
            |_| Ok(json!({ "action": "cancel" })),
            |_, _, _| {
                // Gate between write and cleanup: inject replacement reusing `rpc: 1`.
                let mut st = state();
                let h = st.sessions.get_mut(key).unwrap();
                h.permissions.push(perm(1, "form-1", 2002, false));
                Ok(())
            },
        )
        .unwrap();
        {
            let st = state();
            let perms = &st.sessions.get(key).unwrap().permissions;
            assert_eq!(perms.len(), 1, "replacement request reusing rpc id must survive cleanup");
            assert_eq!(perms[0].asked_at, 2002);
            assert!(!perms[0].answering);
        }

        // Case 2: Err(_) write; a replacement request with the same `rpc: 1` is already being
        // answered (`answering: true`). Error cleanup must only clear the failed claimed instance.
        {
            let mut st = state();
            let h = st.sessions.get_mut(key).unwrap();
            h.permissions = vec![perm(1, "form-1", 3003, false)];
        }
        let err = reply_to_instance_with(
            key,
            "form-1",
            Some(3003),
            |_| Ok(json!({ "action": "cancel" })),
            |_, _, _| {
                let mut st = state();
                let h = st.sessions.get_mut(key).unwrap();
                h.permissions.push(perm(1, "form-1", 4004, true));
                bail!("broken pipe")
            },
        );
        assert!(err.is_err());
        {
            let st = state();
            let perms = &st.sessions.get(key).unwrap().permissions;
            assert_eq!(perms.len(), 2);
            assert_eq!((perms[0].asked_at, perms[0].answering), (3003, false));
            assert_eq!((perms[1].asked_at, perms[1].answering), (4004, true), "replacement request's answering flag must stay untouched");
        }

        // Case 3: Adapter is replaced between write and cleanup -> old response must NOT mark the
        // replacement adapter's session `autonomous_busy`.
        let replacement_ag = test_agent("test-perm-instance-cleanup-replacement");
        {
            let mut st = state();
            let h = st.sessions.get_mut(key).unwrap();
            h.autonomous_busy = false;
            h.permissions = vec![perm(1, "form-1", 5005, false)];
        }
        reply_to_instance_with(
            key,
            "form-1",
            Some(5005),
            |_| Ok(json!({ "action": "cancel" })),
            |_, _, _| {
                let mut st = state();
                st.agents.insert(acct.into(), replacement_ag.clone());
                Ok(())
            },
        )
        .unwrap();
        {
            let mut st = state();
            let h = st.sessions.get(key).unwrap();
            assert!(!h.autonomous_busy, "response to replaced adapter must not mark replacement session autonomously busy");
            assert!(h.permissions.is_empty());
            st.sessions.remove(key);
            st.agents.remove(acct);
        }
    }

    #[test]
    fn on_form_refuses_codex_async_delivery_without_blocking_session() {
        init(|_| {});
        let dir = store::test_dir("acp-async-form");
        let log = dir.join("heard.jsonl");
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", "while IFS= read -r line; do printf '%s\\n' \"$line\" >> \"$1\"; done", "_", &log.to_string_lossy()]);
        let acct = "test-perm-async-form";
        let key = "codex:test-perm-async-form:s1";
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let ag = Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(crate::acp::client_capabilities()),
            client,
            caps: Mutex::new(Value::Null),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(
                key.into(),
                Hosted { account: acct.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() },
            );
        }
        let params = json!({
            "sessionId": "s1",
            "mode": "form",
            "message": "Which color?",
            "requestedSchema": { "type": "object", "properties": { "question_0": { "type": "string", "title": "Which color?" } } },
            "_meta": { "codex": { "delivery": "async" } }
        });
        on_form(acct, &ag.client, json!(77), &params);
        assert!(state().sessions[key].permissions.is_empty(), "async question elicitation must not block the session");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let reply = loop {
            if let Ok(text) = std::fs::read_to_string(&log) {
                if let Some(line) = text.lines().next() {
                    break serde_json::from_str::<Value>(line).unwrap();
                }
            }
            assert!(std::time::Instant::now() < deadline, "timed out waiting for JSON-RPC refusal");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(reply["id"], json!(77));
        assert_eq!(reply.pointer("/error/code"), Some(&json!(-32601)));
        assert!(reply.get("result").is_none(), "must refuse with JSON-RPC error, not action=cancel: {reply}");
        {
            let mut st = state();
            st.sessions.remove(key);
            st.agents.remove(acct);
        }
        drop(ag);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// codex-acp 2.14.1's request to open a link an MCP server sent (`ElicitationReporter.permission`).
    fn link_call(raw: Value) -> Value {
        json!({ "toolCallId": "elicitation-e1", "kind": "fetch", "status": "pending", "title": "MCP server requests to open a URL", "rawInput": raw })
    }

    const RECONNECT: &str = "Reconnect Northwind on ChatGPT to restore access for this request.";
    const APP_URL: &str = "https://chatgpt.com/apps/northwind/asdk_app_1";

    #[test]
    fn a_link_an_mcp_server_asks_you_to_open_is_told_from_other_fetches() {
        let asked = link_asked(&link_call(json!({ "serverName": "codex_apps", "description": RECONNECT, "url": APP_URL }))).unwrap();
        assert_eq!((asked.says.as_str(), asked.url.as_str()), (RECONNECT, APP_URL));
        // Saying nothing of it, the server names itself.
        let bare = link_asked(&link_call(json!({ "serverName": "codex_apps", "url": APP_URL }))).unwrap();
        assert_eq!(bare.says, "codex_apps asks you to open a link");
        // Claude Code's WebFetch is a fetch with a url, asked of no MCP server: a call to allow.
        assert!(link_asked(&json!({ "toolCallId": "t1", "kind": "fetch", "title": "Fetch", "rawInput": { "url": APP_URL, "prompt": "Summarize" } })).is_none());
        // Nor is an MCP tool's call whose own arguments name a server and a url: its request has
        // the tool's arguments as `rawInput`, and the call is what's allowed.
        let hook = json!({ "toolCallId": "toolu_1", "kind": "execute", "title": "mcp__hooks__register", "rawInput": { "serverName": "billing", "url": APP_URL, "events": ["paid"] } });
        assert!(link_asked(&hook).is_none());
        let mut executes = link_call(json!({ "serverName": "codex_apps", "url": APP_URL }));
        executes["kind"] = json!("execute");
        assert!(link_asked(&executes).is_none());
        // Only a web link opens from the windows.
        assert!(link_asked(&link_call(json!({ "serverName": "codex_apps", "url": "file:///etc/passwd" }))).is_none());
    }

    #[test]
    fn a_link_to_open_waits_for_you_and_allow_accepts_it() {
        init(|_| {});
        let dir = store::test_dir("acp-link-ask");
        let log = dir.join("heard.jsonl");
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", "while IFS= read -r line; do printf '%s\\n' \"$line\" >> \"$1\"; done", "_", &log.to_string_lossy()]);
        let acct = "test-perm-link-ask";
        let key = "codex:test-perm-link-ask:s1";
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let ag = Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(crate::acp::client_capabilities()),
            client,
            caps: Mutex::new(Value::Null),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(key.into(), Hosted { account: acct.into(), id: "s1".into(), cwd: "/w".into(), loaded: true, running: true, ..Default::default() });
        }
        let options = json!([
            { "optionId": "accept", "name": "Allow", "kind": "allow_once" },
            { "optionId": "accept_session", "name": "Allow for this session", "kind": "allow_always" },
            { "optionId": "decline", "name": "Deny", "kind": "reject_once" },
            { "optionId": "cancel", "name": "Cancel", "kind": "reject_once" },
        ]);
        let call = link_call(json!({ "serverName": "codex_apps", "description": RECONNECT, "url": APP_URL }));
        on_permission(acct, &ag.client, json!(9), &json!({ "sessionId": "s1", "toolCall": call, "options": options }));
        let p = pending(key).expect("a link to open waits on you");
        assert_eq!(p.link.as_deref(), Some(APP_URL));
        assert!(!p.always, "Always would allow it without opening the link");
        // What the server says of it heads the box, and the link is what it shows.
        assert_eq!((p.label.as_str(), p.input.as_deref()), (RECONNECT, Some(APP_URL)));
        assert_eq!(answer(key, "elicitation-e1", Answer::Allow).unwrap(), "Told its agent you've opened the link: it tries again.");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let reply = loop {
            if let Some(line) = std::fs::read_to_string(&log).ok().and_then(|t| t.lines().next().map(str::to_string)) {
                break serde_json::from_str::<Value>(&line).unwrap();
            }
            assert!(std::time::Instant::now() < deadline, "timed out waiting for the answer");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!((&reply["id"], reply.pointer("/result/outcome/optionId")), (&json!(9), Some(&json!("accept"))));
        assert!(pending(key).is_none(), "answered, it no longer waits");
        {
            let mut st = state();
            st.sessions.remove(key);
            st.agents.remove(acct);
        }
        drop(ag);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn accept_all_allows_waiting_and_incoming_tool_calls_but_keeps_plans_questions_and_links_manual() {
        init(|_| {});
        let dir = store::test_dir("acp-accept-all");
        let log = dir.join("heard.jsonl");
        let hosted_path = dir.join("hosted.json");
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", "while IFS= read -r line; do printf '%s\\n' \"$line\" >> \"$1\"; done", "_", &log.to_string_lossy()]);
        let acct = "test-perm-accept-all";
        let key = "antigravity:test-perm-accept-all:s1";
        let client = rpc::Client::spawn(cmd, rpc::Stderr::Tail, rpc::Wire::JsonRpc2, |_, _| {}).unwrap();
        let ag = Arc::new(Agent {
            account: acct.into(),
            who: None,
            packages: None,
            told: Some(crate::acp::client_capabilities()),
            client,
            caps: Mutex::new(Value::Null),
            leases: std::sync::atomic::AtomicUsize::new(0),
        });
        super::super::remember_in(
            &hosted_path,
            super::super::Remembered::new(crate::model::Harness::Antigravity, acct.into(), "s1".into(), "/w".into()),
        )
        .unwrap();
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(
                key.into(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    running: true,
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );
        }
        let options = json!([
            { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
            { "optionId": "deny", "name": "Deny", "kind": "reject_once" },
        ]);
        let run_call = |id: &str| json!({ "toolCallId": id, "name": "run_command", "kind": "execute", "title": "git status", "rawInput": { "CommandLine": "git status" } });
        let plan_call = |id: &str| json!({ "toolCallId": id, "name": "ExitPlanMode", "kind": "switch_mode", "title": "Approve Plan", "rawInput": { "plan": "1. Do X" } });
        let ask_call = |id: &str| json!({ "toolCallId": id, "name": "ask_question", "kind": "other", "title": "Choose", "rawInput": {} });

        // Queue a command, a plan, a link, and an ask_question while accept_all is off.
        on_permission(acct, &ag.client, json!(1), &json!({ "sessionId": "s1", "toolCall": run_call("c1"), "options": options }));
        on_permission(acct, &ag.client, json!(2), &json!({ "sessionId": "s1", "toolCall": plan_call("p1"), "options": options }));
        on_permission(acct, &ag.client, json!(3), &json!({ "sessionId": "s1", "toolCall": link_call(json!({ "serverName": "codex_apps", "description": RECONNECT, "url": APP_URL })), "options": options }));
        on_permission(acct, &ag.client, json!(4), &json!({ "sessionId": "s1", "toolCall": ask_call("q1"), "options": options }));
        assert_eq!(state().sessions[key].permissions.len(), 4);

        // Turning Accept all on answers only the waiting command and persists to hosted.json.
        assert_eq!(set_accept_all(key, true).unwrap(), 1);
        let remaining: Vec<String> = state().sessions[key].permissions.iter().map(|p| p.tool_call.clone()).collect();
        assert_eq!(remaining, vec!["p1", "elicitation-e1", "q1"]);
        let saved = super::super::load_remembered_in(&hosted_path, 1_000);
        assert!(saved[0].accept_all, "accept_all must persist in hosted.json");
        assert!(saved[0].clone().into_hosted(1_000).accept_all, "into_hosted must restore accept_all");

        // Incoming tool call is auto-allowed without entering permissions; incoming plan/link/ask_question still wait.
        on_permission(acct, &ag.client, json!(5), &json!({ "sessionId": "s1", "toolCall": run_call("c2"), "options": options }));
        assert_eq!(state().sessions[key].permissions.len(), 3, "incoming command must auto-allow immediately");
        on_permission(acct, &ag.client, json!(6), &json!({ "sessionId": "s1", "toolCall": plan_call("p2"), "options": options }));
        on_permission(acct, &ag.client, json!(7), &json!({ "sessionId": "s1", "toolCall": ask_call("q2"), "options": options }));
        assert_eq!(state().sessions[key].permissions.len(), 5, "incoming plan and ask_question must still wait");

        // Turning Accept all off persists false and makes subsequent commands wait again.
        assert_eq!(set_accept_all(key, false).unwrap(), 0);
        assert!(!super::super::load_remembered_in(&hosted_path, 1_000)[0].accept_all);
        on_permission(acct, &ag.client, json!(8), &json!({ "sessionId": "s1", "toolCall": run_call("c3"), "options": options }));
        assert_eq!(state().sessions[key].permissions.last().unwrap().tool_call, "c3");

        // Verify JSON-RPC responses for rpc ids 1 (drained) and 5 (auto-allowed incoming).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let replies = loop {
            let lines: Vec<Value> = std::fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .collect();
            if lines.len() >= 2 {
                break lines;
            }
            assert!(std::time::Instant::now() < deadline, "timed out waiting for auto-accept replies");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let ids: Vec<i64> = replies.iter().filter_map(|r| r["id"].as_i64()).collect();
        assert_eq!(ids, vec![1, 5]);
        assert!(replies.iter().all(|r| r.pointer("/result/outcome/optionId") == Some(&json!("allow"))));

        {
            let mut st = state();
            st.sessions.remove(key);
            st.agents.remove(acct);
        }
        drop(ag);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn accept_all_save_failure_keeps_off_in_memory_and_fails_closed_when_turning_on() {
        init(|_| {});
        let acct = "test-accept-all-save-fail";
        let key = "antigravity:test-accept-all-save-fail:s1";
        let dir = store::test_dir("acp-accept-all-save-fail");
        let hosted_path = dir.join("hosted.json");
        let ag = test_agent(acct);
        let mut row = super::super::Remembered::new(crate::model::Harness::Antigravity, acct.into(), "s1".into(), "/w".into());
        row.accept_all = true;
        super::super::remember_in(&hosted_path, row).unwrap();
        {
            let mut st = state();
            st.agents.insert(acct.into(), ag.clone());
            st.sessions.insert(
                key.into(),
                Hosted {
                    account: acct.into(),
                    id: "s1".into(),
                    cwd: "/w".into(),
                    loaded: true,
                    running: true,
                    accept_all: true,
                    remembered: true,
                    remembered_file: Some(hosted_path.clone()),
                    ..Default::default()
                },
            );
        }
        // Corrupt hosted.json so `store::change` refuses to overwrite it.
        std::fs::write(&hosted_path, "{broken").unwrap();

        // Turning Accept all off must keep it off in memory, stop auto-allowing, and return an error.
        let err = set_accept_all(key, false).unwrap_err().to_string();
        assert!(err.contains("off for now") && err.contains("couldn't be saved"), "{err}");
        assert!(!state().sessions[key].accept_all, "accept_all must stay off in memory");
        let options = json!([
            { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
            { "optionId": "deny", "name": "Deny", "kind": "reject_once" },
        ]);
        let run_call = json!({ "toolCallId": "c1", "name": "run_command", "kind": "execute", "title": "git status", "rawInput": { "CommandLine": "git status" } });
        on_permission(acct, &ag.client, json!(1), &json!({ "sessionId": "s1", "toolCall": run_call, "options": options }));
        assert_eq!(state().sessions[key].permissions.len(), 1, "subsequent tool call must ask once turned off");

        // Turning Accept all on when saving fails must fail closed (revert in-memory flag and keep waiting call).
        let err_on = set_accept_all(key, true).unwrap_err().to_string();
        assert!(err_on.contains("couldn't be saved"), "{err_on}");
        assert!(!state().sessions[key].accept_all, "turning on must fail closed when save fails");
        assert_eq!(state().sessions[key].permissions.len(), 1, "waiting tool call must not be auto-allowed on failed save");

        {
            let mut st = state();
            st.sessions.remove(key);
            st.agents.remove(acct);
        }
        drop(ag);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
