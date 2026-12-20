//! Side conversations: an ephemeral fork of the thread on an app-server of Codealong's own
//! (`Adapter::side`), or an ephemeral thread of its own about a PR (`Adapter::fresh_side`), and the
//! lines that make it and ask it.

use std::path::Path;

use serde_json::Value;

use crate::util::{code, one_line, scan_lines_back};
use super::{appserver, Codex};
use crate::harness::Adapter as _;

/// How a thread's latest turn ran, as its `turn_context` line has it: a side conversation's
/// copy runs the same way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnRan {
    pub model: Option<String>,
    /// `read-only`, `workspace-write` or `danger-full-access` (`sandbox_policy.type`).
    pub sandbox: Option<String>,
    /// `untrusted`, `on-request` or `never`.
    pub approval: Option<String>,
}

/// A thread's latest `turn_context`. Read back from the end, since a turn's output can run to
/// megabytes.
pub(super) fn last_turn(rollout: &Path) -> TurnRan {
    let mut ran = TurnRan::default();
    let Ok(len) = std::fs::metadata(rollout).map(|m| m.len()) else { return ran };
    scan_lines_back(rollout, 0, len, |line| {
        if !line.contains("\"turn_context\"") {
            return false;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return false };
        if v.get("type").and_then(Value::as_str) != Some("turn_context") {
            return false;
        }
        let text = |at: &str| v.pointer(at).and_then(Value::as_str).filter(|t| !t.is_empty()).map(String::from);
        ran = TurnRan {
            model: text("/payload/model"),
            sandbox: text("/payload/sandbox_policy/type").filter(|t| ["read-only", "workspace-write", "danger-full-access"].contains(&t.as_str())),
            approval: text("/payload/approval_policy").filter(|t| ["untrusted", "on-request", "never"].contains(&t.as_str())),
        };
        true
    });
    ran
}

/// How Codealong talks to a side conversation's copy of a thread (side.rs, `Adapter::side`): an
/// app-server of its own, JSON-RPC a line a message, doing what Codex's `/side` does (its
/// tui/src/app/side.rs; checked on 0.157.1, 2026-09-30). `thread/fork` with `ephemeral` copies
/// the thread without a rollout of its own (it needs `excludeTurns`, and a parent that has a
/// rollout), `thread/inject_items` puts the side conversation's rules after the copied history,
/// and each question is a `turn/start`. The answer comes as `item/agentMessage/delta`
/// notifications, each tool as an `item/started`, and `turn/completed` ends it. The copy runs
/// as the thread last did (`TurnRan`: its model, sandbox and approval policy), so it may do what
/// the thread may; an approval that comes to Codealong, with nobody to ask, is declined. A
/// thread that says nothing of how it ran is copied read-only, asking nothing.
///
/// A conversation about a PR is made the same way from nothing: `thread/start` with `ephemeral`
/// (its params also take `developerInstructions`, 0.160's schema), read-only and asking nothing,
/// its rules injected as a copy's are.
///
/// It numbers its own requests and reads their answers itself, rather than asking through the
/// client that carries its lines (rpc.rs): a `Dialect` only turns lines into lines, which is
/// what lets the test below run it without a process. The handshake is appserver.rs's.
pub struct SideThread {
    /// The thread it copies; none for a thread of its own.
    thread: Option<String>,
    /// What it's told before its first question.
    rules: String,
    cwd: String,
    ran: TurnRan,
    /// The copy's thread, once Codex has made it.
    copy: Option<String>,
    /// The copy has its rules and takes questions.
    ready: bool,
    /// The first question, asked while the copy was being made.
    waiting: Option<String>,
    next: i64,
    /// Some of this answer is written: its next message starts a new paragraph.
    said: bool,
    /// The reasoning effort each question is answered at (`turn/start`'s `effort`), where one
    /// was picked; a copy goes on at its thread's.
    effort: Option<String>,
    /// The request id of the latest `turn/start`, for capturing `active_turn` from its response.
    start_req: Option<i64>,
    /// The active turn's id on `copy`, for `turn/interrupt` and `turn/steer`.
    active_turn: Option<String>,
    /// An interrupt was requested before `active_turn` arrived; send `turn/interrupt` as soon as it does.
    cancel_pending: bool,
    /// In-flight `turn/steer` request id awaiting confirmation.
    pending_steer: Option<i64>,
    /// Request ids (`turn/interrupt`, superseded `turn/steer`) whose responses are ignored even on error.
    ignored_ids: Vec<i64>,
}

impl SideThread {
    /// The requests that make the copy, by the ids their answers come back with.
    const INITIALIZE: i64 = 1;
    const FORK: i64 = 2;
    const INJECT: i64 = 3;

    pub fn new(thread: &str, cwd: &Path, ran: TurnRan) -> SideThread {
        SideThread {
            thread: Some(thread.to_string()),
            rules: crate::side::RULES.to_string(),
            cwd: cwd.to_string_lossy().into_owned(),
            ran,
            copy: None,
            ready: false,
            waiting: None,
            next: Self::INJECT,
            said: false,
            effort: None,
            start_req: None,
            active_turn: None,
            cancel_pending: false,
            pending_steer: None,
            ignored_ids: Vec::new(),
        }
    }

    /// The same copy, told `rules` in place of the usual ones: a session's, which say how to tell
    /// it something (`side::rules`).
    pub fn told(self, rules: &str) -> SideThread {
        SideThread { rules: rules.to_string(), ..self }
    }

    /// A thread of its own in `cwd`, told `rules`, that may only look (`Adapter::fresh_side`): on the
    /// model and effort in `on`, else the account's usual ones, read-only, asking nothing.
    pub fn fresh(cwd: &Path, rules: &str, on: crate::side::RunsOn) -> SideThread {
        let ran = TurnRan { model: on.model.map(String::from), sandbox: Some("read-only".into()), approval: Some("never".into()) };
        SideThread { thread: None, rules: rules.to_string(), effort: on.effort.map(String::from), ..SideThread::new("", cwd, ran) }
    }

    fn turn(&mut self, text: &str) -> Value {
        self.next += 1;
        self.start_req = Some(self.next);
        self.active_turn = None;
        self.cancel_pending = false;
        self.said = false;
        let mut params = serde_json::json!({ "threadId": self.copy, "input": [{ "type": "text", "text": text }] });
        if let Some(e) = &self.effort {
            params["effort"] = serde_json::json!(e);
        }
        serde_json::json!({ "id": self.next, "method": "turn/start", "params": params })
    }

    fn send_interrupt(&mut self) -> Option<Value> {
        let (Some(copy), Some(turn_id)) = (self.copy.clone(), self.active_turn.clone()) else { return None };
        self.next += 1;
        self.ignored_ids.push(self.next);
        Some(serde_json::json!({ "id": self.next, "method": "turn/interrupt", "params": { "threadId": copy, "turnId": turn_id } }))
    }

    fn note_turn(&mut self, turn_id: &str) -> Vec<Value> {
        if turn_id.is_empty() {
            return Vec::new();
        }
        self.active_turn = Some(turn_id.to_string());
        if self.cancel_pending {
            self.cancel_pending = false;
            return self.send_interrupt().into_iter().collect();
        }
        Vec::new()
    }
}

impl crate::side::Dialect for SideThread {
    fn open(&mut self) -> Vec<Value> {
        vec![crate::rpc::request_line(Self::INITIALIZE, super::appserver::INITIALIZE, super::appserver::initialize_params())]
    }

    fn ask(&mut self, text: &str) -> Vec<Value> {
        if !self.ready {
            self.waiting = Some(text.to_string());
            return Vec::new();
        }
        vec![self.turn(text)]
    }

    fn interrupt(&mut self) -> (Vec<crate::side::Event>, Vec<Value>) {
        if !self.ready && self.waiting.take().is_some() {
            self.cancel_pending = false;
            return (vec![crate::side::Event::Done(Some("Stopped.".into()))], Vec::new());
        }
        if let Some(steer_id) = self.pending_steer.take() {
            self.ignored_ids.push(steer_id);
        }
        if let Some(req) = self.send_interrupt() {
            self.cancel_pending = false;
            (Vec::new(), vec![req])
        } else {
            self.cancel_pending = true;
            (Vec::new(), Vec::new())
        }
    }

    fn steer(&mut self, text: &str) -> crate::side::Steer {
        if self.ready && self.pending_steer.is_none() {
            if let (Some(copy), Some(turn_id)) = (self.copy.clone(), self.active_turn.clone()) {
                self.next += 1;
                self.pending_steer = Some(self.next);
                return crate::side::Steer::Pending(vec![serde_json::json!({
                    "id": self.next,
                    "method": "turn/steer",
                    "params": { "threadId": copy, "input": [{ "type": "text", "text": text }], "expectedTurnId": turn_id }
                })]);
            }
        }
        let (events, lines) = self.interrupt();
        crate::side::Steer::InterruptFirst(events, lines)
    }

    fn hear(&mut self, line: &Value) -> (Vec<crate::side::Event>, Vec<Value>) {
        use crate::side::Event;
        use serde_json::json;
        let nothing = (Vec::new(), Vec::new());
        let id = line.get("id");
        let method = line.get("method").and_then(Value::as_str);
        match (id, method) {
            // Something Codex asks of its client. A copy has nobody to ask, and no tools of ours.
            (Some(id), Some(method)) => {
                let reply = if method.ends_with("requestApproval") { json!({ "id": id, "result": { "decision": "decline" } }) } else { json!({ "id": id, "error": { "code": -32601, "message": "A side conversation doesn't take this." } }) };
                (Vec::new(), vec![reply])
            }
            // An answer to one of ours.
            (Some(id), None) => {
                let rid = id.as_i64();
                if let Some(pos) = rid.and_then(|n| self.ignored_ids.iter().position(|x| *x == n)) {
                    self.ignored_ids.remove(pos);
                    return nothing;
                }
                if rid.is_some() && rid == self.pending_steer {
                    self.pending_steer = None;
                    if line.get("error").is_some() {
                        // Steer was rejected (e.g. compaction); interrupt so `turn/completed` starts the prompt via `ask`.
                        let replies = self.send_interrupt().into_iter().collect();
                        return (Vec::new(), replies);
                    }
                    self.said = false;
                    return (vec![Event::Steered], Vec::new());
                }
                if let Some(e) = line.get("error") {
                    let why = e.get("message").and_then(Value::as_str).unwrap_or("it wouldn't say why");
                    return (vec![Event::Done(Some(format!("Codex: {why}")))], Vec::new());
                }
                match rid {
                    Some(Self::INITIALIZE) => {
                        let sandbox = self.ran.sandbox.as_deref().unwrap_or("read-only");
                        let approval = self.ran.approval.as_deref().filter(|_| self.ran.sandbox.is_some()).unwrap_or("never");
                        let mut params = json!({ "ephemeral": true, "cwd": self.cwd, "approvalPolicy": approval, "sandbox": sandbox, "developerInstructions": self.rules });
                        if let Some(m) = &self.ran.model {
                            params["model"] = json!(m);
                        }
                        let method = match &self.thread {
                            Some(thread) => {
                                params["threadId"] = json!(thread);
                                params["excludeTurns"] = json!(true);
                                "thread/fork"
                            }
                            None => "thread/start",
                        };
                        (Vec::new(), vec![crate::rpc::note_line(super::appserver::INITIALIZED, Value::Null), json!({ "id": Self::FORK, "method": method, "params": params })])
                    }
                    Some(Self::FORK) => {
                        self.copy = line.pointer("/result/thread/id").and_then(Value::as_str).map(String::from);
                        let rules = json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": self.rules }] });
                        (Vec::new(), vec![json!({ "id": Self::INJECT, "method": "thread/inject_items", "params": { "threadId": self.copy, "items": [rules] } })])
                    }
                    Some(Self::INJECT) => {
                        self.ready = true;
                        let first = self.waiting.take().map(|q| self.turn(&q));
                        (Vec::new(), first.into_iter().collect())
                    }
                    other if other.is_some() && other == self.start_req => {
                        let replies = line.pointer("/result/turn/id").and_then(Value::as_str).map(|t| self.note_turn(t)).unwrap_or_default();
                        (Vec::new(), replies)
                    }
                    _ => nothing,
                }
            }
            (None, Some(method)) => {
                let p = line.get("params").unwrap_or(&Value::Null);
                // The app-server tells of the thread it copied too.
                if p.get("threadId").and_then(Value::as_str).is_some_and(|t| Some(t) != self.copy.as_deref()) {
                    return nothing;
                }
                if method == "turn/started" {
                    let replies = p.pointer("/turn/id").and_then(Value::as_str).map(|t| self.note_turn(t)).unwrap_or_default();
                    return (Vec::new(), replies);
                }
                let item = p.get("item").unwrap_or(&Value::Null);
                let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(String::from);
                let events = match (method, item.get("type").and_then(Value::as_str)) {
                    ("item/agentMessage/delta", _) => {
                        self.said = true;
                        text(p, "delta").map(Event::Said).into_iter().collect()
                    }
                    ("item/started", Some("agentMessage")) if self.said => vec![Event::Said("\n\n".into())],
                    ("item/started", Some("commandExecution")) => vec![Event::Tool(code(&one_line(&text(item, "command").unwrap_or_default(), 100)))],
                    ("item/started", Some("mcpToolCall")) => vec![Event::Tool([text(item, "server"), text(item, "tool")].into_iter().flatten().collect::<Vec<_>>().join(" · "))],
                    ("item/started", Some("webSearch")) => vec![Event::Tool("Searching the web".into())],
                    ("turn/completed", _) => {
                        self.active_turn = None;
                        self.cancel_pending = false;
                        if let Some(steer_id) = self.pending_steer.take() {
                            self.ignored_ids.push(steer_id);
                        }
                        let why = match p.pointer("/turn/status").and_then(Value::as_str) {
                            Some("failed") => Some(p.pointer("/turn/error/message").and_then(Value::as_str).map(|m| format!("Codex: {m}")).unwrap_or_else(|| "Codex couldn't answer.".into())),
                            Some("interrupted") => Some("It was interrupted.".into()),
                            _ => None,
                        };
                        vec![Event::Done(why)]
                    }
                    _ => Vec::new(),
                };
                (events, Vec::new())
            }
            (None, None) => nothing,
        }
    }
}

impl crate::harness::Sides for Codex {
    /// An ephemeral fork of the thread on an app-server of Codealong's own, as Codex's `/side`
    /// makes one (`SideThread`), on the model the thread last ran on and with its sandbox and
    /// approval policy, so the copy may do what the thread may.
    fn side(&self, ctx: &crate::harness::Ctx, s: &crate::model::Session, cwd: &Path) -> anyhow::Result<crate::side::Recipe> {
        let turn = self.records(ctx.account, s).first().map(|p| last_turn(p)).unwrap_or_default();
        Ok(crate::side::Recipe {
            program: appserver::newest_codex_binary(),
            args: ["app-server", "--listen", "stdio://"].iter().map(|a| a.to_string()).collect(),
            env: vec![("CODEX_HOME".into(), ctx.account.home_path().to_string_lossy().into_owned())],
            unset: Vec::new(),
            dialect: Box::new(SideThread::new(&s.id, cwd, turn).told(&crate::side::rules(&s.key))),
        })
    }

    /// An ephemeral thread of its own on the same app-server, read-only, which reads anywhere,
    /// so what it's handed needs no more than its path; on the model and effort picked for it.
    fn supports_fresh_side(&self) -> bool {
        true
    }

    fn fresh_side(&self, ctx: &crate::harness::Ctx, cwd: &Path, rules: &str, _reads: &Path, on: crate::side::RunsOn) -> anyhow::Result<crate::side::Recipe> {
        Ok(crate::side::Recipe {
            program: appserver::newest_codex_binary(),
            args: ["app-server", "--listen", "stdio://"].iter().map(|a| a.to_string()).collect(),
            env: vec![("CODEX_HOME".into(), ctx.account.home_path().to_string_lossy().into_owned())],
            unset: Vec::new(),
            dialect: Box::new(SideThread::fresh(cwd, rules, on)),
        })
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The handshake is appserver.rs's, and reads on the wire as the copy always wrote it.
    #[test]
    fn a_side_thread_opens_with_the_app_servers_handshake() {
        use crate::side::Dialect;
        use serde_json::json;
        let mut t = SideThread::new("parent", Path::new("/w"), TurnRan::default());
        assert_eq!(t.open(), [json!({ "id": 1, "method": "initialize", "params": { "clientInfo": { "name": "codealong", "title": "Codealong", "version": crate::APP_VERSION } } })]);
        assert_eq!(t.hear(&json!({"id": 1, "result": {}})).1[0].to_string(), r#"{"method":"initialized"}"#);
    }

    #[test]
    fn a_side_thread_is_copied_then_asked() {
        use crate::side::{Dialect, Event};
        use serde_json::json;
        let ran = TurnRan { model: Some("gpt-x".into()), sandbox: Some("workspace-write".into()), approval: Some("on-request".into()) };
        let mut t = SideThread::new("parent", Path::new("/w"), ran);
        assert_eq!(t.open()[0]["method"], "initialize");
        // Asked before the copy is made, the question waits.
        assert!(t.ask("Why?").is_empty());
        let out = t.hear(&json!({"id": 1, "result": {}})).1;
        assert_eq!(out[0], json!({"method": "initialized"}));
        assert_eq!(out[1]["method"], "thread/fork");
        let p = &out[1]["params"];
        // It runs as the thread last did, so it may do what the thread may.
        assert_eq!((&p["threadId"], &p["ephemeral"], &p["excludeTurns"], &p["sandbox"], &p["approvalPolicy"], &p["model"], &p["cwd"]), (&json!("parent"), &json!(true), &json!(true), &json!("workspace-write"), &json!("on-request"), &json!("gpt-x"), &json!("/w")));
        let out = t.hear(&json!({"id": 2, "result": {"thread": {"id": "copy", "ephemeral": true}}})).1;
        assert_eq!((&out[0]["method"], &out[0]["params"]["threadId"]), (&json!("thread/inject_items"), &json!("copy")));
        assert_eq!(out[0]["params"]["items"][0]["content"][0]["text"], crate::side::RULES);
        let out = t.hear(&json!({"id": 3, "result": {}})).1;
        assert_eq!(out, [json!({"id": 4, "method": "turn/start", "params": {"threadId": "copy", "input": [{"type": "text", "text": "Why?"}]}})]);
        let lines = [
            json!({"id": 4, "result": {"turn": {"id": "t1"}}}),
            json!({"method": "turn/started", "params": {"threadId": "copy"}}),
            // The thread it copied carries on, and isn't the answer.
            json!({"method": "item/agentMessage/delta", "params": {"threadId": "parent", "delta": "Meanwhile"}}),
            json!({"method": "item/started", "params": {"threadId": "copy", "item": {"type": "agentMessage", "text": ""}}}),
            json!({"method": "item/agentMessage/delta", "params": {"threadId": "copy", "delta": "Looking."}}),
            json!({"method": "item/started", "params": {"threadId": "copy", "item": {"type": "commandExecution", "command": "git log -3\n--oneline"}}}),
            json!({"method": "item/started", "params": {"threadId": "copy", "item": {"type": "mcpToolCall", "server": "docs", "tool": "search"}}}),
            json!({"method": "item/started", "params": {"threadId": "copy", "item": {"type": "agentMessage", "text": ""}}}),
            json!({"method": "item/agentMessage/delta", "params": {"threadId": "copy", "delta": "Because."}}),
            json!({"method": "turn/completed", "params": {"threadId": "copy", "turn": {"status": "completed"}}}),
        ];
        let heard: Vec<Event> = lines.iter().flat_map(|l| t.hear(l).0).collect();
        assert_eq!(heard, [Event::Said("Looking.".into()), Event::Tool("`git log -3`".into()), Event::Tool("docs · search".into()), Event::Said("\n\n".into()), Event::Said("Because.".into()), Event::Done(None)]);
        // The next question goes straight in.
        assert_eq!(t.ask("And?")[0]["id"], 5);
        // What would have to be asked of you is declined, and Codealong lends it no tools.
        assert_eq!(t.hear(&json!({"id": 9, "method": "item/commandExecution/requestApproval", "params": {}})).1, [json!({"id": 9, "result": {"decision": "decline"}})]);
        assert_eq!(t.hear(&json!({"id": 10, "method": "item/tool/call", "params": {}})).1[0]["error"]["code"], -32601);
        let failed = t.hear(&json!({"method": "turn/completed", "params": {"threadId": "copy", "turn": {"status": "failed", "error": {"message": "usage limit"}}}})).0;
        assert_eq!(failed, [Event::Done(Some("Codex: usage limit".into()))]);
        // A thread that can't be copied says why, to the question that waited.
        let mut t = SideThread::new("gone", Path::new("/w"), TurnRan::default());
        t.ask("Why?");
        let out = t.hear(&json!({"id": 1, "result": {}})).1;
        // And one that says nothing of how it ran is copied read-only, asking nothing.
        let p = &out[1]["params"];
        assert!(p.get("model").is_none());
        assert_eq!((&p["sandbox"], &p["approvalPolicy"]), (&json!("read-only"), &json!("never")));
        assert_eq!(t.hear(&json!({"id": 2, "error": {"code": -32600, "message": "no rollout found for thread id gone"}})).0, [Event::Done(Some("Codex: no rollout found for thread id gone".into()))]);
    }

    /// A thread about a PR is started, not copied: ephemeral, read-only, asking nothing, told its
    /// own rules, and asked as a copy is.
    #[test]
    fn a_thread_of_its_own_is_started_then_asked() {
        use crate::side::Dialect;
        use serde_json::json;
        let mut t = SideThread::fresh(Path::new("/w"), "About PR #7.", crate::side::RunsOn::default());
        assert!(t.ask("Why?").is_empty());
        let out = t.hear(&json!({"id": 1, "result": {}})).1;
        assert_eq!(out[1]["method"], "thread/start");
        assert_eq!(out[1]["params"], json!({ "ephemeral": true, "cwd": "/w", "approvalPolicy": "never", "sandbox": "read-only", "developerInstructions": "About PR #7." }));
        let out = t.hear(&json!({"id": 2, "result": {"thread": {"id": "mine", "ephemeral": true}}})).1;
        assert_eq!((&out[0]["method"], &out[0]["params"]["threadId"], &out[0]["params"]["items"][0]["content"][0]["text"]), (&json!("thread/inject_items"), &json!("mine"), &json!("About PR #7.")));
        let out = t.hear(&json!({"id": 3, "result": {}})).1;
        assert_eq!(out, [json!({"id": 4, "method": "turn/start", "params": {"threadId": "mine", "input": [{"type": "text", "text": "Why?"}]}})]);
        // On the model and effort picked with the account: the thread's model, each turn's effort.
        let mut t = SideThread::fresh(Path::new("/w"), "About PR #7.", crate::side::RunsOn { model: Some("gpt-6-luna"), effort: Some("high") });
        t.ask("Why?");
        let out = t.hear(&json!({"id": 1, "result": {}})).1;
        assert_eq!(out[1]["params"]["model"], "gpt-6-luna");
        t.hear(&json!({"id": 2, "result": {"thread": {"id": "mine"}}}));
        let out = t.hear(&json!({"id": 3, "result": {}})).1;
        assert_eq!(out[0]["params"]["effort"], "high");
    }

    #[test]
    fn a_side_thread_interrupts_and_steers_cleanly() {
        use crate::side::{Dialect, Event, Steer};
        use serde_json::json;
        let mut t = SideThread::new("parent", Path::new("/w"), TurnRan::default());
        t.open();
        t.ask("First");
        t.hear(&json!({"id": 1, "result": {}}));
        t.hear(&json!({"id": 2, "result": {"thread": {"id": "copy"}}}));
        let start = t.hear(&json!({"id": 3, "result": {}})).1;
        assert_eq!(start[0]["method"], "turn/start");
        let start_id = start[0]["id"].as_i64().unwrap();
        // Capture turn id from turn/start response and interrupt cleanly.
        t.hear(&json!({"id": start_id, "result": {"turn": {"id": "turn-1"}}}));
        let (ev, lines) = t.interrupt();
        assert!(ev.is_empty());
        assert_eq!(lines[0]["method"], "turn/interrupt");
        assert_eq!((&lines[0]["params"]["threadId"], &lines[0]["params"]["turnId"]), (&json!("copy"), &json!("turn-1")));
        let int_id = lines[0]["id"].as_i64().unwrap();
        // Interrupt response error is ignored cleanly.
        assert!(t.hear(&json!({"id": int_id, "error": {"message": "already ended"}})).0.is_empty());
        let (ev, _) = t.hear(&json!({"method": "turn/completed", "params": {"threadId": "copy", "turn": {"status": "interrupted"}}}));
        assert_eq!(ev, vec![Event::Done(Some("It was interrupted.".into()))]);

        // Second turn: steer succeeds -> Event::Steered.
        let s2 = t.ask("Second");
        t.hear(&json!({"id": s2[0]["id"], "result": {"turn": {"id": "turn-2"}}}));
        let Steer::Pending(steer) = t.steer("Actually wait") else { panic!("expected Pending") };
        assert_eq!(steer[0]["method"], "turn/steer");
        assert_eq!(steer[0]["params"]["expectedTurnId"], "turn-2");
        let (ev, _) = t.hear(&json!({"id": steer[0]["id"], "result": {"turnId": "turn-2"}}));
        assert_eq!(ev, vec![Event::Steered]);

        // Steer failure while turn is still active falls back to turn/interrupt.
        let Steer::Pending(steer2) = t.steer("Redirect") else { panic!("expected Pending") };
        let (ev, fallback) = t.hear(&json!({"id": steer2[0]["id"], "error": {"message": "not steerable"}}));
        assert!(ev.is_empty());
        assert_eq!(fallback[0]["method"], "turn/interrupt");

        // Racing turn/completed before steer reply ignores the late steer error.
        let (ev, _) = t.hear(&json!({"method": "turn/completed", "params": {"threadId": "copy", "turn": {"status": "completed"}}}));
        assert_eq!(ev, vec![Event::Done(None)]);
        let s3 = t.ask("Third");
        t.hear(&json!({"id": s3[0]["id"], "result": {"turn": {"id": "turn-3"}}}));
        let Steer::Pending(steer3) = t.steer("Race") else { panic!("expected Pending") };
        let (ev, _) = t.hear(&json!({"method": "turn/completed", "params": {"threadId": "copy", "turn": {"status": "completed"}}}));
        assert_eq!(ev, vec![Event::Done(None)]);
        assert!(t.hear(&json!({"id": steer3[0]["id"], "error": {"message": "already ended"}})).0.is_empty());
    }

    #[test]
    fn a_copy_runs_as_the_threads_latest_turn_did() {
        let dir = crate::fixtures::scratch("codex-ran");
        let rollout = dir.join("rollout.jsonl");
        let lines = [
            r#"{"timestamp":"2026-09-30T10:00:00.000Z","type":"session_meta","payload":{"id":"t"}}"#.to_string(),
            r#"{"timestamp":"2026-09-30T10:00:01.000Z","type":"turn_context","payload":{"model":"gpt-old","effort":"low","approval_policy":"never","sandbox_policy":{"type":"read-only"}}}"#.to_string(),
            r#"{"timestamp":"2026-09-30T10:00:02.000Z","type":"turn_context","payload":{"model":"gpt-new","effort":"xhigh","approval_policy":"on-request","sandbox_policy":{"type":"workspace-write","network_access":false}}}"#.to_string(),
            // A command's output that only mentions one.
            format!(r#"{{"timestamp":"2026-09-30T10:00:03.000Z","type":"response_item","payload":{{"output":"grep \"turn_context\" {}"}}}}"#, "x".repeat(2000)),
        ];
        std::fs::write(&rollout, lines.join("\n") + "\n").unwrap();
        assert_eq!(last_turn(&rollout), TurnRan { model: Some("gpt-new".into()), sandbox: Some("workspace-write".into()), approval: Some("on-request".into()) });
        // A policy that isn't one of the three names (a granular one) is left to Codex's settings.
        std::fs::write(&rollout, r#"{"timestamp":"2026-09-30T10:00:01.000Z","type":"turn_context","payload":{"model":"gpt-new","approval_policy":{"granular":{}},"sandbox_policy":{"type":"external-sandbox"}}}"#).unwrap();
        assert_eq!(last_turn(&rollout), TurnRan { model: Some("gpt-new".into()), sandbox: None, approval: None });
        std::fs::write(&rollout, &lines[0]).unwrap();
        assert_eq!(last_turn(&rollout), TurnRan::default());
        assert_eq!(last_turn(&dir.join("none.jsonl")), TurnRan::default());
    }
}
