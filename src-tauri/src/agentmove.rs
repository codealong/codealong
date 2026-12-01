//! Agent-initiated self-moves (`codealong session handoff me --to <account>` or `--mcp <service>`):
//! moving a session to another account (e.g. one that reaches an MCP server or connector the
//! current account doesn't) without interrupting the turn that asked.
//!
//! A session moving itself runs the command in the middle of its own turn, so moving it right then
//! would cut its reply short (or fail on harnesses Codealong can't interrupt). Every self-move
//! without `--keep` is held here until the current turn ends (`Phase::WaitingTurn`):
//! - When `[sessions] agent_move = "move"` and moving does not escalate permissions, Codealong
//!   executes the move as soon as the turn finishes cleanly.
//! - When `[sessions] agent_move = "ask"` (the default), OR whenever the target account starts
//!   skipping permission prompts while this session does not (`escalates_to`), the request moves
//!   to `Phase::Confirming` once the turn ends. The session then shows a confirmation prompt in
//!   Codealong (via `Pending::move_to`, across every window and iPhone) until you allow or deny it,
//!   or move on in the session (`board::agent_seen_spent`).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::{bail, Result};
use codealong_peer::api;

use crate::config::{AccountCfg, AgentMove, Config};
use crate::engine::Handle;
use crate::harness::{adapter, of, Ctx};
use crate::model::{Board, ModeKind, Session, Status};
use crate::start::Place;
use crate::util::now_ms;

/// Prefix of every self-move confirmation id (`Pending::id`), so `actions.rs` routes answers here.
const PREFIX: &str = "move-";

/// How long a self-move waits for the asking turn to end before it's dropped.
const TURN_WAIT_MS: i64 = 2 * 60 * 60 * 1000;
/// How long an unanswered confirmation card stays on a session before expiring.
const CONFIRM_WAIT_MS: i64 = 24 * 60 * 60 * 1000;
/// How often the background clock checks between published boards.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

pub fn is_id(id: &str) -> bool {
    id.starts_with(PREFIX)
}

pub fn new_id() -> (String, i64) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let at = now_ms();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    (format!("{PREFIX}{at}-{n}"), at)
}

/// Whether a self-move requires user confirmation before running: always when `[sessions]
/// agent_move = "ask"`, and always when moving would escalate permissions.
pub fn needs_confirmation(mode: AgentMove, escalates: bool) -> bool {
    mode == AgentMove::Ask || escalates
}

/// Whether moving `s` (on `source_acct`) to `target_acct` in `cwd` would escalate permissions
/// from a session that does not skip permission prompts to an account that starts skipping them.
pub fn escalates_to(s: &Session, source_acct: &AccountCfg, target_acct: &AccountCfg, cwd: &Path) -> bool {
    let source_skips = s.mode.as_ref().is_some_and(|m| m.kind == ModeKind::Skips)
        || adapter(s.harness).skips_permission_prompts(&Ctx { account: source_acct }, s);
    let target_skips = of(target_acct).is_some_and(|a| a.starts_skipping_permissions(target_acct, cwd));
    escalates_modes(source_skips, target_skips)
}

/// Pure permission escalation check: only non-skipping → skipping escalates.
pub fn escalates_modes(source_skips: bool, target_skips: bool) -> bool {
    !source_skips && target_skips
}

/// Target chosen by `--mcp <service>` on `codealong session handoff`.
#[derive(Debug, Clone, PartialEq)]
pub struct McpPick {
    pub account: String,
    pub service: String,
    pub model: Option<String>,
}

/// Picks the best target account reaching `query` (matched via `mcp::key`, as `codealong mcp`
/// does) for moving `s` from `source_acct`, respecting enabled state, boundary groups, and active
/// usage-limit exhaustion.
pub fn resolve_mcp_target(
    board: &Board,
    cfg: &Config,
    s: &Session,
    source_acct: &AccountCfg,
    query: &str,
    asked_model: Option<&str>,
    check_boundary: bool,
    check_exhausted: bool,
    now: i64,
) -> Result<McpPick> {
    let mut readings = board.mcp.clone();
    let unread: Vec<AccountCfg> = cfg.accounts.iter().filter(|a| !a.disabled && !readings.iter().any(|m| m.account == a.name)).cloned().collect();
    readings.extend(crate::mcp::read_all(&unread));
    let services = crate::route::reach(board, &readings, cfg, now);
    pick_mcp_account(&services, board, cfg, s, source_acct, query, asked_model, check_boundary, check_exhausted, now, |target| {
        crate::signin::current(target, now, crate::signin::Ask::IfStale).qualifies()
    })
}

/// Pure selection over `services` (from `route::reach`), with sign-in qualification injected for
/// tests.
#[allow(clippy::too_many_arguments)]
pub fn pick_mcp_account(
    services: &[crate::route::Service],
    board: &Board,
    cfg: &Config,
    s: &Session,
    source_acct: &AccountCfg,
    query: &str,
    asked_model: Option<&str>,
    check_boundary: bool,
    check_exhausted: bool,
    now: i64,
    qualifies: impl Fn(&AccountCfg) -> bool,
) -> Result<McpPick> {
    let want = crate::mcp::key(query);
    if want.is_empty() {
        bail!("Give a service's name, or part of it: `--mcp slack`.");
    }
    let matching: Vec<&crate::route::Service> = services.iter().filter(|svc| crate::mcp::key(&svc.name).contains(want.as_str())).collect();
    if matching.is_empty() {
        if services.is_empty() {
            bail!("No account reaches a service whose name has \"{query}\" in it: they reach none through MCP servers or connectors.");
        }
        let all: Vec<&str> = services.iter().map(|svc| svc.name.as_str()).collect();
        bail!("No account reaches a service whose name has \"{query}\" in it. They reach {}.", all.join(", "));
    }

    let primary_service = matching[0].name.clone();
    let mut seen = HashSet::new();
    let mut already_here: Option<String> = None;
    let mut boundary_blocked = false;
    let mut earliest_reset: Option<(String, i64)> = None;

    for svc in &matching {
        for (idx, acct_name) in svc.accounts.iter().enumerate() {
            if !seen.insert(acct_name.as_str()) {
                continue;
            }
            if acct_name == &source_acct.name {
                already_here.get_or_insert_with(|| svc.name.clone());
                continue;
            }
            let Some(target) = cfg.accounts.iter().find(|a| a.name == *acct_name) else { continue };
            if target.ensure_on().is_err() {
                continue;
            }
            if check_boundary && !crate::boundary::may_send(cfg, &source_acct.name, &target.name, qualifies(target)) {
                boundary_blocked = true;
                continue;
            }
            let model = asked_model.map(String::from).or_else(|| if idx == 0 { svc.model.clone() } else { None });
            if check_exhausted {
                if let Some(out) = crate::exhausted::check(board, cfg, &target.name, model.as_deref(), now) {
                    let take = earliest_reset.as_ref().is_none_or(|(_, r)| out.resets_at < *r);
                    if take {
                        earliest_reset = Some((crate::exhausted::limit_noun(out.meter.as_deref()), out.resets_at));
                    }
                    continue;
                }
            }
            return Ok(McpPick { account: target.name.clone(), service: svc.name.clone(), model });
        }
    }

    if let Some((noun, resets_at)) = earliest_reset {
        bail!(
            "Every account that reaches {primary_service} is at its {noun} (earliest resets in {}).",
            crate::exhausted::in_words(resets_at - now)
        );
    }
    if boundary_blocked {
        bail!("“{}” is in a boundary group that doesn't include any eligible account reaching {primary_service}.", s.title);
    }
    if let Some(svc_name) = already_here {
        bail!("“{}” is already on {}, which reaches {svc_name}.", s.title, source_acct.name);
    }
    bail!("No other enabled account reaches {primary_service}.");
}

/// A deferred self-move request queued by an agent (`codealong session handoff me`).
#[derive(Debug, Clone, PartialEq)]
pub struct MoveRequest {
    pub id: String,
    pub session: String,
    pub source_account: String,
    pub target_account: String,
    pub target_harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub place: Option<Place>,
    pub prompt: String,
    pub mcp: Option<String>,
    pub escalates: bool,
    pub native: bool,
    pub needs_confirm: bool,
    pub at: i64,
}

impl MoveRequest {
    pub fn label(&self) -> String {
        match &self.mcp {
            Some(mcp) => format!("Move to {} for {mcp}", self.target_account),
            None => format!("Move to {} ({})", self.target_account, self.target_harness),
        }
    }

    pub fn pending(&self) -> api::Pending {
        api::Pending {
            id: self.id.clone(),
            label: self.label(),
            input: (!self.prompt.trim().is_empty()).then(|| self.prompt.clone()),
            move_to: Some(api::MoveAsk {
                account: self.target_account.clone(),
                harness: self.target_harness.clone(),
                mcp: self.mcp.clone(),
                escalates: self.escalates,
                native: self.native,
            }),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    WaitingTurn,
    Confirming { ready_at: i64 },
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    req: MoveRequest,
    phase: Phase,
}

/// Outcome of advancing the queue on a published board.
#[derive(Debug, Default, PartialEq)]
pub struct TickResult {
    /// Requests whose turn finished cleanly and do not need confirmation: run now.
    pub auto_move: Vec<MoveRequest>,
    /// Whether the visible board overlay changed (entered/left confirmation state).
    pub board_changed: bool,
}

/// Pure state machine for deferred self-moves and pending move confirmations.
#[derive(Debug, Default)]
pub struct Queue {
    entries: HashMap<String, Entry>,
}

impl Queue {
    /// Queues `req` to run or ask once its session's current turn finishes.
    pub fn enqueue(&mut self, req: MoveRequest) {
        self.entries.insert(req.session.clone(), Entry { req, phase: Phase::WaitingTurn });
    }

    /// Places `req` directly into user-confirmation state (e.g. if settings or escalation changed
    /// between queuing and turn end).
    pub fn hold_for_confirm(&mut self, mut req: MoveRequest, ready_at: i64) {
        req.needs_confirm = true;
        self.entries.insert(req.session.clone(), Entry { req, phase: Phase::Confirming { ready_at } });
    }

    /// Advances queued moves against `board` at `now`.
    pub fn tick(&mut self, board: &Board, now: i64) -> TickResult {
        let mut out = TickResult::default();
        let mut keys: Vec<String> = self.entries.keys().cloned().collect();
        keys.sort();
        for key in keys {
            let Some(entry) = self.entries.get(&key) else { continue };
            let was_confirming = matches!(entry.phase, Phase::Confirming { .. });
            let Some((_, s)) = board.session(&key) else {
                self.entries.remove(&key);
                if was_confirming {
                    out.board_changed = true;
                }
                continue;
            };
            if s.archived || crate::board::agent_seen_spent(s, entry.req.at) {
                self.entries.remove(&key);
                if was_confirming {
                    out.board_changed = true;
                }
                continue;
            }
            match entry.phase {
                Phase::WaitingTurn => {
                    if now - entry.req.at > TURN_WAIT_MS {
                        self.entries.remove(&key);
                        continue;
                    }
                    let in_turn = s.status == Status::Working || (s.status == Status::Needs && !s.asks);
                    if in_turn || s.status_since.unwrap_or(s.last_activity) < entry.req.at {
                        continue;
                    }
                    if !matches!(s.status, Status::Unread | Status::Idle | Status::Stopped) {
                        // Turn ended in an error or asking the user a question: cancel the move.
                        self.entries.remove(&key);
                        continue;
                    }
                    if entry.req.needs_confirm {
                        if let Some(e) = self.entries.get_mut(&key) {
                            e.phase = Phase::Confirming { ready_at: now };
                        }
                        out.board_changed = true;
                    } else if let Some(done) = self.entries.remove(&key) {
                        out.auto_move.push(done.req);
                    }
                }
                Phase::Confirming { .. } => {
                    if now - entry.req.at > CONFIRM_WAIT_MS {
                        self.entries.remove(&key);
                        out.board_changed = true;
                    }
                }
            }
        }
        out
    }

    /// The request waiting on the user to confirm for `key`, with when it became ready.
    pub fn confirming_for(&self, key: &str) -> Option<(MoveRequest, i64)> {
        let entry = self.entries.get(key)?;
        match entry.phase {
            Phase::Confirming { ready_at } => Some((entry.req.clone(), ready_at)),
            Phase::WaitingTurn => None,
        }
    }

    /// Removes and returns the confirming request for `key` if its id matches `id`.
    pub fn take(&mut self, key: &str, id: &str) -> Option<MoveRequest> {
        let matches = self.entries.get(key).is_some_and(|e| matches!(e.phase, Phase::Confirming { .. }) && e.req.id == id);
        if matches {
            self.entries.remove(key).map(|e| e.req)
        } else {
            None
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn queue() -> &'static Mutex<Queue> {
    static QUEUE: OnceLock<Mutex<Queue>> = OnceLock::new();
    QUEUE.get_or_init(Default::default)
}

/// Queues a self-move request to wait for the current turn to end.
pub fn enqueue(req: MoveRequest) {
    if let Ok(mut q) = queue().lock() {
        q.enqueue(req);
    }
}

/// The confirmation `Pending` for `key`, when its turn has ended and it waits on the user.
pub fn pending_for(key: &str) -> Option<api::Pending> {
    let q = queue().lock().ok()?;
    q.confirming_for(key).map(|(req, _)| req.pending())
}

/// Takes a confirming request for `key` matching `id` when the user answers it.
pub fn take(key: &str, id: &str) -> Option<MoveRequest> {
    let mut q = queue().lock().ok()?;
    q.take(key, id)
}

/// Answers an agent's self-move confirmation request (`actions.rs::answer_here`): Allow executes
/// the move (only from this machine or your phone), and Deny cancels it, sending `saying` when
/// provided.
pub(crate) fn answer(
    engine: &Handle,
    from: &crate::actions::From,
    key: &str,
    id: &str,
    answer: api::Answer,
    saying: Option<&str>,
) -> std::result::Result<serde_json::Value, String> {
    let gone = || "It isn't waiting on that move any more.".to_string();
    match answer {
        api::Answer::Always => Err("A move request is confirmed each time: allow it once, or deny it. Change Settings › Automation to let agents move automatically.".into()),
        api::Answer::Allow if !matches!(from, crate::actions::From::Here | crate::actions::From::Phone) => Err("A session moves on your confirmation only from its machine or your phone.".into()),
        api::Answer::Deny => {
            let req = take(key, id).ok_or_else(gone)?;
            engine.hosted_changed();
            if let Some(m) = saying {
                let sender = match from {
                    crate::actions::From::Here | crate::actions::From::Phone => crate::send::Sender::You,
                    crate::actions::From::Device => crate::send::Sender::Elsewhere,
                    crate::actions::From::Command(by) => crate::send::Sender::Agent(by.clone()),
                };
                let sent = crate::send::send_here(engine, key, m, sender, false).map_err(|e| format!("Declined the move, but what you wrote wasn't sent: {e:#}"))?;
                if matches!(from, crate::actions::From::Here | crate::actions::From::Phone) {
                    engine.talking(key, true);
                }
                return Ok(serde_json::Value::String(format!("Declined the move and sent what you wrote. {}", sent.message)));
            }
            Ok(serde_json::Value::String(format!("Kept it on {}.", req.source_account)))
        }
        api::Answer::Allow => {
            let req = take(key, id).ok_or_else(gone)?;
            engine.hosted_changed();
            let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
            let started = crate::handoff::run_deferred_move(engine, &cfg, &req, from)?;
            Ok(serde_json::Value::String(started.message.unwrap_or_else(|| format!("Moved to {}.", req.target_account))))
        }
    }
}

/// Lays any active move confirmation onto `s` through `board::apply_move_ask`.
pub fn overlay(s: &mut Session) {
    let Ok(q) = queue().lock() else { return };
    let Some((req, ready_at)) = q.confirming_for(&s.key) else { return };
    crate::board::apply_move_ask(s, req.at, ready_at, req.label());
}

/// Advances queued self-moves against `board` at `now`: called on every published board (serve.rs)
/// and on the background clock (`spawn`).
pub fn tick(engine: &Handle, board: &Board, now: i64) {
    let result = {
        let Ok(mut q) = queue().lock() else { return };
        if q.is_empty() {
            return;
        }
        q.tick(board, now)
    };
    if result.board_changed {
        engine.hosted_changed();
    }
    for req in result.auto_move {
        let engine = engine.clone();
        std::thread::spawn(move || execute_auto(&engine, req));
    }
}

/// Runs a deferred auto-move once its turn has ended. Re-checks settings and escalation in case
/// `config.toml` changed while the turn was finishing; if confirmation is now required, transitions
/// into confirmation state instead of moving silently.
fn execute_auto(engine: &Handle, mut req: MoveRequest) {
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Couldn't read config for deferred move of {}: {e:#}", req.session);
            return;
        }
    };
    let board = engine.board();
    let Ok((s, source_acct)) = crate::harness::find(&board, &cfg, &req.session) else { return };
    let Ok(target_acct) = crate::handoff::resolve_target(&cfg, s, source_acct, &req.target_account) else {
        eprintln!("Deferred move of {} skipped: target account {} is no longer eligible.", req.session, req.target_account);
        return;
    };
    let cwd = Path::new(&s.cwd);
    req.escalates = escalates_to(s, source_acct, target_acct, cwd);
    if needs_confirmation(cfg.sessions.agent_move, req.escalates) {
        if let Ok(mut q) = queue().lock() {
            q.hold_for_confirm(req, now_ms());
        }
        engine.hosted_changed();
        return;
    }
    let now = now_ms();
    let qualifies = crate::signin::current(target_acct, now, crate::signin::Ask::IfStale).qualifies();
    if !crate::boundary::may_send(&cfg, &source_acct.name, &target_acct.name, qualifies) {
        eprintln!("Deferred move of {} to {} blocked by boundary group.", req.session, target_acct.name);
        return;
    }
    if crate::exhausted::check(&board, &cfg, &target_acct.name, req.model.as_deref(), now).is_some() {
        eprintln!("Deferred move of {} to {} skipped: target account is at its usage limit.", req.session, target_acct.name);
        return;
    }
    match crate::handoff::run_deferred_move(engine, &cfg, &req, &crate::actions::From::Command(Some(req.session.clone()))) {
        Ok(started) => eprintln!("Moved {} to {} once its turn ended: {}", req.session, req.target_account, started.message.as_deref().unwrap_or("ok")),
        Err(e) => eprintln!("Couldn't move {} to {} once its turn ended: {e}", req.session, req.target_account),
    }
}

/// Background clock for deferred moves between published boards (e.g. timeouts).
pub fn spawn(engine: Handle) {
    let started = std::thread::Builder::new().name("codealong-agentmove".into()).spawn(move || loop {
        std::thread::sleep(LOOK_EVERY);
        if queue().lock().is_ok_and(|q| !q.is_empty()) {
            tick(&engine, &engine.board(), now_ms());
        }
    });
    if let Err(e) = started {
        eprintln!("codealong: couldn't start deferred move watcher: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
    use crate::model::{Harness, SessionLimit, SessionMode};
    use crate::route::Service;

    const NOW: i64 = 1_800_000_000_000;

    fn acct(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None }
    }

    fn session(key: &str, status: Status) -> Session {
        Session { status, status_since: Some(NOW - 60_000), last_activity: NOW - 60_000, ..crate::fixtures::session(key) }
    }

    fn board_with(sessions: Vec<Session>) -> Board {
        Board { lanes: vec![crate::fixtures::lane("/work", sessions)], ..Board::default() }
    }

    fn req(key: &str, at: i64, needs_confirm: bool, escalates: bool) -> MoveRequest {
        MoveRequest {
            id: "move-1".into(),
            session: key.into(),
            source_account: "claude".into(),
            target_account: "work".into(),
            target_harness: "Claude Code".into(),
            model: None,
            effort: None,
            place: None,
            prompt: "Check #eng-ops in Slack".into(),
            mcp: Some("Slack".into()),
            escalates,
            native: true,
            needs_confirm,
            at,
        }
    }

    #[test]
    fn confirmation_policy_respects_setting_and_always_prompts_on_escalation() {
        assert!(needs_confirmation(AgentMove::Ask, false));
        assert!(needs_confirmation(AgentMove::Ask, true));
        assert!(!needs_confirmation(AgentMove::Move, false));
        assert!(needs_confirmation(AgentMove::Move, true), "permission escalation always prompts");
        assert!(escalates_modes(false, true));
        assert!(!escalates_modes(false, false));
        assert!(!escalates_modes(true, true));
        assert!(!escalates_modes(true, false));
    }

    #[test]
    fn deferred_auto_move_waits_for_turn_end_and_fires_once() {
        let asked = NOW - 30_000;
        let mut q = Queue::default();
        q.enqueue(req("me", asked, false, false));

        // Still working, or at a tool call, or stale status from before the ask: keep waiting.
        let mut s = session("me", Status::Working);
        s.status_since = Some(NOW - 40_000);
        assert!(q.tick(&board_with(vec![s]), NOW).auto_move.is_empty());

        let mut s = session("me", Status::Needs);
        s.status_since = Some(NOW - 10_000);
        s.asks = false;
        assert!(q.tick(&board_with(vec![s]), NOW).auto_move.is_empty());

        let mut s = session("me", Status::Idle);
        s.status_since = Some(asked - 1);
        assert!(q.tick(&board_with(vec![s]), NOW).auto_move.is_empty());

        // Turn ended cleanly: fires once and removes from queue.
        let mut s = session("me", Status::Unread);
        s.status_since = Some(NOW - 5_000);
        let res = q.tick(&board_with(vec![s.clone()]), NOW);
        assert_eq!(res.auto_move.len(), 1);
        assert_eq!(res.auto_move[0].target_account, "work");
        assert!(q.is_empty());
        assert!(q.tick(&board_with(vec![s]), NOW).auto_move.is_empty());
    }

    #[test]
    fn deferred_move_requiring_confirmation_enters_confirming_state_and_overlays_session() {
        let asked = NOW - 30_000;
        let mut q = Queue::default();
        q.enqueue(req("me", asked, true, true));

        // Still in turn: not confirming yet.
        let mut s = session("me", Status::Working);
        s.status_since = Some(NOW - 40_000);
        let res = q.tick(&board_with(vec![s]), NOW);
        assert!(!res.board_changed);
        assert!(q.confirming_for("me").is_none());

        // Turn ends: transitions to Confirming and flags board_changed.
        let mut s = session("me", Status::Unread);
        s.status_since = Some(NOW - 5_000);
        let res = q.tick(&board_with(vec![s.clone()]), NOW);
        assert!(res.board_changed);
        assert!(res.auto_move.is_empty());
        let (pending_req, ready_at) = q.confirming_for("me").unwrap();
        assert_eq!(ready_at, NOW);
        let p = pending_req.pending();
        assert_eq!(p.id, "move-1");
        assert_eq!(p.label, "Move to work for Slack");
        assert_eq!(p.input.as_deref(), Some("Check #eng-ops in Slack"));
        let mv = p.move_to.unwrap();
        assert!(mv.escalates && mv.native && mv.account == "work" && mv.mcp.as_deref() == Some("Slack"));

        // Overlay lays Status::Needs onto the session via board::apply_move_ask.
        crate::board::apply_move_ask(&mut s, pending_req.at, ready_at, pending_req.label());
        assert_eq!(s.status, Status::Needs);
        assert_eq!(s.status_since, Some(NOW));
        assert_eq!(s.excerpt.as_deref(), Some("Move to work for Slack"));
        assert!(!s.asks);

        // Next tick with our own overlay still in place keeps it confirming (no churn).
        let res = q.tick(&board_with(vec![s.clone()]), NOW + 5_000);
        assert!(!res.board_changed);
        assert!(q.confirming_for("me").is_some());

        // Taking with wrong id returns None; right id removes it.
        assert!(q.take("me", "move-other").is_none());
        assert!(q.take("me", "move-1").is_some());
        assert!(q.is_empty());
    }

    #[test]
    fn move_is_cancelled_when_turn_errors_asks_question_or_user_replies() {
        let asked = NOW - 30_000;
        let mut q = Queue::default();

        // Turn ended on an error: dropped.
        q.enqueue(req("me", asked, false, false));
        let mut err_s = session("me", Status::Error);
        err_s.status_since = Some(NOW - 5_000);
        assert!(q.tick(&board_with(vec![err_s]), NOW).auto_move.is_empty());
        assert!(q.is_empty());

        // Turn ended asking a question: dropped.
        q.enqueue(req("me", asked, false, false));
        let mut ask_s = session("me", Status::Needs);
        ask_s.asks = true;
        ask_s.status_since = Some(NOW - 5_000);
        assert!(q.tick(&board_with(vec![ask_s]), NOW).auto_move.is_empty());
        assert!(q.is_empty());

        // Confirming request cancelled if user sends a new prompt.
        q.hold_for_confirm(req("me", asked, true, false), NOW - 10_000);
        let mut replied = session("me", Status::Idle);
        replied.last_prompt_at = NOW - 1_000;
        let res = q.tick(&board_with(vec![replied]), NOW);
        assert!(res.board_changed);
        assert!(q.is_empty());

        // Confirming request expires after CONFIRM_WAIT_MS.
        q.hold_for_confirm(req("me", asked, true, false), NOW - 10_000);
        let idle = session("me", Status::Needs);
        let res = q.tick(&board_with(vec![idle]), asked + CONFIRM_WAIT_MS + 1);
        assert!(res.board_changed);
        assert!(q.is_empty());
    }

    #[test]
    fn pick_mcp_account_skips_current_exhausted_and_out_of_boundary_accounts() {
        let mut cfg = Config::default();
        cfg.accounts = vec![acct("personal", "claude"), acct("work1", "claude"), acct("work2", "codex")];
        let src = &cfg.accounts[0];
        let s = Session { account: "personal".into(), title: "Investigate alert".into(), ..Session::new(Harness::Claude, "personal", "s1") };
        let services = vec![
            Service { name: "Slack".into(), tools: vec![], accounts: vec!["personal".into(), "work1".into(), "work2".into()], model: Some("sonnet".into()) },
            Service { name: "Figma".into(), tools: vec![], accounts: vec!["personal".into()], model: None },
        ];

        // Skips current account ("personal"), picks "work1".
        let pick = pick_mcp_account(&services, &Board::default(), &cfg, &s, src, "slack", None, false, false, NOW, |_| true).unwrap();
        assert_eq!(pick.account, "work1");
        assert_eq!(pick.service, "Slack");
        assert_eq!(pick.model, None, "fallback model applies only to index 0");

        // When work1 is exhausted, falls through to work2!
        let mut exhausted_s = Session::new(Harness::Claude, "work1", "lim");
        exhausted_s.status = Status::Error;
        exhausted_s.last_activity = NOW - 60_000;
        exhausted_s.limit = Some(SessionLimit { meter: Some("session".into()), at: NOW - 60_000, resets_at: Some(NOW + 30 * 60_000), ..Default::default() });
        let board = board_with(vec![exhausted_s]);
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, "slack", None, false, true, NOW, |_| true).unwrap();
        assert_eq!(pick.account, "work2");

        // When only the current account reaches the service, says so clearly.
        let err = pick_mcp_account(&services, &Board::default(), &cfg, &s, src, "figma", None, false, false, NOW, |_| true).unwrap_err().to_string();
        assert!(err.contains("already on personal"), "{err}");

        // Boundary group blocks accounts outside it.
        cfg.routing.groups.push(RoutingGroupCfg {
            name: "work-only".into(),
            strategy: RoutingStrategy::Usage,
            members: vec![GroupMemberCfg { account: "personal".into(), model: String::new(), effort: String::new() }, GroupMemberCfg { account: "work2".into(), model: String::new(), effort: String::new() }],
            boundary: true,
            decisions: None,
        });
        let pick = pick_mcp_account(&services, &Board::default(), &cfg, &s, src, "slack", None, true, false, NOW, |_| true).unwrap();
        assert_eq!(pick.account, "work2", "skips work1 outside boundary and picks work2 inside boundary");

        // Unknown service lists reachable services.
        let err = pick_mcp_account(&services, &Board::default(), &cfg, &s, src, "linear", None, false, false, NOW, |_| true).unwrap_err().to_string();
        assert!(err.contains("Slack, Figma"), "{err}");
    }

    #[test]
    fn escalates_to_checks_source_mode_against_target_account() {
        let dir = crate::store::test_dir("agentmove-escalates");
        std::fs::write(dir.join("settings.json"), r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#).unwrap();
        let src_acct = acct("claude-ask", "claude");
        let mut target_acct = acct("claude-bypass", "claude");
        target_acct.home = dir.to_string_lossy().into_owned();

        let mut ask_session = Session::new(Harness::Claude, "claude-ask", "s1");
        ask_session.mode = Some(SessionMode::new(ModeKind::Asks, "Default", ""));
        assert!(escalates_to(&ask_session, &src_acct, &target_acct, &dir));

        let mut skip_session = Session::new(Harness::Claude, "claude-ask", "s2");
        skip_session.mode = Some(SessionMode::new(ModeKind::Skips, "Bypass", ""));
        assert!(!escalates_to(&skip_session, &src_acct, &target_acct, &dir));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
