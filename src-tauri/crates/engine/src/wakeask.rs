//! Messages held for a stopped session awaiting its user's one-click "Resume & send" approval
//! (`send.rs::NeedsWakeApproval`).
//!
//! When an agent sends a message to a stopped, unarchived session (`codealong session send`) and
//! automatic waking doesn't apply (`[sessions] resume_for_any_session` is off without a start link
//! or a waking bot's own session, or the stopped session skips permission prompts where the sender
//! doesn't), the server holds the message here instead of failing with nothing sent.
//!
//! Unlike `outbox.rs` (which auto-sends once a live session's prompt clears), a held wake NEVER
//! resumes or sends on its own: it lays a `Pending::wake` card onto the target session
//! (`board::apply_wake_ask`, surfacing it in Needs you and waking any earlier snooze) until its
//! user explicitly clicks **Resume & send** (from this machine or their phone) or **Deny**.
//! Persisted in `held-wakes.json` next to the config so it outlasts a relaunch, and dropped after
//! a day (or if the target is archived or moved).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use codealong_peer::api;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::{Call, From};
use crate::attachments::{self, Style};
use crate::config::{AccountCfg, Config};
use crate::engine::{Handle, Trouble};
use crate::model::{Board, Session, Status};
use crate::origins::Store as Origins;
use crate::send::{self, quoted, Route, Sender, Sent, WaitsOnItsUser};
use crate::start::Place;

/// Typed error returned by `send::wake::wakes` when an agent sends a message to a stopped, unarchived
/// session that automatic waking won't resume on its own (`resume_for_any_session` off, or target
/// skips permission prompts where the sender doesn't). The server catches this to hold the message
/// for one-click "Resume & send" approval; callers without a server see `reason`.
#[derive(Debug, Clone)]
pub(crate) struct NeedsWakeApproval {
    pub(crate) to: String,
    pub(crate) title: String,
    pub(crate) escalates: bool,
    pub(crate) bot_slug: Option<String>,
    pub(crate) reason: String,
}

impl std::fmt::Display for NeedsWakeApproval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for NeedsWakeApproval {}

impl NeedsWakeApproval {
    pub(crate) fn setting_refused(to: &str, title: &str, bot_slug: Option<&str>, whom: Option<&str>, escalates: bool) -> Self {
        let q = quoted(title);
        let instead = "Its user can resume it, or `codealong start` starts a new session.";
        let reason = match whom {
            Some(w) => format!("{q} isn't running, and its user turned off resuming a session for {w}, or for any session (`[sessions] resume_for_sessions_it_started` and `resume_for_any_session`), so nothing was sent. {instead}"),
            None => match bot_slug {
                Some(slug) => format!("{q} isn't running, and its user turned off resuming a session for another session's message (`[sessions] resume_for_any_session`), so nothing was sent. {instead} Its user can let this bot's messages resume sessions in the bot's settings (May wake sessions), or with `codealong bot edit {slug} --may-wake` in their own terminal."),
                None => format!("{q} isn't running, and its user turned off resuming a session for another session's message (`[sessions] resume_for_any_session`), so nothing was sent. {instead}"),
            },
        };
        Self { to: to.into(), title: title.into(), escalates, bot_slug: bot_slug.map(String::from), reason }
    }

    pub(crate) fn permission_refused(to: &str, title: &str, bot_slug: Option<&str>) -> Self {
        let q = quoted(title);
        let instead = "Its user can resume it, or `codealong start` starts a new session.";
        let reason = format!("{q} isn't running, and it skips permission prompts (or may: Codealong can't tell) where your session doesn't, so it would hold your message for its user: Codealong doesn't resume it on it, and nothing was sent. {instead}");
        Self { to: to.into(), title: title.into(), escalates: true, bot_slug: bot_slug.map(String::from), reason }
    }
}

/// Checks whether automatic waking of a stopped session is allowed, or returns a refusal
/// (`NeedsWakeApproval` when the server should hold it for Resume & send, or a plain error when
/// the session is archived or has no out-of-sight resume place).
pub(crate) fn check_auto_wake(
    cfg: &Config,
    session: &Session,
    linked_whom: Option<&str>,
    bot: Option<(&str, bool)>,
    bypasses: bool,
    holds: impl FnOnce() -> bool,
    place: impl FnOnce() -> Option<Place>,
) -> Result<Place> {
    let title = quoted(&session.title);
    let instead = "Its user can resume it, or `codealong start` starts a new session.";
    if session.archived {
        bail!("{title} isn't running, and its user archived it or marked it done, so Codealong doesn't resume it and nothing was sent. {instead}");
    }
    let sessions = &cfg.sessions;
    let bot_slug = bot.map(|(s, _)| s);
    let waking_bot = bot.is_some_and(|(_, w)| w);
    let setting_blocks = if !sessions.resume_for_any_session && !waking_bot {
        match linked_whom {
            None => Some(None),
            Some(_) if sessions.resume_for_sessions_it_started => None,
            Some(w) => Some(Some(w)),
        }
    } else {
        None
    };
    let permission_blocks = !bypasses && holds();
    if let Some(whom) = setting_blocks {
        return Err(NeedsWakeApproval::setting_refused(&session.key, &session.title, bot_slug, whom, permission_blocks).into());
    }
    if permission_blocks {
        return Err(NeedsWakeApproval::permission_refused(&session.key, &session.title, bot_slug).into());
    }
    place().ok_or_else(|| anyhow!("{title} isn't running, and its account can't resume it out of sight, so nothing was sent. {instead}"))
}

/// Where resuming a session for an approved held wake goes: out of sight where its account offers
/// that, else its default resume place (`start::default_resume_place`).
fn wake_place(account: &AccountCfg) -> Place {
    let home = crate::util::home();
    crate::start::resume_out_of_sight(account, &home).unwrap_or_else(|| crate::start::default_resume_place(account, &home))
}

/// Human phrase for where an approved held wake will resume `session` ("in the background",
/// "in Codealong", "in Rex").
fn wake_place_words(cfg: &Config, session: &Session) -> String {
    let Some(account) = crate::harness::account_of(cfg, session) else { return "in the background".into() };
    crate::start::place_words(wake_place(&account), cfg)
}

/// Where `session`, which isn't running, is resumed with a message you let out of a boundary to it
/// (letout.rs), as an approved held wake resumes one. None for one that runs, or that takes what
/// it's sent without a resume (one Codealong runs, the Codex app), and for one that can't be
/// resumed, whose send says why.
pub(crate) fn place_to_resume(cfg: &Config, session: &Session) -> Option<Place> {
    if session.live || session.archived || session.hosted || session.host_app.is_some() {
        return None;
    }
    let account = crate::harness::account_of(cfg, session).filter(|a| a.ensure_on().is_ok())?;
    let resumes = crate::harness::adapter(session.harness).routes(&account, session).iter().any(|r| matches!(r, Route::Resume));
    resumes.then(|| wake_place(&account))
}

/// What a card that would resume `session` (`place_to_resume`) for a message of the session
/// `from` says of it: where, and whether it skips permission prompts where `from` doesn't.
pub(crate) fn ask_to_resume(board: &Board, cfg: &Config, from: &str, session: &Session) -> Option<api::WakeAsk> {
    let place = crate::start::place_words(place_to_resume(cfg, session)?, cfg);
    let account = crate::harness::account_of(cfg, session)?;
    let holds = || crate::harness::adapter(session.harness).would_hold_messages(&crate::harness::Ctx::of(&account), session);
    let escalates = !send::claims_bypass(board, cfg, from) && holds();
    Some(api::WakeAsk { place, escalates })
}

/// Whether `send::deliver_with` may evaluate `wakes` ahead of `ensure_not_waiting` for a stopped
/// session: true unless a terminal run or account-move confirmation is already waiting on `key`
/// (which takes precedence over waking).
pub(crate) fn allows_before_wait(key: &str) -> bool {
    crate::terminal::of_session(key).is_none() && crate::agentmove::pending_for(key).is_none()
}

/// Delivers a held wake-and-send message that its user explicitly approved: validates move/archive/
/// boundary/account state, resumes the session if still stopped, or delivers to it if live.
fn deliver_approved(engine: &Handle, board: &Board, cfg: &Config, session_key: &str, text: &str, sender: &Sender) -> Result<Sent> {
    let origins = crate::origins::current();
    send::ensure_not_moved(&origins, board, session_key)?;
    let (lane, session) = board.session(session_key).ok_or_else(|| anyhow!("That session isn't on the board any more."))?;
    if session.archived {
        bail!("{} was archived, so nothing was sent.", quoted(&session.title));
    }
    if text.trim().is_empty() {
        bail!("There's nothing to send.");
    }
    let account = crate::harness::account_of(cfg, session).ok_or_else(|| anyhow!("There's no account named {} in config.toml.", session.account))?;
    if let Some(group) = send::leaves_boundary(board, cfg, sender, session) {
        bail!("{} is outside the boundary {group} its sender is in, so nothing was sent.", quoted(&session.title));
    }
    if !allows_before_wait(session_key) {
        return Err(WaitsOnItsUser { to: session.key.clone(), title: session.title.clone(), agent: true }.into());
    }
    if session.hosted {
        if crate::acp::pending(session_key).is_some() {
            return Err(WaitsOnItsUser { to: session.key.clone(), title: session.title.clone(), agent: true }.into());
        }
        let formatted = send::format_for_question(board, text, sender);
        let expanded = attachments::expand(&formatted, Style::Path);
        return crate::acp::send_as(&account, session_key, &expanded, Some(Path::new(&lane.path)), crate::acp::QueueAuthor::from_sender(sender));
    }
    if !session.live && session.status != Status::Working {
        account.ensure_on()?;
    }
    let adapter = crate::harness::adapter(session.harness);
    let routes = adapter.routes(&account, session);
    if !session.live && routes.iter().any(|r| matches!(r, Route::Resume)) {
        return send::send_approved_wake(engine, board, cfg, &origins, session, &account, text, sender, Some(wake_place(&account)));
    }
    let ctx = crate::harness::Ctx::of(&account);
    if adapter.pending(&ctx, session).is_some() {
        return Err(WaitsOnItsUser { to: session.key.clone(), title: session.title.clone(), agent: true }.into());
    }
    send::send_approved_wake(engine, board, cfg, &origins, session, &account, text, sender, None)
}

/// Prefix of every held wake-and-send confirmation id (`Pending::id`), so `actions/prompts.rs`
/// routes answers and discards here.
const PREFIX: &str = "wake-";

/// How long an unanswered Resume & send card stays held before expiring.
const KEEP_MS: i64 = 24 * 60 * 60 * 1000;

/// Maximum held wake approvals queued per target session.
const MOST: usize = 20;

/// How often the background clock checks for expiry while anything is held.
const LOOK_EVERY: Duration = Duration::from_secs(30);

const POISONED_MSG: &str = "The wake-approval automation stopped after an internal error (its state was left inconsistent). Quitting Codealong and its server starts it afresh.";

pub fn is_id(id: &str) -> bool {
    id.starts_with(PREFIX)
}

fn next_id(at: i64) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{PREFIX}{at}-{}", N.fetch_add(1, Ordering::Relaxed))
}

/// One agent message waiting for user approval to resume a stopped session.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HeldWake {
    pub id: String,
    /// Target session key.
    pub to: String,
    /// Target session title when held.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Original sending session key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Sender session title when held (kept if the sender is archived later).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from_title: String,
    pub text: String,
    /// One-way notice (`--fyi`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    /// Target skips permission prompts (or may) where the sending session doesn't.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalates: bool,
    /// When it was held (epoch ms).
    pub at: i64,
    /// Persisted true while delivery is in flight so a restart never resumes a session twice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attempted: bool,
}

impl HeldWake {
    pub(crate) fn sender(&self) -> Sender {
        if self.fyi { Sender::AgentFyi(self.from.clone()) } else { Sender::Agent(self.from.clone()) }
    }

    fn from_name<'a>(&'a self, board: Option<&'a Board>) -> &'a str {
        let live = self
            .from
            .as_deref()
            .and_then(|k| board.and_then(|b| b.session(k)).map(|(_, s)| s.title.trim()))
            .filter(|t| !t.is_empty());
        live.or_else(|| (!self.from_title.trim().is_empty()).then_some(self.from_title.trim())).unwrap_or("Another session")
    }

    fn from_quoted(&self, board: Option<&Board>) -> String {
        let name = self.from_name(board);
        if name == "Another session" { "another session".into() } else { quoted(name) }
    }
}

/// Outcome of trying to hold a wake approval.
#[derive(Debug, PartialEq)]
pub enum Holding {
    Held,
    Already,
    Full,
}

/// Outcome of discarding a held wake approval.
#[derive(Debug, PartialEq)]
pub enum Discard {
    Removed(HeldWake),
    Sending,
    Missing,
}

/// Notice owed to a sending session (if still live) when a held wake is dropped.
#[derive(Debug, Clone, PartialEq)]
struct DroppedNotice {
    from: Option<String>,
    text: String,
}

/// Pure in-memory store for held Resume & send approvals (persisted to `held-wakes.json`).
#[derive(Debug, Default)]
pub struct Store {
    held: Vec<HeldWake>,
    in_flight: HashSet<String>,
    /// Notices about entries dropped due to crash recovery on load.
    uncertain_notices: Vec<String>,
}

impl Store {
    pub fn new_at(held: Vec<HeldWake>, now: i64) -> Store {
        let (attempted, kept): (Vec<HeldWake>, Vec<HeldWake>) = held.into_iter().partition(|h| h.attempted);
        let mut uncertain_notices = Vec::new();
        for h in &attempted {
            let to = if h.title.trim().is_empty() { format!("the session {}", h.to) } else { quoted(&h.title) };
            let ago = crate::util::ago_words(h.at, now);
            uncertain_notices.push(format!(
                "A held Resume & send message for {to} (from {ago}) was already resuming when the previous server stopped; Codealong didn't resume it a second time. Check {to}."
            ));
        }
        Store { held: kept, in_flight: HashSet::new(), uncertain_notices }
    }

    pub fn hold(&mut self, h: HeldWake) -> Holding {
        let theirs = || self.held.iter().filter(|o| o.to == h.to);
        if theirs().any(|o| o.from == h.from && o.text.trim() == h.text.trim()) {
            return Holding::Already;
        }
        if theirs().count() >= MOST {
            return Holding::Full;
        }
        self.held.push(h);
        Holding::Held
    }

    pub fn first_for(&self, key: &str) -> Option<&HeldWake> {
        self.held.iter().find(|h| h.to == key && !self.in_flight.contains(&h.id))
    }

    pub fn stamp_for(&self, key: &str) -> Option<String> {
        let mut count = 0u32;
        let mut hash: u64 = 0xcbf29ce484222325;
        for h in self.held.iter().filter(|h| h.to == key && !self.in_flight.contains(&h.id)) {
            count += 1;
            for b in h.id.as_bytes() {
                hash ^= u64::from(*b);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            hash ^= 0xff;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        (count > 0).then(|| format!("w{count}:{hash:016x}"))
    }

    fn as_held_message(board: &Board, h: &HeldWake) -> api::HeldMessage {
        api::HeldMessage {
            id: h.id.clone(),
            from: h.from_name(Some(board)).to_string(),
            from_key: h.from.clone(),
            from_side: None,
            text: h.text.clone(),
            at: h.at,
        }
    }

    /// Pending approval card for the oldest unclaimed wake ask on `key`, with any additional held
    /// wakes attached in `Pending::held`.
    pub fn pending_for(&self, board: &Board, cfg: &Config, key: &str) -> Option<api::Pending> {
        let (_, session) = board.session(key)?;
        if session.archived {
            return None;
        }
        let mut matching = self.held.iter().filter(|h| h.to == key && !self.in_flight.contains(&h.id));
        let first = matching.next()?;
        let extras: Vec<api::HeldMessage> = matching.map(|h| Self::as_held_message(board, h)).collect();
        let place = wake_place_words(cfg, session);
        // Include resume + permission warning in `label` so older phone clients that ignore
        // `Pending::wake` still disclose both consequences before Allow.
        let label = if first.escalates {
            format!("Resume & send from {} · skips permission prompts", first.from_quoted(Some(board)))
        } else {
            format!("Resume & send from {}", first.from_quoted(Some(board)))
        };
        Some(api::Pending {
            id: first.id.clone(),
            label,
            input: Some(first.text.clone()),
            message: true,
            from_key: first.from.clone(),
            wake: Some(api::WakeAsk { place, escalates: first.escalates }),
            held: extras,
            ..api::Pending::default()
        })
    }

    /// All unclaimed held wakes for `key` as `HeldMessage` items (when another `Pending` has
    /// primary priority on `key`).
    pub fn all_as_held(&self, board: &Board, key: &str) -> Vec<api::HeldMessage> {
        self.held.iter().filter(|h| h.to == key && !self.in_flight.contains(&h.id)).map(|h| Self::as_held_message(board, h)).collect()
    }

    pub fn discard_at(&mut self, key: &str, id: &str) -> std::result::Result<(usize, HeldWake), Discard> {
        let Some(i) = self.held.iter().position(|h| h.to == key && h.id == id) else {
            return Err(Discard::Missing);
        };
        if self.in_flight.contains(id) {
            return Err(Discard::Sending);
        }
        Ok((i, self.held.remove(i)))
    }

    pub fn claim(&mut self, key: &str, id: &str) -> Option<HeldWake> {
        if self.in_flight.contains(id) {
            return None;
        }
        let i = self.held.iter().position(|h| h.to == key && h.id == id)?;
        self.held[i].attempted = true;
        self.in_flight.insert(id.to_string());
        Some(self.held[i].clone())
    }

    pub fn finish_claim(&mut self, id: &str, remove: bool) -> bool {
        self.in_flight.remove(id);
        let Some(i) = self.held.iter().position(|h| h.id == id) else { return false };
        if remove {
            self.held.remove(i);
            true
        } else {
            self.held[i].attempted = false;
            true
        }
    }

    /// Drops expired entries (> 24h) and entries whose target session was archived (including
    /// sessions extracted from `board` into `archived_index` by `ArchivedIndex::extract`) or moved.
    fn tick_with(&mut self, origins: &Origins, board: &Board, archived_index: &crate::archived::ArchivedIndex, now: i64) -> (bool, Vec<DroppedNotice>) {
        if board.loading {
            return (false, Vec::new());
        }
        let mut changed = false;
        let mut notices = Vec::new();
        let mut kept = Vec::with_capacity(self.held.len());
        for h in std::mem::take(&mut self.held) {
            if self.in_flight.contains(&h.id) {
                kept.push(h);
                continue;
            }
            let expired = now - h.at > KEEP_MS;
            let archived = archived_index.contains(&h.to) || board.session(&h.to).is_some_and(|(_, s)| s.archived);
            let moved = origins.moved_to(&h.to, |k| board.session(k).is_some());
            if !expired && !archived && moved.is_none() {
                kept.push(h);
                continue;
            }
            changed = true;
            let to = if h.title.trim().is_empty() { format!("the session {}", h.to) } else { quoted(&h.title) };
            let ago = crate::util::ago_words(h.at, now);
            let said = crate::util::clip(&h.text, 300);
            let why = if let Some(copy) = moved {
                format!("it moved to {copy}")
            } else if archived {
                "its user archived it".into()
            } else {
                "its user didn't approve resuming it within a day".into()
            };
            notices.push(DroppedNotice {
                from: h.from,
                text: format!("Your message to {to} ({}), held {ago} for Resume & send, wasn't sent: {why}. It began: “{said}”", h.to),
            });
        }
        self.held = kept;
        (changed, notices)
    }
}

static RUNS: AtomicBool = AtomicBool::new(false);

pub fn runs() -> bool {
    RUNS.load(Ordering::SeqCst)
}

fn path() -> PathBuf {
    crate::config::support_dir().join("held-wakes.json")
}

fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(Store::new_at(crate::store::load_whole(&path(), "held wake approvals"), crate::util::now_ms())))
}

fn save(st: &Store) -> Result<()> {
    let saved = crate::store::save_whole(&path(), &st.held);
    if let Err(e) = &saved {
        eprintln!("Couldn't save held wake approvals: {e:#}");
    }
    saved
}

/// Starts the held-wake store in the server, loading persisted entries from `held-wakes.json` and
/// running a lightweight expiry clock while any entries are held.
pub fn start(engine: Handle) {
    let (n, uncertain) = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        let uncertain = std::mem::take(&mut st.uncertain_notices);
        if !uncertain.is_empty() {
            let _ = save(&st);
        }
        (st.held.len(), uncertain)
    };
    if !uncertain.is_empty() {
        engine.went(Trouble::HeldMessages, Err(uncertain.join(" ")));
    }
    if n > 0 {
        eprintln!("Holding {n} message(s) awaiting Resume & send approval from before this server started.");
    }
    RUNS.store(true, Ordering::SeqCst);
    let started = std::thread::Builder::new().name("codealong-wakeask".into()).spawn(move || loop {
        std::thread::sleep(LOOK_EVERY);
        match store().lock() {
            Ok(st) if st.held.is_empty() => continue,
            Ok(st) => {
                drop(st);
                if let Err(why) = tick(&engine, &engine.board(), crate::util::now_ms()) {
                    engine.automation_fault("wakeask", Some(why));
                }
            }
            Err(_) => engine.automation_fault("wakeask", Some(POISONED_MSG.to_string())),
        }
    });
    if let Err(e) = started {
        eprintln!("codealong: held wake approvals expire only as the board changes: {e}");
    }
}

/// Holds an agent message for user Resume & send approval and returns what to tell the sender.
#[allow(clippy::too_many_arguments)]
pub fn hold(
    engine: &Handle,
    to: &str,
    title: &str,
    from: Option<String>,
    text: &str,
    fyi: bool,
    escalates: bool,
    bot_slug: Option<&str>,
) -> Result<Sent> {
    let board = engine.board();
    let from_title = from
        .as_deref()
        .and_then(|k| board.session(k).map(|(_, s)| s.title.trim().to_string()))
        .unwrap_or_default();
    let at = crate::util::now_ms();
    let h = HeldWake {
        id: next_id(at),
        to: to.to_string(),
        title: title.to_string(),
        from,
        from_title,
        text: text.to_string(),
        fyi,
        escalates,
        at,
        attempted: false,
    };
    let holding = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        let holding = st.hold(h);
        if holding == Holding::Held {
            if let Err(e) = save(&st) {
                st.held.pop();
                bail!("{} isn't running, and Codealong couldn't keep your message for Resume & send ({e:#}), so nothing was sent.", quoted(title));
            }
            eprintln!("Holding a message for {to} awaiting Resume & send approval.");
        }
        holding
    };
    if holding == Holding::Held {
        engine.hosted_changed();
    }
    let quoted_title = quoted(title);
    match holding {
        Holding::Held => {
            let bot_hint = match bot_slug {
                Some(slug) => format!(
                    " Its user can also let this bot resume sessions automatically in the bot's settings (May wake sessions), or with `codealong bot edit {slug} --may-wake` in their own terminal."
                ),
                None => String::new(),
            };
            Ok(send::sent(format!(
                "{quoted_title} isn't running, so Codealong holds your message for its user to Resume & send (for up to a day). Don't send it again.{bot_hint}"
            )))
        }
        Holding::Already => Ok(send::sent(format!(
            "Codealong already holds that message for {quoted_title} for its user to Resume & send, so it wasn't held twice."
        ))),
        Holding::Full => bail!(
            "{quoted_title} isn't running, and Codealong already holds {MOST} messages waiting for its user to Resume & send, so nothing was sent."
        ),
    }
}

/// Lays any active held wake approval onto `s` (`board::apply_wake_ask`) and mixes its fingerprint
/// into `s.held_stamp` so windows refresh `session_pending` whenever held wakes change.
pub fn overlay(s: &mut Session) {
    if !RUNS.load(Ordering::SeqCst) {
        return;
    }
    let Ok(st) = store().lock() else { return };
    if let Some(first) = st.first_for(&s.key) {
        let from = first.from_quoted(None);
        crate::board::apply_wake_ask(s, first.at, &from);
    }
    if let Some(stamp) = st.stamp_for(&s.key) {
        s.held_stamp = Some(match &s.held_stamp {
            Some(existing) => format!("{existing}+{stamp}"),
            None => stamp,
        });
    }
}

/// Primary `Pending::wake` card for `key`, when `key` has held wake approvals.
pub fn pending_for(board: &Board, cfg: &Config, key: &str) -> Option<api::Pending> {
    if !RUNS.load(Ordering::SeqCst) {
        return None;
    }
    store().lock().ok()?.pending_for(board, cfg, key)
}

/// All held wake approvals for `key` formatted as `HeldMessage` items (attached when another
/// `Pending` takes primary priority on `key`).
pub fn extra_held_for(board: &Board, key: &str) -> Vec<api::HeldMessage> {
    if !RUNS.load(Ordering::SeqCst) {
        return Vec::new();
    }
    store().lock().map(|st| st.all_as_held(board, key)).unwrap_or_default()
}

/// Discards held wake `id` for `key` (called from `actions/prompts.rs::discard_held`), persisting
/// `held-wakes.json` and notifying a live sender.
pub fn discard(engine: &Handle, key: &str, id: &str) -> Result<Discard> {
    if !RUNS.load(Ordering::SeqCst) {
        return Ok(Discard::Missing);
    }
    let result = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        match st.discard_at(key, id) {
            Ok((idx, removed)) => {
                if let Err(e) = save(&st) {
                    st.held.insert(idx, removed);
                    return Err(e);
                }
                Discard::Removed(removed)
            }
            Err(status) => status,
        }
    };
    if let Discard::Removed(ref h) = result {
        engine.hosted_changed();
        notify_declined(engine, h);
    }
    Ok(result)
}

/// Answers a held wake approval (`actions/prompts.rs::answer_here`):
/// - `Allow` (Resume & send): only from this machine or your phone; resumes the stopped session
///   (or delivers to it if it came back to life) with the sender's original byline and `bypasses = true`.
/// - `Deny`: drops it, notifies the sending session if still live, and if `saying` is provided,
///   sends/resumes with the user's own words.
pub(crate) fn answer(
    engine: &Handle,
    c: &Call,
    key: &str,
    id: &str,
    answer: api::Answer,
    saying: Option<&str>,
) -> std::result::Result<Value, String> {
    answer_with(
        engine,
        c,
        key,
        id,
        answer,
        saying,
        |k, i| discard(engine, k, i).map_err(|e| format!("{e:#}")),
        |e, call, k, words, said| crate::actions::sent_after(e, call, k, words, said),
    )
}

#[allow(clippy::too_many_arguments)]
fn answer_with(
    engine: &Handle,
    c: &Call,
    key: &str,
    id: &str,
    answer: api::Answer,
    saying: Option<&str>,
    discard_fn: impl FnOnce(&str, &str) -> std::result::Result<Discard, String>,
    send_after: impl FnOnce(&Handle, &Call, &str, &str, &str) -> std::result::Result<Value, String>,
) -> std::result::Result<Value, String> {
    let gone = || "It isn't waiting on that held message any more.".to_string();
    match answer {
        api::Answer::Always => Err("Each held message is confirmed once: choose Resume & send, or Deny. Change Settings › Automation to resume stopped sessions automatically.".into()),
        api::Answer::Allow if !matches!(c.from, From::Here | From::Phone) => {
            Err("Resuming a stopped session for another session's message is confirmed only from its machine or your phone.".into())
        }
        api::Answer::Deny => {
            let _removed = match discard_fn(key, id)? {
                Discard::Removed(h) => h,
                Discard::Missing => return Err(gone()),
                Discard::Sending => return Err("That message is being sent right now and couldn't be declined.".into()),
            };
            if let Some(words) = saying {
                return send_after(engine, c, key, words, "Declined the held message.");
            }
            Ok(Value::String("Declined the held message.".into()))
        }
        api::Answer::Allow => {
            let claimed = {
                let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
                let Some(h) = st.claim(key, id) else { return Err(gone()) };
                if let Err(e) = save(&st) {
                    st.finish_claim(id, false);
                    return Err(format!("Couldn't save held-wakes.json before resuming: {e:#}"));
                }
                h
            };
            let cfg = match crate::config::current() {
                Ok(c) => c,
                Err(e) => {
                    finish_and_save(engine, id, false);
                    return Err(format!("{e:#}"));
                }
            };
            let board = engine.board();
            let sender = claimed.sender();
            match deliver_approved(engine, &board, &cfg, key, &claimed.text, &sender) {
                Ok(sent) => {
                    finish_and_save(engine, id, true);
                    Ok(Value::String(sent.message))
                }
                Err(e) => {
                    let drop_permanent = e.is::<send::MayHaveArrived>()
                        || e.is::<send::DeliveryUncertain>()
                        || e.is::<send::SessionMoved>()
                        || board.session(key).is_none_or(|(_, s)| s.archived);
                    finish_and_save(engine, id, drop_permanent);
                    Err(format!("{e:#}"))
                }
            }
        }
    }
}

fn finish_and_save(engine: &Handle, id: &str, remove: bool) {
    let changed = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        let changed = st.finish_claim(id, remove);
        if changed {
            let _ = save(&st);
        }
        changed
    };
    if changed {
        engine.hosted_changed();
    }
}

fn notify_declined(engine: &Handle, h: &HeldWake) {
    let to = if h.title.trim().is_empty() { format!("the session {}", h.to) } else { quoted(&h.title) };
    let said = crate::util::clip(&h.text, 300);
    let text = format!("Its user declined to resume {to} ({}) for your message. It began: “{said}”", h.to);
    notify_live_sender(engine, h.from.as_deref(), text);
}

/// Tells the sending session why its held wake was declined or expired, ONLY if that sender (or
/// its moved copy) is still live and unarchived on this Mac so stopped helpers don't generate
/// failed-delivery notices. letout.rs tells the sender of a message it couldn't let out this way too.
pub(crate) fn notify_live_sender(engine: &Handle, from: Option<&str>, text: String) {
    let Some(from) = from else { return };
    let Some(target) = live_sender(&engine.board(), &crate::origins::current(), from) else { return };
    let engine = engine.clone();
    std::thread::spawn(move || {
        crate::outbox::send_or_hold_codealong(&engine, &target, &text);
    });
}

/// The session `from` (or its moved copy) to tell why its message didn't go, where it's still
/// live and unarchived on this Mac: Codealong's word never starts or loads a sender again, which
/// one that has stopped (or been put away, as Codealong puts away a session it runs) would spend
/// a turn on for nothing (acp/queue/unread.rs too).
pub(crate) fn live_sender(board: &Board, origins: &Origins, from: &str) -> Option<String> {
    let target = origins.follow_move(from, |k| board.session(k).is_some());
    let (_, s) = board.session(&target)?;
    (s.live && !s.archived).then_some(target)
}

/// Board-driven tick (`serve.rs::WakeAskAutomation`) + background clock: expires stale held wakes
/// and drops entries whose target session was archived or moved.
pub fn tick(engine: &Handle, board: &Board, now: i64) -> std::result::Result<(), String> {
    if !RUNS.load(Ordering::SeqCst) {
        return Ok(());
    }
    tick_on(store(), engine, board, now)
}

pub(crate) fn tick_on(store_lock: &Mutex<Store>, engine: &Handle, board: &Board, now: i64) -> std::result::Result<(), String> {
    {
        let st = store_lock.lock().map_err(|_| POISONED_MSG.to_string())?;
        if st.held.is_empty() {
            return Ok(());
        }
    }
    let origins = crate::origins::current();
    let (_, archived) = engine.snapshot();
    let (changed, notices) = {
        let mut st = store_lock.lock().map_err(|_| POISONED_MSG.to_string())?;
        let (changed, notices) = st.tick_with(&origins, board, &archived, now);
        if changed {
            let _ = save(&st);
        }
        (changed, notices)
    };
    if changed {
        engine.hosted_changed();
    }
    for n in notices {
        notify_live_sender(engine, n.from.as_deref(), n.text);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::{Harness, OriginHow};
    use crate::origins::Entry;

    fn board(lanes: Vec<crate::model::Lane>) -> Board {
        Board { lanes, ..Board::default() }
    }

    fn wake(id: &str, to: &str, from: &str, text: &str, at: i64) -> HeldWake {
        HeldWake {
            id: format!("wake-{id}"),
            to: to.into(),
            title: "workspace sso policy continuity".into(),
            from: Some(from.into()),
            from_title: "Launch checklist helper".into(),
            text: text.into(),
            fyi: false,
            escalates: false,
            at,
            attempted: false,
        }
    }

    #[test]
    fn holds_deduplicates_caps_and_builds_pending_with_extras() {
        let mut st = Store::default();
        let target = "claude:claude2:67806074";
        let sender = "claude:claude:868e1574";
        assert_eq!(st.hold(wake("1", target, sender, "Rebuild launcher.", 1_000)), Holding::Held);
        assert_eq!(st.hold(wake("dup", target, sender, "  Rebuild launcher.  ", 1_001)), Holding::Already);
        assert_eq!(st.hold(wake("2", target, "claude:claude:other", "Second note.", 2_000)), Holding::Held);

        let mut target_s = Session { key: target.into(), title: "workspace sso policy continuity".into(), live: false, status: Status::Stopped, ..Session::new(Harness::Claude, "claude2", "67806074") };
        target_s.archived = false;
        let b = board(vec![lane("/w", vec![target_s])]);
        let cfg = Config::default();

        let p = st.pending_for(&b, &cfg, target).expect("pending wake");
        assert_eq!(p.id, "wake-1");
        assert_eq!(p.label, "Resume & send from “Launch checklist helper”");
        assert_eq!(p.input.as_deref(), Some("Rebuild launcher."));
        assert!(p.message);
        assert_eq!(p.from_key.as_deref(), Some(sender));
        assert!(p.wake.is_some());
        assert_eq!(p.held.len(), 1);
        assert_eq!(p.held[0].id, "wake-2");
        assert_eq!(p.held[0].text, "Second note.");

        // An escalating wake discloses both resume and permission-skipping in `label` alone so
        // older phone clients that ignore `Pending::wake` still show both consequences.
        let mut esc_store = Store::default();
        let mut esc = wake("esc", target, sender, "Deploy now.", 2_500);
        esc.escalates = true;
        assert_eq!(esc_store.hold(esc), Holding::Held);
        let p_esc = esc_store.pending_for(&b, &cfg, target).expect("escalated pending");
        let without_wake = api::Pending { wake: None, ..p_esc };
        assert!(without_wake.label.contains("Resume & send") && without_wake.label.contains("skips permission prompts"), "{}", without_wake.label);

        // Claiming the first hides it from stamp/pending until finished.
        let stamp_before = st.stamp_for(target);
        assert!(st.claim(target, "wake-1").is_some());
        assert_ne!(st.stamp_for(target), stamp_before);
        assert_eq!(st.discard_at(target, "wake-1"), Err(Discard::Sending));
        assert!(st.finish_claim("wake-1", true));
        let p2 = st.pending_for(&b, &cfg, target).expect("second wake becomes primary");
        assert_eq!(p2.id, "wake-2");
        assert!(p2.held.is_empty());

        // Cap at MOST per session.
        for i in 0..MOST {
            let _ = st.hold(wake(&format!("cap-{i}"), target, sender, &format!("msg {i}"), 3_000 + i as i64));
        }
        assert_eq!(st.hold(wake("overflow", target, sender, "one too many", 9_999)), Holding::Full);
    }

    #[test]
    fn crash_recovery_drops_attempted_entries_and_tick_expires_archived_or_moved() {
        let now = 10 * KEEP_MS;
        let mut att = wake("att", "claude:claude2:a", "claude:claude:s", "In flight.", now - 1_000);
        att.attempted = true;
        let fresh = wake("fresh", "claude:claude2:a", "claude:claude:s", "Still waiting.", now - 1_000);
        let stale = wake("stale", "claude:claude2:b", "claude:claude:s", "Too old.", now - KEEP_MS - 1);
        let archived_w = wake("arch", "claude:claude2:c", "claude:claude:s", "On archived.", now - 1_000);
        let moved_w = wake("moved", "claude:claude2:d", "claude:claude:s", "On moved.", now - 1_000);

        let mut st = Store::new_at(vec![att, fresh, stale, archived_w, moved_w], now);
        assert_eq!(st.uncertain_notices.len(), 1, "attempted entry dropped with uncertain notice");
        assert_eq!(st.held.len(), 4);

        let s_a = Session { key: "claude:claude2:a".into(), live: false, status: Status::Stopped, ..session("a") };
        let s_b = Session { key: "claude:claude2:b".into(), live: false, status: Status::Stopped, ..session("b") };
        let s_c = Session { key: "claude:claude2:c".into(), live: false, status: Status::Stopped, archived: true, ..session("c") };
        let s_d = Session { key: "claude:claude2:d".into(), live: false, status: Status::Stopped, ..session("d") };
        let s_d2 = Session { key: "claude:claude:d2".into(), live: true, status: Status::Idle, ..session("d2") };
        let mut b = board(vec![lane("/w", vec![s_a, s_b, s_c, s_d, s_d2])]);
        // Exercise the real supervisor path where `ArchivedIndex::extract` removes archived
        // sessions from `board` before `tick_with` sees it.
        let archived_index = crate::archived::ArchivedIndex::extract(&mut b);
        assert!(b.session("claude:claude2:c").is_none(), "extracted off board");
        assert!(archived_index.contains("claude:claude2:c"));

        let mut origins = Origins::default();
        origins.sessions.insert("claude:claude:d2".into(), Entry { from: "claude:claude2:d".into(), how: OriginHow::Fork, at: now - 500, helper: false, report: false, known: true });

        let (changed, notices) = st.tick_with(&origins, &b, &archived_index, now);
        assert!(changed);
        assert_eq!(st.held.len(), 1);
        assert_eq!(st.held[0].id, "wake-fresh");
        assert_eq!(notices.len(), 3);
        assert!(notices.iter().any(|n| n.text.contains("within a day")));
        assert!(notices.iter().any(|n| n.text.contains("archived")));
        assert!(notices.iter().any(|n| n.text.contains("moved to claude:claude:d2")));
    }

    #[test]
    fn answer_rejects_always_and_non_user_allow_and_routes_deny_saying_through_sent_after() {
        let (handle, _) = crate::engine::Handle::for_tests_engine();
        let params = Value::Null;
        let here = From::Here;
        let always = answer(&handle, &Call { key: "claude:claude2:x", params: &params, from: &here }, "claude:claude2:x", "wake-1", api::Answer::Always, None);
        assert!(always.unwrap_err().contains("confirmed once"));

        for from in [From::Command(Some("claude:claude:agent".into())), From::Device] {
            let err = answer(&handle, &Call { key: "claude:claude2:x", params: &params, from: &from }, "claude:claude2:x", "wake-1", api::Answer::Allow, None).unwrap_err();
            assert!(err.contains("from its machine or your phone"), "{err}");
        }

        // Denying with replacement words delegates to `sent_after` with the original caller
        // (`From::Here` -> `Sender::You`, `From::Device` -> `Sender::Elsewhere`).
        for (from, expect_sender) in [(From::Here, Sender::You), (From::Device, Sender::Elsewhere)] {
            let mut seen_sender = None;
            let mut seen_words = None;
            let res = answer_with(
                &handle,
                &Call { key: "claude:claude2:x", params: &params, from: &from },
                "claude:claude2:x",
                "wake-1",
                api::Answer::Deny,
                Some("Handle it another way."),
                |k, id| Ok(Discard::Removed(wake(id, k, "claude:claude:s", "Old.", 1_000))),
                |_e, call, _k, words, said| {
                    seen_sender = Some(match call.from {
                        From::Here | From::Phone => Sender::You,
                        From::Device => Sender::Elsewhere,
                        From::Command(k) => Sender::Agent(k.clone()),
                    });
                    seen_words = Some((words.to_string(), said.to_string()));
                    Ok(Value::String(format!("{said} Sent.")))
                },
            );
            assert!(res.is_ok(), "{res:?}");
            assert_eq!(seen_sender, Some(expect_sender));
            assert_eq!(seen_words, Some(("Handle it another way.".into(), "Declined the held message.".into())));
        }
    }

    #[test]
    fn pending_move_takes_precedence_over_waking_a_stopped_session() {
        let key = "claude:claude2:wake-vs-move";
        let (move_id, at) = crate::agentmove::new_id();
        crate::agentmove::enqueue(crate::agentmove::MoveRequest {
            id: move_id.clone(),
            session: key.into(),
            source_account: "claude2".into(),
            target_account: "claude".into(),
            target_harness: "Claude Code".into(),
            mcp: None,
            model: None,
            effort: None,
            place: None,
            prompt: String::new(),
            escalates: false,
            native: true,
            needs_confirm: true,
            at: at - 10_000,
            why: None,
            until: None,
            signed_out: None,
        });
        let (handle, _) = crate::engine::Handle::for_tests_engine();
        let mut ended = Session { key: key.into(), title: "Stopped with move".into(), live: true, status: Status::Unread, status_since: Some(at - 1_000), ..Session::new(Harness::Claude, "claude2", "wake-vs-move") };
        crate::agentmove::tick(&handle, &board(vec![lane("/w", vec![ended.clone()])]), at).unwrap();
        assert!(crate::agentmove::pending_for(key).is_some(), "move confirmation is active");

        // Now the session stops while the move confirmation is still pending: both
        // `allows_before_wait` and `deliver_approved` must defer to the pending move.
        ended.live = false;
        ended.status = Status::Stopped;
        let b = board(vec![lane("/w", vec![ended])]);
        assert!(!allows_before_wait(key));
        let mut cfg = Config::default();
        cfg.accounts.push(AccountCfg { name: "claude2".into(), harness: "claude".into(), home: "~/.claude2".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        let err = deliver_approved(&handle, &b, &cfg, key, "Rebuild launcher.", &Sender::Agent(Some("claude:claude:other".into()))).unwrap_err();
        assert!(err.is::<WaitsOnItsUser>(), "expected WaitsOnItsUser, got: {err:#}");

        // Clean up global agentmove state for this test key.
        assert!(crate::agentmove::take(key, &move_id).is_some());
        assert!(allows_before_wait(key));
    }
}
