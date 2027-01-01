//! What a boundary group (boundary.rs) lets out when you say so: a session outside it reading one
//! of its sessions, and one of its sessions' messages to a session outside it.
//!
//! Reading. An agent outside a group that asks for what one of the group's sessions said
//! (`codealong session transcript`, `session pending`) is turned down, as boundary.rs says, and
//! Codealong asks you instead: the command's request (`READ_ASK` in actions.rs) holds an ask here.
//! Allow lets that session read that one session from then on, as the group its card named keeps
//! it (`lets_in`, which actions.rs `boundary_keeper` asks): a copy still showing a record another
//! group keeps is asked for again, naming that group. That session's messages to it and a helper's
//! news of it go through too (send.rs `leaves_boundary`, helpers.rs `strip_excerpts`), since it
//! may read them anyway; its agent is told so, with the command that reads it. Deny keeps it in, and its agent
//! is told that. It's that conversation, to that session alone: not the group's other sessions, not
//! its words in `codealong sessions`, and not to another session, a helper of the one let read
//! included. An ask its session moved on from before you answered (a prompt of yours, another
//! session's message: board `agent_seen_spent`) lapses, as a move it asks for does (agentmove.rs).
//! What you allowed lasts until the session you let read is archived.
//!
//! Sending. A member's message to a session outside its group (`codealong session send`) isn't
//! sent (`LeavesBoundary`): outbox.rs holds it here instead. Allow sends it on, in
//! Codealong's name, saying whose it is and that you let it out, and once it's gone (or waits in
//! the outbox for the turn of the session it's for) its sender is told; one that couldn't go stays
//! held, and you're told why. A session that has stopped is resumed with it (`Ask::resumes`), and
//! its card says so before you let it: Resume & send, where, and whether the session skips
//! permission prompts where its sender doesn't, as the card of a message held for a stopped
//! session does (wakeask.rs). Deny drops it, and its sender is told that. It's held whatever its
//! session does meanwhile, but not once the session it's for is archived, as a helper is when its
//! parent marks it done: Codealong sends an archived session nothing (send.rs `waking`), so Send
//! could only fail. It goes as the next board comes (`on_board`), or as you send it, and its
//! sender is told. One that moved to another account, archived where it was, isn't gone: Send
//! goes to its copy, as Codealong's word does (send.rs `resolve_moved_target`).
//!
//! A message for a session on another of your machines is held the same way, where its boundary says
//! so, and only you answer it (letout/there.rs).
//!
//! A member's question to a teammate about a PR (`codealong team ask`) is held the same way
//! (`hold_question`), for a person rather than a session: Allow asks them, as your agent.
//!
//! Either way the session that asked waits on you once the turn it asked in has ended (`overlay`),
//! with a card naming the session across the boundary and the group (`Pending::read`,
//! `Pending::leaves`, with the message as its `input`). A held message's card is on its sender, a
//! member, so what it says is kept from those the group keeps it from as the sender's own words are
//! (actions.rs `READS_TEXT`). Only you allow either, at this Mac or from your phone: never the
//! command, nor another Mac, where an agent may have asked. One left unanswered for a day goes. All
//! of it is kept in `let-out.json` next to the config, so a relaunch keeps it.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use codealong_peer::api;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::{Call, From};
use crate::config::Config;
use crate::engine::Handle;
use crate::model::{Board, Session};
use crate::outbox::SendOutcome;
use crate::send::{quoted, Sender, Sent, WaitsOnItsUser};
use crate::start::{Place, Resumed};
use crate::util::{now_ms, DAY_MS};

pub(crate) mod there;

/// How every ask's id starts (`Pending::id`), so actions/prompts.rs sends its answer here.
const PREFIX: &str = "letout-";

/// How long an ask you haven't answered stays.
const KEEP_MS: i64 = DAY_MS;

/// The most asks one session may have waiting on you at once.
const MOST: usize = 10;

pub fn is_id(id: &str) -> bool {
    id.starts_with(PREFIX)
}

fn next_id(at: i64) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{PREFIX}{at}-{}", N.fetch_add(1, Ordering::Relaxed))
}

/// A session's ask to have something cross a boundary group: to read a session the group keeps
/// from it, or to send a message out of it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: String,
    /// The session that asks, by its key: the one that would read, or the message's sender.
    pub asker: String,
    /// The session across the boundary, by its key: the one it would read, or send to. Empty for a
    /// question to a teammate (`question`).
    pub key: String,
    /// What that session was called when it asked.
    #[serde(default)]
    pub title: String,
    /// The boundary group it would cross.
    #[serde(default)]
    pub group: String,
    /// The message it would send; none for an ask to read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The message is a notice that wants no reply (`codealong session send --fyi`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    /// What the session that asks was called, which a message it sends is said to be from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asker_title: String,
    /// The question it would ask a teammate, with `text` the same in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<Question>,
    /// Where it goes, for a message to a session on another of your machines, whose `key` starts
    /// with its device (`@<device>:`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub there: Option<there::There>,
    /// When it asked (epoch ms).
    pub at: i64,
}

/// A question to a teammate about a PR, held for you to let out (sharing/network/requests.rs).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Question {
    pub pr: String,
    /// The teammate as the agent named them, and as the team does.
    pub to: String,
    pub recipient: String,
    pub what: crate::sharing::network::requests::What,
}

impl Question {
    /// It in words, to read before you let it out.
    fn words(&self) -> String {
        match &self.what {
            crate::sharing::network::requests::What::Words(t) => t.trim().to_string(),
            crate::sharing::network::requests::What::Card(c) => crate::sharing::network::cards::in_words(c),
        }
    }
}

/// What you allowed: `reader` may read `key`, as the boundary group `group` keeps it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub reader: String,
    pub key: String,
    #[serde(default)]
    pub group: String,
    /// When you allowed it (epoch ms).
    pub at: i64,
}

/// What `Store::ask` did.
#[derive(Debug, PartialEq)]
pub enum Asked {
    Asked,
    Already,
    Full,
}

/// The asks and what was allowed, as `let-out.json` keeps them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    #[serde(default)]
    pub asks: Vec<Ask>,
    #[serde(default)]
    pub grants: Vec<Grant>,
    /// Who on another machine may answer a session here, since you let it write to them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<there::Replies>,
}

impl Store {
    /// Whether you let `reader` read `key`, as any group keeps it: what it says itself, its
    /// messages and news.
    pub fn lets(&self, reader: &str, key: &str) -> bool {
        self.grants.iter().any(|g| g.reader == reader && g.key == key)
    }

    /// Whether you let `reader` read `key` as the group `group` keeps it: a copy that shows
    /// another group's record is that group's to let read too (actions.rs `boundary_keeper`).
    pub fn lets_in(&self, reader: &str, key: &str, group: &str) -> bool {
        self.grants.iter().any(|g| g.reader == reader && g.key == key && g.group == group)
    }

    /// Holds `a` for you, unless the same ask waits already or its session has `MOST` waiting.
    pub fn ask(&mut self, a: Ask) -> Asked {
        let theirs = || self.asks.iter().filter(|o| o.asker == a.asker);
        // A question to a teammate has no session's key: whom it's for and which PR tell it apart.
        fn to(a: &Ask) -> Option<(&str, &str)> {
            a.question.as_ref().map(|q| (q.recipient.as_str(), q.pr.as_str()))
        }
        if theirs().any(|o| o.key == a.key && o.text == a.text && to(o) == to(&a)) {
            return Asked::Already;
        }
        if theirs().count() >= MOST {
            return Asked::Full;
        }
        self.asks.push(a);
        Asked::Asked
    }

    /// The oldest ask of `asker` still standing at `now`, for its session `s` where the board has
    /// it (`stands`).
    pub fn first_for(&self, asker: &str, s: Option<&Session>, now: i64) -> Option<&Ask> {
        self.asks.iter().find(|a| a.asker == asker && !a.going() && stands(a, s, now))
    }

    /// Takes the ask `id` of `asker` out, letting it read what it asked to when `allow`.
    pub fn answer(&mut self, asker: &str, id: &str, allow: bool, now: i64) -> Option<Ask> {
        let i = self.asks.iter().position(|a| a.asker == asker && a.id == id && !a.going())?;
        let a = self.asks.remove(i);
        if allow && a.text.is_none() && !self.lets_in(&a.asker, &a.key, &a.group) {
            self.grants.push(Grant { reader: a.asker.clone(), key: a.key.clone(), group: a.group.clone(), at: now });
        }
        Some(a)
    }

    /// Takes out the messages held for a session `gone` says was archived, which can't be sent
    /// (`on_board`), for their senders to be told. An ask to read one stays: an archived
    /// session's conversation is there to read.
    pub fn unsendable(&mut self, gone: impl Fn(&str) -> bool) -> Vec<Ask> {
        let (unsent, kept): (Vec<Ask>, Vec<Ask>) = std::mem::take(&mut self.asks).into_iter().partition(|a| a.text.is_some() && gone(&a.key));
        self.asks = kept;
        unsent
    }

    /// Grants `reader` permission to read `key` as each boundary in `groups` keeps it, returning
    /// the boundary names newly added.
    pub fn grant_many(&mut self, reader: &str, key: &str, groups: &[String], at: i64) -> Vec<String> {
        let mut added = Vec::new();
        for group in groups {
            let group = group.trim();
            if !group.is_empty() && !self.lets_in(reader, key, group) {
                self.grants.push(Grant { reader: reader.into(), key: key.into(), group: group.into(), at });
                added.push(group.into());
            }
        }
        added
    }

    /// Revokes grants for `(reader, key)`: only `groups` when `Some`, or all of them when `None`.
    pub fn revoke(&mut self, reader: &str, key: &str, groups: Option<&[String]>) -> bool {
        let before = self.grants.len();
        self.grants.retain(|g| {
            g.reader != reader
                || g.key != key
                || groups.is_some_and(|only| !only.iter().any(|x| x == &g.group))
        });
        self.grants.len() != before
    }

    /// Drops every bot-scoped grant (`bot:<id>`) for session `key` (called when detached via Make
    /// it my own).
    pub fn revoke_bot_grants_for(&mut self, key: &str) -> bool {
        let before = self.grants.len();
        self.grants.retain(|g| !(g.key == key && g.reader.starts_with(crate::bots::PREFIX)));
        self.grants.len() != before
    }

    /// Drops every bot-scoped grant for `key` belonging to a bot other than `keep_bot` (called
    /// when putting a session under `keep_bot`, whether prior ownership lived in `bot_helpers` or
    /// `origins.json`).
    pub fn revoke_other_bots(&mut self, keep_bot: &str, key: &str) -> bool {
        let keep_reader = crate::bots::stand_in_key(keep_bot);
        let before = self.grants.len();
        self.grants.retain(|g| !(g.key == key && g.reader.starts_with(crate::bots::PREFIX) && g.reader != keep_reader));
        self.grants.len() != before
    }

    /// Moves any bot-scoped grants for session `from` onto `copy` when a confirmed handover moves
    /// the session, removing `from`'s grants so detaching or reassigning `copy` later leaves no
    /// lingering access to the archived source, and preserving each grant's exact boundary group
    /// name so a move into a different boundary still fails closed.
    pub fn transfer_bot_grants(&mut self, from: &str, copy: &str) -> bool {
        if from == copy {
            return false;
        }
        let mut moved = Vec::new();
        self.grants.retain(|g| {
            if g.key == from && g.reader.starts_with(crate::bots::PREFIX) {
                moved.push(g.clone());
                false
            } else {
                true
            }
        });
        if moved.is_empty() {
            return false;
        }
        for g in moved {
            if !self.lets_in(&g.reader, copy, &g.group) {
                self.grants.push(Grant { key: copy.into(), ..g });
            }
        }
        true
    }

    /// Drops bot-scoped grants whose bot no longer exists in `live_bots` (called only after a
    /// successful `bots.json` read so a corrupt file never wipes bot grants).
    pub fn prune_bots(&mut self, live_bots: &std::collections::HashSet<&str>) -> bool {
        let before = self.grants.len();
        self.grants.retain(|g| g.reader.strip_prefix(crate::bots::PREFIX).is_none_or(|id| live_bots.contains(id)));
        self.grants.len() != before
    }

    /// Drops what no longer stands: asks a day old, whose session was archived, or an ask to read
    /// its session moved on from, and what was allowed a session since archived (`archived` says
    /// which are). Bot-scoped grants (`bot:<id>`) are pruned via `prune_bots` once `bots.json`
    /// loads cleanly. Whether it changed.
    pub fn prune(&mut self, board: &Board, archived: impl Fn(&str) -> bool, now: i64) -> bool {
        let before = (self.asks.len(), self.grants.len());
        // One for another machine is told of as it goes (letout/there.rs `on_board`).
        self.asks.retain(|a| !archived(&a.asker) && (a.there.is_some() || stands(a, board.session(&a.asker).map(|(_, s)| s), now)));
        self.grants.retain(|g| g.reader.starts_with(crate::bots::PREFIX) || !archived(&g.reader));
        before != (self.asks.len(), self.grants.len())
    }
}

/// Whether ask `a` still stands at `now` for its session `s`: not a day old nor archived, and an
/// ask to read not moved on from. A message is held whatever its session does meanwhile.
fn stands(a: &Ask, s: Option<&Session>, now: i64) -> bool {
    now - a.at <= KEEP_MS && s.is_none_or(|s| !s.archived && (a.text.is_some() || !crate::board::agent_seen_spent(s, a.at)))
}

impl Ask {
    /// It's on its way to another machine just now (`There::sending`).
    fn going(&self) -> bool {
        self.there.as_ref().is_some_and(|t| t.sending.is_some())
    }

    /// The line it shows as, which is all a device that knows neither `Pending::read` nor
    /// `Pending::leaves` shows, with the message; `resumes`, that sending it resumes its session.
    fn label(&self, resumes: bool) -> String {
        match self.text {
            None => format!("Read {} · kept in {}", quoted(&self.title), self.group),
            Some(_) if self.question.is_some() => format!("Ask {} · leaves {}", self.title, self.group),
            Some(_) if self.there.is_some() => format!("Send to {} on {} · leaves {}", quoted(&self.title), self.there.as_ref().map_or("", |t| t.machine.as_str()), self.group),
            Some(_) => format!("{} to {} · leaves {}", if resumes { "Resume & send" } else { "Send" }, quoted(&self.title), self.group),
        }
    }

    /// Its card, as `session-pending` gives it for the session that asked; `wake`, how sending it
    /// resumes the session it's for, where that isn't running.
    fn pending(&self, wake: Option<api::WakeAsk>) -> api::Pending {
        let mut label = self.label(wake.is_some());
        if wake.as_ref().is_some_and(|w| w.escalates) {
            label.push_str(" · skips permission prompts");
        }
        let crossing = Some(api::Crossing { key: self.key.clone(), title: self.title.clone(), group: self.group.clone(), wake, there: self.there.as_ref().map(|t| t.card(self)) });
        let (read, leaves) = if self.text.is_some() { (None, crossing) } else { (crossing, None) };
        api::Pending { id: self.id.clone(), label, input: self.text.clone(), read, leaves, ..api::Pending::default() }
    }

    /// The session its message would go to, where that has stopped, and where it's resumed with
    /// it (wakeask.rs `place_to_resume`): the copy one that moved goes on as, where Codealong's
    /// word goes too. None for an ask to read.
    fn resumes<'a>(&self, board: &'a Board, cfg: &Config) -> Option<(&'a Session, Place)> {
        self.text.as_ref()?;
        let to = crate::origins::current().follow_move(&self.key, |k| board.session(k).is_some());
        let (_, session) = board.session(&to)?;
        Some((session, crate::wakeask::place_to_resume(cfg, session)?))
    }

    /// What the sender of a message held for a session since archived is told (`unsendable`).
    fn unsent(&self) -> String {
        format!("Your message to {} ({}) wasn't sent: it was archived before your user let it out of the boundary {}.", quoted(&self.title), self.key, self.group)
    }

    /// The message as the session it's sent to gets it, from Codealong: whose it is, and that you
    /// let it out.
    fn relayed(&self, text: &str) -> String {
        let from = if self.asker_title.trim().is_empty() { "A session".to_string() } else { quoted(&self.asker_title) };
        let reply = if self.fyi { "It's a notice: it needs no reply.".to_string() } else { format!("`codealong session send {}` replies.", self.asker) };
        format!("{from} ({}), in the boundary {}, sent you this, and your user let it out to you. {reply}\n\n{text}", self.asker, self.group)
    }
}

/// An agent's message that would take what its boundary group's sessions say to a session outside
/// the group (send.rs `leaves_boundary`): not sent, and the server holds it for its user to let
/// out (outbox.rs, `hold_send`). Without a server, the agent is told to ask its user.
#[derive(Debug, Clone)]
pub(crate) struct LeavesBoundary {
    pub(crate) to: String,
    pub(crate) title: String,
    pub(crate) group: String,
}

impl std::fmt::Display for LeavesBoundary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is outside the boundary {} your session is in, and what's said there stays there unless your user lets it out, so nothing was sent. Ask your user to send it from Codealong if they want it to go.", quoted(&self.title), self.group)
    }
}

impl std::error::Error for LeavesBoundary {}

/// What `session-read-ask` answers (actions.rs `read_ask`): whether the session running the
/// command may read the one it named, and when it may not, what its agent is told.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub lets: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

static RUNS: AtomicBool = AtomicBool::new(false);

fn path() -> PathBuf {
    crate::config::support_dir().join("let-out.json")
}

fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(crate::store::load_whole(&path(), "what boundaries let out")))
}

fn save(st: &Store) -> anyhow::Result<()> {
    crate::store::save_whole(&path(), st)
}

/// Starts it in the server, which is the one place asks are held and answered, with your other
/// devices, where some of them go.
pub fn start(peers: Option<crate::peers::Peers>) {
    let _ = store();
    there::start(peers);
    RUNS.store(true, Ordering::SeqCst);
}

/// Whether it runs here: only the server holds asks.
pub fn runs() -> bool {
    RUNS.load(Ordering::SeqCst)
}

/// Whether you let the session `reader` read the session `key`, which its messages and its news
/// as a helper go by (send.rs `leaves_boundary`, helpers.rs). Never outside the server.
pub fn lets(reader: &str, key: &str) -> bool {
    runs() && store().lock().is_ok_and(|st| st.lets(reader, key))
}

/// Whether you let the session `reader` read the session `key` as the boundary group `group`
/// keeps it (actions.rs `boundary_keeper`). Never outside the server.
pub fn lets_in(reader: &str, key: &str, group: &str) -> bool {
    runs() && store().lock().is_ok_and(|st| st.lets_in(reader, key, group))
}

/// Whether you let bot `bot_id` (across its session rotations) read session `key`. Never outside
/// the server.
pub fn lets_bot(bot_id: &str, key: &str) -> bool {
    lets(&crate::bots::stand_in_key(bot_id), key)
}

/// Whether you let bot `bot_id` (across its session rotations) read session `key` as the boundary
/// group `group` keeps it. Never outside the server.
pub fn lets_bot_in(bot_id: &str, key: &str, group: &str) -> bool {
    lets_in(&crate::bots::stand_in_key(bot_id), key, group)
}

fn path_in(support: &std::path::Path) -> PathBuf {
    support.join("let-out.json")
}

/// Grants bot `bot_id` permission to read session `key` across each boundary in `groups`
/// (user-only; called when putting or starting a helper under a bot with a boundary override).
/// Returns the boundary groups newly added so a failed attach can roll back only what it added.
pub(crate) fn grant_bot_in(support: &std::path::Path, bot_id: &str, key: &str, groups: &[String], at: i64) -> anyhow::Result<Vec<String>> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let reader = crate::bots::stand_in_key(bot_id);
    if runs() && support == crate::config::support_dir() {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        let kept = st.clone();
        let added = st.grant_many(&reader, key, groups, at);
        if !added.is_empty() {
            if let Err(e) = save(&st) {
                *st = kept;
                return Err(e);
            }
        }
        return Ok(added);
    }
    let mut added = Vec::new();
    let p = path_in(support);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::store::change(&p, "what boundaries let out", |st: &mut Store| {
        added = st.grant_many(&reader, key, groups, at);
        !added.is_empty()
    })?;
    Ok(added)
}

/// Revokes bot `bot_id`'s grants for session `key` (`Some(groups)` for rollback of newly added
/// groups, `None` for all groups).
pub(crate) fn revoke_bot_in(support: &std::path::Path, bot_id: &str, key: &str, groups: Option<&[String]>) {
    if groups.is_some_and(|g| g.is_empty()) {
        return;
    }
    let reader = crate::bots::stand_in_key(bot_id);
    if runs() && support == crate::config::support_dir() {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        if st.revoke(&reader, key, groups) {
            if let Err(e) = save(&st) {
                eprintln!("Couldn't save let-out.json: {e:#}");
            }
        }
        return;
    }
    let p = path_in(support);
    if p.exists() {
        let _ = crate::store::change(&p, "what boundaries let out", |st: &mut Store| st.revoke(&reader, key, groups));
    }
}

/// Revokes bot-scoped grants for session `key` belonging to every bot other than `keep_bot`.
pub(crate) fn revoke_other_bots_in(support: &std::path::Path, keep_bot: &str, key: &str) {
    if runs() && support == crate::config::support_dir() {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        if st.revoke_other_bots(keep_bot, key) {
            if let Err(e) = save(&st) {
                eprintln!("Couldn't save let-out.json: {e:#}");
            }
        }
        return;
    }
    let p = path_in(support);
    if p.exists() {
        let _ = crate::store::change(&p, "what boundaries let out", |st: &mut Store| st.revoke_other_bots(keep_bot, key));
    }
}

/// Drops bot-scoped grants for session `key` when the user detaches it (`Make it my own`).
pub(crate) fn revoke_for_bot_detach(key: &str) {
    if !runs() {
        return;
    }
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    if st.revoke_bot_grants_for(key) {
        if let Err(e) = save(&st) {
            eprintln!("Couldn't save let-out.json: {e:#}");
        }
    }
}

/// Carries any bot-scoped grants for session `from` over to `copy` on session handover.
pub(crate) fn transfer_bot_grants(from: &str, copy: &str) {
    if !runs() || from == copy {
        return;
    }
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    if st.transfer_bot_grants(from, copy) {
        if let Err(e) = save(&st) {
            eprintln!("Couldn't save let-out.json: {e:#}");
        }
    }
}

/// Drops bot-scoped grants for bots no longer in `live_bots`, called after `bots.json` reads cleanly.
pub(crate) fn prune_bots(live_bots: &std::collections::HashSet<&str>) {
    if !runs() {
        return;
    }
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    if st.prune_bots(live_bots) {
        if let Err(e) = save(&st) {
            eprintln!("Couldn't save let-out.json: {e:#}");
        }
    }
}

/// Holds `a` for you, saved before it's said to be: what `Store::ask` did, or why it couldn't.
fn keep(engine: &Handle, a: Ask) -> Result<Asked, String> {
    if !runs() {
        return Err("Only Codealong's server asks your user to let something out of a boundary, and none answers here.".into());
    }
    let (board, archived) = engine.snapshot();
    let asked = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        st.prune(&board, |k| archived.contains(k), a.at);
        let asked = st.ask(a);
        if asked == Asked::Asked {
            if let Err(e) = save(&st) {
                st.asks.pop();
                return Err(format!("Codealong couldn't keep it for your user to answer ({e:#})."));
            }
        }
        asked
    };
    if asked == Asked::Asked {
        engine.hosted_changed();
    }
    Ok(asked)
}

/// Holds the session `reader`'s ask to read `key` (titled `title`, kept in `group`) for you, and
/// says what its agent is told.
pub fn hold_read(engine: &Handle, reader: &str, key: &str, title: &str, group: &str) -> Result<String, String> {
    let at = now_ms();
    let a = Ask { id: next_id(at), asker: reader.into(), key: key.into(), title: title.into(), group: group.into(), text: None, fyi: false, asker_title: String::new(), question: None, there: None, at };
    let q = quoted(title);
    match keep(engine, a).map_err(|e| format!("{q} is in the boundary {group}, which your session isn't in, so what it says stays there. {e}"))? {
        Asked::Asked => Ok(format!("{q} is in the boundary {group}, which your session isn't in, so what it says stays there unless your user lets you read it. Codealong has asked them, on your session once this turn ends. If they allow it you'll be sent a message saying so, and `codealong session transcript {key}` reads it then. Don't ask again meanwhile.")),
        Asked::Already => Ok(format!("Codealong has already asked your user to let you read {q}, which is in the boundary {group}. If they allow it you'll be sent a message saying so.")),
        Asked::Full => Err(format!("{q} is in the boundary {group}, and {MOST} asks of yours wait on your user already, so Codealong didn't ask again.")),
    }
}

/// Holds the session `from`'s message `text` to `to` (titled `title`, outside `group`) for you to
/// let out, and says what its agent is told.
pub fn hold_send(engine: &Handle, from: &str, to: &str, title: &str, group: &str, text: &str, fyi: bool) -> anyhow::Result<Sent> {
    let at = now_ms();
    let asker_title = engine.board().session(from).map(|(_, s)| s.title.trim().to_string()).unwrap_or_default();
    let a = Ask { id: next_id(at), asker: from.into(), key: to.into(), title: title.into(), group: group.into(), text: Some(text.into()), fyi, asker_title, question: None, there: None, at };
    let q = quoted(title);
    match keep(engine, a).map_err(|e| anyhow::anyhow!("{q} is outside the boundary {group} your session is in, so nothing was sent. {e}"))? {
        Asked::Asked => Ok(crate::send::sent(format!("{q} is outside the boundary {group} your session is in, so Codealong holds your message for your user to let out (for up to a day), on your session once this turn ends. If they do, it's sent to {q} in Codealong's name, saying it's from you; you'll be told either way. Don't send it again."))),
        Asked::Already => Ok(crate::send::sent(format!("Codealong already holds that message to {q} for your user to let out of the boundary {group}, so it wasn't held twice."))),
        Asked::Full => anyhow::bail!("{q} is outside the boundary {group} your session is in, and {MOST} asks of yours wait on your user already, so nothing was sent."),
    }
}

/// Holds the session `from`'s question to a teammate for you to let out of `group`.
pub fn hold_question(engine: &Handle, from: &str, group: &str, q: Question) -> anyhow::Result<()> {
    let at = now_ms();
    let a = Ask { id: next_id(at), asker: from.into(), key: String::new(), title: format!("{} about {}", q.recipient, q.pr), group: group.into(), text: Some(q.words()), fyi: false, asker_title: String::new(), question: Some(q), there: None, at };
    let title = a.title.clone();
    match keep(engine, a).map_err(|e| anyhow::anyhow!("Your session is in the boundary {group}, which keeps what it says from the team, so nothing was sent. {e}"))? {
        Asked::Asked => Ok(()),
        Asked::Already => anyhow::bail!("Codealong already holds that question (to {title}) for your user to let out of the boundary {group}, so it wasn't held twice."),
        Asked::Full => anyhow::bail!("Your session is in the boundary {group}, and {MOST} asks of yours wait on your user already, so nothing was sent."),
    }
}

/// The card for what the session `key` asks to let out, while an ask of its stands.
pub fn pending_for(board: &Board, key: &str) -> Option<api::Pending> {
    if !runs() {
        return None;
    }
    let s = board.session(key).map(|(_, s)| s);
    let mut a = store().lock().ok()?.first_for(key, s, now_ms()).cloned()?;
    there::learn_kept(&mut a);
    let wake = crate::config::current().ok().and_then(|cfg| {
        let (to, _) = a.resumes(board, &cfg)?;
        crate::wakeask::ask_to_resume(board, &cfg, &a.asker, to)
    });
    Some(a.pending(wake))
}

/// Whether the session `key` is gone for a message: archived, on `board` still or put away with
/// the rest (archived.rs), and not moved to a copy that isn't, which a move archives the session
/// it was made from for, and which Codealong's word goes on to (send.rs `resolve_moved_target`).
/// A copy the board doesn't list yet counts: a move archives the session it was made from on a
/// board published before its copy shows (handover.rs `hand_over_leg`).
fn gone(board: &Board, archived: &crate::archived::ArchivedIndex, origins: &crate::origins::Store, key: &str) -> bool {
    let put_away = |k: &str| archived.contains(k) || board.session(k).is_some_and(|(_, s)| s.archived);
    put_away(key) && origins.moved_to(key, |k| !put_away(k)).is_none()
}

/// The held messages, by id, whose session has stopped, as the last board had it: their line says
/// they resume it (`overlay`, which has no board to look at), and a line that changes has the
/// windows read the card again.
fn resuming() -> &'static Mutex<HashSet<String>> {
    static RESUMING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    RESUMING.get_or_init(Default::default)
}

/// Notes which held messages' sessions have stopped or run again since the last board
/// (`resuming`), and has the board built again when that changes a line.
fn note_resuming(engine: &Handle, board: &Board) {
    let held: Vec<Ask> = store().lock().unwrap_or_else(|e| e.into_inner()).asks.iter().filter(|a| a.text.is_some()).cloned().collect();
    let now: HashSet<String> = if held.is_empty() {
        HashSet::new()
    } else {
        // The lines stay as they were: a config that doesn't read is a notice of its own.
        let Ok(cfg) = crate::config::current() else { return };
        held.into_iter().filter(|a| a.resumes(board, &cfg).is_some()).map(|a| a.id).collect()
    };
    let mut was = resuming().lock().unwrap_or_else(|e| e.into_inner());
    if *was != now {
        *was = now;
        engine.hosted_changed();
    }
}

/// Drops, as each board comes (serve.rs `LetOutAutomation`), the messages held for a session since
/// archived (`Store::unsendable`), so their cards don't offer you a Send that can only fail, and
/// tells each sender, where it's still live (wakeask.rs `notify_live_sender`). Notes too which of
/// the rest would resume the session they're for (`note_resuming`).
pub fn on_board(engine: &Handle, board: &Board) {
    if !runs() || board.loading {
        return;
    }
    drop_unsendable(engine, board);
    let (archived, origins) = (engine.archived(), crate::origins::current());
    there::on_board(engine, |k| gone(board, &archived, &origins, k));
    note_resuming(engine, board);
}

fn drop_unsendable(engine: &Handle, board: &Board) {
    let unsent = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        if !st.asks.iter().any(|a| a.text.is_some()) {
            return;
        }
        let (archived, origins) = (engine.archived(), crate::origins::current());
        let unsent = st.unsendable(|k| gone(board, &archived, &origins, k));
        if unsent.is_empty() {
            return;
        }
        if let Err(e) = save(&st) {
            eprintln!("Couldn't save let-out.json: {e:#}");
        }
        unsent
    };
    engine.hosted_changed();
    for a in unsent {
        crate::wakeask::notify_live_sender(engine, Some(&a.asker), a.unsent());
    }
}

/// Lays what `s` asks to let out over it once the turn it asked in has ended
/// (`board::apply_boundary_ask`).
pub fn overlay(s: &mut Session) {
    if !runs() {
        return;
    }
    let Ok(st) = store().lock() else { return };
    if let Some(a) = st.first_for(&s.key, Some(s), now_ms()) {
        let resumes = resuming().lock().is_ok_and(|r| r.contains(&a.id));
        crate::board::apply_boundary_ask(s, a.at, a.label(resumes));
    }
}

/// Answers the ask `id` of the session `key` (actions/prompts.rs `answer_here`): Allow lets it
/// read the session it asked to from then on, or sends its message on; Deny keeps either in the
/// group. Its agent is told either way. Only you allow it, from a window here or your phone.
pub(crate) fn answer(engine: &Handle, c: &Call, key: &str, id: &str, answer: api::Answer, saying: Option<&str>) -> Result<Value, String> {
    answer_with(engine, c, key, id, answer, saying, &Codealong)
}

/// How an answer reaches the sessions it's about, in Codealong's name.
trait Says {
    /// Tells the session `key` something, without waiting on it.
    fn tell(&self, engine: &Handle, key: &str, text: String);
    /// Sends the session `key` a message you let out: whether it went or waits for its turn
    /// (outbox.rs), or why neither.
    fn relay(&self, engine: &Handle, key: &str, text: &str) -> anyhow::Result<SendOutcome>;
    /// Asks a teammate the question of the session `key`.
    fn ask(&self, engine: &Handle, key: &str, q: &Question) -> anyhow::Result<()>;
    /// Sends the message `a` to the session on another machine it's for, as the agent's own: what
    /// that machine said of it.
    fn across(&self, engine: &Handle, a: &Ask) -> Result<String, crate::peers::NoAnswer>;
    /// Resumes `session`, which has stopped, `place` with a message you let out.
    fn resume(&self, engine: &Handle, board: &Board, cfg: &Config, session: &Session, place: Place, text: &str) -> anyhow::Result<Resumed>;
}

/// Codealong's own voice.
struct Codealong;

impl Says for Codealong {
    /// Off this thread: what it's told may wait for its turn.
    fn tell(&self, engine: &Handle, key: &str, text: String) {
        let (engine, key) = (engine.clone(), key.to_string());
        std::thread::spawn(move || crate::outbox::send_or_hold_codealong(&engine, &key, &text));
    }

    fn relay(&self, engine: &Handle, key: &str, text: &str) -> anyhow::Result<SendOutcome> {
        crate::outbox::send_or_hold_codealong_outcome(engine, key, text)
    }

    fn ask(&self, engine: &Handle, key: &str, q: &Question) -> anyhow::Result<()> {
        crate::sharing::network::requests::ask_let_out(engine, key, &q.pr, &q.to, q.what.clone()).map(|_| ())
    }

    fn across(&self, engine: &Handle, a: &Ask) -> Result<String, crate::peers::NoAnswer> {
        there::across(engine, a)
    }

    fn resume(&self, engine: &Handle, board: &Board, cfg: &Config, session: &Session, place: Place, text: &str) -> anyhow::Result<Resumed> {
        // A run or a move it waits on you for comes first, as it does before a held wake.
        if !crate::wakeask::allows_before_wait(&session.key) {
            return Err(WaitsOnItsUser { to: session.key.clone(), title: session.title.clone(), agent: false }.into());
        }
        let resumed = crate::send::resume_to_tell(board, cfg, session, place, text, &Sender::Codealong)?;
        if let Some(copy) = resumed.key.as_deref().filter(|k| *k != session.key) {
            crate::actions::hand_over(engine, &session.key, copy);
        }
        Ok(resumed)
    }
}

/// `answer`, saying what it says through `says`.
fn answer_with(engine: &Handle, c: &Call, key: &str, id: &str, answer: api::Answer, saying: Option<&str>, says: &impl Says) -> Result<Value, String> {
    let allow = match answer {
        api::Answer::Always => return Err("Each is answered once: allow it or deny it.".into()),
        api::Answer::Allow if !matches!(c.from, From::Here | From::Phone) => {
            return Err("Only you let something out of a boundary, on its machine or from your phone.".into());
        }
        api::Answer::Allow => true,
        api::Answer::Deny => false,
    };
    if there::only_yours(id) {
        if !matches!(c.from, From::Here | From::Phone) {
            return Err(there::ONLY_YOU.into());
        }
        if allow {
            return there::send(engine, says, key, id);
        }
    }
    // Taken out before anything is sent, so a second answer finds nothing to send twice.
    let a = {
        let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
        let kept = st.clone();
        let a = st.answer(key, id, allow, now_ms()).ok_or("It isn't waiting on that any more.")?;
        if let Err(e) = save(&st) {
            *st = kept;
            return Err(format!("Couldn't save let-out.json: {e:#}"));
        }
        a
    };
    engine.hosted_changed();
    let (q, group) = (quoted(&a.title), a.group.as_str());
    let (said, told) = match (&a.text, allow) {
        (None, true) => {
            says.tell(engine, key, format!("Your user let you read {q} ({}), which is in the boundary {group}: `codealong session transcript {}` reads it, now and from now on.", a.key, a.key));
            return Ok(Value::String(format!("Let it read {q}.")));
        }
        (Some(_), true) if a.question.is_some() => return ask_teammate(engine, says, key, &a),
        (Some(text), true) => return relay(engine, says, key, &a, text),
        (None, false) => (format!("Kept {q} in {group}."), format!("Your user kept {q} ({}) in its boundary, {group}: you can't read it. Don't ask again unless they tell you to.", a.key)),
        (Some(_), false) if a.question.is_some() => (format!("Kept the question in {group}."), format!("Your user kept your question to {} in the boundary {group}: it wasn't asked. Don't ask it again unless they tell you to.", a.title)),
        (Some(_), false) => (format!("Kept the message in {group}."), format!("Your user kept your message to {q} ({}) in the boundary {group}: it wasn't sent. Don't send it again unless they tell you to.", a.key)),
    };
    says.tell(engine, key, told);
    // Words you wrote with Deny go to it as yours, after Codealong's.
    match saying {
        Some(words) => crate::actions::sent_after(engine, c, key, words, &said),
        None => Ok(Value::String(said)),
    }
}

/// Asks a teammate what the session `key` would, once you've let it out, and tells the session it
/// went. One that couldn't is held again, as a message is (`relay`).
fn ask_teammate(engine: &Handle, says: &impl Says, key: &str, a: &Ask) -> Result<Value, String> {
    let (Some(question), title, group) = (&a.question, &a.title, a.group.as_str()) else { return Err("It asks nothing.".into()) };
    match says.ask(engine, key, question) {
        Ok(()) => {
            let answer = if matches!(question.what, crate::sharing::network::requests::What::Card(_)) { "What they pick is sent to you, and is on the PR." } else { "Their answer comes on the PR." };
            says.tell(engine, key, format!("Your user let your question to {title} out of the boundary {group}, and it was asked. {answer}"));
            Ok(Value::String(format!("Asked {}.", question.recipient)))
        }
        Err(e) => Err(format!("Couldn't ask {}, so it's held for you still{}. {e:#}", question.recipient, held_again(engine, a))),
    }
}

/// Holds `a` once more, in its old place, and says what of that couldn't be saved.
fn held_again(engine: &Handle, a: &Ask) -> String {
    let mut st = store().lock().unwrap_or_else(|e| e.into_inner());
    let i = st.asks.iter().position(|o| o.at > a.at).unwrap_or(st.asks.len());
    st.asks.insert(i, a.clone());
    let kept = save(&st).map_or_else(|e| format!(", until Codealong quits: it couldn't save let-out.json ({e:#})"), |()| String::new());
    drop(st);
    engine.hosted_changed();
    kept
}

/// Sends on the message `a` of the session `key` once you've let it out, resuming the session it's
/// for where that has stopped (`Ask::resumes`), and only then tells its sender it went. One that
/// couldn't go is held again, for you to send or deny once more; one that may have arrived isn't,
/// lest it arrive twice; nor one for a session since archived, which Codealong never sends to (a
/// card from before `on_board` dropped it).
fn relay(engine: &Handle, says: &impl Says, key: &str, a: &Ask, text: &str) -> Result<Value, String> {
    let (q, to, group) = (quoted(&a.title), a.key.as_str(), a.group.as_str());
    let (board, archived) = engine.snapshot();
    if gone(&board, &archived, &crate::origins::current(), to) {
        says.tell(engine, key, a.unsent());
        return Err(format!("{q} was archived, so the message wasn't sent, and it isn't held any more."));
    }
    let cfg = crate::config::current().unwrap_or_default();
    let resumes = a.resumes(&board, &cfg);
    let text = a.relayed(text);
    let sent = match resumes {
        Some((session, place)) => says.resume(engine, &board, &cfg, session, place, &text).map(|r| {
            let copied = r.key.filter(|k| *k != session.key).map(|k| format!(" (it goes on as {k}: send there from now on)")).unwrap_or_default();
            (r.sent.message, format!("it had stopped, so Codealong resumed it with your message{copied}"))
        }),
        None => says.relay(engine, to, &text).map(|sent| match sent {
            SendOutcome::Sent(_) => (format!("Sent it to {q}."), "it was sent".to_string()),
            SendOutcome::Held(held) => (held.message, format!("it's sent once {q} has answered the prompt it waits on")),
        }),
    };
    let (said, went) = match sent {
        Ok(went) => went,
        Err(e) if e.is::<crate::send::MayHaveArrived>() || e.is::<crate::send::DeliveryUncertain>() => {
            says.tell(engine, key, format!("Your user let your message to {q} ({to}) out of the boundary {group}, and Codealong couldn't tell whether it arrived. Don't send it again."));
            return Err(format!("{e:#}"));
        }
        Err(e) => return Err(format!("Couldn't send it to {q}, so it's held for you still{}. {e:#}", held_again(engine, a))),
    };
    says.tell(engine, key, format!("Your user let your message to {q} ({to}) out of the boundary {group}: {went}, in Codealong's name, saying it's from you."));
    Ok(Value::String(said))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};

    fn ask(id: &str, asker: &str, key: &str, at: i64) -> Ask {
        Ask { id: format!("letout-{id}"), asker: asker.into(), key: key.into(), title: "Astra review".into(), group: "authorized".into(), text: None, fyi: false, asker_title: String::new(), question: None, there: None, at }
    }

    fn message(id: &str, from: &str, to: &str, text: &str, at: i64) -> Ask {
        Ask { title: "Multi-file skills".into(), text: Some(text.into()), asker_title: "Astra review".into(), ..ask(id, from, to, at) }
    }

    const READER: &str = "agy:antigravity:r1";
    const SECRET: &str = "codex:codex-work:h1";

    /// What an answer told whom, which sessions it resumed to tell them, and a session it can't
    /// reach, for one that sends there.
    #[derive(Default)]
    pub(super) struct Told {
        pub(super) told: Mutex<Vec<(String, String)>>,
        resumed: Mutex<Vec<String>>,
        unreachable: AtomicBool,
        /// What another machine answers each message, in turn, and the messages it had.
        pub(super) across: Mutex<Vec<Result<String, crate::peers::NoAnswer>>>,
        pub(super) crossed: Mutex<Vec<(String, String)>>,
    }

    impl Says for Told {
        fn tell(&self, _: &Handle, key: &str, text: String) {
            self.told.lock().unwrap().push((key.to_string(), text));
        }

        fn relay(&self, engine: &Handle, key: &str, text: &str) -> anyhow::Result<SendOutcome> {
            if self.unreachable.load(Ordering::SeqCst) {
                anyhow::bail!("Codealong can't reach “Multi-file skills”.");
            }
            self.tell(engine, key, text.to_string());
            Ok(SendOutcome::Sent(crate::send::sent(String::new())))
        }

        fn ask(&self, engine: &Handle, _: &str, q: &Question) -> anyhow::Result<()> {
            if self.unreachable.load(Ordering::SeqCst) {
                anyhow::bail!("Asking teammates is off.");
            }
            self.tell(engine, &q.to, q.words());
            Ok(())
        }

        fn across(&self, _: &Handle, a: &Ask) -> Result<String, crate::peers::NoAnswer> {
            self.crossed.lock().unwrap().push((a.key.clone(), a.text.clone().unwrap_or_default()));
            self.across.lock().unwrap().remove(0)
        }

        fn resume(&self, engine: &Handle, _: &Board, _: &Config, session: &Session, _: Place, text: &str) -> anyhow::Result<Resumed> {
            if self.unreachable.load(Ordering::SeqCst) {
                anyhow::bail!("{} is being resumed for something else just now.", quoted(&session.title));
            }
            self.resumed.lock().unwrap().push(session.key.clone());
            self.tell(engine, &session.key, text.to_string());
            Ok(Resumed { key: Some(session.key.clone()), sent: crate::send::sent(format!("Resumed {}.", quoted(&session.title))) })
        }
    }

    impl Told {
        pub(super) fn take(&self) -> Vec<(String, String)> {
            std::mem::take(&mut *self.told.lock().unwrap())
        }
    }

    /// A question to a teammate is held as a message is, for a person: its card names them and no
    /// session, Allow asks them, and one that can't be asked waits on.
    #[test]
    fn a_question_to_a_teammate_goes_once_you_let_it_out() {
        use crate::sharing::network::requests::What;
        let q = Question { pr: "northwind/web#12".into(), to: "sam".into(), recipient: "Sam Smith".into(), what: What::Words("Ship it?".into()) };
        let a = Ask { key: String::new(), title: "Sam Smith about northwind/web#12".into(), text: Some(q.words()), question: Some(q), ..ask("9", SECRET, "", 1_000) };
        let p = a.pending(None);
        assert_eq!((p.label.as_str(), p.input.as_deref()), ("Ask Sam Smith about northwind/web#12 · leaves authorized", Some("Ship it?")));
        assert_eq!(p.leaves.as_ref().map(|c| c.key.as_str()), Some(""));
        let back: Ask = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back, a, "it's kept across a relaunch");
        let mut st = Store::default();
        assert_eq!((st.ask(a.clone()), st.ask(a.clone())), (Asked::Asked, Asked::Already));
        // The same words to someone else, or about another PR, are another question.
        let other = |recipient: &str, pr: &str| Ask { question: Some(Question { recipient: recipient.into(), pr: pr.into(), ..a.question.clone().unwrap() }), ..a.clone() };
        let mut more = st.clone();
        assert_eq!((more.ask(other("Ana Ruiz", "northwind/web#12")), more.ask(other("Sam Smith", "northwind/web#13"))), (Asked::Asked, Asked::Asked));
        assert!(st.unsendable(|_| false).is_empty());
        let engine = Handle::for_tests_extracted(Board::default());
        let says = Told::default();
        ask_teammate(&engine, &says, SECRET, &a).unwrap();
        let told = says.take();
        assert_eq!((told[0].0.as_str(), told[0].1.as_str()), ("sam", "Ship it?"));
        assert!(told[1].0 == SECRET && told[1].1.contains("it was asked"), "{told:?}");
    }

    #[test]
    fn allowing_lets_that_session_read_that_one_session_only() {
        let mut st = Store::default();
        assert_eq!(st.ask(ask("1", READER, SECRET, 1_000)), Asked::Asked);
        assert!(!st.lets(READER, SECRET), "asking isn't being let");
        let a = st.answer(READER, "letout-1", true, 2_000).unwrap();
        assert_eq!(a.key, SECRET);
        assert!(st.asks.is_empty());
        assert!(st.lets(READER, SECRET));
        assert!(st.lets_in(READER, SECRET, "authorized") && !st.lets_in(READER, SECRET, "personal"), "as the group its card named keeps it");
        assert!(!st.lets(READER, "codex:codex-work:h2"), "not the group's other sessions");
        assert!(!st.lets("agy:antigravity:r2", SECRET), "not another session");
        assert!(st.answer(READER, "letout-1", true, 3_000).is_none(), "answered once");
    }

    #[test]
    fn denying_lets_nothing_and_asking_again_asks_again() {
        let mut st = Store::default();
        st.ask(ask("1", READER, SECRET, 1_000));
        assert_eq!(st.ask(ask("2", READER, SECRET, 1_500)), Asked::Already);
        assert!(st.answer(READER, "letout-1", false, 2_000).is_some());
        assert!(!st.lets(READER, SECRET));
        assert_eq!(st.ask(ask("3", READER, SECRET, 3_000)), Asked::Asked);
    }

    #[test]
    fn an_ask_is_answered_only_for_the_session_that_asked() {
        let mut st = Store::default();
        st.ask(ask("1", READER, SECRET, 1_000));
        assert!(st.answer("agy:antigravity:other", "letout-1", true, 2_000).is_none());
        assert!(!st.lets("agy:antigravity:other", SECRET));
        assert_eq!(st.asks.len(), 1);
    }

    #[test]
    fn a_session_has_only_so_many_asks_waiting() {
        let mut st = Store::default();
        for n in 0..MOST {
            assert_eq!(st.ask(ask(&n.to_string(), READER, &format!("codex:codex-work:h{n}"), 1_000)), Asked::Asked);
        }
        assert_eq!(st.ask(ask("x", READER, "codex:codex-work:more", 1_000)), Asked::Full);
        assert_eq!(st.ask(ask("y", "agy:antigravity:r2", SECRET, 1_000)), Asked::Asked, "another session's are its own");
    }

    #[test]
    fn an_ask_to_read_goes_after_a_day_or_once_its_session_moves_on() {
        let mut st = Store::default();
        st.ask(ask("1", READER, SECRET, 1_000));
        let idle = session(READER);
        assert!(st.first_for(READER, Some(&idle), 1_000 + KEEP_MS).is_some());
        assert!(st.first_for(READER, Some(&idle), 1_001 + KEEP_MS).is_none(), "a day old");
        // A prompt of yours after it asked: it went on to something else.
        let moved_on = Session { last_prompt_at: 5_000, ..session(READER) };
        assert!(st.first_for(READER, Some(&moved_on), 6_000).is_none());
        let archived = Session { archived: true, ..session(READER) };
        assert!(st.first_for(READER, Some(&archived), 2_000).is_none());
    }

    /// A message is held whatever its session does meanwhile, each message once, and letting one
    /// out lets nothing be read.
    #[test]
    fn a_held_message_waits_for_you_however_its_session_moves_on() {
        let mut st = Store::default();
        assert_eq!(st.ask(message("1", SECRET, READER, "The review found two issues.", 1_000)), Asked::Asked);
        assert_eq!(st.ask(message("2", SECRET, READER, "The review found two issues.", 1_100)), Asked::Already);
        assert_eq!(st.ask(message("3", SECRET, READER, "And a third.", 1_200)), Asked::Asked, "another message is its own");
        let moved_on = Session { last_prompt_at: 5_000, ..session(SECRET) };
        assert_eq!(st.first_for(SECRET, Some(&moved_on), 6_000).map(|a| a.id.as_str()), Some("letout-1"));
        assert!(st.first_for(SECRET, Some(&moved_on), 1_201 + KEEP_MS).is_none(), "a day old, all of them");
        let a = st.answer(SECRET, "letout-1", true, 7_000).unwrap();
        assert_eq!(a.text.as_deref(), Some("The review found two issues."));
        assert!(st.grants.is_empty() && !st.lets(READER, SECRET) && !st.lets(SECRET, READER));
    }

    /// A message held for a session since archived can't be sent, so it's taken out for its
    /// sender to be told; one for another session stays, and so does an ask to read the archived
    /// one, whose conversation is still there to read.
    #[test]
    fn a_message_for_a_session_since_archived_is_taken_out() {
        let mut st = Store::default();
        st.ask(message("1", SECRET, READER, "Use the boiler page.", 1_000));
        st.ask(message("2", SECRET, "agy:antigravity:r2", "And the fan's.", 1_100));
        st.ask(ask("3", "agy:antigravity:r3", READER, 1_200));
        let unsent = st.unsendable(|k| k == READER);
        assert_eq!(unsent.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["letout-1"]);
        assert_eq!(st.asks.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["letout-2", "letout-3"]);
        let told = unsent[0].unsent();
        assert!(told.starts_with("Your message to “Multi-file skills” (agy:antigravity:r1) wasn't sent: it was archived") && told.ends_with("boundary authorized."), "{told}");
        assert!(st.unsendable(|_| false).is_empty());
    }

    /// A session moved to another account is archived where it was, and Codealong's word goes on
    /// to its copy (send.rs `resolve_moved_target`), so a message held for it isn't gone.
    #[test]
    fn a_message_for_a_session_that_moved_follows_it() {
        const COPY: &str = "agy:antigravity2:c1";
        // The session it was for, archived, beside its copy as the board shows it, if it does.
        let shown = |copy: Option<Session>| {
            let mut board = Board { lanes: vec![lane("/tmp/repo", std::iter::once(Session { archived: true, ..session(READER) }).chain(copy).collect())], ..Default::default() };
            let archived = crate::archived::ArchivedIndex::extract(&mut board);
            (board, archived)
        };
        let mut origins = crate::origins::Store::default();
        let (board, archived) = shown(Some(session(COPY)));
        assert!(gone(&board, &archived, &origins, READER), "archived, and moved nowhere");
        assert!(!gone(&board, &archived, &origins, COPY));
        assert!(!gone(&board, &archived, &origins, "agy:antigravity:r2"), "nor one the board doesn't list yet");
        origins.record_move(READER, COPY, 10, Some(9));
        assert!(!gone(&board, &archived, &origins, READER), "its copy has it");
        // A move archives the session it was made from on a board before its copy shows.
        let (board, archived) = shown(None);
        assert!(!gone(&board, &archived, &origins, READER), "its copy is yet to show");
        let (board, archived) = shown(Some(Session { archived: true, ..session(COPY) }));
        assert!(gone(&board, &archived, &origins, READER), "its copy was archived too");
    }

    #[test]
    fn pruning_drops_what_a_session_archived_since_was_let_read() {
        let mut st = Store::default();
        st.ask(ask("1", READER, SECRET, 1_000));
        st.answer(READER, "letout-1", true, 2_000);
        st.ask(ask("2", "agy:antigravity:r2", SECRET, 1_000));
        let board = Board { lanes: vec![lane("/tmp/repo", vec![session(READER), session("agy:antigravity:r2")])], ..Default::default() };
        assert!(!st.prune(&board, |_| false, 3_000), "nothing to drop");
        assert!(st.prune(&board, |k| k == READER, 3_000));
        assert!(!st.lets(READER, SECRET));
        assert_eq!(st.asks.len(), 1);
        assert!(st.prune(&board, |_| false, 2_000 + KEEP_MS), "the other ask is a day old");
        assert!(st.asks.is_empty());
    }

    #[test]
    fn its_card_names_the_session_across_and_the_group_and_shows_a_message() {
        let crossing = |title: &str, key: &str| Some(api::Crossing { key: key.into(), title: title.into(), group: "authorized".into(), wake: None, there: None });
        let p = ask("1", READER, SECRET, 1_000).pending(None);
        assert!(is_id(&p.id));
        assert_eq!(p.label, "Read “Astra review” · kept in authorized");
        assert_eq!((p.read, p.leaves, p.input), (crossing("Astra review", SECRET), None, None));
        assert!(!p.always, "there's no Always");

        let held = message("2", SECRET, READER, "The review found two issues.", 1_000);
        let p = held.pending(None);
        assert_eq!(p.label, "Send to “Multi-file skills” · leaves authorized");
        assert_eq!((p.read, p.leaves), (None, crossing("Multi-file skills", READER)));
        assert_eq!(p.input.as_deref(), Some("The review found two issues."));

        // Its session has stopped: the line says so too, for a device that shows only that.
        let wake = |escalates| Some(api::WakeAsk { place: "in the background".into(), escalates });
        let p = held.pending(wake(false));
        assert_eq!(p.label, "Resume & send to “Multi-file skills” · leaves authorized");
        assert_eq!((p.leaves.unwrap().wake, p.wake), (wake(false), None), "it's the other session that's resumed, not this one");
        assert_eq!(held.pending(wake(true)).label, "Resume & send to “Multi-file skills” · leaves authorized · skips permission prompts");
    }

    #[test]
    fn a_message_let_out_says_whose_it_is_and_how_to_answer() {
        let said = message("1", SECRET, READER, "The review found two issues.", 1_000).relayed("The review found two issues.");
        assert!(said.starts_with("“Astra review” (codex:codex-work:h1), in the boundary authorized, sent you this, and your user let it out to you."), "{said}");
        assert!(said.contains("`codealong session send codex:codex-work:h1` replies.") && said.ends_with("\n\nThe review found two issues."), "{said}");
        let notice = Ask { fyi: true, ..message("2", SECRET, READER, "FYI", 1_000) }.relayed("FYI");
        assert!(notice.contains("It's a notice: it needs no reply.") && !notice.contains("replies."), "{notice}");
    }

    /// Through the requests the command makes and the answers a window gives, in a home of its own
    /// (the store is a file in it): an outside session's read is asked about, not let, until you
    /// allow it, then it reads that session alone and has its messages; a member's message out is
    /// held until you let it out, and resumes a session that has stopped, its card saying so
    /// first; a Deny lets nothing, and only you allow.
    #[test]
    fn what_crosses_a_boundary_crosses_once_you_allow_it() {
        use crate::actions::{boundary_may_read_in, local, READ_ASK};
        use crate::config::{self, AccountCfg};
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-letout-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["letout::tests::what_crosses_a_boundary_crosses_once_you_allow_it", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), PathBuf::from(own), "never the real home folder");
        let account = |name: &str, harness: &str| AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut cfg = config::Config { accounts: vec![account("codex-work", "codex"), account("antigravity", "antigravity"), account("claude-lab", "claude")], ..Default::default() };
        let boundary = |name: &str, account: &str| config::BoundaryCfg {
            name: name.into(),
            accounts: vec![account.into()],
            ..Default::default()
        };
        cfg.boundaries = vec![boundary("authorized", "codex-work"), boundary("personal", "claude-home")];
        config::write(&cfg).unwrap();
        let cfg = config::current().unwrap();

        const OTHER_READER: &str = "antigravity:antigravity:r2";
        const READER: &str = "antigravity:antigravity:r1";
        const OTHER_SECRET: &str = "codex:codex-work:h2";
        const COPY: &str = "codex:codex-work:c1";
        const STOPPED: &str = "antigravity:antigravity:r3";
        const STOPPED_CLAUDE: &str = "claude:claude-lab:r4";
        let member = |key: &str| Session { account: "codex-work".into(), title: "Astra review".into(), ..session(key) };
        let outside = |key: &str| Session { account: "antigravity".into(), title: "Multi-file skills".into(), ..session(key) };
        let stopped = Session { title: "Reconnect loop".into(), live: false, status: crate::model::Status::Stopped, harness: crate::model::Harness::Antigravity, ..outside(STOPPED) };
        let stopped_claude = Session { account: "claude-lab".into(), harness: crate::model::Harness::Claude, ..Session { key: STOPPED_CLAUDE.into(), ..stopped.clone() } };
        // A copy that shows the record it was made from, which another group keeps, until it writes its own.
        let origin = Some(crate::model::SessionOrigin { key: "claude:claude-home:o1".into(), how: crate::model::OriginHow::Fork });
        let copy = Session { origin, continues: Some("o1".into()), ..member(COPY) };
        let board = Board { lanes: vec![lane("/tmp/atlas", vec![member(SECRET), member(OTHER_SECRET), copy, outside(READER), outside(OTHER_READER), stopped, stopped_claude])], ..Default::default() };
        let engine = Handle::for_tests_extracted(board);
        start(None);

        let reading = |reader: &str, key: &str, ask: bool| -> Reading {
            serde_json::from_value(local(&engine, &From::Command(Some(reader.into())), READ_ASK, key, serde_json::json!({ "ask": ask })).unwrap()).unwrap()
        };
        let may = |reader: &str, key: &str| {
            let (board, archived) = engine.snapshot();
            boundary_may_read_in(&cfg, &board, &archived, &From::Command(Some(reader.into())), key).is_ok()
        };
        let says = Told::default();
        let answer = |key: &str, id: &str, from: &From, allow: bool| {
            let params = serde_json::json!({ "id": id, "answer": if allow { "allow" } else { "deny" } });
            let c = Call { key, params: &params, from };
            answer_with(&engine, &c, key, id, if allow { api::Answer::Allow } else { api::Answer::Deny }, None, &says)
        };
        let kept = || serde_json::from_str::<Store>(&std::fs::read_to_string(path()).unwrap()).unwrap();

        // Looked at, it's turned down and nothing is asked; asked for, you're asked, once.
        let looked = reading(READER, SECRET, false);
        assert!(!looked.lets && looked.said.as_deref().is_some_and(|s| s.contains("authorized")), "{looked:?}");
        assert!(pending_for(&engine.board(), READER).is_none());
        let asked = reading(READER, SECRET, true);
        assert!(!asked.lets && asked.said.as_deref().is_some_and(|s| s.contains("Codealong has asked them")), "{asked:?}");
        assert!(reading(READER, SECRET, true).said.unwrap().contains("already asked"));
        let p = pending_for(&engine.board(), READER).expect("its card");
        assert_eq!(p.read.as_ref().map(|r| r.key.as_str()), Some(SECRET));
        assert!(!may(READER, SECRET));

        // Its agent can't allow it, nor another Mac.
        let params = serde_json::json!({ "id": p.id, "answer": "allow" });
        assert!(local(&engine, &From::Command(Some(READER.into())), api::SESSION_ANSWER, READER, &params).is_err());
        assert!(answer(READER, &p.id, &From::Device, true).is_err());
        assert!(!may(READER, SECRET));

        // You allow it: that session reads that one, and its agent is told how.
        answer(READER, &p.id, &From::Here, true).unwrap();
        assert!(may(READER, SECRET) && reading(READER, SECRET, false).lets);
        assert!(!may(READER, OTHER_SECRET) && !may(OTHER_READER, SECRET), "that one, to that one");
        assert!(pending_for(&engine.board(), READER).is_none());
        let (to, text) = says.told.lock().unwrap().pop().unwrap();
        assert_eq!(to, READER);
        assert!(text.contains(&format!("`codealong session transcript {SECRET}`")), "{text}");
        assert!(kept().lets(READER, SECRET), "kept for the next server");

        // A copy showing a record another group keeps is let read as each group's card is allowed.
        let group_asked = || {
            reading(READER, COPY, true);
            let p = pending_for(&engine.board(), READER).expect("its card");
            (p.id.clone(), p.read.unwrap().group)
        };
        let (id, group) = group_asked();
        assert_eq!(group, "authorized", "its own first");
        answer(READER, &id, &From::Here, true).unwrap();
        assert!(!may(READER, COPY), "what it shows is personal's to let read");
        let (id, group) = group_asked();
        assert_eq!(group, "personal");
        answer(READER, &id, &From::Here, true).unwrap();
        assert!(may(READER, COPY));
        says.take();

        // And so it may have that session's messages, which another outside session may not.
        let board = engine.board();
        let to = |key: &str| board.session(key).unwrap().1.clone();
        let from_secret = crate::send::Sender::Agent(Some(SECRET.into()));
        assert_eq!(crate::send::leaves_boundary(&board, &cfg, &from_secret, &to(READER)), None);
        assert_eq!(crate::send::leaves_boundary(&board, &cfg, &from_secret, &to(OTHER_READER)).as_deref(), Some("authorized"));
        // Your words passed on from it (`session send --yours`, an ask for its helpers) stay in as
        // what it says does, and go where it's let.
        let given = crate::send::Sender::Given { to: "bot:x".into(), from: SECRET.into() };
        assert_eq!(crate::send::leaves_boundary(&board, &cfg, &given, &to(OTHER_READER)).as_deref(), Some("authorized"));
        assert_eq!(crate::send::leaves_boundary(&board, &cfg, &given, &to(READER)), None);

        // That message is held for you, on its sender, and let out in Codealong's name.
        let held = crate::outbox::send_or_hold_outcome(&engine, OTHER_READER, "The review found two issues.", from_secret.clone(), false).unwrap();
        let crate::outbox::SendOutcome::Held(held) = held else { panic!("sent past the boundary") };
        assert!(held.message.contains("holds your message for your user to let out"), "{}", held.message);
        assert!(pending_for(&engine.board(), OTHER_READER).is_none(), "not on the session it's for");
        let p = pending_for(&engine.board(), SECRET).expect("its card");
        assert_eq!((p.leaves.as_ref().map(|l| l.key.as_str()), p.input.as_deref()), (Some(OTHER_READER), Some("The review found two issues.")));
        assert!(answer(SECRET, &p.id, &From::Device, true).is_err());
        // Where it can't be sent, it's held still and nobody is told it went.
        says.unreachable.store(true, Ordering::SeqCst);
        let e = answer(SECRET, &p.id, &From::Phone, true).unwrap_err();
        assert!(e.contains("held for you still") && e.contains("can't reach"), "{e}");
        assert!(says.take().is_empty());
        assert_eq!(pending_for(&engine.board(), SECRET).map(|p| p.id), Some(p.id.clone()));
        assert!(kept().asks.iter().any(|a| a.id == p.id), "kept for the next server");
        says.unreachable.store(false, Ordering::SeqCst);
        answer(SECRET, &p.id, &From::Phone, true).unwrap();
        let tells = says.take();
        assert_eq!(tells.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), [OTHER_READER, SECRET]);
        assert!(tells[0].1.contains("your user let it out to you") && tells[0].1.ends_with("The review found two issues."), "{}", tells[0].1);
        assert!(tells[1].1.contains("it was sent"), "{}", tells[1].1);
        assert!(!may(OTHER_READER, SECRET), "a message let out lets nothing be read");

        // Denied, nothing is let or sent, and its agent is told.
        reading(OTHER_READER, SECRET, true);
        let p = pending_for(&engine.board(), OTHER_READER).unwrap();
        answer(OTHER_READER, &p.id, &From::Here, false).unwrap();
        assert!(!may(OTHER_READER, SECRET));
        assert!(says.told.lock().unwrap().pop().unwrap().1.contains("kept “Astra review”"));
        crate::outbox::send_or_hold_outcome(&engine, OTHER_READER, "Another try.", from_secret, false).unwrap();
        let p = pending_for(&engine.board(), SECRET).unwrap();
        answer(SECRET, &p.id, &From::Here, false).unwrap();
        let tells = says.take();
        assert_eq!(tells.len(), 1, "nothing sent on");
        assert_eq!(tells[0].0, SECRET);
        assert!(tells[0].1.contains("it wasn't sent"), "{}", tells[0].1);

        // To a session that has stopped, it resumes that session, which the card and its line say
        // before you let it go: sent there as to one that runs, it could only fail, each time.
        let from_secret = crate::send::Sender::Agent(Some(SECRET.into()));
        crate::outbox::send_or_hold_outcome(&engine, STOPPED, "Leave the guard to me.", from_secret.clone(), false).unwrap();
        let line = || {
            let mut s = member(SECRET);
            overlay(&mut s);
            s.excerpt.unwrap()
        };
        on_board(&engine, &engine.board());
        assert_eq!(line(), "Resume & send to “Reconnect loop” · leaves authorized");
        let p = pending_for(&engine.board(), SECRET).unwrap();
        assert_eq!(p.label, line());
        let wake = p.leaves.as_ref().and_then(|l| l.wake.as_ref()).expect("its card says it resumes it");
        assert!(!wake.place.is_empty() && !wake.escalates, "{wake:?}");
        // Running again by the next board, it's only sent there.
        let mut running = (*engine.board()).clone();
        running.lanes[0].sessions.iter_mut().filter(|s| s.key == STOPPED).for_each(|s| (s.live, s.pid) = (true, Some(42)));
        on_board(&engine, &running);
        assert_eq!(line(), "Send to “Reconnect loop” · leaves authorized");
        assert_eq!(pending_for(&running, SECRET).unwrap().leaves.unwrap().wake, None);
        // One that can't be resumed just now is held still, and nobody is told it went.
        says.unreachable.store(true, Ordering::SeqCst);
        let e = answer(SECRET, &p.id, &From::Here, true).unwrap_err();
        assert!(e.contains("held for you still") && e.contains("being resumed for something else"), "{e}");
        assert!(says.take().is_empty() && kept().asks.iter().any(|a| a.id == p.id));
        says.unreachable.store(false, Ordering::SeqCst);
        assert_eq!(answer(SECRET, &p.id, &From::Here, true).unwrap(), "Resumed “Reconnect loop”.");
        assert_eq!(std::mem::take(&mut *says.resumed.lock().unwrap()), [STOPPED]);
        let tells = says.take();
        assert_eq!(tells.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), [STOPPED, SECRET]);
        assert!(tells[0].1.contains("your user let it out to you") && tells[0].1.ends_with("Leave the guard to me."), "{}", tells[0].1);
        assert!(tells[1].1.contains("it had stopped, so Codealong resumed it with your message, in Codealong's name"), "{}", tells[1].1);
        // One that may skip permission prompts, where the session writing to it doesn't, says that.
        crate::outbox::send_or_hold_outcome(&engine, STOPPED_CLAUDE, "Rebuild it.", from_secret, false).unwrap();
        let p = pending_for(&engine.board(), SECRET).unwrap();
        assert!(p.leaves.unwrap().wake.is_some_and(|w| w.escalates) && p.label.ends_with(" · skips permission prompts"), "{}", p.label);
        answer(SECRET, &p.id, &From::Here, false).unwrap();
        says.take();

        // Held for a session archived before you answer (a helper its parent marked done), it
        // can't go: Send on a card from before says so, holding it no more, and the next board
        // drops the rest unsent, so no card offers a Send that can only fail.
        let from_secret = crate::send::Sender::Agent(Some(SECRET.into()));
        for text in ["Use the boiler page.", "And the fan's."] {
            crate::outbox::send_or_hold_outcome(&engine, OTHER_READER, text, from_secret.clone(), false).unwrap();
        }
        let p = pending_for(&engine.board(), SECRET).unwrap();
        engine.archive(OTHER_READER, true).unwrap();
        let e = answer(SECRET, &p.id, &From::Phone, true).unwrap_err();
        assert!(e.contains("was archived") && !e.contains("held for you still"), "{e}");
        let tells = says.take();
        assert_eq!(tells.len(), 1, "nothing sent on");
        assert!(tells[0].0 == SECRET && tells[0].1.contains("wasn't sent: it was archived"), "{tells:?}");
        assert!(pending_for(&engine.board(), SECRET).is_some_and(|q| q.id != p.id), "the other waits for the next board");
        on_board(&engine, &engine.board());
        assert!(pending_for(&engine.board(), SECRET).is_none());
        assert!(kept().asks.is_empty(), "nor kept for the next server");
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    #[test]
    fn bot_grants_grant_revoke_transfer_and_prune_when_bot_deleted() {
        let mut st = Store::default();
        let added = st.grant_many("bot:b-personal", SECRET, &["work".into(), "work".into(), "".into()], 1_000);
        assert_eq!(added, vec!["work".to_string()]);
        assert!(st.lets("bot:b-personal", SECRET));
        assert!(st.lets_in("bot:b-personal", SECRET, "work"));
        assert!(!st.lets_in("bot:b-personal", SECRET, "other"));
        // Transferring a moved session moves the grant off the source onto the copy with its exact
        // boundary group, so detaching the copy leaves no lingering access to the archived source.
        assert!(st.transfer_bot_grants(SECRET, "codex:codex-work:h2"));
        assert!(!st.lets("bot:b-personal", SECRET), "source grant moved off archived origin");
        assert!(st.lets_in("bot:b-personal", "codex:codex-work:h2", "work"));
        assert!(!st.transfer_bot_grants(SECRET, "codex:codex-work:h2"), "idempotent once moved");
        // Session prune leaves bot grants untouched (even on an empty board); `prune_bots` drops
        // them once bots.json loads without that bot.
        assert!(!st.prune(&Board::default(), |_| true, 2_000));
        let keep_set: std::collections::HashSet<&str> = ["b-personal"].into_iter().collect();
        assert!(!st.prune_bots(&keep_set));
        assert!(st.prune_bots(&std::collections::HashSet::new()), "bot deleted");
        assert!(!st.lets("bot:b-personal", "codex:codex-work:h2"));
        // Revoke only newly added groups (rollback), other bots on reassignment, or all on detach.
        st.grant_many("bot:b-1", SECRET, &["work".into(), "client".into()], 3_000);
        st.grant_many("bot:b-2", SECRET, &["work".into()], 3_100);
        assert!(st.revoke_other_bots("b-2", SECRET));
        assert!(!st.lets("bot:b-1", SECRET) && st.lets_in("bot:b-2", SECRET, "work"));
        st.grant_many("bot:b-2", SECRET, &["client".into()], 3_200);
        assert!(st.revoke("bot:b-2", SECRET, Some(&["client".into()])));
        assert!(st.lets_in("bot:b-2", SECRET, "work") && !st.lets_in("bot:b-2", SECRET, "client"));
        assert!(st.revoke_bot_grants_for(SECRET));
        assert!(!st.lets("bot:b-2", SECRET));
    }

    /// Bot-scoped boundary override (`bot:<id>` in `let-out.json`): lets the bot's active session
    /// read that one session and receive its messages across bot rotations, keeps unrelated
    /// sessions and retired bot sessions out, and revokes on detach.
    #[test]
    fn bot_boundary_override_follows_bot_rotations_and_revokes_on_detach() {
        use crate::actions::boundary_may_read_in;
        use crate::config::{self, AccountCfg};
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-letout-bot-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["letout::tests::bot_boundary_override_follows_bot_rotations_and_revokes_on_detach", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), PathBuf::from(own), "never the real home folder");
        let account = |name: &str, harness: &str| AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut cfg = config::Config { accounts: vec![account("claude-work2", "claude"), account("claude", "claude")], ..Default::default() };
        cfg.boundaries = vec![config::BoundaryCfg { name: "work".into(), accounts: vec!["claude-work2".into()], require_commercial: false, ..Default::default() }];
        config::write(&cfg).unwrap();
        let cfg = config::current().unwrap();
        start(None);

        const HELPER: &str = "claude:claude-work2:finances";
        const OTHER_WORK: &str = "claude:claude-work2:payroll";
        const BOT_S1: &str = "claude:claude:bot1";
        const BOT_S2: &str = "claude:claude:bot2";
        const OUTSIDER: &str = "claude:claude:other";
        let work_sess = |key: &str| Session { account: "claude-work2".into(), title: "Finances".into(), ..session(key) };
        let personal_sess = |key: &str| Session { account: "claude".into(), title: "Personal".into(), ..session(key) };
        let make_board = |active_bot_session: &str| {
            let bot_item = crate::bots::Item {
                bot: crate::bots::Bot { id: "b-personal".into(), slug: "personal".into(), name: "Personal".into(), account: "claude".into(), ..Default::default() },
                session: Some(active_bot_session.into()),
                attached: vec![HELPER.into()],
                ..Default::default()
            };
            Board {
                lanes: vec![lane("/tmp/finances", vec![work_sess(HELPER), work_sess(OTHER_WORK), personal_sess(BOT_S1), personal_sess(BOT_S2), personal_sess(OUTSIDER)])],
                bots: vec![bot_item],
                ..Default::default()
            }
        };
        let archived = crate::archived::ArchivedIndex::default();
        let may = |b: &Board, caller: &str, target: &str| boundary_may_read_in(&cfg, b, &archived, &From::Command(Some(caller.into())), target).is_ok();
        let from_helper = crate::send::Sender::Agent(Some(HELPER.into()));

        // Before grant: Personal's session 1 cannot read HELPER or receive its messages.
        let b1 = make_board(BOT_S1);
        assert!(!may(&b1, BOT_S1, HELPER));
        assert_eq!(crate::send::leaves_boundary(&b1, &cfg, &from_helper, b1.session(BOT_S1).unwrap().1).as_deref(), Some("work"));

        // Grant bot:b-personal access to HELPER across `work`.
        grant_bot_in(&crate::config::support_dir(), "b-personal", HELPER, &["work".into()], 1_000).unwrap();
        assert!(may(&b1, BOT_S1, HELPER), "bot's active session reads HELPER");
        assert!(!may(&b1, BOT_S1, OTHER_WORK), "never other sessions in work");
        assert!(!may(&b1, OUTSIDER, HELPER), "never unrelated outside sessions");
        assert_eq!(crate::send::leaves_boundary(&b1, &cfg, &from_helper, b1.session(BOT_S1).unwrap().1), None, "messages reach active bot session");
        assert_eq!(crate::send::leaves_boundary(&b1, &cfg, &from_helper, b1.session(OUTSIDER).unwrap().1).as_deref(), Some("work"));

        // Bot rotates to BOT_S2: BOT_S2 inherits access, retired BOT_S1 loses access!
        let b2 = make_board(BOT_S2);
        assert!(may(&b2, BOT_S2, HELPER), "rotated bot session inherits grant");
        assert!(!may(&b2, BOT_S1, HELPER), "retired bot session loses grant");
        assert_eq!(crate::send::leaves_boundary(&b2, &cfg, &from_helper, b2.session(BOT_S2).unwrap().1), None);
        assert_eq!(crate::send::leaves_boundary(&b2, &cfg, &from_helper, b2.session(BOT_S1).unwrap().1).as_deref(), Some("work"));

        // Detaching revokes the bot grant cleanly.
        revoke_for_bot_detach(HELPER);
        assert!(!may(&b2, BOT_S2, HELPER));
        assert_eq!(crate::send::leaves_boundary(&b2, &cfg, &from_helper, b2.session(BOT_S2).unwrap().1).as_deref(), Some("work"));
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }
}
