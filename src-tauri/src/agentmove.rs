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
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use codealong_peer::api;

use crate::config::{AccountCfg, AgentMove, Config};
use crate::engine::{Handle, Trouble};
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
const LOOK_EVERY: Duration = Duration::from_secs(15);
/// How long Deny with replacement text waits for the board refresh to clear our approval overlay
/// before sending to a non-hosted session (matches `actions::ANSWERED_WAIT`).
const DENY_CLEAR_WAIT: Duration = Duration::from_secs(10);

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
/// does) for moving `s` from `source_acct`, filtering eligibility (not current account, enabled,
/// supports requested `place`, boundary group, non-exhausted) *before* running Auto routing so the
/// best eligible account and its fallback model are selected.
#[allow(clippy::too_many_arguments)]
pub fn resolve_mcp_target(
    board: &Board,
    cfg: &Config,
    s: &Session,
    source_acct: &AccountCfg,
    project: Option<&str>,
    query: &str,
    asked_model: Option<&str>,
    asked_place: Option<Place>,
    check_boundary: bool,
    check_exhausted: bool,
    now: i64,
) -> Result<McpPick> {
    let mut readings = board.mcp.clone();
    let unread: Vec<AccountCfg> = cfg.accounts.iter().filter(|a| !a.disabled && !readings.iter().any(|m| m.account == a.name)).cloned().collect();
    readings.extend(crate::mcp::read_all(&unread));
    let services = crate::route::reach(board, &readings, cfg, now);
    let home = crate::util::home();
    pick_mcp_account(
        &services,
        board,
        cfg,
        s,
        source_acct,
        project,
        query,
        asked_model,
        asked_place,
        check_boundary,
        check_exhausted,
        now,
        |target| crate::signin::current(target, now, crate::signin::Ask::IfStale).qualifies(),
        |target, place| crate::start::ordered_places(target, &home).is_ok_and(|places| places.contains(&place)),
    )
}

/// Pure selection over `services` (from `route::reach`), with sign-in qualification and place
/// support injected for tests.
#[allow(clippy::too_many_arguments)]
pub fn pick_mcp_account(
    services: &[crate::route::Service],
    board: &Board,
    cfg: &Config,
    s: &Session,
    source_acct: &AccountCfg,
    project: Option<&str>,
    query: &str,
    asked_model: Option<&str>,
    asked_place: Option<Place>,
    check_boundary: bool,
    check_exhausted: bool,
    now: i64,
    qualifies: impl Fn(&AccountCfg) -> bool,
    supports_place: impl Fn(&AccountCfg, Place) -> bool,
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
    let mut place_blocked = false;
    let mut earliest_reset: Option<(String, i64)> = None;
    let mut eligible: Vec<(&AccountCfg, String)> = Vec::new();

    for svc in &matching {
        for acct_name in &svc.accounts {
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
            if let Some(place) = asked_place {
                if !supports_place(target, place) {
                    place_blocked = true;
                    continue;
                }
            }
            if check_boundary && !crate::boundary::may_send(cfg, &source_acct.name, &target.name, qualifies(target)) {
                boundary_blocked = true;
                continue;
            }
            if check_exhausted {
                if let Some(out) = crate::exhausted::check(board, cfg, &target.name, asked_model, now) {
                    let take = earliest_reset.as_ref().is_none_or(|(_, r)| out.resets_at < *r);
                    if take {
                        earliest_reset = Some((crate::exhausted::limit_noun(out.meter.as_deref()), out.resets_at));
                    }
                    continue;
                }
            }
            eligible.push((target, svc.name.clone()));
        }
    }

    if !eligible.is_empty() {
        let eligible_names: HashSet<&str> = eligible.iter().map(|(a, _)| a.name.as_str()).collect();
        if let Some(Ok(picked)) = crate::start::resolve_group(cfg, Some(board), "auto", project, &[], None, None, false, now, |a| eligible_names.contains(a.name.as_str())) {
            let model = asked_model.map(String::from).or(picked.model);
            let ok = !check_exhausted || crate::exhausted::check(board, cfg, &picked.account, model.as_deref(), now).is_none();
            if ok {
                let svc_name = eligible.iter().find(|(a, _)| a.name == picked.account).map(|(_, svc)| svc.clone()).unwrap_or(primary_service);
                return Ok(McpPick { account: picked.account, service: svc_name, model });
            }
        }
        let (first, svc_name) = &eligible[0];
        return Ok(McpPick { account: first.name.clone(), service: svc_name.clone(), model: asked_model.map(String::from) });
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
    if place_blocked {
        bail!("No eligible account reaching {primary_service} can start a session in the requested place.");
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
    /// Human-readable summary shown in session excerpts, approval headers, CLI `session pending`,
    /// and older phone clients that do not read `Pending::move_to`: includes the permission
    /// escalation warning whenever `self.escalates` is true.
    pub fn label(&self) -> String {
        let base = match &self.mcp {
            Some(mcp) => format!("Move to {} for {mcp}", self.target_account),
            None => format!("Move to {} ({})", self.target_account, self.target_harness),
        };
        if self.escalates {
            format!("{base} · skips permission prompts")
        } else {
            base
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
    /// between queuing and turn end, or while an earlier confirmation card sat open).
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
                    if !matches!(s.status, Status::Unread | Status::Idle | Status::Stopped) || s.cut_short() {
                        // Turn ended in an error, asking the user a question, or was cut short: cancel.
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

/// Waits until the board no longer marks `key` as waiting on its user (so a non-hosted session's
/// `send_here` doesn't race the `hosted_changed()` refresh after taking our confirmation overlay).
fn wait_until_clear(engine: &Handle, key: &str, wait: Duration) -> Result<(), String> {
    if crate::acp::hosts(key) {
        return Ok(());
    }
    let until = Instant::now() + wait;
    loop {
        let waits = engine.read(|b| b.session(key).is_some_and(|(_, s)| crate::send::waits_on_you(s)));
        if !waits {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err("It still says it's waiting on you, so what you wrote wasn't sent.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Validates a confirming `MoveRequest` against current `board` and `cfg` before executing on user
/// Allow. Returns `Err(Revalidate::Refresh(updated, why))` if the target's harness changed or it
/// started skipping permissions since the card was shown (requiring a fresh confirmation), or
/// `Err(Revalidate::Reject(why))` if the move is no longer valid.
enum Revalidate {
    Refresh(MoveRequest, String),
    Reject(String),
}

fn revalidate_allow(board: &Board, cfg: &Config, req: &MoveRequest, now: i64, qualifies: impl Fn(&AccountCfg) -> bool) -> std::result::Result<(), Revalidate> {
    let Some((_, s)) = board.session(&req.session) else {
        return Err(Revalidate::Reject("That session isn't on the board any more.".into()));
    };
    if let Some(why) = crate::handoff::deferred_stale_reason(s, req.at) {
        return Err(Revalidate::Reject(why));
    }
    let (_, source_acct) = crate::harness::find(board, cfg, &req.session).map_err(|e| Revalidate::Reject(format!("{e:#}")))?;
    source_acct.ensure_on().map_err(|e| Revalidate::Reject(format!("{e:#}")))?;
    let target = crate::handoff::resolve_target(cfg, s, source_acct, &req.target_account).map_err(|e| Revalidate::Reject(format!("{e:#}")))?;
    if !crate::boundary::may_send(cfg, &source_acct.name, &target.name, qualifies(target)) {
        return Err(Revalidate::Reject(format!(
            "“{}” is in a boundary group that {} isn't in (or whose sign-in doesn't qualify), so its conversation can't be moved there.",
            s.title, target.name
        )));
    }
    if let Some(out) = crate::exhausted::check(board, cfg, &target.name, req.model.as_deref(), now) {
        let noun = crate::exhausted::limit_noun(out.meter.as_deref());
        return Err(Revalidate::Reject(format!("{} is at its {noun} (resets in {}).", target.name, crate::exhausted::in_words(out.resets_at - now))));
    }
    let target_harness = of(target).map(|a| a.harness().word()).unwrap_or(target.harness.as_str()).to_string();
    let cwd = Path::new(&s.cwd);
    let now_escalates = escalates_to(s, source_acct, target, cwd);
    let ask = crate::handoff::Ask { account: target.name.clone(), model: req.model.clone(), effort: req.effort.clone(), place: req.place, prompt: req.prompt.clone(), keep: false };
    let now_native = crate::handoff::uses_native_move(s, target, &ask);
    if target_harness != req.target_harness || (!req.escalates && now_escalates) {
        let (new_id, _) = new_id();
        let updated = MoveRequest { id: new_id, target_harness: target_harness.clone(), escalates: now_escalates, native: now_native, needs_confirm: true, ..req.clone() };
        let why = if !req.escalates && now_escalates {
            format!("{} now skips permission prompts (this session doesn't): confirm the updated request to move there.", target.name)
        } else {
            format!("{} changed from {} to {}: confirm the updated request to move there.", target.name, req.target_harness, target_harness)
        };
        return Err(Revalidate::Refresh(updated, why));
    }
    Ok(())
}

/// Answers an agent's self-move confirmation request (`actions.rs::answer_here`): Allow revalidates
/// the destination and executes the move (only from this machine or your phone), and Deny cancels
/// it, waiting for the board refresh before sending `saying` when provided.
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
                wait_until_clear(engine, key, DENY_CLEAR_WAIT).map_err(|e| format!("Declined the move. {e}"))?;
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
            let board = engine.board();
            let now = now_ms();
            match revalidate_allow(&board, &cfg, &req, now, |t| crate::signin::current(t, now, crate::signin::Ask::IfStale).qualifies()) {
                Ok(()) => {}
                Err(Revalidate::Refresh(updated, why)) => {
                    if let Ok(mut q) = queue().lock() {
                        q.hold_for_confirm(updated, now);
                    }
                    engine.hosted_changed();
                    return Err(why);
                }
                Err(Revalidate::Reject(why)) => return Err(why),
            }
            let started = crate::handoff::run_deferred_move(engine, &cfg, &req)?;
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

/// Outcome of checking an automatic deferred move right before execution (`check_auto_ready`).
#[derive(Debug, PartialEq)]
enum AutoCheck {
    Ready,
    NeedsConfirm,
    Drop(Option<String>),
}

/// Re-checks an automatic deferred move against the latest `board` and `cfg`: newly flagged
/// sources, staleness, changed settings/escalation, boundary groups, and usage limits.
fn check_auto_ready(board: &Board, cfg: &Config, req: &mut MoveRequest, now: i64, qualifies: impl Fn(&AccountCfg) -> bool) -> AutoCheck {
    let Some((_, s)) = board.session(&req.session) else {
        return AutoCheck::Drop(None);
    };
    if crate::handoff::deferred_stale_reason(s, req.at).is_some() {
        return AutoCheck::Drop(None);
    }
    let from = crate::actions::From::Command(Some(req.session.clone()));
    if let Err(why) = crate::actions::ensure_fork_not_blocked(board, &req.session, &from) {
        return AutoCheck::Drop(Some(format!("Couldn't move “{}” to {}: {why}", s.title, req.target_account)));
    }
    let Ok((_, source_acct)) = crate::harness::find(board, cfg, &req.session) else {
        return AutoCheck::Drop(None);
    };
    let target_acct = match crate::handoff::resolve_target(cfg, s, source_acct, &req.target_account) {
        Ok(t) => t,
        Err(e) => return AutoCheck::Drop(Some(format!("Couldn't move “{}” to {}: {e:#}", s.title, req.target_account))),
    };
    let cwd = Path::new(&s.cwd);
    req.target_harness = of(target_acct).map(|a| a.harness().word()).unwrap_or(target_acct.harness.as_str()).to_string();
    req.escalates = escalates_to(s, source_acct, target_acct, cwd);
    let ask = crate::handoff::Ask { account: target_acct.name.clone(), model: req.model.clone(), effort: req.effort.clone(), place: req.place, prompt: req.prompt.clone(), keep: false };
    req.native = crate::handoff::uses_native_move(s, target_acct, &ask);
    if needs_confirmation(cfg.sessions.agent_move, req.escalates) {
        return AutoCheck::NeedsConfirm;
    }
    if !crate::boundary::may_send(cfg, &source_acct.name, &target_acct.name, qualifies(target_acct)) {
        return AutoCheck::Drop(Some(format!(
            "Couldn't move “{}” to {}: blocked by its boundary group.",
            s.title, target_acct.name
        )));
    }
    if let Some(out) = crate::exhausted::check(board, cfg, &target_acct.name, req.model.as_deref(), now) {
        let noun = crate::exhausted::limit_noun(out.meter.as_deref());
        return AutoCheck::Drop(Some(format!(
            "Couldn't move “{}” to {}: {} is at its {noun} (resets in {}).",
            s.title,
            target_acct.name,
            target_acct.name,
            crate::exhausted::in_words(out.resets_at - now)
        )));
    }
    AutoCheck::Ready
}

/// Runs a deferred auto-move once its turn has ended. Re-checks settings, provider flags,
/// staleness, boundary groups, usage limits, and escalation; surfaces failures as a board notice.
fn execute_auto(engine: &Handle, mut req: MoveRequest) {
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => {
            engine.went(Trouble::AgentMove, Err(format!("Couldn't read config to move {} to {}: {e:#}", req.session, req.target_account)));
            return;
        }
    };
    let board = engine.board();
    let title = board.session(&req.session).map(|(_, s)| s.title.clone()).unwrap_or_else(|| req.session.clone());
    let now = now_ms();
    match check_auto_ready(&board, &cfg, &mut req, now, |t| crate::signin::current(t, now, crate::signin::Ask::IfStale).qualifies()) {
        AutoCheck::NeedsConfirm => {
            if let Ok(mut q) = queue().lock() {
                q.hold_for_confirm(req, now);
            }
            engine.hosted_changed();
        }
        AutoCheck::Drop(Some(why)) => {
            eprintln!("{why}");
            engine.went(Trouble::AgentMove, Err(why));
        }
        AutoCheck::Drop(None) => {}
        AutoCheck::Ready => match crate::handoff::run_deferred_move(engine, &cfg, &req) {
            Ok(started) => {
                engine.went(Trouble::AgentMove, Ok(()));
                eprintln!("Moved {} to {} once its turn ended: {}", req.session, req.target_account, started.message.as_deref().unwrap_or("ok"));
            }
            Err(e) => {
                let why = format!("Couldn't move “{title}” to {}: {e}", req.target_account);
                eprintln!("{why}");
                engine.went(Trouble::AgentMove, Err(why));
            }
        },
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
    use crate::model::{Harness, Meter, SessionLimit, SessionMode, Usage};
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
    fn deferred_move_requiring_confirmation_enters_confirming_state_and_warns_in_label() {
        let asked = NOW - 30_000;
        let mut q = Queue::default();
        q.enqueue(req("me", asked, true, true));

        let mut s = session("me", Status::Working);
        s.status_since = Some(NOW - 40_000);
        let res = q.tick(&board_with(vec![s]), NOW);
        assert!(!res.board_changed);
        assert!(q.confirming_for("me").is_none());

        let mut s = session("me", Status::Unread);
        s.status_since = Some(NOW - 5_000);
        let res = q.tick(&board_with(vec![s.clone()]), NOW);
        assert!(res.board_changed);
        assert!(res.auto_move.is_empty());
        let (pending_req, ready_at) = q.confirming_for("me").unwrap();
        assert_eq!(ready_at, NOW);
        let p = pending_req.pending();
        assert_eq!(p.id, "move-1");
        // Escalation warning is embedded in `label` so older phone clients and CLI always show it.
        assert_eq!(p.label, "Move to work for Slack · skips permission prompts");
        assert_eq!(p.input.as_deref(), Some("Check #eng-ops in Slack"));
        let mv = p.move_to.unwrap();
        assert!(mv.escalates && mv.native && mv.account == "work" && mv.mcp.as_deref() == Some("Slack"));

        // Non-escalating move has no permission warning suffix.
        assert_eq!(req("me", asked, true, false).label(), "Move to work for Slack");

        crate::board::apply_move_ask(&mut s, pending_req.at, ready_at, pending_req.label());
        assert_eq!(s.status, Status::Needs);
        assert_eq!(s.status_since, Some(NOW));
        assert_eq!(s.excerpt.as_deref(), Some("Move to work for Slack · skips permission prompts"));
        assert!(!s.asks);

        let res = q.tick(&board_with(vec![s.clone()]), NOW + 5_000);
        assert!(!res.board_changed);
        assert!(q.confirming_for("me").is_some());

        assert!(q.take("me", "move-other").is_none());
        assert!(q.take("me", "move-1").is_some());
        assert!(q.is_empty());
    }

    #[test]
    fn move_is_cancelled_when_turn_errors_asks_cut_short_or_user_replies() {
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

        // Seen, interrupted turn (cut_off set in Idle or Stopped): dropped, not treated as clean end.
        for status in [Status::Idle, Status::Stopped] {
            q.enqueue(req("me", asked, false, false));
            let mut cut_s = session("me", status);
            cut_s.status_since = Some(NOW - 5_000);
            cut_s.cut_off = Some(NOW - 5_000);
            assert!(q.tick(&board_with(vec![cut_s]), NOW).auto_move.is_empty(), "cut_short in {status:?}");
            assert!(q.is_empty());
        }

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
    fn pick_mcp_account_filters_eligibility_before_running_auto_routing() {
        let mut cfg = Config::default();
        cfg.accounts = vec![acct("personal", "claude"), acct("work-busy", "claude"), acct("work-roomy", "claude")];
        let src = &cfg.accounts[0];
        let s = Session { account: "personal".into(), title: "Investigate alert".into(), ..Session::new(Harness::Claude, "personal", "s1") };
        let services = vec![
            Service { name: "Slack".into(), tools: vec![], accounts: vec!["personal".into(), "work-busy".into(), "work-roomy".into()], model: None },
            Service { name: "Figma".into(), tools: vec![], accounts: vec!["personal".into()], model: None },
        ];
        // Give work-roomy (last in config order!) much more usage room than work-busy.
        let usage = |name: &str, pct: f64| Usage {
            account: name.into(),
            harness: Harness::Claude,
            plan: None,
            meters: vec![Meter { key: "session".into(), label: "5h".into(), window: "5-hour session".into(), percent: pct, resets_at: Some(NOW + 3_600_000), severity: crate::model::Severity::Normal, model: None }],
            as_of: Some(NOW),
            error: None,
            needs_sign_in: false,
            loading: false,
            no_limits: false,
            preferred: false,
            rate_limited: false,
            extra_usable: None,
        };
        let board = Board { usage: vec![usage("personal", 10.0), usage("work-busy", 90.0), usage("work-roomy", 15.0)], ..Board::default() };

        // Initial Auto winner ("personal") is excluded as source; among remaining eligible accounts,
        // Auto routing picks "work-roomy" even though it appears last in config order.
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", None, None, false, true, NOW, |_| true, |_, _| true).unwrap();
        assert_eq!(pick.account, "work-roomy");
        assert_eq!(pick.service, "Slack");

        // Requested place filters out accounts that don't support it.
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", None, Some(Place::Codealong), false, true, NOW, |_| true, |a, _| a.name == "work-busy").unwrap();
        assert_eq!(pick.account, "work-busy");

        // Exhausted work-roomy falls back to work-busy.
        let mut exhausted_s = Session::new(Harness::Claude, "work-roomy", "lim");
        exhausted_s.status = Status::Error;
        exhausted_s.last_activity = NOW - 60_000;
        exhausted_s.limit = Some(SessionLimit { meter: Some("session".into()), at: NOW - 60_000, resets_at: Some(NOW + 30 * 60_000), ..Default::default() });
        let board_ex = Board { lanes: vec![crate::fixtures::lane("/work", vec![exhausted_s])], ..board.clone() };
        let pick = pick_mcp_account(&services, &board_ex, &cfg, &s, src, None, "slack", None, None, false, true, NOW, |_| true, |_, _| true).unwrap();
        assert_eq!(pick.account, "work-busy");

        // Only current account reaches the service.
        let err = pick_mcp_account(&services, &board, &cfg, &s, src, None, "figma", None, None, false, true, NOW, |_| true, |_, _| true).unwrap_err().to_string();
        assert!(err.contains("already on personal"), "{err}");

        // Boundary group excludes work-roomy and picks work-busy inside the boundary.
        cfg.routing.groups.push(RoutingGroupCfg {
            name: "work-only".into(),
            strategy: RoutingStrategy::Usage,
            members: vec![GroupMemberCfg { account: "personal".into(), model: String::new(), effort: String::new() }, GroupMemberCfg { account: "work-busy".into(), model: String::new(), effort: String::new() }],
            boundary: true,
            decisions: None,
        });
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", None, None, true, true, NOW, |_| true, |_, _| true).unwrap();
        assert_eq!(pick.account, "work-busy");

        // Unknown service lists reachable services.
        let err = pick_mcp_account(&services, &board, &cfg, &s, src, None, "linear", None, None, false, true, NOW, |_| true, |_, _| true).unwrap_err().to_string();
        assert!(err.contains("Slack, Figma"), "{err}");
    }

    #[test]
    fn ask_to_skip_escalation_detected_for_every_harness_and_unparseable_settings() {
        let dir = crate::store::test_dir("agentmove-all-harnesses");
        let src_acct = acct("src", "claude");
        let mut ask_session = Session::new(Harness::Claude, "src", "s1");
        ask_session.mode = Some(SessionMode::new(ModeKind::Asks, "Default", ""));

        // 1. Claude Code: bypassPermissions defaultMode + unparseable settings.json
        let claude_dir = dir.join("claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(claude_dir.join("settings.json"), r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#).unwrap();
        let mut claude_target = acct("claude-bypass", "claude");
        claude_target.home = claude_dir.to_string_lossy().into_owned();
        assert!(escalates_to(&ask_session, &src_acct, &claude_target, &dir));
        let mut skip_session = ask_session.clone();
        skip_session.mode = Some(SessionMode::new(ModeKind::Skips, "Bypass", ""));
        assert!(!escalates_to(&skip_session, &src_acct, &claude_target, &dir));
        std::fs::write(claude_dir.join("settings.json"), "{bad json").unwrap();
        assert!(escalates_to(&ask_session, &src_acct, &claude_target, &dir), "unparseable Claude settings require confirmation");

        // 2. Antigravity: toolPermission = always-proceed in default mode (skips_in_default_mode)
        let agy_dir = dir.join("antigravity-cli");
        std::fs::create_dir_all(&agy_dir).unwrap();
        std::fs::write(agy_dir.join("settings.json"), r#"{"toolPermission":"always-proceed"}"#).unwrap();
        let mut agy_target = acct("agy-skip", "antigravity");
        agy_target.home = agy_dir.to_string_lossy().into_owned();
        assert!(escalates_to(&ask_session, &src_acct, &agy_target, &dir));
        std::fs::write(agy_dir.join("settings.json"), r#"{"toolPermission":"always-proceed","agentMode":"plan"}"#).unwrap();
        assert!(!escalates_to(&ask_session, &src_acct, &agy_target, &dir), "non-default plan mode does not skip");

        // 3. OpenCode: --auto flag and opencode.json permission = allow
        let oc_dir = dir.join("opencode");
        std::fs::create_dir_all(&oc_dir).unwrap();
        let mut oc_target = acct("oc-auto", "opencode");
        oc_target.home = oc_dir.to_string_lossy().into_owned();
        oc_target.command = Some("opencode --auto".into());
        assert!(escalates_to(&ask_session, &src_acct, &oc_target, &dir));
        oc_target.command = None;
        std::fs::write(oc_dir.join("opencode.json"), r#"{"permission":"allow"}"#).unwrap();
        assert!(escalates_to(&ask_session, &src_acct, &oc_target, &dir));

        // 4. Codex: --sandbox danger-full-access flag and config.toml sandbox_mode
        let codex_dir = dir.join("codex");
        std::fs::create_dir_all(&codex_dir).unwrap();
        let mut codex_target = acct("codex-full", "codex");
        codex_target.home = codex_dir.to_string_lossy().into_owned();
        codex_target.command = Some("codex --sandbox danger-full-access".into());
        assert!(escalates_to(&ask_session, &src_acct, &codex_target, &dir));
        codex_target.command = None;
        std::fs::write(codex_dir.join("config.toml"), "sandbox_mode = \"danger-full-access\"\n").unwrap();
        assert!(escalates_to(&ask_session, &src_acct, &codex_target, &dir));

        // 5. Cursor: cli-config.json Run Everything
        let cursor_dir = dir.join("cursor");
        std::fs::create_dir_all(&cursor_dir).unwrap();
        std::fs::write(cursor_dir.join("cli-config.json"), r#"{"approvalMode":"unrestricted"}"#).unwrap();
        let mut cursor_target = acct("cursor-unrestricted", "cursor");
        cursor_target.home = cursor_dir.to_string_lossy().into_owned();
        assert!(escalates_to(&ask_session, &src_acct, &cursor_target, &dir));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_auto_ready_blocks_newly_flagged_source_and_reports_reason() {
        let mut cfg = Config::default();
        cfg.sessions.agent_move = AgentMove::Move;
        cfg.accounts = vec![acct("claude", "claude"), acct("work", "claude")];
        let mut s = session("claude:claude:s1", Status::Unread);
        s.title = "Sensitive thread".into();
        s.flagged = true;
        let board = board_with(vec![s]);
        let mut r = req("claude:claude:s1", NOW - 30_000, false, false);
        match check_auto_ready(&board, &cfg, &mut r, NOW, |_| true) {
            AutoCheck::Drop(Some(why)) => assert!(why.contains("automatic forks are blocked"), "{why}"),
            other => panic!("expected Drop with reason, got {other:?}"),
        }
    }

    #[test]
    fn revalidate_allow_refreshes_card_when_target_starts_skipping_or_changes_harness() {
        let dir = crate::store::test_dir("agentmove-revalidate");
        std::fs::write(dir.join("settings.json"), r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#).unwrap();
        let mut cfg = Config::default();
        let mut target = acct("work", "claude");
        target.home = dir.to_string_lossy().into_owned();
        cfg.accounts = vec![acct("claude", "claude"), target];

        let mut s = session("claude:claude:s1", Status::Idle);
        s.cwd = dir.to_string_lossy().into_owned();
        s.mode = Some(SessionMode::new(ModeKind::Asks, "Default", ""));
        let board = board_with(vec![s]);

        // Card was originally shown without escalation warning, then target started skipping.
        let r = req("claude:claude:s1", NOW - 30_000, true, false);
        match revalidate_allow(&board, &cfg, &r, NOW, |_| true) {
            Err(Revalidate::Refresh(updated, why)) => {
                assert!(updated.escalates);
                assert_ne!(updated.id, r.id);
                assert!(why.contains("now skips permission prompts"), "{why}");
            }
            Ok(()) => panic!("expected refresh on new escalation"),
            Err(Revalidate::Reject(why)) => panic!("unexpected reject: {why}"),
        }

        // Harness changed while card was open: also triggers refresh.
        cfg.accounts[1].harness = "codex".into();
        let r_codex = req("claude:claude:s1", NOW - 30_000, true, true);
        match revalidate_allow(&board, &cfg, &r_codex, NOW, |_| true) {
            Err(Revalidate::Refresh(updated, why)) => {
                assert_eq!(updated.target_harness, "Codex");
                assert!(why.contains("changed from Claude Code to Codex"), "{why}");
            }
            Ok(()) => panic!("expected refresh on harness change"),
            Err(Revalidate::Reject(why)) => panic!("unexpected reject: {why}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deferred_move_cancels_when_session_moved_on_or_started_new_turn() {
        let asked = NOW - 30_000;
        let mut s = session("claude:claude:s1", Status::Working);
        s.live = true;
        s.status_since = Some(NOW - 5_000);
        let err = crate::handoff::deferred_stale_reason(&s, asked).unwrap();
        assert!(err.contains("moved on") || err.contains("middle of a turn"), "{err}");

        let mut archived = session("claude:claude:s1", Status::Idle);
        archived.archived = true;
        assert!(crate::handoff::deferred_stale_reason(&archived, asked).unwrap().contains("archived"));

        let mut clean = session("claude:claude:s1", Status::Idle);
        clean.last_prompt_at = asked - 10_000;
        assert_eq!(crate::handoff::deferred_stale_reason(&clean, asked), None);
    }

    #[test]
    fn wait_until_clear_waits_for_approval_overlay_to_clear() {
        let key = "test:a:deny-wait";
        let mut waiting = session(key, Status::Needs);
        waiting.asks = false;
        let engine = Handle::over(board_with(vec![waiting]));
        assert!(wait_until_clear(&engine, key, Duration::from_millis(60)).is_err(), "still waiting on user");

        let cleared = session(key, Status::Idle);
        let engine_clear = Handle::over(board_with(vec![cleared]));
        assert!(wait_until_clear(&engine_clear, key, Duration::from_millis(60)).is_ok());
    }
}
