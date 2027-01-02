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
//!
//! A bot's session whose account hit a usage limit is proposed a move the same way, straight to
//! confirmation, to another account of the bot's routing group (bots/switch.rs `proposals`,
//! asked each tick): it says why (`MoveRequest::why`), lapses once the limit lifts (`until`), and
//! once denied isn't asked again until its account is refused again (`Queue::declined`). Left
//! unanswered while nobody's at this machine, the bot makes it by itself (`night_moves`, by
//! bots/switch.rs `moves_itself`).
//!
//! One whose account is signed out moves itself without being asked first, unless config.toml says
//! to ask (bots/switch.rs `off_signed_out`), once two reads of the account say so: the first the
//! engine's, begun after the refused turn ended (`leave_signed_out`), and one of its own at least
//! `SETTLES_MS` later, straight before it goes (`look_again`). From the first on, what's sent to
//! its bot waits, to go to it where it goes on (`Queue::holds`).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{bail, Result};
use codealong_peer::api;

use crate::bots::switch::{self, Off};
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
/// How long after the read that found a bot's account signed out it's read once more, before the
/// bot moves off it or you're asked to have it. A renewal that lost a race is renewed within half
/// a minute by the process that won it, and a read can fail alone (a keychain that didn't answer
/// in time): neither lasts this long, and the read itself is up to five minutes behind the turn.
const SETTLES_MS: i64 = 2 * 60_000;
/// How long after a bot moved itself off a signed-out account it doesn't move itself back there.
const JUST_LEFT_MS: i64 = 60 * 60_000;
/// How long after a bot at a usage limit is started afresh it isn't asked about the session it had:
/// its new one takes that long to start at most, and is waited for longer where it's yet to show.
const AFRESH_MS: i64 = 2 * 60_000;
/// How often the background clock checks between published boards.
const LOOK_EVERY: Duration = Duration::from_secs(15);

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

/// Whether moving `s` (on `source_acct`) to `target_acct` in `cwd` at `place` would escalate
/// permissions from a session that does not skip permission prompts to an account that starts
/// skipping them (or uses a custom `account.acp` launcher for a hosted target whose permission
/// behavior cannot be established).
pub fn escalates_to(s: &Session, source_acct: &AccountCfg, target_acct: &AccountCfg, cwd: &Path, place: Place) -> bool {
    let source_skips = s.mode.as_ref().is_some_and(|m| m.kind == ModeKind::Skips)
        || adapter(s.harness).skips_permission_prompts(&Ctx::of(source_acct), s);
    if source_skips {
        return false;
    }
    if place == Place::Codealong && target_acct.acp.as_deref().is_some_and(|c| !c.trim().is_empty()) {
        return true;
    }
    let target_skips = of(target_acct).is_some_and(|a| a.starts_skipping_permissions(target_acct, cwd, place));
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
/// supports requested `place` and `asked_model`, boundary group) *before* running Auto routing,
/// and checking model-specific exhaustion on the actual model each candidate would launch on.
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
        |target, model| of(target).is_some_and(|a| a.takes_model() && a.offers_model(target, model)),
    )
}

/// Pure selection over `services` (from `route::reach`), with sign-in qualification, place
/// support, and model support injected for tests.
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
    supports_model: impl Fn(&AccountCfg, &str) -> bool,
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
    let mut model_blocked = false;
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
            if let Some(m) = asked_model {
                if !supports_model(target, m) {
                    model_blocked = true;
                    continue;
                }
            }
            if check_boundary && !crate::boundary::may_send(cfg, &source_acct.name, &target.name, qualifies(target)) {
                boundary_blocked = true;
                continue;
            }
            eligible.push((target, svc.name.clone()));
        }
    }

    // Iteratively run Auto routing over the remaining eligible accounts, checking model-specific
    // exhaustion on the actual model each candidate would launch on (so an account whose default
    // model is exhausted can still win on its routing group's or Auto's fallback model).
    let mut remaining: HashSet<String> = eligible.iter().map(|(a, _)| a.name.clone()).collect();
    while !remaining.is_empty() {
        let Some(Ok(picked)) = crate::start::resolve_group(cfg, Some(board), "auto", project, &[], asked_model, None, false, now, |a| remaining.contains(&a.name)) else {
            break;
        };
        let model = asked_model.map(String::from).or(picked.model);
        if check_exhausted {
            if let Some(out) = crate::exhausted::check(board, cfg, &picked.account, model.as_deref(), now) {
                if earliest_reset.as_ref().is_none_or(|(_, r)| out.resets_at < *r) {
                    earliest_reset = Some((crate::exhausted::limit_noun(out.meter.as_deref()), out.resets_at));
                }
                remaining.remove(&picked.account);
                continue;
            }
        }
        let svc_name = eligible.iter().find(|(a, _)| a.name == picked.account).map(|(_, svc)| svc.clone()).unwrap_or(primary_service);
        return Ok(McpPick { account: picked.account, service: svc_name, model });
    }

    // Fallback when Auto routing doesn't cover remaining eligible candidates (e.g. a configured
    // Auto group that omits one of the accounts reaching the MCP): check exhaustion per remaining
    // eligible candidate (which already satisfied place, model, and boundary filters).
    for (target, svc_name) in &eligible {
        if !remaining.contains(&target.name) {
            continue;
        }
        if check_exhausted {
            if let Some(out) = crate::exhausted::check(board, cfg, &target.name, asked_model, now) {
                if earliest_reset.as_ref().is_none_or(|(_, r)| out.resets_at < *r) {
                    earliest_reset = Some((crate::exhausted::limit_noun(out.meter.as_deref()), out.resets_at));
                }
                continue;
            }
        }
        return Ok(McpPick { account: target.name.clone(), service: svc_name.clone(), model: asked_model.map(String::from) });
    }

    if let Some((noun, resets_at)) = earliest_reset {
        bail!(
            "Every account that reaches {primary_service} is at its {noun} (earliest resets in {}).",
            crate::exhausted::in_words(resets_at - now)
        );
    }
    if boundary_blocked {
        bail!("“{}” is in a boundary that doesn't include any eligible account reaching {primary_service}.", s.title);
    }
    if model_blocked {
        bail!(
            "No eligible account reaching {primary_service} offers model {}.",
            asked_model.unwrap_or_default()
        );
    }
    if place_blocked {
        bail!("No eligible account reaching {primary_service} can start a session in the requested place.");
    }
    if let Some(svc_name) = already_here {
        bail!("“{}” is already on {}, which reaches {svc_name}.", s.title, source_acct.name);
    }
    bail!("No other enabled account reaches {primary_service}.");
}

/// Whether `target` currently reaches the MCP server/connector `mcp_name`, using `board.mcp` when
/// available or reading `target`'s MCP servers directly.
pub fn account_reaches_mcp(board: &Board, target: &AccountCfg, mcp_name: &str) -> bool {
    let want = crate::mcp::key(mcp_name);
    if want.is_empty() {
        return true;
    }
    if let Some(reading) = board.mcp.iter().find(|m| m.account == target.name) {
        return reading.servers.iter().any(|s| crate::mcp::key(&s.name).contains(&want));
    }
    crate::mcp::read(target).servers.iter().any(|s| crate::mcp::key(&s.name).contains(&want))
}

/// A deferred self-move request queued by an agent (`codealong session handoff me`), or a move
/// Codealong proposes for a bot's session at a usage limit (bots/switch.rs).
#[derive(Debug, Clone, Default, PartialEq)]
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
    /// Why Codealong proposes it, said after where it goes: a bot's account at its usage limit, or
    /// signed out (bots/switch.rs), which only such a move has.
    pub why: Option<String>,
    /// When the turn ended that its account's sign-in stopped, for one made or proposed because
    /// that account is signed out: it stands while that does (bots/switch.rs `still_signed_out`).
    pub signed_out: Option<i64>,
    /// When it lapses unanswered: as the limit it's proposed for lifts, where that's known.
    pub until: Option<i64>,
}

impl MoveRequest {
    /// Human-readable summary shown in session excerpts, approval headers, CLI `session pending`,
    /// and older phone clients that do not read `Pending::move_to`: includes the permission
    /// escalation warning whenever `self.escalates` is true.
    pub fn label(&self) -> String {
        let base = match (&self.mcp, &self.why) {
            (Some(mcp), _) => format!("Move to {} for {mcp}", self.target_account),
            (None, Some(why)) => format!("Move to {} ({}): {why}", self.target_account, self.target_harness),
            (None, None) => format!("Move to {} ({})", self.target_account, self.target_harness),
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
    /// Its bot's account read signed out at `read` (when that read began), and is read once more
    /// `SETTLES_MS` later, before the bot moves itself or you're asked (`leave_signed_out`).
    Settling { read: i64 },
    /// That second read is out (`look_again`).
    Looking,
    /// Left unanswered, or off a signed-out account, its bot is making it (bots/switch.rs
    /// `moves_itself`, `off_signed_out`): it isn't put to you meanwhile, nor proposed again, and
    /// goes to you if it doesn't go (`Queue::put_back`).
    Making { ready_at: i64 },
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
    /// When you last turned down a move proposed for a session at a usage limit, or on an account
    /// signed out, by its key: not asked again until its account is refused after that.
    declined: HashMap<String, i64>,
    /// The moves proposed at a usage limit that their bots tried to make by themselves, by id: one
    /// that didn't go is put to you again, and left to you.
    tried: HashSet<String>,
    /// When a second read of a session's account last didn't find it signed out after all, or its
    /// bot was started afresh instead (`start_instead`), by the session's key: it takes a read
    /// since then to look again.
    looked: HashMap<String, i64>,
    /// When the bot of a session you were asked to move was started afresh instead
    /// (`start_instead`), by the session's key.
    afresh: HashMap<String, i64>,
    /// The signed-out account each session moved itself off, and when, by the copy's key.
    left: HashMap<String, (String, i64)>,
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

    /// Whether a move waits for `key`'s turn to end or for you.
    pub fn has(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// When you turned down the move proposed for `key` at a usage limit, if you did.
    pub fn declined_at(&self, key: &str) -> Option<i64> {
        self.declined.get(key).copied()
    }

    /// Notes that you turned down `req`, a move proposed at a usage limit, at `now`.
    pub fn decline(&mut self, req: &MoveRequest, now: i64) {
        if req.why.is_some() {
            self.declined.insert(req.session.clone(), now);
        }
    }

    /// The moves proposed at a usage limit (bots/switch.rs) that have waited for you since
    /// `before` or longer, with when each began to, none its bot tried to make by itself already.
    pub fn unanswered(&self, before: i64) -> Vec<(MoveRequest, i64)> {
        let mut out: Vec<(MoveRequest, i64)> = self
            .entries
            .values()
            .filter_map(|e| match e.phase {
                Phase::Confirming { ready_at } if e.req.why.is_some() && ready_at <= before && !self.tried.contains(&e.req.id) => Some((e.req.clone(), ready_at)),
                _ => None,
            })
            .collect();
        out.sort_by(|a, b| a.0.session.cmp(&b.0.session));
        out
    }

    /// Takes the move `id` put to you for `key` for its bot to make by itself (`Phase::Making`),
    /// with when it was put to you: once only, as your answer would.
    pub fn take_to_make(&mut self, key: &str, id: &str) -> Option<(MoveRequest, i64)> {
        let e = self.entries.get_mut(key).filter(|e| e.req.id == id)?;
        let Phase::Confirming { ready_at } = e.phase else { return None };
        e.phase = Phase::Making { ready_at };
        self.tried.insert(id.to_string());
        Some((e.req.clone(), ready_at))
    }

    /// Whether a move proposed at a usage limit, or off a signed-out account, holds `key`'s bot: it
    /// waits on you, or its bot is making it or about to.
    pub fn holds(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(|e| !matches!(e.phase, Phase::WaitingTurn))
    }

    /// Whether `key`'s bot is moving it now, or its account is being read for it to: what's asked of
    /// the bot waits for that (runner.rs `moving_off`), and the account it leaves signing in doesn't
    /// have the session told to carry on where it is (reconnect.rs), or two of it would go on.
    pub fn leaving(&self, key: &str) -> bool {
        self.entries.get(key).is_some_and(|e| matches!(e.phase, Phase::Looking | Phase::Making { .. }))
    }

    /// The account `key` only just moved itself off as it was signed out.
    fn just_left(&self, key: &str, now: i64) -> Option<&str> {
        self.left.get(key).filter(|(_, at)| now - at < JUST_LEFT_MS).map(|(account, _)| account.as_str())
    }

    /// Notes that the session `copy` is where one went as it moved itself off `account`, which was
    /// signed out.
    fn moved_off(&mut self, copy: &str, account: &str, now: i64) {
        self.left.retain(|_, (_, at)| now - *at < JUST_LEFT_MS);
        self.left.insert(copy.to_string(), (account.to_string(), now));
    }

    /// What a second read of the account of `key`'s session came to: it's signed out still
    /// (`signed_out`), and the move that `off` finds now is its bot's to make, which comes back, or
    /// is put to you; or it isn't, or couldn't be read, or nothing's left to move or nowhere to go,
    /// and it stays. One whose turn left a command or agents running, which the move would end,
    /// waits for them, and its account is read again then.
    fn settle(&mut self, board: &Board, key: &str, signed_out: bool, now: i64, off: impl FnOnce(Option<&str>) -> Option<Off>) -> Option<MoveRequest> {
        let e = self.entries.get(key).filter(|e| e.phase == Phase::Looking)?;
        let at = e.req.signed_out?;
        let left = self.just_left(key, now).map(String::from);
        let stands = switch::still_signed_out(board, key, at);
        self.entries.remove(key);
        if !signed_out {
            self.looked.retain(|_, at| now - *at < crate::util::DAY_MS);
            self.looked.insert(key.to_string(), now);
        }
        if !signed_out || !stands {
            return None;
        }
        match off(left.as_deref())? {
            Off::Itself(req) if board.session(key).is_some_and(|(_, s)| codealong_core::board::would_end_work(s)) => {
                self.entries.insert(key.to_string(), Entry { req, phase: Phase::Settling { read: now } });
                None
            }
            Off::Itself(req) => {
                self.tried.insert(req.id.clone());
                self.entries.insert(key.to_string(), Entry { req: req.clone(), phase: Phase::Making { ready_at: now } });
                Some(req)
            }
            Off::Ask(req) => {
                self.hold_for_confirm(req, now);
                None
            }
        }
    }

    /// Makes way for a new session of `key`'s bot, started afresh: a move of the one it has that
    /// holds the bot (`holds`), waiting on you or about to be made, is let go, or the bot would go on
    /// in both. One being made can't be called back: false, and the start waits for it.
    fn start_instead(&mut self, key: &str, now: i64) -> bool {
        let Some(e) = self.entries.get(key).filter(|_| self.holds(key)) else { return true };
        if matches!(e.phase, Phase::Making { .. }) {
            return false;
        }
        let noted = if e.req.signed_out.is_some() { &mut self.looked } else { &mut self.afresh };
        noted.retain(|_, at| now - *at < crate::util::DAY_MS);
        noted.insert(key.to_string(), now);
        self.entries.remove(key);
        true
    }

    /// Whether `key`'s bot was started afresh just now, or its new session is still starting
    /// (`starting`): it isn't asked about the one it had, which goes as the new one shows.
    fn gives_way(&self, key: &str, starting: bool, now: i64) -> bool {
        self.afresh.get(key).is_some_and(|at| starting || now - at < AFRESH_MS)
    }

    /// When the read that found the account of `key`'s session signed out began, while its bot
    /// waits to have it read once more.
    fn settling(&self, key: &str) -> Option<i64> {
        match self.entries.get(key)?.phase {
            Phase::Settling { read } => Some(read),
            _ => None,
        }
    }

    /// Lets the move `id` that `key`'s bot was making go: its session stays where it is.
    fn let_go(&mut self, key: &str, id: &str) {
        if self.entries.get(key).is_some_and(|e| e.req.id == id) {
            self.entries.remove(key);
        }
    }

    /// Puts the move `id` its bot couldn't make for `key` back to you, as it was.
    pub fn put_back(&mut self, key: &str, id: &str) {
        if let Some(e) = self.entries.get_mut(key).filter(|e| e.req.id == id) {
            if let Phase::Making { ready_at } = e.phase {
                e.phase = Phase::Confirming { ready_at };
            }
        }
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
                // One its bot made stays till its session no longer waits on it, so it isn't
                // proposed again meanwhile.
                Phase::Confirming { .. } | Phase::Making { .. } | Phase::Settling { .. } | Phase::Looking => {
                    let lifted = match (entry.req.signed_out, &entry.phase) {
                        // One off a signed-out account lapses as it's signed in again. Not while
                        // the bot makes it: its session would be told to carry on where it is, and
                        // go on in two places (`Queue::leaving`).
                        (Some(at), Phase::Confirming { .. }) => !switch::still_signed_out(board, &key, at),
                        (Some(at), Phase::Settling { .. }) => switch::signed_out_since(board, s, now).is_none_or(|(out, _)| out.at != at),
                        (Some(_), _) => false,
                        // One proposed at a usage limit lapses as the limit lifts.
                        (None, _) => entry.req.why.is_some() && (entry.req.until.is_some_and(|until| until <= now) || s.limit.is_none()),
                    };
                    if lifted || now - entry.req.at > CONFIRM_WAIT_MS {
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
            _ => None,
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

/// Whether a move for `key` waits on you or is being made by its bot (`Queue::holds`): what's sent
/// to its bot waits meanwhile (bots/run.rs).
pub fn holds(key: &str) -> bool {
    queue().lock().is_ok_and(|q| q.holds(key))
}

/// Makes way for a new session of `key`'s bot, started afresh (`Queue::start_instead`); false while
/// a move of it is being made, which the start waits for.
pub fn start_instead(engine: &Handle, key: &str) -> bool {
    let free = queue().lock().map_or(true, |mut q| q.start_instead(key, now_ms()));
    engine.hosted_changed();
    free
}

/// A move of `key` proposed by Codealong, off its signed-out account or at a usage limit, under way
/// or not yet (a question at a limit), for bots/run.rs's tests.
#[cfg(test)]
pub(crate) fn moving_for_tests(key: &str, signed_out: bool, under_way: bool) {
    let why = if signed_out { "claude is signed out" } else { "claude is at its 5-hour limit" };
    let req = MoveRequest { id: new_id().0, session: key.into(), signed_out: signed_out.then_some(1), why: Some(why.into()), ..MoveRequest::default() };
    let phase = match (under_way, signed_out) {
        (true, _) => Phase::Making { ready_at: 2 },
        (false, true) => Phase::Settling { read: 2 },
        (false, false) => Phase::Confirming { ready_at: 2 },
    };
    queue().lock().unwrap().entries.insert(key.into(), Entry { req, phase });
}

/// Whether `key`'s bot is moving it now, or about to know whether it does (`Queue::leaving`).
pub fn leaving(key: &str) -> bool {
    queue().lock().is_ok_and(|q| q.leaving(key))
}

/// Takes a confirming request for `key` matching `id` when the user answers it.
pub fn take(key: &str, id: &str) -> Option<MoveRequest> {
    let mut q = queue().lock().ok()?;
    q.take(key, id)
}

/// Resolves the effective launch place for `target` given `s` and `req`, used to evaluate
/// place-aware permission escalation.
pub(crate) fn resolved_place(s: &Session, target: &AccountCfg, req: &MoveRequest, native: bool) -> Place {
    let home = crate::util::home();
    if native {
        crate::handoff::native_place(s, target, req.place, &home).unwrap_or(Place::Terminal)
    } else {
        crate::handoff::resolve_place(target, req.place, &home).unwrap_or(Place::Terminal)
    }
}

/// Validates a confirming `MoveRequest` against current `board` and `cfg` before executing on user
/// Allow. Returns `Err(Revalidate::Refresh(updated, why))` if the target's harness changed or it
/// started skipping permissions since the card was shown (requiring a fresh confirmation), or
/// `Err(Revalidate::Reject(why))` if the move is no longer valid (including if `req.mcp` vanished).
enum Revalidate {
    Refresh(MoveRequest, String),
    Reject(String),
}

fn revalidate_allow(board: &Board, cfg: &Config, req: &MoveRequest, now: i64, qualifies: impl Fn(&AccountCfg) -> bool) -> std::result::Result<(), Revalidate> {
    let Some((_, s)) = board.session(&req.session) else {
        return Err(Revalidate::Reject("That session isn't on the board any more.".into()));
    };
    // One proposed at a usage limit stopped there, so it's cut short by design; it goes only
    // where its bot may still go (bots/switch.rs).
    match &req.why {
        Some(_) if s.archived => return Err(Revalidate::Reject(format!("“{}” was archived before the move ran.", s.title))),
        Some(_) if !crate::bots::switch::may_go(board, cfg, &req.session, &req.target_account) => {
            return Err(Revalidate::Reject(format!("{} isn't in its bot's group any more, so “{}” stays on {}.", req.target_account, s.title, req.source_account)));
        }
        Some(_) => {}
        None => {
            if let Some(why) = crate::handoff::deferred_stale_reason(s, req.at) {
                return Err(Revalidate::Reject(why));
            }
        }
    }
    let (_, source_acct) = crate::harness::find(board, cfg, &req.session).map_err(|e| Revalidate::Reject(format!("{e:#}")))?;
    source_acct.ensure_on().map_err(|e| Revalidate::Reject(format!("{e:#}")))?;
    let target = crate::handoff::resolve_target(cfg, s, &source_acct, &req.target_account).map_err(|e| Revalidate::Reject(format!("{e:#}")))?;
    if let Some(mcp_name) = &req.mcp {
        if !account_reaches_mcp(board, target, mcp_name) {
            return Err(Revalidate::Reject(format!("{} no longer reaches {mcp_name}, so the session stays on {}.", target.name, source_acct.name)));
        }
    }
    if !crate::boundary::may_send(cfg, &source_acct.name, &target.name, qualifies(target)) {
        return Err(Revalidate::Reject(format!(
            "“{}” is in a boundary that {} isn't in (or whose sign-in doesn't qualify), so its conversation can't be moved there.",
            s.title, target.name
        )));
    }
    if let Some(out) = crate::exhausted::check(board, cfg, &target.name, req.model.as_deref(), now) {
        let noun = crate::exhausted::limit_noun(out.meter.as_deref());
        return Err(Revalidate::Reject(format!("{} is at its {noun} (resets in {}).", target.name, crate::exhausted::in_words(out.resets_at - now))));
    }
    let target_harness = of(target).map(|a| a.harness().word()).unwrap_or(target.harness.as_str()).to_string();
    let cwd = Path::new(&s.cwd);
    let ask = crate::handoff::Ask { account: target.name.clone(), model: req.model.clone(), effort: req.effort.clone(), place: req.place, prompt: req.prompt.clone(), keep: false, replaces: false, withdrew: None };
    let now_native = crate::handoff::uses_native_move(s, target, &ask);
    let place = resolved_place(s, target, req, now_native);
    let now_escalates = escalates_to(s, &source_acct, target, cwd, place);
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
/// it, sharing `actions::sent_after` to wait for the board refresh before sending replacement text.
pub(crate) fn answer(
    engine: &Handle,
    c: &crate::actions::Call,
    key: &str,
    id: &str,
    answer: api::Answer,
    saying: Option<&str>,
) -> std::result::Result<serde_json::Value, String> {
    answer_with(engine, c, key, id, answer, saying, |e, c, k, m, s| crate::actions::sent_after(e, c, k, m, s))
}

fn answer_with(
    engine: &Handle,
    c: &crate::actions::Call,
    key: &str,
    id: &str,
    answer: api::Answer,
    saying: Option<&str>,
    send_after: impl FnOnce(&Handle, &crate::actions::Call, &str, &str, &str) -> std::result::Result<serde_json::Value, String>,
) -> std::result::Result<serde_json::Value, String> {
    let gone = || "It isn't waiting on that move any more.".to_string();
    match answer {
        api::Answer::Always => Err("A move request is confirmed each time: allow it once, or deny it. Change Settings › Automation to let agents move automatically.".into()),
        api::Answer::Allow if !matches!(c.from, crate::actions::From::Here | crate::actions::From::Phone) => Err("A session moves on your confirmation only from its machine or your phone.".into()),
        api::Answer::Deny => {
            let req = take(key, id).ok_or_else(gone)?;
            if let Ok(mut q) = queue().lock() {
                q.decline(&req, now_ms());
            }
            engine.hosted_changed();
            if let Some(m) = saying {
                return send_after(engine, c, key, m, "Declined the move.");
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
            // One proposed at a usage limit (bots/switch.rs) moves as Move on its limit's card
            // does: its session stopped there, it's told to carry on where it stopped.
            if req.why.is_some() {
                let to = crate::actions::params::Move { account: req.target_account.clone(), model: req.model.clone(), effort: req.effort.clone(), place: req.place, ..Default::default() };
                let started = crate::handoff::run_move(engine, &cfg, key, to, &c.from)?;
                let message = started.message.unwrap_or_else(|| format!("Moved to {}.", req.target_account));
                return Ok(answer_move_value(c.from, message, true, started.key));
            }
            let settled = crate::handoff::run_deferred_move(engine, &cfg, &req)?;
            let message = settled.started.message.unwrap_or_else(|| format!("Moved to {}.", req.target_account));
            Ok(answer_move_value(c.from, message, settled.moved, settled.started.key))
        }
    }
}

/// Encodes a confirmed move answer: local windows receive `MovedAnswer` so they know
/// whether the move replaced the source and which copy key to follow; remote callers (phone/peer)
/// still receive a plain string for wire compatibility.
fn answer_move_value(from: &crate::actions::From, message: String, moved: bool, key: Option<String>) -> serde_json::Value {
    if matches!(from, crate::actions::From::Here) {
        let out = MovedAnswer { message: message.clone(), moved, key: moved.then_some(key).flatten() };
        serde_json::to_value(out).unwrap_or(serde_json::Value::String(message))
    } else {
        serde_json::Value::String(message)
    }
}

/// Lays any active move confirmation onto `s` through `board::apply_move_ask`.
pub fn overlay(s: &mut Session) {
    let Ok(q) = queue().lock() else { return };
    let Some((req, ready_at)) = q.confirming_for(&s.key) else { return };
    crate::board::apply_move_ask(s, req.at, ready_at, req.label());
}

const POISONED_MSG: &str = "The agentmove automation stopped after an internal error (its state was left inconsistent). Quitting Codealong and its server starts it afresh.";

/// Advances queued self-moves against `board` at `now`: called on every published board (serve.rs)
/// and on the background clock (`spawn`). Returns `Err` if the move queue mutex is poisoned so
/// `automate::Supervisor` keeps the outage visible instead of clearing it.
pub fn tick(engine: &Handle, board: &Board, now: i64) -> Result<(), String> {
    tick_on(queue(), engine, board, now)
}

pub(crate) fn tick_on(queue: &Mutex<Queue>, engine: &Handle, board: &Board, now: i64) -> Result<(), String> {
    tick_on_with(queue, engine, board, now, accounts_known)
}

/// `tick_on`, with what says whether it's known which accounts can start.
fn tick_on_with(queue: &Mutex<Queue>, engine: &Handle, board: &Board, now: i64, known: impl FnOnce() -> bool) -> Result<(), String> {
    // Before the queue's taken, which every board waits on (`overlay`).
    let picks = one_is_stopped(board) && known();
    let Some((result, night, looks)) = crate::detect::by_last_said(|| look_on(queue, board, now, picks))? else { return Ok(()) };
    if result.board_changed {
        engine.hosted_changed();
    }
    for req in result.auto_move {
        let engine = engine.clone();
        std::thread::spawn(move || execute_auto(&engine, req));
    }
    for n in night {
        let engine = engine.clone();
        std::thread::spawn(move || make_own_move(&engine, n));
    }
    for key in looks {
        look_again(engine, key);
    }
    Ok(())
}

/// What a look at the queue came to (`look_on`): its own moves, those bots make by themselves, and the
/// sessions whose accounts are to be read once more.
type Looked = (TickResult, Vec<OwnMove>, Vec<String>);

/// `tick_on`'s look, under the queue's lock. `picks`: an account may be picked for a bot's stopped
/// session to go to. None when there's nothing to do about it.
fn look_on(queue: &Mutex<Queue>, board: &Board, now: i64, picks: bool) -> Result<Option<Looked>, String> {
    let mut q = queue.lock().map_err(|_| POISONED_MSG.to_string())?;
    // A bot's session whose account hit its limit is asked whether to move (bots/switch.rs).
    let proposed = picks && propose_limit_moves(&mut q, board, now);
    let mut result = q.tick(board, now);
    // One whose account is signed out moves itself, once a second read says so too.
    let looks = if picks { leave_signed_out(&mut q, board, now) } else { Vec::new() };
    if q.is_empty() && !result.board_changed && result.auto_move.is_empty() {
        return Ok(None);
    }
    // Asked and left unanswered while nobody's here, the bot moves itself.
    let night = if picks { night_moves(&mut q, board, now, crate::launch::screen_locked) } else { Vec::new() };
    result.board_changed |= proposed || !night.is_empty();
    Ok(Some((result, night, looks)))
}

/// Whether a bot's session was stopped by a usage limit or its account's sign-in, which is when an
/// account is picked for it to go to.
fn one_is_stopped(board: &Board) -> bool {
    board.bots.iter().filter_map(|i| board.session(i.session.as_deref()?)).any(|(_, s)| s.limit.is_some() || s.signed_out.is_some())
}

/// Whether it's known which accounts can start a session, which a pick goes by: where a quicker
/// look doesn't find an account's command line, a login shell is asked (`start::places_of`), half a
/// second at best. The engine's thread doesn't wait for it, so there it isn't known until the shell
/// has said, and the pick is left to the clock (`spawn`), which waits: one made meanwhile could be
/// to an account that can't start.
fn accounts_known() -> bool {
    let Ok(cfg) = crate::config::current() else { return false };
    let home = crate::util::home();
    crate::detect::sure_of_shell(|| cfg.accounts.iter().filter(|a| !a.disabled).for_each(|a| drop(crate::start::places_of(a, &home))))
}

/// Takes on the moves of bots' sessions off accounts that are signed out (bots/switch.rs
/// `off_signed_out`), and says which sessions' accounts to read once more now (`look_again`).
fn leave_signed_out(q: &mut Queue, board: &Board, now: i64) -> Vec<String> {
    let stopped = |i: &crate::bots::Item| i.session.as_deref().and_then(|k| board.session(k)).is_some_and(|(_, s)| s.signed_out.is_some());
    if !board.bots.iter().any(stopped) {
        return Vec::new();
    }
    let Ok(cfg) = crate::config::current() else { return Vec::new() };
    leave_signed_out_with(q, board, &cfg, &crate::origins::current(), now)
}

/// `leave_signed_out`, with the settings and the moves noted. A session whose account a read since
/// its refused turn found signed out, and that has somewhere to go, is taken on, which has what's
/// sent to its bot wait (`Queue::holds`): on that account it would only fail. Its account is read
/// again once `SETTLES_MS` have gone by, and a command or agents the turn left running are done,
/// where the bot is to move itself. Not one being moved already, one you turned down a move for
/// since it was refused, nor one whose account a second read found signed in, until the engine's
/// own next finds it out again.
fn leave_signed_out_with(q: &mut Queue, board: &Board, cfg: &Config, origins: &crate::origins::Store, now: i64) -> Vec<String> {
    let mut looks = Vec::new();
    // One whose new session is starting is left to it: the one it has is put away as that shows.
    for item in board.bots.iter().filter(|i| !i.starting) {
        let Some((_, s)) = item.session.as_deref().and_then(|k| board.session(k)) else { continue };
        let Some((out, began)) = switch::signed_out_since(board, s, now) else { continue };
        let key = s.key.as_str();
        let settled = q.settling(key).is_some_and(|read| now - read >= SETTLES_MS);
        let spoken_for = || crate::placemove::moving(key) || origins.moving_out(key, now).is_some() || q.declined_at(key).is_some_and(|d| d >= out.at) || q.looked.get(key).is_some_and(|at| *at >= began);
        if !settled && (q.has(key) || spoken_for()) {
            continue;
        }
        match switch::off_signed_out(board, cfg, item, now, q.just_left(key, now), qualifies_on(board, now)) {
            None => {
                q.entries.remove(key);
            }
            Some(Off::Itself(_)) if settled && codealong_core::board::would_end_work(s) => {}
            Some(Off::Itself(req) | Off::Ask(req)) => {
                let phase = if settled { Phase::Looking } else { Phase::Settling { read: began } };
                q.entries.insert(key.to_string(), Entry { req, phase });
                if settled {
                    looks.push(key.to_string());
                }
            }
        }
    }
    looks
}

/// Reads the account of session `key` once more, off this thread, and moves its bot or asks you as
/// that comes out (`Queue::settle`). It's the last word before the bot goes, made just then, so an
/// account signed in since the engine's own read keeps its session.
fn look_again(engine: &Handle, key: String) {
    let account = engine.read(|b| b.session(&key).map(|(_, s)| s.account.clone())).unwrap_or_default();
    let engine = engine.clone();
    crate::throttle::background("codealong-signed-out", move || reads_signed_out(&account), move |found| looked(&engine, &key, found == Some(true)));
}

/// Whether a read of `account` made now finds it signed out, as the engine's own does
/// (`Limits::read_usage`): one that fails otherwise doesn't say so.
fn reads_signed_out(account: &str) -> bool {
    let Ok(cfg) = crate::config::current() else { return false };
    let Some(a) = cfg.accounts.iter().find(|a| a.name == account && !a.disabled) else { return false };
    of(a).filter(|h| h.polls_usage(a)).is_some_and(|h| h.read_usage(a, now_ms()).needs_sign_in)
}

/// What a second read of the account of session `key` came to (`Queue::settle`).
fn looked(engine: &Handle, key: &str, signed_out: bool) {
    let (board, now) = (engine.board(), now_ms());
    let cfg = crate::config::current().ok();
    let off = |left: Option<&str>| {
        let item = board.bots.iter().find(|i| i.session.as_deref() == Some(key))?;
        switch::off_signed_out(&board, cfg.as_deref()?, item, now, left, qualifies_on(&board, now))
    };
    // Asked before the queue's taken, as a look does (`tick_on`), when there's an account to pick.
    if signed_out {
        accounts_known();
    }
    let made = crate::detect::by_last_said(|| queue().lock().ok().and_then(|mut q| q.settle(&board, key, signed_out, now, off)));
    engine.hosted_changed();
    if let Some(req) = made {
        let engine = engine.clone();
        std::thread::spawn(move || make_own_move(&engine, OwnMove { asked: req.clone(), to: req, unanswered: false }));
    }
}

/// Whether an account's sign-in qualifies for a boundary group now, as `board` says it.
fn qualifies_on(board: &Board, now: i64) -> impl Fn(&AccountCfg) -> bool + '_ {
    move |a: &AccountCfg| match board.sign_ins.iter().find(|s| s.account == a.name) {
        Some(s) => s.qualifies(),
        None => crate::signin::current(a, now, crate::signin::Ask::Never).qualifies(),
    }
}

/// Puts the moves proposed for bots' sessions at a usage limit (bots/switch.rs `proposals`) up for
/// you to confirm; whether any was.
fn propose_limit_moves(q: &mut Queue, board: &Board, now: i64) -> bool {
    if board.bots.is_empty() {
        return false;
    }
    let Ok(cfg) = crate::config::current() else { return false };
    propose_limit_moves_with(q, board, &cfg, &crate::origins::current(), now)
}

/// `propose_limit_moves`, with the settings and the moves noted. Not one being moved now, nor one
/// whose copy hasn't shown yet: Move took its question out of `q`, and its card would come back to
/// be clicked again while the move goes; nor one whose bot was started afresh instead.
fn propose_limit_moves_with(q: &mut Queue, board: &Board, cfg: &Config, origins: &crate::origins::Store, now: i64) -> bool {
    let starting = |k: &str| board.bots.iter().any(|i| i.starting && i.session.as_deref() == Some(k));
    let asked = |k: &str| q.has(k) || q.gives_way(k, starting(k), now) || crate::placemove::moving(k) || origins.moving_out(k, now).is_some();
    let proposed = crate::bots::switch::proposals(board, cfg, now, asked, |k| q.declined_at(k), qualifies_on(board, now));
    let any = !proposed.is_empty();
    for req in proposed {
        q.hold_for_confirm(req, now);
    }
    any
}

/// A move a bot makes by itself: the one you were asked (`asked`), and the one it makes (`to`), to
/// the account its group would start on now. One made unasked, off a signed-out account, is both,
/// and not `unanswered`.
struct OwnMove {
    asked: MoveRequest,
    to: MoveRequest,
    unanswered: bool,
}

/// Takes from `q` the moves bots make by themselves now (bots/switch.rs `moves_itself`): those
/// left unanswered long enough, with nobody at this machine now (`away`, asked only then).
fn night_moves(q: &mut Queue, board: &Board, now: i64, away: impl FnOnce() -> bool) -> Vec<OwnMove> {
    let asked = q.unanswered(now - crate::bots::switch::UNANSWERED_MS);
    // The window server is asked only once a move has waited that long.
    if asked.is_empty() {
        return Vec::new();
    }
    let away = away();
    let Ok(cfg) = crate::config::current() else { return Vec::new() };
    night_moves_with(q, board, &cfg, now, &asked, away)
}

fn night_moves_with(q: &mut Queue, board: &Board, cfg: &Config, now: i64, asked: &[(MoveRequest, i64)], away: bool) -> Vec<OwnMove> {
    let moves = crate::bots::switch::moves_itself(board, cfg, now, away, asked, qualifies_on(board, now));
    moves.into_iter().filter_map(|(id, to)| q.take_to_make(&to.session, &id).map(|(asked, _)| OwnMove { asked, to, unanswered: true })).collect()
}

/// Makes a move a bot makes by itself (`night_moves`, `looked`), checked again as Allow checks one
/// (with its sign-ins asked afresh), and says so in its conversation; one that doesn't go is put to
/// you, with a notice saying why. One off a signed-out account that was signed in just now, or whose
/// session is at work again, isn't made: it goes on where it is.
fn make_own_move(engine: &Handle, n: OwnMove) {
    let OwnMove { asked, to, unanswered } = n;
    let asks = if unanswered { "it's still asking" } else { "it's asking you" };
    let board = engine.board();
    let title = board.session(&to.session).map(|(_, s)| s.title.clone()).unwrap_or_else(|| to.session.clone());
    let put_back = |why: String| {
        if let Ok(mut q) = queue().lock() {
            q.put_back(&asked.session, &asked.id);
        }
        engine.hosted_changed();
        eprintln!("{why}");
        engine.went(Trouble::AgentMove, Err(why));
    };
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return put_back(format!("Couldn't read the settings to move “{title}” to {}: {e:#}", to.target_account)),
    };
    let now = now_ms();
    match revalidate_allow(&board, &cfg, &to, now, |t| crate::signin::current(t, now, crate::signin::Ask::IfStale).qualifies()) {
        Ok(()) => {}
        Err(Revalidate::Refresh(_, why) | Revalidate::Reject(why)) => return put_back(format!("“{title}” didn't move itself to {}, so {asks}: {why}", to.target_account)),
    }
    let stands = |at: i64| engine.read(|b| switch::still_signed_out(b, &to.session, at) && b.session(&to.session).is_some_and(|(_, s)| !crate::harness::turn_running(s) && !crate::acp::begun_a_turn(s)));
    if to.signed_out.is_some_and(|at| !stands(at)) {
        if let Ok(mut q) = queue().lock() {
            q.let_go(&asked.session, &asked.id);
        }
        return engine.hosted_changed();
    }
    let bot = board.bots.iter().find(|i| i.session.as_deref() == Some(to.session.as_str())).map(|i| (i.bot.id.clone(), i.n));
    let params = crate::actions::params::Move { account: to.target_account.clone(), model: to.model.clone(), effort: to.effort.clone(), place: to.place, ..Default::default() };
    match crate::handoff::run_move(engine, &cfg, &to.session, params, &crate::actions::From::Here) {
        Ok(started) => {
            engine.went(Trouble::AgentMove, Ok(()));
            eprintln!("“{title}” moved itself to {}: {}", to.target_account, started.message.as_deref().unwrap_or("ok"));
            if let (Some(copy), Some(_), Ok(mut q)) = (&started.key, to.signed_out, queue().lock()) {
                q.moved_off(copy, &to.source_account, now_ms());
            }
            let Some((id, n)) = bot else { return };
            let note = crate::bots::voice::Entry { kind: crate::bots::voice::Kind::Post, at: now_ms(), text: switch::moved_itself_note(&to, unanswered), session: to.session.clone(), n, ..Default::default() };
            if let Err(e) = crate::bots::voice::append_in(&crate::config::support_dir(), &id, &[note]) {
                eprintln!("codealong: couldn't note in a bot's conversation that it moved itself: {e:#}");
            }
        }
        Err(e) => {
            let stopped = if to.signed_out.is_some() { "stopped as its account is signed out" } else { "stopped at its usage limit" };
            put_back(format!("“{title}” {stopped}, and moving itself to {} didn't work, so {asks}: {e}", to.target_account));
        }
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
/// sources, staleness, MCP service reachability, changed settings/escalation, boundary groups, and
/// usage limits.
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
    let target_acct = match crate::handoff::resolve_target(cfg, s, &source_acct, &req.target_account) {
        Ok(t) => t,
        Err(e) => return AutoCheck::Drop(Some(format!("Couldn't move “{}” to {}: {e:#}", s.title, req.target_account))),
    };
    if let Some(mcp_name) = &req.mcp {
        if !account_reaches_mcp(board, target_acct, mcp_name) {
            return AutoCheck::Drop(Some(format!("Couldn't move “{}” to {}: {} no longer reaches {mcp_name}.", s.title, target_acct.name, target_acct.name)));
        }
    }
    let cwd = Path::new(&s.cwd);
    req.target_harness = of(target_acct).map(|a| a.harness().word()).unwrap_or(target_acct.harness.as_str()).to_string();
    let ask = crate::handoff::Ask { account: target_acct.name.clone(), model: req.model.clone(), effort: req.effort.clone(), place: req.place, prompt: req.prompt.clone(), keep: false, replaces: false, withdrew: None };
    req.native = crate::handoff::uses_native_move(s, target_acct, &ask);
    let place = resolved_place(s, target_acct, req, req.native);
    req.escalates = escalates_to(s, &source_acct, target_acct, cwd, place);
    if needs_confirmation(cfg.sessions.agent_move, req.escalates) {
        return AutoCheck::NeedsConfirm;
    }
    if !crate::boundary::may_send(cfg, &source_acct.name, &target_acct.name, qualifies(target_acct)) {
        return AutoCheck::Drop(Some(format!(
            "Couldn't move “{}” to {}: blocked by its boundary.",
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
/// staleness, MCP reachability, boundary groups, usage limits, and escalation; surfaces failures
/// as a board notice.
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
            Ok(settled) => {
                engine.went(Trouble::AgentMove, Ok(()));
                eprintln!("Moved {} to {} once its turn ended: {}", req.session, req.target_account, settled.started.message.as_deref().unwrap_or("ok"));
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
        let board = engine.board();
        match queue().lock() {
            // With a bot's session stopped there may be a pick the engine's look left to this one
            // (`accounts_known`).
            Ok(q) if q.is_empty() && !one_is_stopped(&board) => continue,
            Ok(q) => {
                drop(q);
                if let Err(why) = tick(&engine, &board, now_ms()) {
                    engine.automation_fault("agentmove", Some(why));
                }
            }
            Err(_) => engine.automation_fault("agentmove", Some(POISONED_MSG.to_string())),
        }
    });
    if let Err(e) = started {
        eprintln!("codealong: couldn't start deferred move watcher: {e}");
    }
}

/// Outcome of confirming a local move request (`session_answer`): message plus whether the move
/// replaced the source session (`moved: true`, with the copy's exact `key` when known or `None`
/// for a confirmed async launch) or left the source open (`moved: false`).
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MovedAnswer {
    pub message: String,
    pub moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
    use crate::mcp::{Mcp, Server};
    use crate::model::{Harness, Meter, SessionLimit, SessionMode, Usage};
    use crate::route::Service;

    const NOW: i64 = 1_800_000_000_000;

    fn acct(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn session(key: &str, status: Status) -> Session {
        Session { status, status_since: Some(NOW - 60_000), last_activity: NOW - 60_000, ..crate::fixtures::session(key) }
    }

    fn board_with(sessions: Vec<Session>) -> Board {
        Board { lanes: vec![crate::fixtures::lane("/work", sessions)], ..Board::default() }
    }

    fn mcp_reading(account: &str, names: &[&str]) -> Mcp {
        Mcp { account: account.into(), servers: names.iter().map(|n| Server::new(*n, "test")).collect(), note: None, as_of: Some(NOW), stale: None, playwright_non_chrome: false }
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
            ..MoveRequest::default()
        }
    }

    fn claude_usage(name: &str, pct: f64) -> Usage {
        Usage {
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
            signed_in_as: None,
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
        assert_eq!(p.label, "Move to work for Slack · skips permission prompts");
        assert_eq!(p.input.as_deref(), Some("Check #eng-ops in Slack"));
        let mv = p.move_to.unwrap();
        assert!(mv.escalates && mv.native && mv.account == "work" && mv.mcp.as_deref() == Some("Slack"));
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

    /// A move proposed for a bot's session at a usage limit (bots/switch.rs) waits on you with why,
    /// lapses as the limit lifts, and once turned down is remembered by when; one an agent asked
    /// for isn't.
    #[test]
    fn a_move_proposed_at_a_limit_lapses_as_it_lifts_and_a_denial_is_remembered() {
        let limited = || {
            let mut s = session("me", Status::Error);
            s.limit = Some(crate::model::SessionLimit { resets_at: Some(NOW + 60_000), at: NOW - 60_000, ..Default::default() });
            s
        };
        let proposed = MoveRequest { mcp: None, prompt: String::new(), why: Some("claude is at its 5-hour limit".into()), until: Some(NOW + 60_000), ..req("me", NOW, true, false) };
        assert_eq!(proposed.label(), "Move to work (Claude Code): claude is at its 5-hour limit");
        let mut q = Queue::default();
        q.hold_for_confirm(proposed.clone(), NOW);
        assert!(q.has("me") && !q.tick(&board_with(vec![limited()]), NOW + 1_000).board_changed && q.confirming_for("me").is_some());
        // Lifted by the clock, or its session no longer stopped by it: it lapses.
        assert!(q.tick(&board_with(vec![limited()]), NOW + 60_000).board_changed && !q.has("me"));
        q.hold_for_confirm(proposed.clone(), NOW);
        assert!(q.tick(&board_with(vec![session("me", Status::Idle)]), NOW + 1_000).board_changed && !q.has("me"));
        // Denied, it's remembered; an agent's own move isn't.
        q.decline(&req("me", NOW, true, false), NOW + 2_000);
        assert_eq!(q.declined_at("me"), None);
        q.decline(&proposed, NOW + 3_000);
        assert_eq!(q.declined_at("me"), Some(NOW + 3_000));
    }

    /// A move a bot's session is asked at a usage limit and you answer in time is yours: the bot
    /// makes none. Left unanswered, the bot takes it to make, and an answer after finds nothing;
    /// one that didn't go is put back to you, and the bot never tries it again.
    #[test]
    fn your_answer_in_time_wins_over_a_bot_moving_itself() {
        use crate::bots::switch::UNANSWERED_MS;
        let member = |a: &str| GroupMemberCfg { account: a.into(), ..Default::default() };
        let mut cfg = Config { accounts: vec![acct("claude", "claude"), acct("work", "claude")], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "ops".into(), members: vec![member("claude"), member("work")], ..Default::default() }];
        let mut s = session("me", Status::Error);
        s.limit = Some(SessionLimit { resets_at: Some(NOW + 5 * 3_600_000), at: NOW - 60_000, ..Default::default() });
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), account: "ops".into(), ..Default::default() };
        let board = Board { bots: vec![crate::bots::Item { bot, session: Some("me".into()), ..Default::default() }], ..board_with(vec![s]) };
        let proposed = crate::bots::switch::proposals(&board, &cfg, NOW, |_| false, |_| None, |_| true);
        let [asked] = proposed.as_slice() else { panic!("{proposed:?}") };
        let night = |q: &mut Queue, now: i64| {
            let waiting = q.unanswered(now - UNANSWERED_MS);
            night_moves_with(q, &board, &cfg, now, &waiting, true)
        };
        let late = NOW + UNANSWERED_MS;
        // You answered in time: the bot has nothing to make.
        let mut answered = Queue::default();
        answered.hold_for_confirm(asked.clone(), NOW);
        let yours = answered.take("me", &asked.id).unwrap();
        answered.decline(&yours, late - 1);
        assert!(night(&mut answered, late).is_empty());
        // Unanswered, not yet; then the bot takes it, and your answer after finds nothing.
        let mut q = Queue::default();
        q.hold_for_confirm(asked.clone(), NOW);
        assert!(night(&mut q, late - 1).is_empty() && q.confirming_for("me").is_some());
        let made = night(&mut q, late);
        let [m] = made.as_slice() else { panic!("one move") };
        assert_eq!((m.asked.id.as_str(), m.to.target_account.as_str()), (asked.id.as_str(), "work"));
        assert!(q.take("me", &asked.id).is_none() && q.confirming_for("me").is_none());
        // While it's made, it isn't proposed again.
        assert!(q.has("me") && crate::bots::switch::proposals(&board, &cfg, late, |k| q.has(k), |_| None, |_| true).is_empty());
        // It didn't go: you're asked again, as before, and it's left to you.
        q.put_back("me", &asked.id);
        assert_eq!(q.confirming_for("me"), Some((asked.clone(), NOW)));
        assert!(night(&mut q, late + 3_600_000).is_empty());
    }

    /// Move takes its question away as the move starts, which takes a few seconds: it isn't asked
    /// again meanwhile, or its card is back to be clicked a second time.
    #[test]
    fn a_bots_move_isnt_asked_again_while_it_is_being_made() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), ..Default::default() };
        let mut cfg = Config { accounts: vec![acct("claude", "claude"), acct("work", "claude")], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "ops".into(), members: vec![member("claude"), member("work")], ..Default::default() }];
        let key = "claude:claude:asked-once";
        let mut s = session(key, Status::Error);
        s.limit = Some(SessionLimit { resets_at: Some(NOW + 5 * 3_600_000), at: NOW - 60_000, ..Default::default() });
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), account: "ops".into(), ..Default::default() };
        let board = Board { bots: vec![crate::bots::Item { bot, session: Some(key.into()), ..Default::default() }], ..board_with(vec![s]) };
        let none = crate::origins::Store::default();
        let mut q = Queue::default();
        assert!(propose_limit_moves_with(&mut q, &board, &cfg, &none, NOW));
        let id = q.confirming_for(key).unwrap().0.id;
        q.take(key, &id).unwrap();
        let moving = crate::placemove::claim(key).unwrap();
        assert!(!propose_limit_moves_with(&mut q, &board, &cfg, &none, NOW) && !q.has(key));
        drop(moving);
        // Made, its copy still to show itself (Codex, in a terminal).
        let start = crate::origins::Pending { from: key.into(), how: crate::model::OriginHow::Fork, lane: "/work".into(), account: "codex".into(), at: NOW, helper: false, report: false, opens: Some("# Handoff".into()), terminal: true, incognito: false };
        let handover = crate::origins::PendingHandover { keep: false, was_pinned: false, seen_through: None };
        let waits = crate::origins::Store { pending: vec![start], handovers: [(NOW, handover)].into(), ..Default::default() };
        assert!(!propose_limit_moves_with(&mut q, &board, &cfg, &waits, NOW + 5 * 60_000) && !q.has(key));
        // It didn't go: it's asked again.
        assert!(propose_limit_moves_with(&mut q, &board, &cfg, &none, NOW) && q.has(key));
    }

    /// Every board waits on the queue (`overlay`), so it's free while a login shell is asked
    /// whether an account a bot's session could move to has its command line.
    #[test]
    fn the_queue_is_free_while_a_login_shell_is_asked() {
        const NAME: &str = "agentmove::tests::the_queue_is_free_while_a_login_shell_is_asked";
        // In a process of its own, for a home, settings and a shell's answers of its own.
        let Some(home) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = crate::fixtures::scratch("move-shell");
            let mut itself = std::process::Command::new(std::env::current_exe().unwrap());
            itself.args([NAME, "--exact", "--nocapture"]).env("HOME", &*home).env("CODEALONG_TEST_HOME", &*home).env_remove("XDG_CONFIG_HOME").env_remove("XDG_DATA_HOME");
            let run = itself.output().unwrap();
            let said = format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            assert!(run.status.success() && said.contains("1 passed"), "{said}");
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(home), "never the real home folder");
        let member = |a: &str| GroupMemberCfg { account: a.into(), ..Default::default() };
        let mut cfg = Config { accounts: vec![acct("one", "antigravity"), acct("two", "antigravity")], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "ops".into(), members: vec![member("one"), member("two")], ..Default::default() }];
        crate::config::write(&cfg).unwrap();
        let key = "test:one:limited";
        let mut s = Session { account: "one".into(), ..session(key, Status::Error) };
        s.limit = Some(SessionLimit { resets_at: Some(NOW + 5 * 3_600_000), at: NOW - 60_000, ..Default::default() });
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), account: "ops".into(), ..Default::default() };
        let board = Board { bots: vec![crate::bots::Item { bot, session: Some(key.into()), ..Default::default() }], ..board_with(vec![s]) };

        let queue: std::rc::Rc<Mutex<Queue>> = Default::default();
        let asked: std::rc::Rc<std::cell::RefCell<Vec<bool>>> = Default::default();
        let (looked_at, heard) = (queue.clone(), asked.clone());
        crate::procs::stand_in::set(Some(Box::new(move |_, args, _, _| {
            assert!(args.contains(&"-ilc"), "only the login shell is run: {args:?}");
            heard.borrow_mut().push(looked_at.try_lock().is_ok());
            Err(anyhow::anyhow!("it never answered"))
        })));
        // Of a program no machine has: the shell is asked about these accounts' only where that
        // isn't on the PATH.
        let known = || {
            crate::detect::shell_finds("codealong-test-no-such-agent");
            accounts_known()
        };
        tick_on_with(&queue, &Handle::for_tests(), &board, NOW, known).unwrap();
        crate::procs::stand_in::set(None);
        assert!(!asked.borrow().is_empty(), "the shell was asked");
        assert!(asked.borrow().iter().all(|free| *free), "asked with the queue held: {asked:?}");
        assert!(queue.lock().unwrap().has(key), "and the move is put to you");
        // While it isn't known which accounts can start, none is picked; then one is.
        let fresh: Mutex<Queue> = Default::default();
        assert!(look_on(&fresh, &board, NOW, false).unwrap().is_none() && !fresh.lock().unwrap().has(key));
        assert!(look_on(&fresh, &board, NOW, true).unwrap().is_some() && fresh.lock().unwrap().has(key));
    }

    const OUT: &str = "claude:claude:out";
    const MIN: i64 = 60_000;

    /// A bot's session `OUT`, refused for its sign-in at `at`, on an account last read at `read`
    /// (when that read began), which found it signed out or not.
    fn signed_out_board(at: i64, read: i64, out: bool) -> Board {
        let mut s = session(OUT, Status::Unread);
        s.signed_out = Some(crate::model::SignedOut { at, said: "OAuth token revoked · Please run /login".into(), read_out: (out && read > at).then_some(read), ..Default::default() });
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), account: "ops".into(), ..Default::default() };
        let usage = Usage { needs_sign_in: out, as_of: (!out).then_some(read), meters: Vec::new(), ..claude_usage("claude", 0.0) };
        Board { bots: vec![crate::bots::Item { bot, session: Some(OUT.into()), ..Default::default() }], usage: vec![usage], ..board_with(vec![s]) }
    }

    fn ops_group() -> Config {
        let member = |a: &str| GroupMemberCfg { account: a.into(), ..Default::default() };
        let mut cfg = Config { accounts: vec![acct("claude", "claude"), acct("work", "claude")], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "ops".into(), members: vec![member("claude"), member("work")], ..Default::default() }];
        cfg
    }

    /// One look at `board`, as `tick_on` takes one: the sessions whose accounts are read again now.
    fn look(q: &mut Queue, cfg: &Config, board: &Board, now: i64) -> Vec<String> {
        q.tick(board, now);
        leave_signed_out_with(q, board, cfg, &crate::origins::Store::default(), now)
    }

    /// What that second read, made at `now`, comes to: the account the bot moves itself to.
    fn found(q: &mut Queue, cfg: &Config, board: &Board, signed_out: bool, now: i64) -> Option<MoveRequest> {
        q.settle(board, OUT, signed_out, now, |left| switch::off_signed_out(board, cfg, &board.bots[0], now, left, |_| true))
    }

    /// A bot's session refused for its sign-in stays until the engine's next read of its account,
    /// begun since, finds it signed out; what's sent to it waits from then. The account is read once
    /// more two minutes on, and the bot moves itself, once, when that says so too.
    #[test]
    fn a_bot_leaves_a_signed_out_account_after_two_reads_of_it() {
        let (cfg, mut q, at) = (ops_group(), Queue::default(), NOW);
        // Refused, and read signed out before that alone: nothing yet, and what's sent goes to it.
        assert!(look(&mut q, &cfg, &signed_out_board(at, at - MIN, true), NOW + MIN).is_empty() && !q.holds(OUT));
        // Read since: it waits to be read again, and its bot's messages with it, no question up.
        let read = at + 3 * MIN;
        let board = signed_out_board(at, read, true);
        assert!(look(&mut q, &cfg, &board, read).is_empty());
        assert!(q.holds(OUT) && !q.leaving(OUT) && q.confirming_for(OUT).is_none());
        assert!(look(&mut q, &cfg, &board, read + SETTLES_MS - 1).is_empty());
        let due = read + SETTLES_MS;
        assert_eq!(look(&mut q, &cfg, &board, due), [OUT]);
        assert!(q.leaving(OUT) && look(&mut q, &cfg, &board, due + 1).is_empty(), "read once");
        // Signed out still: the bot makes the move, once.
        let made = found(&mut q, &cfg, &board, true, due).expect("it moves itself");
        assert_eq!((made.target_account.as_str(), made.signed_out), ("work", Some(at)));
        assert!(found(&mut q, &cfg, &board, true, due).is_none() && look(&mut q, &cfg, &board, due + 10 * MIN).is_empty());
        // Signing in as it goes changes nothing: the move is still under way, and it isn't told to
        // carry on where it was (reconnect.rs) until the move has put it away or was let go.
        let signed_in = signed_out_board(at, due + 1, false);
        assert!(look(&mut q, &cfg, &signed_in, due + 1).is_empty() && q.leaving(OUT) && q.holds(OUT));
        let gone = Board { lanes: Vec::new(), ..signed_in };
        look(&mut q, &cfg, &gone, due + 2);
        assert!(q.is_empty() && !q.leaving(OUT));
    }

    /// One read that finds the account signed out moves nothing by itself: the engine's next one,
    /// or the bot's own second one, finding it signed in lets its session carry on where it is. And
    /// that second read isn't made again until the engine's own finds the account out once more.
    #[test]
    fn a_bot_stays_where_one_read_alone_found_its_account_signed_out() {
        let (cfg, at, read) = (ops_group(), NOW, NOW + 3 * MIN);
        let board = signed_out_board(at, read, true);
        let mut q = Queue::default();
        look(&mut q, &cfg, &board, read);
        assert!(look(&mut q, &cfg, &signed_out_board(at, read + MIN, false), read + MIN).is_empty() && !q.holds(OUT), "signed in at the next read");
        // The second read finds it signed in, or can't say.
        look(&mut q, &cfg, &board, read);
        let due = read + SETTLES_MS;
        assert_eq!(look(&mut q, &cfg, &board, due), [OUT]);
        assert!(found(&mut q, &cfg, &board, false, due).is_none() && !q.holds(OUT) && !q.leaving(OUT));
        assert!(look(&mut q, &cfg, &board, due + 10 * MIN).is_empty() && !q.holds(OUT), "nothing new to go by");
        look(&mut q, &cfg, &signed_out_board(at, due + MIN, true), due + MIN);
        assert!(q.holds(OUT), "found out again");
        // Refused again meanwhile (you sent it something), it's the read after that that counts.
        let again = due + 2 * MIN;
        assert!(look(&mut q, &cfg, &signed_out_board(again, due + MIN, true), due + 4 * MIN).is_empty() && !q.holds(OUT));
        // The account signed in just before the second read came back: its session goes on there.
        look(&mut q, &cfg, &signed_out_board(again, again + MIN, true), again + MIN);
        assert_eq!(look(&mut q, &cfg, &signed_out_board(again, again + MIN, true), again + 4 * MIN), [OUT]);
        assert!(found(&mut q, &cfg, &signed_out_board(again, again + 4 * MIN, false), true, again + 4 * MIN).is_none() && q.is_empty());
    }

    /// A command its refused turn left running isn't cut off by the move: it waits for that, its
    /// account read again once it's done.
    #[test]
    fn a_bot_leaves_a_signed_out_account_only_once_its_turns_command_is_done() {
        let (cfg, mut q, read) = (ops_group(), Queue::default(), NOW + 3 * MIN);
        let board = signed_out_board(NOW, read, true);
        let mut building = board.clone();
        building.lanes[0].sessions[0].background = Some("npm run build".into());
        look(&mut q, &cfg, &building, read);
        let due = read + SETTLES_MS;
        assert!(look(&mut q, &cfg, &building, due).is_empty() && q.holds(OUT));
        assert_eq!(look(&mut q, &cfg, &board, due + MIN), [OUT]);
        // One begun as its account was read again is waited for too.
        assert!(found(&mut q, &cfg, &building, true, due + MIN).is_none() && q.holds(OUT) && !q.leaving(OUT));
        assert_eq!(look(&mut q, &cfg, &board, due + 4 * MIN), [OUT]);
        assert!(found(&mut q, &cfg, &board, true, due + 4 * MIN).is_some());
    }

    /// Set to ask, the bot asks you after the same two reads. The question lapses as the account
    /// signs in; turned down, it isn't asked again until the account refuses a turn after that.
    #[test]
    fn a_bot_set_to_ask_asks_before_it_leaves_a_signed_out_account() {
        let (mut cfg, read) = (ops_group(), NOW + 3 * MIN);
        cfg.sessions.when_bot_signed_out = crate::config::WhenBotSignedOut::Ask;
        let (board, due) = (signed_out_board(NOW, read, true), read + SETTLES_MS);
        let ask = |q: &mut Queue| {
            look(q, &cfg, &board, read);
            assert!(q.confirming_for(OUT).is_none(), "not on one read");
            assert_eq!(look(q, &cfg, &board, due), [OUT]);
            assert!(found(q, &cfg, &board, true, due).is_none(), "it moves only on your word");
            q.confirming_for(OUT).expect("you're asked").0
        };
        let mut q = Queue::default();
        let asked = ask(&mut q);
        assert_eq!(asked.label(), "Move to work (Claude Code): claude is signed out, and work has room, in the group ops");
        assert!(q.holds(OUT) && !q.leaving(OUT));
        look(&mut q, &cfg, &signed_out_board(NOW, due + MIN, false), due + MIN);
        assert!(!q.holds(OUT), "signed in again");
        let mut q = Queue::default();
        let asked = ask(&mut q);
        let denied = q.take(OUT, &asked.id).unwrap();
        q.decline(&denied, due + MIN);
        look(&mut q, &cfg, &signed_out_board(NOW, due + 5 * MIN, true), due + 5 * MIN);
        assert!(!q.holds(OUT), "you said to leave it");
        look(&mut q, &cfg, &signed_out_board(due + 6 * MIN, due + 8 * MIN, true), due + 8 * MIN);
        assert!(q.holds(OUT), "refused again since");
    }

    /// Started afresh, a bot goes on in a new session, so the one it has isn't moved too: a move
    /// waiting to go, being looked at or put to you is let go, and isn't taken up again until its
    /// account is read out once more, nor while the new one is starting. One being made goes on.
    #[test]
    fn a_bot_started_afresh_isnt_moved_too() {
        let (cfg, read) = (ops_group(), NOW + 3 * MIN);
        let (board, due) = (signed_out_board(NOW, read, true), read + SETTLES_MS);
        // Waiting to be read again.
        let mut q = Queue::default();
        look(&mut q, &cfg, &board, read);
        assert!(q.start_instead(OUT, read + MIN) && !q.holds(OUT));
        assert!(look(&mut q, &cfg, &board, due + MIN).is_empty() && !q.holds(OUT), "nothing new to go by");
        // Its new session never showed, and its account still reads signed out: it moves after all.
        let later = signed_out_board(NOW, due + 2 * MIN, true);
        let mut starting = later.clone();
        starting.bots[0].starting = true;
        look(&mut q, &cfg, &starting, due + 2 * MIN);
        assert!(!q.holds(OUT), "its new session is starting");
        look(&mut q, &cfg, &later, due + 3 * MIN);
        assert!(q.holds(OUT));
        // Being read again: what that finds moves nothing.
        let mut q = Queue::default();
        look(&mut q, &cfg, &board, read);
        assert_eq!(look(&mut q, &cfg, &board, due), [OUT]);
        assert!(q.start_instead(OUT, due) && found(&mut q, &cfg, &board, true, due + 1).is_none() && q.is_empty());
        // Being made, it can't be called back, and the start waits for it.
        let mut q = Queue::default();
        look(&mut q, &cfg, &board, read);
        look(&mut q, &cfg, &board, due);
        assert!(found(&mut q, &cfg, &board, true, due).is_some());
        assert!(!q.start_instead(OUT, due + 1) && q.leaving(OUT));
    }

    /// The same at a usage limit: started afresh while you're asked whether to move its session, a
    /// bot starts its new one and the question goes. It isn't asked again while that's starting,
    /// but is where none came of it. A move the bot is making goes on, and one its agent asked for
    /// that waits on you gives way too.
    #[test]
    fn a_bot_at_its_limit_started_afresh_isnt_asked_about_the_session_it_had() {
        let (cfg, none) = (ops_group(), crate::origins::Store::default());
        let mut board = signed_out_board(NOW, NOW, false);
        let s = &mut board.lanes[0].sessions[0];
        (s.signed_out, s.status) = (None, Status::Error);
        s.limit = Some(SessionLimit { resets_at: Some(NOW + 5 * 3_600_000), at: NOW - MIN, ..Default::default() });
        let mut q = Queue::default();
        assert!(propose_limit_moves_with(&mut q, &board, &cfg, &none, NOW) && q.holds(OUT));
        assert!(q.start_instead(OUT, NOW + MIN) && !q.holds(OUT));
        assert!(!propose_limit_moves_with(&mut q, &board, &cfg, &none, NOW + 2 * MIN));
        let mut starting = board.clone();
        starting.bots[0].starting = true;
        assert!(!propose_limit_moves_with(&mut q, &starting, &cfg, &none, NOW + 10 * MIN), "its new session is yet to show");
        assert!(propose_limit_moves_with(&mut q, &board, &cfg, &none, NOW + MIN + AFRESH_MS), "it never did");
        // Being made, as nobody answered, it can't be called back.
        let id = q.confirming_for(OUT).unwrap().0.id;
        q.take_to_make(OUT, &id).unwrap();
        assert!(!q.start_instead(OUT, NOW + 40 * MIN) && q.leaving(OUT));
        // Asked for by its agent: held while it waits on you, not while its turn goes on.
        let mut q = Queue::default();
        q.hold_for_confirm(req(OUT, NOW, true, false), NOW);
        assert!(q.start_instead(OUT, NOW) && q.is_empty());
        q.enqueue(req(OUT, NOW, true, false));
        assert!(q.start_instead(OUT, NOW) && q.has(OUT));
    }

    /// Two accounts that take turns at being signed out don't pass a bot back and forth: within the
    /// hour it asks before it goes back to the one it left.
    #[test]
    fn a_bot_asks_before_it_goes_back_to_an_account_it_just_left() {
        let (cfg, read) = (ops_group(), NOW + 3 * MIN);
        let (board, due) = (signed_out_board(NOW, read, true), read + SETTLES_MS);
        for (left_at, itself) in [(due - 10 * MIN, false), (due - JUST_LEFT_MS, true)] {
            let mut q = Queue::default();
            q.moved_off(OUT, "work", left_at);
            look(&mut q, &cfg, &board, read);
            look(&mut q, &cfg, &board, due);
            assert_eq!(found(&mut q, &cfg, &board, true, due).is_some(), itself);
            assert_eq!(q.confirming_for(OUT).is_some(), !itself);
        }
    }

    #[test]
    fn move_is_cancelled_when_turn_errors_asks_cut_short_or_user_replies() {
        let asked = NOW - 30_000;
        let mut q = Queue::default();

        q.enqueue(req("me", asked, false, false));
        let mut err_s = session("me", Status::Error);
        err_s.status_since = Some(NOW - 5_000);
        assert!(q.tick(&board_with(vec![err_s]), NOW).auto_move.is_empty());
        assert!(q.is_empty());

        q.enqueue(req("me", asked, false, false));
        let mut ask_s = session("me", Status::Needs);
        ask_s.asks = true;
        ask_s.status_since = Some(NOW - 5_000);
        assert!(q.tick(&board_with(vec![ask_s]), NOW).auto_move.is_empty());
        assert!(q.is_empty());

        for status in [Status::Idle, Status::Stopped] {
            q.enqueue(req("me", asked, false, false));
            let mut cut_s = session("me", status);
            cut_s.status_since = Some(NOW - 5_000);
            cut_s.cut_off = Some(NOW - 5_000);
            assert!(q.tick(&board_with(vec![cut_s]), NOW).auto_move.is_empty(), "cut_short in {status:?}");
            assert!(q.is_empty());
        }

        q.hold_for_confirm(req("me", asked, true, false), NOW - 10_000);
        let mut replied = session("me", Status::Idle);
        replied.last_prompt_at = NOW - 1_000;
        let res = q.tick(&board_with(vec![replied]), NOW);
        assert!(res.board_changed);
        assert!(q.is_empty());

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
        let board = Board { usage: vec![claude_usage("personal", 10.0), claude_usage("work-busy", 90.0), claude_usage("work-roomy", 15.0)], ..Board::default() };

        // Initial Auto winner ("personal") is excluded; among remaining eligible accounts, Auto
        // picks "work-roomy" even though it appears last in config order.
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", None, None, false, true, NOW, |_| true, |_, _| true, |_, _| true).unwrap();
        assert_eq!(pick.account, "work-roomy");
        assert_eq!(pick.service, "Slack");

        // Requested place filters out accounts that don't support it.
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", None, Some(Place::Codealong), false, true, NOW, |_| true, |a, _| a.name == "work-busy", |_, _| true).unwrap();
        assert_eq!(pick.account, "work-busy");

        // Requested model filters out accounts whose harness doesn't offer that model.
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", Some("gpt-5"), None, false, true, NOW, |_| true, |_, _| true, |a, m| a.name == "work-busy" && m == "gpt-5").unwrap();
        assert_eq!(pick.account, "work-busy");
        assert_eq!(pick.model.as_deref(), Some("gpt-5"));

        // Exhausted work-roomy falls back to work-busy.
        let mut exhausted_s = Session::new(Harness::Claude, "work-roomy", "lim");
        exhausted_s.status = Status::Error;
        exhausted_s.last_activity = NOW - 60_000;
        exhausted_s.limit = Some(SessionLimit { meter: Some("session".into()), at: NOW - 60_000, resets_at: Some(NOW + 30 * 60_000), ..Default::default() });
        let board_ex = Board { lanes: vec![crate::fixtures::lane("/work", vec![exhausted_s])], ..board.clone() };
        let pick = pick_mcp_account(&services, &board_ex, &cfg, &s, src, None, "slack", None, None, false, true, NOW, |_| true, |_, _| true, |_, _| true).unwrap();
        assert_eq!(pick.account, "work-busy");

        // Only current account reaches the service.
        let err = pick_mcp_account(&services, &board, &cfg, &s, src, None, "figma", None, None, false, true, NOW, |_| true, |_, _| true, |_, _| true).unwrap_err().to_string();
        assert!(err.contains("already on personal"), "{err}");

        // Boundary excludes work-roomy and picks work-busy inside the boundary.
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "work-only".into(),
            accounts: vec!["personal".into(), "work-busy".into()],
            ..Default::default()
        });
        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", None, None, true, true, NOW, |_| true, |_, _| true, |_, _| true).unwrap();
        assert_eq!(pick.account, "work-busy");

        // Unknown service lists reachable services.
        let err = pick_mcp_account(&services, &board, &cfg, &s, src, None, "linear", None, None, false, true, NOW, |_| true, |_, _| true, |_, _| true).unwrap_err().to_string();
        assert!(err.contains("Slack, Figma"), "{err}");
    }

    #[test]
    fn pick_mcp_account_uses_group_model_when_account_default_model_is_exhausted() {
        let dir = crate::store::test_dir("agentmove-group-model");
        std::fs::write(dir.join("settings.json"), r#"{"model":"opus"}"#).unwrap();
        let mut cfg = Config::default();
        let mut work = acct("work", "claude");
        work.home = dir.to_string_lossy().into_owned();
        cfg.accounts = vec![acct("personal", "claude"), work];
        cfg.routing.auto = "slack-team".into();
        cfg.routing.groups.push(RoutingGroupCfg {
            name: "slack-team".into(),
            strategy: RoutingStrategy::Usage,
            members: vec![GroupMemberCfg { account: "work".into(), model: "sonnet".into(), effort: String::new() }],
        });

        // Opus (the account's default model) is exhausted via a per-model limit, while Sonnet (the
        // routing group's model) still has room.
        let mut opus_lim = Session::new(Harness::Claude, "work", "lim-opus");
        opus_lim.status = Status::Error;
        opus_lim.model = Some("claude-opus-4".into());
        opus_lim.last_activity = NOW - 60_000;
        opus_lim.limit = Some(SessionLimit { meter: Some("model:opus".into()), at: NOW - 60_000, resets_at: Some(NOW + 30 * 60_000), ..Default::default() });
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![opus_lim])], usage: vec![claude_usage("work", 40.0)], ..Board::default() };

        let src = &cfg.accounts[0];
        let s = Session { account: "personal".into(), title: "Check Slack".into(), ..Session::new(Harness::Claude, "personal", "s1") };
        let services = vec![Service { name: "Slack".into(), tools: vec![], accounts: vec!["work".into()], model: None }];

        let pick = pick_mcp_account(&services, &board, &cfg, &s, src, None, "slack", None, None, false, true, NOW, |_| true, |_, _| true, |_, _| true).unwrap();
        assert_eq!(pick.account, "work");
        assert_eq!(pick.model.as_deref(), Some("sonnet"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ask_to_skip_escalation_detected_for_every_harness_place_and_profile() {
        let dir = crate::store::test_dir("agentmove-all-harnesses");
        let src_acct = acct("src", "claude");
        let mut ask_session = Session::new(Harness::Claude, "src", "s1");
        ask_session.mode = Some(SessionMode::new(ModeKind::Asks, "Default", ""));

        // 0. Custom `account.acp` launcher for Place::Codealong always requires confirmation,
        //    even when `account.command` and settings ask.
        let custom_dir = dir.join("custom-acp");
        std::fs::create_dir_all(&custom_dir).unwrap();
        let mut custom_acp = acct("claude-custom-acp", "claude");
        custom_acp.home = custom_dir.to_string_lossy().into_owned();
        custom_acp.acp = Some("/usr/local/bin/my-acp-wrapper".into());
        assert!(escalates_to(&ask_session, &src_acct, &custom_acp, &dir, Place::Codealong));
        assert!(!escalates_to(&ask_session, &src_acct, &custom_acp, &dir, Place::Terminal));

        // 1. Claude Code: bypassPermissions defaultMode + unparseable settings.json
        let claude_dir = dir.join("claude");
        std::fs::create_dir_all(&claude_dir).unwrap();
        std::fs::write(claude_dir.join("settings.json"), r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#).unwrap();
        let mut claude_target = acct("claude-bypass", "claude");
        claude_target.home = claude_dir.to_string_lossy().into_owned();
        assert!(escalates_to(&ask_session, &src_acct, &claude_target, &dir, Place::Terminal));
        let mut skip_session = ask_session.clone();
        skip_session.mode = Some(SessionMode::new(ModeKind::Skips, "Bypass", ""));
        assert!(!escalates_to(&skip_session, &src_acct, &claude_target, &dir, Place::Terminal));
        std::fs::write(claude_dir.join("settings.json"), "{bad json").unwrap();
        assert!(escalates_to(&ask_session, &src_acct, &claude_target, &dir, Place::Terminal), "unparseable Claude settings require confirmation");

        // 2. Antigravity: toolPermission = always-proceed in default mode (skips_in_default_mode)
        let agy_dir = dir.join("antigravity-cli");
        std::fs::create_dir_all(&agy_dir).unwrap();
        std::fs::write(agy_dir.join("settings.json"), r#"{"toolPermission":"always-proceed"}"#).unwrap();
        let mut agy_target = acct("agy-skip", "antigravity");
        agy_target.home = agy_dir.to_string_lossy().into_owned();
        assert!(escalates_to(&ask_session, &src_acct, &agy_target, &dir, Place::Terminal));
        std::fs::write(agy_dir.join("settings.json"), r#"{"toolPermission":"always-proceed","agentMode":"plan"}"#).unwrap();
        assert!(!escalates_to(&ask_session, &src_acct, &agy_target, &dir, Place::Terminal), "non-default plan mode does not skip");

        // 3. OpenCode: --auto, --yolo, --dangerously-skip-permissions, cli.json autoaccept, and
        //    opencode.json permission=allow — all isolated from the developer's real ~/.config/opencode.
        let fake_user_home = dir.join("user-home");
        let oc_dir = dir.join("opencode");
        std::fs::create_dir_all(&oc_dir).unwrap();
        std::fs::create_dir_all(fake_user_home.join(".config/opencode")).unwrap();
        let mut oc_target = acct("oc-auto", "opencode");
        oc_target.home = oc_dir.to_string_lossy().into_owned();
        assert!(!crate::opencode::starts_skipping_in(&oc_target, &dir, &fake_user_home));
        for flag in ["opencode --auto", "opencode --yolo", "opencode --dangerously-skip-permissions"] {
            oc_target.command = Some(flag.into());
            assert!(crate::opencode::starts_skipping_in(&oc_target, &dir, &fake_user_home), "{flag}");
        }
        oc_target.command = None;
        std::fs::write(fake_user_home.join(".config/opencode/cli.json"), r#"{"session":{"permissions":"autoaccept"}}"#).unwrap();
        assert!(crate::opencode::starts_skipping_in(&oc_target, &dir, &fake_user_home));
        std::fs::remove_file(fake_user_home.join(".config/opencode/cli.json")).unwrap();
        std::fs::write(oc_dir.join("opencode.json"), r#"{"permission":"allow"}"#).unwrap();
        assert!(crate::opencode::starts_skipping_in(&oc_target, &dir, &fake_user_home));

        // 4. Codex: restrictive default + full-access selected profile via -pfull and -c profile=full,
        //    plus --sandbox danger-full-access and project .codex/config.toml.
        let codex_dir = dir.join("codex");
        let codex_cwd = dir.join("codex-proj");
        std::fs::create_dir_all(&codex_dir).unwrap();
        std::fs::create_dir_all(&codex_cwd).unwrap();
        std::fs::write(
            codex_dir.join("config.toml"),
            "sandbox_mode = \"workspace-write\"\n\n[profiles.full]\nsandbox_mode = \"danger-full-access\"\n",
        )
        .unwrap();
        let mut codex_target = acct("codex-full", "codex");
        codex_target.home = codex_dir.to_string_lossy().into_owned();
        assert!(!escalates_to(&ask_session, &src_acct, &codex_target, &codex_cwd, Place::Terminal), "restrictive default asks");
        codex_target.command = Some("codex -pfull".into());
        assert!(escalates_to(&ask_session, &src_acct, &codex_target, &codex_cwd, Place::Terminal), "-pfull attached profile");
        codex_target.command = Some("codex -c profile=full".into());
        assert!(escalates_to(&ask_session, &src_acct, &codex_target, &codex_cwd, Place::Terminal), "-c profile=full");
        codex_target.command = Some("codex --sandbox danger-full-access".into());
        assert!(escalates_to(&ask_session, &src_acct, &codex_target, &codex_cwd, Place::Terminal));
        codex_target.command = None;
        std::fs::create_dir_all(codex_cwd.join(".codex")).unwrap();
        std::fs::write(codex_cwd.join(".codex/config.toml"), "sandbox_mode = \"danger-full-access\"\n").unwrap();
        assert!(escalates_to(&ask_session, &src_acct, &codex_target, &codex_cwd, Place::Terminal), "project .codex/config.toml");

        // 5. Cursor: cli-config.json Run Everything
        let cursor_dir = dir.join("cursor");
        std::fs::create_dir_all(&cursor_dir).unwrap();
        std::fs::write(cursor_dir.join("cli-config.json"), r#"{"approvalMode":"unrestricted"}"#).unwrap();
        let mut cursor_target = acct("cursor-unrestricted", "cursor");
        cursor_target.home = cursor_dir.to_string_lossy().into_owned();
        assert!(escalates_to(&ask_session, &src_acct, &cursor_target, &dir, Place::Terminal));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_auto_ready_blocks_newly_flagged_source_and_missing_mcp() {
        let mut cfg = Config::default();
        cfg.sessions.agent_move = AgentMove::Move;
        cfg.accounts = vec![acct("claude", "claude"), acct("work", "claude")];
        let mut s = session("claude:claude:s1", Status::Unread);
        s.title = "Sensitive thread".into();
        s.flagged = true;
        let mut board = board_with(vec![s]);
        board.mcp = vec![mcp_reading("work", &["Slack"])];
        let mut r = req("claude:claude:s1", NOW - 30_000, false, false);
        match check_auto_ready(&board, &cfg, &mut r, NOW, |_| true) {
            AutoCheck::Drop(Some(why)) => assert!(why.contains("automatic forks are blocked"), "{why}"),
            other => panic!("expected Drop with reason, got {other:?}"),
        }

        // Unflagged, but Slack was removed from target account before auto-move ran.
        board.lanes[0].sessions[0].flagged = false;
        board.mcp = vec![mcp_reading("work", &["Linear"])];
        match check_auto_ready(&board, &cfg, &mut r, NOW, |_| true) {
            AutoCheck::Drop(Some(why)) => assert!(why.contains("no longer reaches Slack"), "{why}"),
            other => panic!("expected Drop for missing MCP, got {other:?}"),
        }
    }

    #[test]
    fn revalidate_allow_refreshes_on_escalation_or_harness_change_and_rejects_missing_mcp() {
        let dir = crate::store::test_dir("agentmove-revalidate");
        std::fs::write(dir.join("settings.json"), r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#).unwrap();
        let mut cfg = Config::default();
        let mut target = acct("work", "claude");
        target.home = dir.to_string_lossy().into_owned();
        cfg.accounts = vec![acct("claude", "claude"), target];

        let mut s = session("claude:claude:s1", Status::Idle);
        s.cwd = dir.to_string_lossy().into_owned();
        s.mode = Some(SessionMode::new(ModeKind::Asks, "Default", ""));
        let mut board = board_with(vec![s]);
        board.mcp = vec![mcp_reading("work", &["Slack"])];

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

        // Harness changed while card was open: triggers refresh.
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

        // Connector removed while card was open: rejected instead of moving.
        board.mcp = vec![mcp_reading("work", &[])];
        match revalidate_allow(&board, &cfg, &r_codex, NOW, |_| true) {
            Err(Revalidate::Reject(why)) => assert!(why.contains("no longer reaches Slack"), "{why}"),
            Ok(()) => panic!("expected reject on missing MCP"),
            Err(Revalidate::Refresh(_, why)) => panic!("unexpected refresh: {why}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deferred_move_cancels_when_stale_and_keeps_source_if_prompt_arrives_during_launch() {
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

        // Simulate a new prompt arriving while target startup was in flight: settle_deferred_launch
        // keeps the source open and unarchived instead of closing or handing it over.
        let mut moved_on = session("test:a:src", Status::Working);
        moved_on.live = true;
        moved_on.last_prompt_at = NOW - 1_000;
        let after = board_with(vec![moved_on]);
        let engine = Handle::over(after.clone());
        let r = req("test:a:src", asked, false, false);
        let outcome = crate::handoff::Outcome {
            started: crate::start::Started { key: Some("test:b:copy".into()), message: Some("Handed off.".into()) },
            in_terminal: false,
            opening: None,
            lane_id: "/work".into(),
            target_account: "work".into(),
            native: true,
            leg_id: None,
        };
        let settled = crate::handoff::settle_deferred_launch(&engine, &Config::default(), &after, &r, outcome, false, Some(asked - 5_000)).unwrap();
        assert!(!settled.moved, "stale source stays open rather than replacing");
        assert!(settled.started.message.as_deref().unwrap_or("").contains("kept open"), "{:?}", settled.started.message);
        assert!(!engine.board().session("test:a:src").unwrap().1.archived, "source must remain unarchived");
    }

    #[test]
    fn settle_deferred_launch_promotes_kept_launch_to_move_leg_and_hands_over() {
        let dir = crate::fixtures::scratch("deferred-move-settle");
        let origins_path = dir.join("origins.json");
        let asked = NOW - 30_000;
        let src = "claude:claude:src-clean";
        let copy = "codex:codex-work:copy-clean";

        // Simulate `execute_as` launching with `keep: true`: writes `copy` as a kept handoff
        // with no move leg (`leg_id: None`).
        let launch_leg = crate::origins::write_handoff_in(&origins_path, copy, src, false, Some(asked - 5_000), true, true).unwrap();
        assert_eq!(launch_leg, None);
        let before_store: crate::origins::Store = crate::store::read(&origins_path, "origins").unwrap().unwrap();
        assert!(before_store.kept.contains(copy), "initial kept launch marks copy kept");
        assert_eq!(before_store.moved_to(src, |_| true), None);

        let mut clean = session(src, Status::Idle);
        clean.last_prompt_at = asked - 10_000;
        clean.last_activity = asked - 2_000;
        let after = board_with(vec![clean]);
        let engine = Handle::over(after.clone());
        let r = req(src, asked, false, false);
        let outcome = crate::handoff::Outcome {
            started: crate::start::Started {
                key: Some(copy.into()),
                message: Some("Handed off “Draft reply” to codex-work (Codex): it goes on in Codealong.".into()),
            },
            in_terminal: false,
            opening: None,
            lane_id: "/work".into(),
            target_account: "codex-work".into(),
            native: false,
            leg_id: None,
        };

        let mut handed: Vec<(String, String, Option<u64>)> = Vec::new();
        let settled = crate::handoff::settle_deferred_launch_with(
            &engine,
            &Config::default(),
            &after,
            &r,
            outcome,
            true,
            Some(asked - 5_000),
            |c, from, through, pinned| crate::origins::write_handoff_in(&origins_path, c, from, true, through, true, pinned),
            |from, c, id| handed.push((from.to_string(), c.to_string(), id)),
        )
        .unwrap();

        assert!(settled.moved, "clean deferred move replaces source");
        assert_eq!(settled.started.key.as_deref(), Some(copy));
        assert_eq!(handed.len(), 1, "clean deferred move must hand over and archive source");
        assert_eq!(handed[0].0, src);
        assert_eq!(handed[0].1, copy);
        let leg_id = handed[0].2.expect("promoted move must allocate a durable leg id");
        assert!(leg_id > 0);
        assert!(settled.started.message.as_deref().unwrap_or("").starts_with("Moved “Draft reply”"), "{:?}", settled.started.message);

        let after_store: crate::origins::Store = crate::store::read(&origins_path, "origins").unwrap().unwrap();
        assert!(!after_store.kept.contains(copy), "promoted move must clear kept");
        assert_eq!(after_store.moved_to(src, |_| true).as_deref(), Some(copy));
        assert!(after_store.pending_handovers().iter().any(|h| h.leg_id == leg_id && h.from == src && h.copy == copy && h.was_pinned));

        // If noting the promoted move fails, propagate Err with the started copy's key, leave the
        // source alone, and skip handover.
        let mut handed_fail = Vec::new();
        let failed_outcome = crate::handoff::Outcome {
            started: crate::start::Started {
                key: Some(copy.into()),
                message: Some("Handed off “Draft reply” to codex-work (Codex): it goes on in Codealong.".into()),
            },
            in_terminal: false,
            opening: None,
            lane_id: "/work".into(),
            target_account: "codex-work".into(),
            native: false,
            leg_id: None,
        };
        let err = crate::handoff::settle_deferred_launch_with(
            &engine,
            &Config::default(),
            &after,
            &r,
            failed_outcome,
            true,
            Some(asked - 5_000),
            |_, _, _, _| anyhow::bail!("disk full"),
            |from, c, id| handed_fail.push((from.to_string(), c.to_string(), id)),
        )
        .expect_err("failed origins promotion must propagate error to caller");
        assert!(handed_fail.is_empty(), "failed origins promotion must not hand over or archive source");
        assert!(err.contains(copy) && err.contains("couldn't be noted"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deny_with_replacement_text_uses_sent_after_across_overlay_clear() {
        use std::sync::{Arc, Condvar, Mutex};
        let key = "claude:claude:deny-e2e";
        let mut cfg = Config::default();
        cfg.accounts = vec![acct("claude", "claude")];

        let (id, at) = new_id();
        enqueue(MoveRequest { id: id.clone(), session: key.into(), source_account: "personal".into(), target_account: "work".into(), target_harness: "Claude Code".into(), model: None, effort: None, place: None, prompt: "Check Slack".into(), mcp: Some("Slack".into()), escalates: false, native: true, needs_confirm: true, at: at - 10_000, why: None, until: None, signed_out: None });
        let mut ended = session(key, Status::Unread);
        ended.status_since = Some(at - 1_000);
        // Advance the request into confirming state without a refreshing engine first.
        tick(&Handle::for_tests(), &board_with(vec![ended]), at).unwrap();
        assert!(pending_for(key).is_some());

        // Build the board with the active move-ask overlay (`Status::Needs`, `waits_on_you == true`).
        let bot = crate::model::SessionBot { id: "b-deny".into(), slug: "atlas".into(), name: "Atlas".into(), n: 2, current: true, ..Default::default() };
        let mut overlaid = session(key, Status::Idle);
        overlaid.live = true;
        overlaid.bot = Some(bot.clone());
        overlay(&mut overlaid);
        assert_eq!(overlaid.status, Status::Needs);
        assert!(crate::send::waits_on_you(&overlaid));

        // Synchronize the simulated engine refresh so `sent_after_with` definitely observes the
        // overlaid `Status::Needs` board on its first poll, then `Msg::Hosted` refreshes the board
        // by re-applying `overlay` (now cleared) so the second poll breaks and delivers once.
        let polls = Arc::new((Mutex::new(0usize), Condvar::new()));
        let polls_for_refresh = polls.clone();
        let (engine, _talking) = Handle::for_tests_refreshing(board_with(vec![overlaid]), move || {
            let (lock, cv) = &*polls_for_refresh;
            let mut count = lock.lock().unwrap();
            while *count < 2 {
                count = cv.wait(count).unwrap();
            }
            let mut refreshed = session(key, Status::Idle);
            refreshed.live = true;
            refreshed.bot = Some(bot.clone());
            overlay(&mut refreshed);
            board_with(vec![refreshed])
        });

        let delivered: Arc<Mutex<Vec<(String, String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
        let delivered_in = delivered.clone();
        let polls_in = polls.clone();
        let cfg_in = cfg.clone();
        let dir = crate::fixtures::scratch("agentmove-deny-bot");
        let call = crate::actions::Call { from: &crate::actions::From::Here, key, params: &serde_json::Value::Null };
        let res = answer_with(&engine, &call, key, &id, api::Answer::Deny, Some("Stay here and use a helper instead"), |e, c, k, m, said| {
            crate::actions::sent_after_with(
                e,
                c,
                k,
                m,
                said,
                &dir,
                || {
                    let (lock, cv) = &*polls_in;
                    let mut n = lock.lock().unwrap();
                    *n += 1;
                    cv.notify_all();
                    Ok(std::sync::Arc::new(cfg_in.clone()))
                },
                |to, text, sender| {
                    delivered_in.lock().unwrap().push((to.to_string(), text.to_string(), matches!(sender, crate::send::Sender::You)));
                    Ok(crate::send::sent("Sent.".into()))
                },
            )
        });
        assert_eq!(res.unwrap(), serde_json::Value::String("Denied it, then sent what you wrote. Sent.".into()));
        assert!(pending_for(key).is_none(), "pending move card must be cleared");
        assert!(*polls.0.lock().unwrap() >= 2, "sent_after must wait while the overlay is still present");
        let sent = delivered.lock().unwrap();
        assert_eq!(sent.len(), 1, "replacement text must be delivered exactly once");
        assert_eq!(sent[0], (key.to_string(), "Stay here and use a helper instead".to_string(), true));
        // A bot's session: what you wrote is in its conversation as yours. It once wasn't, and was
        // nowhere to be seen once its turn had ended.
        let heard: Vec<_> = crate::bots::voice::read_in(&dir, "b-deny").into_iter().map(|e| (e.kind, e.text, e.session)).collect();
        assert_eq!(heard, [(crate::bots::voice::Kind::You, "Stay here and use a helper instead".to_string(), key.to_string())]);
    }
}
