//! Messages held for a session that waits on its user to answer a prompt (send.rs
//! `waits_on_you`), sent once it doesn't. A message from another agent (`codealong session send`)
//! or from a session's side conversation never goes to such a session, since typed in it would
//! answer the prompt (send.rs `ensure_not_waiting`), and a prompt can wait for hours on a user
//! who's away: an agent that was turned away had to remember to send again, and the work it
//! meant to hand over often never reached the session (2026-11-09). So the server holds it here
//! instead, in `held-messages.json` next to the config, so it outlasts a relaunch.
//!
//! Every board the engine publishes is looked at (serve.rs), and the board as it stands every few
//! seconds while anything is held (`start`). A message goes once the session it's
//! for no longer waits on its user to answer a prompt, whether they answered, denied the call or
//! closed the session, the same way it would have gone then (send.rs `send_here`, with the sender
//! it was sent with), led by a line saying when it was sent and that it was held. Several for one
//! session go in the order they were sent. One that finds the session waiting again is held on;
//! one that fails is tried again a little later, a few times. A message that can't go, or is still
//! held a day on, is dropped, and the session that sent it is told why, as Codealong's own message
//! (send.rs `Sender::Codealong`), held here too while that session waits on its user, however
//! many it has held. Every one dropped is a notice too, until a later one goes. A message the
//! server couldn't save isn't held: the sender is told nothing was sent.
//!
//! Only the server sends what's held, so only the server holds (`init`): the command run where
//! it can't reach one (an agent's sandbox) sends by itself, and is turned away as before.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::engine::{Escalation, Handle, Trouble};
use crate::model::Board;
use crate::send::{self, quoted, Sender, Sent, WaitsOnItsUser};

/// How long a message is held before it's given up on: the prompt likely waits on a user who's
/// away, and what an agent meant to say a day ago is likely stale.
const KEEP_MS: i64 = 24 * 60 * 60 * 1000;

/// How many messages one session may have held at once.
const MOST: usize = 20;

/// How many times a send is tried before it's given up on, and how long after a failed one it's
/// tried again: the first wait, doubled each time.
const TRIES: u32 = 4;
const RETRY_MS: i64 = 30_000;

/// Who a held message is from, as send.rs sends it (`Sender`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum By {
    /// An agent, through `codealong session send` (`Sender::Agent`).
    Agent,
    /// The session's own side conversation (`Sender::Side`).
    Side,
    /// Codealong, telling the session that sent a held message why it didn't go.
    Codealong,
}

/// A message held for a session.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub id: String,
    /// The session it's for.
    pub to: String,
    /// What that session was called when it was held, to name it in word that it didn't go.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub by: By,
    /// Who sent it: for `By::Agent`, the ORIGINAL sending session's key (never rewritten when the
    /// sender moves, so permission checks in `send::Message::new` cannot inherit a moved bypass
    /// copy's permissions); for `By::Side`, the side conversation's record id (`Side::id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Where drop/uncertain notices for a `By::Agent` sender should be delivered when the sender
    /// moved after sending (`None` falls back to `from`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_to: Option<String>,
    pub text: String,
    /// Into the turn the session is taking at once, as it was asked (`--now`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// One-way notice (`--fyi`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    /// When it was sent (ms).
    pub at: i64,
    /// Sends that failed in a row.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failures: u32,
    /// Not tried again before this (ms).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub next_at: i64,
    /// Delivery was started before the last save: if the server stops or fails to persist cleanup
    /// after sending, the next server sees this and drops it with a notice rather than sending it
    /// a second time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attempted: bool,
    /// Destination copy waiting for its permission mode to become known (`Escalation::Unknown`)
    /// before forwarding or dropping this untrusted `By::Agent` message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deferred_to: Option<String>,
}

fn is_zero<T: Default + PartialEq>(n: &T) -> bool {
    *n == T::default()
}

impl Held {
    /// The sender it goes as (always the original sending identity, never rewritten on move).
    pub(crate) fn sender(&self) -> Sender {
        match self.by {
            By::Agent if self.fyi => Sender::AgentFyi(self.from.clone()),
            By::Agent => Sender::Agent(self.from.clone()),
            By::Side => Sender::Side(self.from.clone()),
            By::Codealong => Sender::Codealong,
        }
    }

    /// Current address for drop/uncertain `By::Codealong` notices sent back to the sender.
    fn notify_target(&self) -> Option<&str> {
        self.notify_to.as_deref().or(self.from.as_deref())
    }

    /// The text it goes with at `now` (ms): a line saying when it was sent and that it was held,
    /// then the message. Codealong's word about a message goes as it is, held only because its
    /// session was being sent something already.
    fn text_at(&self, now: i64) -> String {
        if self.by == By::Codealong {
            return self.text.clone();
        }
        format!("Sent {}; Codealong held it while you waited on your user to answer a prompt.\n\n{}", crate::util::ago_words(self.at, now), self.text.trim())
    }
}

/// What holding a message came to.
#[derive(Debug, PartialEq)]
pub enum Holding {
    Held,
    /// The same message from the same sender is held for the session already.
    Already,
    /// The session has `MOST` held already.
    Full,
    /// The session moved to a bypass-permissions copy before this untrusted agent message could be
    /// held, so Codealong did not hold or forward it automatically.
    DroppedOnEscalation,
}

/// How sending a held message went — the single delivery-outcome classifier shared by the outbox
/// worker, "Use as answer", and side-question resolution.
#[derive(Debug, PartialEq)]
pub enum Went {
    Sent,
    /// The session waits on its user again: keep held without counting a failure.
    Waits,
    /// The session moved to `copy` before exact-recipient dispatch: reconcile under the outbox
    /// lock using the authoritative permission-escalation decision from handover.
    Moved {
        from: String,
        copy: String,
        escalation: Escalation,
    },
    Failed(String),
    /// Delivery may already have occurred (unconfirmed terminal write, post-write steer timeout,
    /// or failed `hosted.json` rollback): remove from `held-messages.json` with an
    /// uncertain-delivery notice carrying the warning and never retry.
    Uncertain(String),
}

/// How to finalize a claimed held-message entry (`finish_claim_as`).
#[derive(Debug, PartialEq)]
pub enum ClaimEnd {
    /// Confirmed delivered: remove from `held-messages.json`.
    Remove,
    /// Delivery is uncertain: remove from `held-messages.json` and record an uncertain-delivery
    /// notice so a restart or retry can never deliver it a second time.
    Uncertain(String),
    /// The recipient moved before delivery: reconcile under the outbox lock using the same
    /// permission-escalation rule as `Outbox::follow`.
    Moved {
        from: String,
        copy: String,
        escalation: Escalation,
    },
    /// Did not go (still waiting, stale question, or pre-delivery error): clear `attempted` and
    /// return the entry to the outbox (reconciling any move recorded while the claim was active).
    Release,
}

/// Single classifier mapping any outbound `send` result into `Went`, preserving `Sent::uncertain`,
/// `WaitsOnItsUser`, `SessionMoved` (carrying handover's authoritative escalation when known), and
/// `DeliveryUncertain` identically across all callers.
pub fn classify_send(result: Result<Sent>, escalates_fn: impl FnOnce(&str, &str) -> Escalation) -> Went {
    match result {
        Ok(s) if s.uncertain => Went::Uncertain(s.message),
        Ok(_) => Went::Sent,
        Err(e) if e.is::<WaitsOnItsUser>() => Went::Waits,
        Err(e) if e.is::<send::SessionMoved>() => {
            let m = e.downcast_ref::<send::SessionMoved>().expect("checked");
            let escalation = match m.escalates {
                Some(v) => Escalation::from_option(Some(v)),
                None => escalates_fn(&m.from, &m.to),
            };
            Went::Moved { from: m.from.clone(), copy: m.to.clone(), escalation }
        }
        Err(e) if e.is::<send::DeliveryUncertain>() => Went::Uncertain(format!("{e:#}")),
        Err(e) => Went::Failed(format!("{e:#}")),
    }
}

/// Outcome of discarding a held message (`Outbox::discard`).
#[derive(Debug, PartialEq)]
pub enum Discard {
    /// Removed from the outbox at its former index.
    Removed(Held),
    /// Currently in flight and could not be discarded (it may still go or return to the queue).
    Sending,
    /// No held message with that id was waiting for this session.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MoveEdge {
    from: String,
    to: String,
    escalation: Escalation,
    seq: u64,
}

/// The messages held for sessions, and which of them a send has now.
#[derive(Debug, Default)]
pub struct Outbox {
    held: Vec<Held>,
    sending: HashSet<String>,
    /// Why each message dropped since `take_dropped` was, for a notice.
    dropped: Vec<String>,
    /// Ordered move edges (`from -> to`) with monotonic sequence numbers so one-way moves,
    /// round-trips (`A -> B -> A`), and deferred unknown-permission moves reconcile accurately.
    edges: Vec<MoveEdge>,
    seq: u64,
}

fn combine_escalation(a: Escalation, b: Escalation) -> Escalation {
    match (a, b) {
        (Escalation::Escalates, _) | (_, Escalation::Escalates) => Escalation::Escalates,
        (Escalation::Unknown, _) | (_, Escalation::Unknown) => Escalation::Unknown,
        (Escalation::Safe, Escalation::Safe) => Escalation::Safe,
    }
}

impl Outbox {
    fn new(held: Vec<Held>) -> Outbox {
        Self::new_at(held, crate::util::now_ms())
    }

    /// Current move sequence number (monotonic per `follow`), used by `hold_since` to distinguish
    /// fresh sends after a round-trip (`A -> B -> A`) from mail that predates it.
    pub fn move_seq(&self) -> u64 {
        self.seq
    }

    /// Walks move edges recorded strictly after `since_seq` starting from `start`, returning
    /// `(final_target, combined_escalation)` if any move happened along the path.
    fn resolve_edges_since(&self, start: &str, since_seq: u64) -> Option<(String, Escalation)> {
        let mut cur = start;
        let mut moved = false;
        let mut esc = Escalation::Safe;
        for e in self.edges.iter().filter(|e| e.seq > since_seq) {
            if e.from == cur {
                cur = &e.to;
                moved = true;
                esc = combine_escalation(esc, e.escalation);
            }
        }
        moved.then(|| (cur.to_string(), esc))
    }

    /// Active move off `key` when `key` is NOT the active head of its latest chain (returns `None`
    /// after a round-trip `A -> B -> A` when `A` is active again).
    fn active_move(&self, key: &str) -> Option<(String, Escalation)> {
        let last = self.edges.iter().rev().find(|e| e.from == key || e.to == key)?;
        if last.to == key {
            return None;
        }
        self.resolve_edges_since(key, last.seq - 1)
    }

    /// Loads persisted held messages at `now` (ms): any entry marked `attempted` was mid-delivery
    /// when the previous server stopped or failed to save cleanup, so it is dropped with a notice
    /// rather than sent a second time.
    pub fn new_at(held: Vec<Held>, now: i64) -> Outbox {
        let (attempted, kept): (Vec<Held>, Vec<Held>) = held.into_iter().partition(|h| h.attempted);
        let mut out = Outbox { held: kept, ..Outbox::default() };
        for h in &attempted {
            out.dropped_uncertain(h, now);
        }
        out
    }

    /// Holds `h` for its session, reconciling against any active move off `h.to` (without
    /// rejecting fresh mail addressed to a session that returned to active head after a round trip).
    #[cfg(test)]
    pub fn hold(&mut self, h: Held) -> Holding {
        self.hold_inner(h, None)
    }

    /// Holds `h` for its session as of `since_seq` (captured before `send_here` ran), so mail that
    /// predates a round-trip (`A -> B (bypass) -> A`) is still fenced while fresh mail to active `A`
    /// is held normally.
    pub fn hold_since(&mut self, h: Held, since_seq: u64) -> Holding {
        self.hold_inner(h, Some(since_seq))
    }

    fn hold_inner(&mut self, mut h: Held, since_seq: Option<u64>) -> Holding {
        // Update only `notify_to` when a `By::Agent` sender moved — NEVER rewrite `h.from` so
        // delivery permissions stay tied to the original sending session.
        if h.by == By::Agent {
            if let Some(orig) = h.notify_target().map(str::to_string) {
                let sender_move = match since_seq {
                    Some(seq) => self.resolve_edges_since(&orig, seq),
                    None => self.active_move(&orig),
                };
                if let Some((copy, _)) = sender_move {
                    if copy != orig {
                        h.notify_to = Some(copy);
                    }
                }
            }
        }
        let recipient_move = match since_seq {
            Some(seq) => self.resolve_edges_since(&h.to, seq),
            None => self.active_move(&h.to),
        };
        if let Some((copy, esc)) = recipient_move {
            match esc {
                Escalation::Escalates if h.by == By::Agent => return Holding::DroppedOnEscalation,
                Escalation::Unknown if h.by == By::Agent => {
                    h.deferred_to = Some(copy);
                }
                _ => {
                    h.to = copy;
                    h.deferred_to = None;
                }
            }
        }
        let theirs = || self.held.iter().filter(|o| o.to == h.to && o.deferred_to == h.deferred_to);
        if theirs().any(|o| o.by == h.by && o.from == h.from && o.text.trim() == h.text.trim()) {
            return Holding::Already;
        }
        if theirs().count() >= MOST {
            return Holding::Full;
        }
        self.held.push(h);
        Holding::Held
    }

    /// Drops the messages held too long at `now` (ms), their senders owed word of it. Whether any
    /// were.
    pub fn expire(&mut self, now: i64) -> bool {
        let (stale, kept): (Vec<Held>, Vec<Held>) = std::mem::take(&mut self.held).into_iter().partition(|h| !self.sending.contains(&h.id) && now - h.at > KEEP_MS);
        self.held = kept;
        for h in &stale {
            self.dropped(h, "its user didn't answer the prompt it waits on within a day, so Codealong stopped holding it", now);
        }
        !stale.is_empty()
    }

    /// The messages to send now, as `board` shows the sessions at `now` (ms), in the order each
    /// session's were sent: for each session that doesn't wait on its user to answer a prompt,
    /// those held for it up to one still waiting to be tried again. One the board doesn't have is
    /// sent too, and the send says why it can't go. None while the board is still being read,
    /// which lists nothing yet.
    pub fn due(&mut self, board: &Board, now: i64) -> Vec<Held> {
        if board.loading {
            return Vec::new();
        }
        let mut blocked: HashSet<&str> = HashSet::new();
        let mut out = Vec::new();
        for h in &self.held {
            if h.deferred_to.is_some() || blocked.contains(h.to.as_str()) {
                continue;
            }
            let waits = board.session(&h.to).is_some_and(|(_, s)| send::waits_on_you(s));
            // One being sent, or waiting to be tried again, keeps the later ones back.
            if waits || self.sending.contains(&h.id) || now < h.next_at {
                blocked.insert(&h.to);
                continue;
            }
            out.push(h.clone());
        }
        self.sending.extend(out.iter().map(|h| h.id.clone()));
        out
    }

    /// How sending the held message `id` went, at `now` (ms): sent, it's held no longer; turned
    /// away because the session waits on its user again, it's held on as it was; failed, it's
    /// tried again later, or dropped after `TRIES`, its sender owed word of it.
    pub fn went(&mut self, id: &str, went: Went, now: i64) {
        self.sending.remove(id);
        let Some(i) = self.held.iter().position(|h| h.id == id) else { return };
        match went {
            Went::Sent => {
                self.held.remove(i);
            }
            Went::Waits => {
                self.held[i].attempted = false;
                self.reconcile_if_moved(i, now);
            }
            Went::Moved { from, copy, escalation } => {
                self.reconcile_moved(i, &from, copy, escalation, now);
            }
            Went::Failed(why) => {
                self.held[i].attempted = false;
                if self.reconcile_if_moved(i, now) {
                    return;
                }
                let h = &mut self.held[i];
                h.failures += 1;
                if h.failures < TRIES {
                    h.next_at = now + crate::automate::RetryBackoff::delay_ms(h.failures, RETRY_MS, None);
                } else {
                    let h = self.held.remove(i);
                    self.dropped(&h, &why, now);
                }
            }
            Went::Uncertain(why) => {
                let h = self.held.remove(i);
                self.dropped_uncertain_with(&h, Some(&why), now);
            }
        }
    }

    /// Notes that `h` was dropped, and why, for a notice (`take_dropped`), and owes the session
    /// that sent it word of it, as a message from Codealong held here too, however many it has
    /// held already: it goes once that session doesn't wait on its user. A message from no
    /// session, or Codealong's own word, tells nobody but the notice.
    fn dropped(&mut self, h: &Held, why: &str, now: i64) {
        let why = why.trim().trim_end_matches('.');
        let to = if h.title.trim().is_empty() { format!("the session {}", h.to) } else { quoted(&h.title) };
        let ago = crate::util::ago_words(h.at, now);
        eprintln!("Codealong dropped a message held for {} since {}: {why}", h.to, h.at);
        self.dropped.push(match h.by {
            By::Codealong => format!("Codealong couldn't tell {to} that a message it sent wasn't sent: {why}."),
            _ => format!("A message for {to}, held from {ago} while it waited on you, wasn't sent: {why}."),
        });
        let (By::Agent, Some(notify)) = (&h.by, h.notify_target()) else { return };
        let said = crate::util::clip(&h.text, 300);
        let text = format!("Your message to {to} ({}), sent {ago} while it waited on its user to answer a prompt, wasn't sent: {why}. It began: “{said}”", h.to);
        self.held.push(Held { id: next_id(now), to: notify.to_string(), title: String::new(), by: By::Codealong, from: None, notify_to: None, text, now: false, fyi: false, at: now, failures: 0, next_at: 0, attempted: false, deferred_to: None });
    }

    /// Like `dropped`, for a message already marked `attempted` when a previous server stopped or
    /// couldn't save, or whose delivery returned an uncertain confirmation: delivery may already
    /// have occurred, so both the notice and the sending agent preserve any specific warning and
    /// are told to check the recipient before resending.
    fn dropped_uncertain(&mut self, h: &Held, now: i64) {
        self.dropped_uncertain_with(h, None, now);
    }

    fn dropped_uncertain_with(&mut self, h: &Held, detail: Option<&str>, now: i64) {
        let to = if h.title.trim().is_empty() { format!("the session {}", h.to) } else { quoted(&h.title) };
        let ago = crate::util::ago_words(h.at, now);
        let detail = detail.map(str::trim).filter(|s| !s.is_empty());
        eprintln!("Codealong didn't resend an uncertain message held for {} since {}{}.", h.to, h.at, detail.map(|d| format!(": {d}")).unwrap_or_default());
        let notice = match detail {
            Some(d) => format!("Delivery of a held message for {to} (from {ago}) is uncertain: {d} Codealong didn't resend it. Check {to} before resending."),
            None => format!("A message for {to}, held from {ago}, was already being sent when the previous server stopped or couldn't save; Codealong didn't resend it. Check {to} before resending."),
        };
        self.dropped.push(notice);
        let (By::Agent, Some(notify)) = (&h.by, h.notify_target()) else { return };
        let said = crate::util::clip(&h.text, 300);
        let text = match detail {
            Some(d) => format!("Your message to {to} ({}), sent {ago}, had uncertain delivery ({d}), so Codealong didn't send it a second time. Check {to} before resending. It began: “{said}”", h.to),
            None => format!("Your message to {to} ({}), sent {ago}, was already being sent when Codealong stopped or couldn't save, so delivery is uncertain and Codealong didn't send it a second time. Check {to} before resending. It began: “{said}”", h.to),
        };
        self.held.push(Held { id: next_id(now), to: notify.to_string(), title: String::new(), by: By::Codealong, from: None, notify_to: None, text, now: false, fyi: false, at: now, failures: 0, next_at: 0, attempted: false, deferred_to: None });
    }

    /// What was dropped since it was last asked, a sentence each.
    pub fn take_dropped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }

    /// Moves unclaimed held messages for `from` over to `copy` when `from` moves to another
    /// account/harness, and redirects `notify_to` (never `from`, preserving original sender
    /// permissions) so drop notices reach `copy`. Active in-flight claims (`h.attempted == true`)
    /// are left untouched so the active claim settles its actual delivery outcome without false
    /// "wasn't sent" notices. When `escalation == Escalation::Unknown`, untrusted `By::Agent` mail
    /// is deferred (`deferred_to`) until the destination's permissions become known.
    pub fn follow(&mut self, from: &str, copy: &str, escalation: Escalation, now: i64) -> bool {
        if from.is_empty() || copy.is_empty() || from == copy {
            return false;
        }
        self.seq += 1;
        self.edges.push(MoveEdge { from: from.to_string(), to: copy.to_string(), escalation, seq: self.seq });
        let mut changed = false;
        let mut dropped = Vec::new();
        let mut kept = Vec::with_capacity(self.held.len());
        for mut h in std::mem::take(&mut self.held) {
            if h.by == By::Agent && h.notify_target() == Some(from) {
                h.notify_to = Some(copy.to_string());
                changed = true;
            }
            let targets_from = h.to == from || h.deferred_to.as_deref() == Some(from);
            if targets_from {
                // An active in-flight claim (`attempted: true`) owns settling its own delivery.
                if h.attempted {
                    kept.push(h);
                    continue;
                }
                changed = true;
                match escalation {
                    Escalation::Escalates if h.by == By::Agent => {
                        dropped.push(h);
                        continue;
                    }
                    Escalation::Unknown if h.by == By::Agent => {
                        h.deferred_to = Some(copy.to_string());
                    }
                    _ => {
                        h.to = copy.to_string();
                        h.deferred_to = None;
                        h.failures = 0;
                        h.next_at = 0;
                    }
                }
            }
            kept.push(h);
        }
        self.held = kept;
        for h in &dropped {
            self.dropped(h, "the session moved to a bypass-permissions copy after this message was held, so Codealong did not forward it automatically", now);
        }
        changed
    }

    /// Re-evaluates any unclaimed `By::Agent` entries whose forwarding was deferred while the
    /// destination's permissions were `Escalation::Unknown`, retargeting once `Safe` or dropping
    /// once `Escalates`. Returns whether any entries changed.
    pub fn resolve_deferred(&mut self, eval: impl Fn(&str, &str) -> Escalation, now: i64) -> bool {
        if !self.held.iter().any(|h| h.deferred_to.is_some()) {
            return false;
        }
        let mut changed = false;
        let mut dropped = Vec::new();
        let mut kept = Vec::with_capacity(self.held.len());
        for mut h in std::mem::take(&mut self.held) {
            if h.attempted {
                kept.push(h);
                continue;
            }
            let Some(copy) = h.deferred_to.clone() else {
                kept.push(h);
                continue;
            };
            match eval(&h.to, &copy) {
                Escalation::Unknown => kept.push(h),
                Escalation::Safe => {
                    for e in self.edges.iter_mut().filter(|e| e.from == h.to && e.to == copy && e.escalation == Escalation::Unknown) {
                        e.escalation = Escalation::Safe;
                    }
                    h.to = copy;
                    h.deferred_to = None;
                    h.failures = 0;
                    h.next_at = 0;
                    changed = true;
                    kept.push(h);
                }
                Escalation::Escalates => {
                    for e in self.edges.iter_mut().filter(|e| e.from == h.to && e.to == copy && e.escalation == Escalation::Unknown) {
                        e.escalation = Escalation::Escalates;
                    }
                    changed = true;
                    dropped.push(h);
                }
            }
        }
        self.held = kept;
        for h in &dropped {
            self.dropped(h, "the session moved to a bypass-permissions copy after this message was held, so Codealong did not forward it automatically", now);
        }
        changed
    }

    /// Fingerprint of the held messages waiting for `key` (excluding ones currently mid-send):
    /// changes whenever entries are added, discarded, reordered, or replaced at the same count.
    pub fn stamp_for(&self, key: &str) -> Option<String> {
        let mut count = 0u32;
        let mut hash: u64 = 0xcbf29ce484222325;
        for h in self.held.iter().filter(|h| h.to == key && !self.sending.contains(&h.id)) {
            count += 1;
            for b in h.id.as_bytes() {
                hash ^= u64::from(*b);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            hash ^= 0xff;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        (count > 0).then(|| format!("{count}:{hash:016x}"))
    }

    /// The held messages waiting for `key`, in the order they'll go, formatted for `Pending::held`.
    pub fn for_session(&self, board: &Board, key: &str) -> Vec<codealong_peer::api::HeldMessage> {
        self.held
            .iter()
            .filter(|h| h.to == key && !self.sending.contains(&h.id))
            .map(|h| {
                let (from, from_key, from_side) = match h.by {
                    By::Side => ("Side conversation".to_string(), None, h.from.clone()),
                    By::Codealong => ("Codealong".to_string(), None, None),
                    By::Agent => {
                        let name = h
                            .from
                            .as_deref()
                            .and_then(|k| board.session(k).map(|(_, s)| s.title.trim()))
                            .filter(|t| !t.is_empty())
                            .map(String::from)
                            .unwrap_or_else(|| "Another agent".to_string());
                        (name, h.from.clone(), None)
                    }
                };
                codealong_peer::api::HeldMessage {
                    id: h.id.clone(),
                    from,
                    from_key,
                    from_side,
                    text: h.text.clone(),
                    at: h.at,
                }
            })
            .collect()
    }

    /// Removes held message `id` for `key` if it isn't currently mid-send, returning its former
    /// index so a failed persistence write can restore it in its original delivery order.
    pub fn discard_at(&mut self, key: &str, id: &str) -> Result<(usize, Held), Discard> {
        let Some(i) = self.held.iter().position(|h| h.to == key && h.id == id) else {
            return Err(Discard::Missing);
        };
        if self.sending.contains(id) {
            return Err(Discard::Sending);
        }
        Ok((i, self.held.remove(i)))
    }

    /// Marks `id` as attempted just before delivering it.
    pub fn mark_attempted(&mut self, id: &str) -> bool {
        if let Some(h) = self.held.iter_mut().find(|h| h.id == id) {
            h.attempted = true;
            return true;
        }
        false
    }

    /// Claims held message `id` for `key` while it's being delivered as a question answer, marking
    /// it in `sending` and `attempted` so neither the background loop nor a post-crash restart can
    /// double-deliver it.
    pub fn claim(&mut self, key: &str, id: &str) -> Option<Held> {
        if self.sending.contains(id) {
            return None;
        }
        let h = self.held.iter_mut().find(|h| h.to == key && h.id == id)?;
        h.attempted = true;
        let out = h.clone();
        self.sending.insert(id.to_string());
        Some(out)
    }

    /// Applies the canonical move-reconciliation rule to `self.held[i]` (shared by `Outbox::went`
    /// and `Outbox::finish_claim_as`): uses the authoritative `escalation` from handover without
    /// falsely escalating a safe move, defers when `Unknown`, drops `By::Agent` when `Escalates`,
    /// or retargets safe moves and resets `attempted`/backoff.
    fn reconcile_moved(&mut self, i: usize, from: &str, copy: String, escalation: Escalation, now: i64) {
        let (target, escalation) = match self.active_move(from) {
            Some((known_copy, known_esc)) => {
                // Prefer handover's recorded decision when known; never let an uncertain/missing-end
                // board guess override an authoritative `Safe` decision.
                let resolved = match (known_esc, escalation) {
                    (Escalation::Unknown, other) | (other, Escalation::Unknown) => other,
                    (known, _) => known,
                };
                (known_copy, resolved)
            }
            None => (copy, escalation),
        };
        match escalation {
            Escalation::Escalates if self.held[i].by == By::Agent => {
                let h = self.held.remove(i);
                self.dropped(&h, "the session moved to a bypass-permissions copy after this message was held, so Codealong did not forward it automatically", now);
            }
            Escalation::Unknown if self.held[i].by == By::Agent => {
                let h = &mut self.held[i];
                h.deferred_to = Some(target);
                h.attempted = false;
            }
            _ => {
                let h = &mut self.held[i];
                h.to = target;
                h.deferred_to = None;
                h.attempted = false;
                h.failures = 0;
                h.next_at = 0;
            }
        }
    }

    /// Reconciles an entry whose recipient moved while an active claim was in flight (`follow`
    /// skipped it so the active claim could settle its actual outcome first). Returns `true` if
    /// the entry was moved, deferred, or dropped.
    fn reconcile_if_moved(&mut self, i: usize, now: i64) -> bool {
        let from = self.held[i].to.clone();
        if let Some((copy, escalation)) = self.active_move(&from) {
            self.reconcile_moved(i, &from, copy, escalation, now);
            return true;
        }
        false
    }

    /// Finishes a claimed delivery using one canonical rule (`ClaimEnd`): removes on `Remove`,
    /// removes with an uncertain-delivery notice on `Uncertain` (never making it retryable),
    /// reconciles moved recipients on `Moved`, or clears `attempted` on `Release` (settling any
    /// move recorded while the claim was active). Returns whether the visible held list changed.
    pub fn finish_claim_as(&mut self, id: &str, end: ClaimEnd, now: i64) -> bool {
        self.sending.remove(id);
        match end {
            ClaimEnd::Remove => {
                if let Some(i) = self.held.iter().position(|h| h.id == id) {
                    self.held.remove(i);
                    return true;
                }
                false
            }
            ClaimEnd::Uncertain(why) => {
                if let Some(i) = self.held.iter().position(|h| h.id == id) {
                    let h = self.held.remove(i);
                    self.dropped_uncertain_with(&h, Some(&why), now);
                    return true;
                }
                false
            }
            ClaimEnd::Moved { from, copy, escalation } => {
                if let Some(i) = self.held.iter().position(|h| h.id == id) {
                    self.reconcile_moved(i, &from, copy, escalation, now);
                    return true;
                }
                false
            }
            ClaimEnd::Release => {
                if let Some(i) = self.held.iter().position(|h| h.id == id) {
                    self.held[i].attempted = false;
                    return self.reconcile_if_moved(i, now);
                }
                false
            }
        }
    }

    /// Compatibility helper for `finish_claim_as` with boolean `remove`.
    pub fn finish_claim(&mut self, id: &str, remove: bool) -> bool {
        self.finish_claim_as(id, if remove { ClaimEnd::Remove } else { ClaimEnd::Release }, crate::util::now_ms())
    }

    /// What to tell the engine once a batch is done, `sent` saying whether any of it went: what
    /// was dropped since it last asked, as a notice, whatever else went, so a drop and a send
    /// in one batch still leave the notice up; with none dropped, a message that went clears one;
    /// else nothing.
    pub fn verdict(&mut self, sent: bool) -> Option<std::result::Result<(), String>> {
        let dropped = self.take_dropped();
        match (dropped.is_empty(), sent) {
            (false, _) => Some(Err(dropped.join(" "))),
            (true, true) => Some(Ok(())),
            (true, false) => None,
        }
    }
}

/// A new held message's id: when it was sent, and a count, so two sent in the same millisecond
/// differ.
fn next_id(at: i64) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{at}-{}", N.fetch_add(1, Ordering::Relaxed))
}

/// Set once the server holds and sends messages (`start`).
static RUNS: AtomicBool = AtomicBool::new(false);

/// How often the clock looks while anything is held.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

fn path() -> PathBuf {
    crate::config::support_dir().join("held-messages.json")
}

fn outbox() -> &'static Mutex<Outbox> {
    static OUTBOX: OnceLock<Mutex<Outbox>> = OnceLock::new();
    OUTBOX.get_or_init(|| Mutex::new(Outbox::new(crate::store::load_whole(&path(), "held messages"))))
}

/// Saves what's held, which a relaunch reads again (`start`). One that fails is a notice too
/// (store.rs `noted`).
fn save(out: &Outbox) -> Result<()> {
    let saved = crate::store::save_whole(&path(), &out.held);
    if let Err(e) = &saved {
        eprintln!("Couldn't save the held messages: {e:#}");
    }
    saved
}

/// Has this process hold messages for sessions that wait on their user, and send them (`send_due`)
/// as boards come and on a clock of its own: the server, which runs for as long as the sessions
/// do. The clock is for a board that sits still, which isn't published again (engine/publish.rs
/// `publish`), while a failed send waits to be tried again or a message to be dropped. What a
/// server before it held is read now, to go as the first boards allow.
pub fn start(engine: Handle) {
    let n = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        if !out.dropped.is_empty() {
            let _ = save(&out);
            report(&engine, &mut out, false);
        }
        out.held.len()
    };
    if n > 0 {
        eprintln!("Holding {n} message(s) for sessions that waited on their user, from before this server started.");
    }
    RUNS.store(true, Ordering::SeqCst);
    let started = std::thread::Builder::new().name("codealong-outbox".into()).spawn(move || loop {
        std::thread::sleep(LOOK_EVERY);
        match outbox().lock() {
            Ok(o) if o.held.is_empty() => continue,
            Ok(o) => {
                drop(o);
                if let Err(why) = send_due(&engine, &engine.board(), crate::util::now_ms()) {
                    engine.automation_fault("outbox", Some(why));
                }
            }
            Err(_) => engine.automation_fault("outbox", Some(POISONED_MSG.to_string())),
        }
    });
    if let Err(e) = started {
        eprintln!("codealong: messages held for sessions are sent only as the board changes: {e}");
    }
}

/// Lays the held-message fingerprint onto `s` so windows refresh `session_pending` whenever
/// held messages for `s` are added, removed, reordered, or replaced.
pub fn overlay(s: &mut crate::model::Session) {
    if !RUNS.load(Ordering::SeqCst) {
        return;
    }
    if let Ok(out) = outbox().lock() {
        s.held_stamp = out.stamp_for(&s.key);
    }
}

/// Held messages currently waiting for `key` in the outbox, for `Pending::held`.
pub fn held_for(board: &Board, key: &str) -> Vec<codealong_peer::api::HeldMessage> {
    if !RUNS.load(Ordering::SeqCst) {
        return Vec::new();
    }
    outbox().lock().map(|o| o.for_session(board, key)).unwrap_or_default()
}

/// Discards held message `id` for `key`, persists `held-messages.json`, and notifies the engine.
/// Restores the message at its original index if persistence fails so delivery order is preserved.
pub fn discard(engine: &Handle, key: &str, id: &str) -> Result<Discard> {
    if !RUNS.load(Ordering::SeqCst) {
        return Ok(Discard::Missing);
    }
    let result = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        match out.discard_at(key, id) {
            Ok((idx, removed)) => {
                if let Err(e) = save(&out) {
                    out.held.insert(idx, removed);
                    return Err(e);
                }
                Discard::Removed(removed)
            }
            Err(status) => status,
        }
    };
    if matches!(result, Discard::Removed(_)) {
        engine.hosted_changed();
    }
    Ok(result)
}

/// Claims held message `id` for `key` while delivering it as the answer to an open question,
/// persisting `attempted: true` before delivery so a restart after a failed post-delivery save
/// never sends it a second time.
pub fn claim(key: &str, id: &str) -> Result<Option<Held>> {
    if !RUNS.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = out.claim(key, id) else {
        return Ok(None);
    };
    if let Err(e) = save(&out) {
        out.finish_claim(id, false);
        return Err(e);
    }
    Ok(Some(h))
}

/// Completes a claimed held-message delivery using the single canonical `ClaimEnd` rule,
/// persisting the change and surfacing persistence or uncertain-delivery notices.
pub fn finish_claim_as(engine: &Handle, id: &str, end: ClaimEnd) -> std::result::Result<(), String> {
    if !RUNS.load(Ordering::SeqCst) {
        return Ok(());
    }
    let result = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        let res = finish_claim_as_with(&mut out, id, end, crate::util::now_ms(), save);
        if !out.dropped.is_empty() {
            report(engine, &mut out, false);
        }
        res
    };
    match result {
        Ok(changed) => {
            if changed {
                engine.hosted_changed();
            }
            Ok(())
        }
        Err((changed, why)) => {
            engine.went(Trouble::HeldMessages, Err(why.clone()));
            if changed {
                engine.hosted_changed();
            }
            Err(why)
        }
    }
}

fn finish_claim_as_with(out: &mut Outbox, id: &str, end: ClaimEnd, now: i64, save_fn: impl FnOnce(&Outbox) -> Result<()>) -> std::result::Result<bool, (bool, String)> {
    let action = match &end {
        ClaimEnd::Remove | ClaimEnd::Uncertain(_) => "delivering",
        ClaimEnd::Moved { .. } | ClaimEnd::Release => "requeueing",
    };
    let changed = out.finish_claim_as(id, end, now);
    match save_fn(out) {
        Ok(()) => Ok(changed),
        Err(e) => Err((changed, format!("Couldn't update held-messages.json after {action} a held message: {e:#}"))),
    }
}

/// Monotonic move sequence number mirrored from `Outbox::seq` so `send_or_hold_outcome` can
/// snapshot the active move generation before `send_here` without taking the outbox mutex.
static MOVE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Moves any held messages for `from` over to `copy` (`Outbox::follow`) and persists the change.
pub fn follow(from: &str, copy: &str, escalation: Escalation) {
    if !RUNS.load(Ordering::SeqCst) || from.is_empty() || copy.is_empty() || from == copy {
        return;
    }
    let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
    let changed = out.follow(from, copy, escalation, crate::util::now_ms());
    MOVE_SEQ.store(out.move_seq(), Ordering::SeqCst);
    if changed {
        let _ = save(&out);
    }
}

/// Tells the engine how a batch went (`Outbox::verdict`, `Trouble::HeldMessages`), once for the
/// batch: a notice set and cleared within one look would never reach a board.
fn report(engine: &Handle, out: &mut Outbox, sent: bool) {
    if let Some(verdict) = out.verdict(sent) {
        engine.went(Trouble::HeldMessages, verdict);
    }
}

/// Whether `send_or_hold_outcome` delivered the message immediately or held it in the outbox.
#[derive(Debug)]
pub enum SendOutcome {
    Sent(Sent),
    Held(Sent),
}

/// Sends `text` to the session `key` as send.rs `send_here` does, and where it waits on its user
/// to answer a prompt, holds a message from an agent or a side conversation to send once it
/// doesn't (`Outbox`), in a server that sends it then. The answer says it's held.
pub fn send_or_hold(engine: &Handle, key: &str, text: &str, sender: Sender, now: bool) -> Result<Sent> {
    match send_or_hold_outcome(engine, key, text, sender, now)? {
        SendOutcome::Sent(s) | SendOutcome::Held(s) => Ok(s),
    }
}

/// Like `send_or_hold`, preserving whether the message went immediately (`SendOutcome::Sent`) or
/// was held in the outbox (`SendOutcome::Held`).
pub fn send_or_hold_outcome(engine: &Handle, key: &str, text: &str, sender: Sender, now: bool) -> Result<SendOutcome> {
    let fyi = sender.is_fyi();
    let (by, from) = match &sender {
        Sender::Agent(from) | Sender::AgentFyi(from) => (Some(By::Agent), from.clone()),
        Sender::Side(from) => (Some(By::Side), from.clone()),
        _ => (None, None),
    };
    let since_seq = MOVE_SEQ.load(Ordering::SeqCst);
    let sent = send::send_here(engine, key, text, sender, now);
    let (Some(by), true, Err(e)) = (by, RUNS.load(Ordering::SeqCst), &sent) else {
        return sent.map(SendOutcome::Sent);
    };
    let Some(waits) = e.downcast_ref::<WaitsOnItsUser>() else {
        return sent.map(SendOutcome::Sent);
    };
    let title = waits.title.clone();
    let to = if waits.to.is_empty() { key.to_string() } else { waits.to.clone() };
    let at = crate::util::now_ms();
    let told = sender_told(&by, &from);
    let h = Held { id: next_id(at), to: to.clone(), title: title.clone(), by, from, notify_to: None, text: text.to_string(), now, fyi, at, failures: 0, next_at: 0, attempted: false, deferred_to: None };
    let holding = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        let holding = out.hold_since(h, since_seq);
        if holding == Holding::Held {
            // Kept only in memory, it would be gone after a relaunch with nobody told.
            if let Err(e) = save(&out) {
                out.held.pop();
                anyhow::bail!("{} is waiting on its user to answer a prompt, and Codealong couldn't keep your message to send later ({e:#}), so nothing was sent. Try again once they have.", quoted(&title));
            }
            eprintln!("Holding a message for {} until its user answers the prompt it waits on.", out.held.last().map(|m| m.to.as_str()).unwrap_or(&to));
        }
        holding
    };
    if holding == Holding::Held {
        engine.hosted_changed();
    }
    Ok(SendOutcome::Held(send::sent(held_words(&title, holding, told)?)))
}

/// Whether the sender is a session that Codealong can tell if a held message is dropped (`By::Agent`
/// with a session key; a side conversation's `from` is its record id, not a session to message).
fn sender_told(by: &By, from: &Option<String>) -> bool {
    *by == By::Agent && from.is_some()
}

/// What the sender is told of a message held, or not held, for the session `title`; `told` says
/// whether a session sent it, which is told if it's dropped.
fn held_words(title: &str, holding: Holding, told: bool) -> Result<String> {
    let title = quoted(title);
    Ok(match holding {
        Holding::Held => {
            let tell = if told { " If it can't be sent by then, this session is told why." } else { "" };
            format!("{title} is waiting on its user to answer a prompt, so Codealong holds your message and sends it once they have, for up to a day.{tell} Don't send it again.")
        }
        Holding::Already => format!("Codealong already holds that message for {title} until its user answers the prompt it waits on, so it wasn't held twice."),
        Holding::Full => anyhow::bail!("{title} is waiting on its user to answer a prompt, and Codealong already holds {MOST} messages for it, so nothing was sent. Try again once they have."),
        Holding::DroppedOnEscalation => anyhow::bail!("{title} moved to a bypass-permissions copy while it waited on its user, so Codealong did not hold or forward your message automatically."),
    })
}

const POISONED_MSG: &str = "The outbox automation stopped after an internal error (its state was left inconsistent). Quitting Codealong and its server starts it afresh.";

/// Sends what's held for sessions `board` shows no longer waiting on their user, at `now` (ms),
/// in the server (serve.rs, for each board the engine publishes, and `start`'s clock): one thread
/// for the batch, in the order they were sent, since two sends typing into one terminal at once
/// would interleave. Returns `Err` if the outbox mutex is poisoned so `automate::Supervisor` keeps
/// the outage visible instead of clearing it.
pub fn send_due(engine: &Handle, board: &Board, now: i64) -> Result<(), String> {
    if !RUNS.load(Ordering::SeqCst) {
        return Ok(());
    }
    send_due_on(outbox(), engine, board, now)
}

pub(crate) fn send_due_on(outbox_lock: &Mutex<Outbox>, engine: &Handle, board: &Board, now: i64) -> Result<(), String> {
    let due = {
        let mut out = outbox_lock.lock().map_err(|_| POISONED_MSG.to_string())?;
        if out.held.is_empty() {
            return Ok(());
        }
        if out.held.iter().any(|h| h.deferred_to.is_some()) {
            if let Ok(cfg) = crate::config::current() {
                let (_, archived) = engine.snapshot();
                if out.resolve_deferred(|from, copy| crate::engine::escalates_permissions(&cfg, board, &archived, from, copy), now) {
                    let _ = save(&out);
                    engine.hosted_changed();
                }
            }
        }
        if out.expire(now) {
            let _ = save(&out);
            engine.hosted_changed();
        }
        let due = out.due(board, now);
        // What expired is said now when nothing goes, else with how the batch went.
        if due.is_empty() {
            report(engine, &mut out, false);
        }
        due
    };
    if due.is_empty() {
        return Ok(());
    }
    let ids: Vec<String> = due.iter().map(|h| h.id.clone()).collect();
    let engine = engine.clone();
    crate::throttle::background(
        "codealong-outbox-send",
        move || send_now(&engine, due),
        move |went| {
            if went.is_none() {
                eprintln!("codealong: sending held messages stopped unexpectedly");
                if let Ok(mut out) = outbox().lock() {
                    for id in ids {
                        out.sending.remove(&id);
                    }
                }
            }
        },
    );
    Ok(())
}

/// Sends each held message as it would have gone, and notes how it went. Once one for a session
/// doesn't go, the ones after it are held on as they were, so none goes ahead of it.
fn send_now(engine: &Handle, due: Vec<Held>) {
    let sent_any = send_due_with(
        outbox(),
        due,
        crate::util::now_ms,
        save,
        |h, text| {
            // Bound strictly to `h.to` (`send_here_exact`): if a permission-escalating move drops
            // this entry after pre-send persistence, delivery to `h.to` refuses to forward onto the
            // moved copy; a safe move reconciles under the outbox lock and retries cleanly.
            // One that falls over counts as failed, so it isn't left as being sent for good.
            let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| send::send_here_exact(engine, &h.to, text, h.sender(), h.now)));
            match went {
                Ok(res) => classify_send(res, |from, copy| {
                    let (board, archived) = engine.snapshot();
                    crate::config::current().map_or(Escalation::Unknown, |cfg| crate::engine::escalates_permissions(&cfg, &board, &archived, from, copy))
                }),
                Err(_) => Went::Failed("sending it stopped partway".into()),
            }
        },
    );
    let changed = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        let had_dropped = !out.dropped.is_empty();
        report(engine, &mut out, sent_any);
        sent_any || had_dropped
    };
    if changed {
        engine.hosted_changed();
    }
}

/// Core batch sender for `send_now`: requires each entry to still be present in `store` (skipping
/// any dropped concurrently, e.g. by a permission-escalating move) and requires persisting
/// `attempted: true` to succeed before calling `deliver`.
fn send_due_with(
    store: &Mutex<Outbox>,
    due: Vec<Held>,
    now_fn: impl Fn() -> i64,
    save_fn: impl Fn(&Outbox) -> Result<()>,
    mut deliver: impl FnMut(&Held, &str) -> Went,
) -> bool {
    let mut stopped: HashSet<String> = HashSet::new();
    let mut sent_any = false;
    for h in due {
        if stopped.contains(&h.to) {
            store.lock().unwrap_or_else(|e| e.into_inner()).went(&h.id, Went::Waits, now_fn());
            continue;
        }
        let prepared = {
            let mut out = store.lock().unwrap_or_else(|e| e.into_inner());
            if !out.mark_attempted(&h.id) {
                out.sending.remove(&h.id);
                false
            } else if let Err(e) = save_fn(&out) {
                out.went(&h.id, Went::Waits, now_fn());
                out.dropped.push(format!("Couldn't save held-messages.json before sending a held message: {e:#}."));
                stopped.insert(h.to.clone());
                false
            } else {
                true
            }
        };
        if !prepared {
            continue;
        }
        let now = now_fn();
        let text = h.text_at(now);
        let went = deliver(&h, &text);
        match &went {
            Went::Sent => eprintln!("Sent {} the message held for it since {}.", h.to, h.at),
            Went::Failed(why) => eprintln!("Couldn't send {} the message held for it: {why}", h.to),
            Went::Uncertain(why) => eprintln!("Uncertain delivery for {}'s held message: {why}", h.to),
            Went::Waits | Went::Moved { .. } => {}
        }
        if went == Went::Sent {
            sent_any = true;
        } else {
            stopped.insert(h.to.clone());
        }
        let mut out = store.lock().unwrap_or_else(|e| e.into_inner());
        out.went(&h.id, went, now_fn());
        if let Err(e) = save_fn(&out) {
            out.dropped.push(format!("Couldn't update held-messages.json after handling a held message: {e:#}."));
        }
    }
    sent_any
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Session, Status};

    const NOW: i64 = 1_800_000_000_000;
    const TO: &str = "claude:claude:to";
    const FROM: &str = "claude:claude2:from";

    fn session(key: &str, status: Status) -> Session {
        Session { status, live: true, ..crate::fixtures::session(key) }
    }

    fn board(sessions: Vec<Session>) -> Board {
        Board { lanes: vec![crate::fixtures::lane("/r/app", sessions)], ..Board::default() }
    }

    fn held(text: &str, at: i64) -> Held {
        Held { id: format!("{text}@{at}"), to: TO.into(), title: "Fix the build".into(), by: By::Agent, from: Some(FROM.into()), notify_to: None, text: text.into(), now: false, fyi: false, at, failures: 0, next_at: 0, attempted: false, deferred_to: None }
    }

    fn ids(due: &[Held]) -> Vec<&str> {
        due.iter().map(|h| h.id.as_str()).collect()
    }

    #[test]
    fn a_message_is_held_while_its_session_waits_on_its_user_and_sent_in_order_once_it_doesnt() {
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("first", NOW)), Holding::Held);
        assert_eq!(out.hold(held("second", NOW + 1)), Holding::Held);
        let waiting = board(vec![session(TO, Status::Needs), session(FROM, Status::Working)]);
        assert!(out.due(&waiting, NOW + 60_000).is_empty());
        // One whose reply only asks something takes a message like any prompt.
        let asks = board(vec![Session { asks: true, ..session(TO, Status::Needs) }]);
        assert_eq!(ids(&out.due(&asks, NOW + 60_000)), ["first@1800000000000", "second@1800000000001"]);
        // Being sent, they aren't taken again.
        assert!(out.due(&asks, NOW + 61_000).is_empty());
        out.went("first@1800000000000", Went::Sent, NOW + 62_000);
        out.went("second@1800000000001", Went::Sent, NOW + 62_000);
        assert!(out.held.is_empty());
    }

    #[test]
    fn nothing_is_sent_while_the_board_is_still_being_read() {
        let mut out = Outbox::default();
        out.hold(held("hi", NOW));
        let loading = Board { loading: true, ..board(vec![]) };
        assert!(out.due(&loading, NOW + 1).is_empty());
        // Once read, a session the board doesn't have is sent to anyway, and the send says why.
        assert_eq!(out.due(&board(vec![]), NOW + 1).len(), 1);
    }

    #[test]
    fn the_same_message_is_held_once_and_a_session_holds_only_so_many() {
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("same", NOW)), Holding::Held);
        assert_eq!(out.hold(Held { text: " same ".into(), ..held("same", NOW + 5) }), Holding::Already);
        // Another sender's, or another session's, isn't the same.
        assert_eq!(out.hold(Held { from: Some("claude:claude:other".into()), ..held("same", NOW + 6) }), Holding::Held);
        assert_eq!(out.hold(Held { to: "claude:claude:else".into(), ..held("same", NOW + 7) }), Holding::Held);
        for i in 0..MOST - 2 {
            assert_eq!(out.hold(held(&format!("m{i}"), NOW + 10 + i as i64)), Holding::Held);
        }
        assert_eq!(out.hold(held("one too many", NOW + 100)), Holding::Full);
    }

    #[test]
    fn a_session_waiting_again_holds_it_on_and_a_failed_send_is_tried_again_then_dropped_and_told() {
        let mut out = Outbox::default();
        out.hold(held("first", NOW));
        out.hold(held("second", NOW + 1));
        let free = board(vec![session(TO, Status::Working), session(FROM, Status::Working)]);
        let due = out.due(&free, NOW + 10_000);
        assert_eq!(due.len(), 2);
        // It waited again by the time the first went: both are held as they were.
        out.went(&due[0].id, Went::Waits, NOW + 11_000);
        out.went(&due[1].id, Went::Waits, NOW + 11_000);
        assert_eq!(out.held.iter().map(|h| h.failures).collect::<Vec<_>>(), [0, 0]);
        // A failure holds back the ones after it until it's tried again.
        let due = out.due(&free, NOW + 12_000);
        out.went(&due[0].id, Went::Failed("the terminal didn't answer".into()), NOW + 13_000);
        out.went(&due[1].id, Went::Waits, NOW + 13_000);
        assert!(out.due(&free, NOW + 13_000 + RETRY_MS - 1).is_empty());
        let mut at = NOW + 13_000 + RETRY_MS;
        for tried in 2..=TRIES {
            let due = out.due(&free, at);
            assert_eq!(ids(&due), ["first@1800000000000", "second@1800000000001"], "try {tried}");
            // The batch holds back the one after a failure (`send_now`).
            out.went(&due[0].id, Went::Failed("the terminal didn't answer.".into()), at);
            out.went(&due[1].id, Went::Waits, at);
            at += RETRY_MS << (tried - 1);
        }
        // Dropped after its last try, a notice says so, its sender is owed word of it, and the
        // next goes.
        assert!(out.held.iter().all(|h| h.id != "first@1800000000000"));
        let dropped = out.take_dropped();
        assert_eq!(dropped.len(), 1);
        assert!(dropped[0].starts_with("A message for “Fix the build”, held from ") && dropped[0].ends_with(" while it waited on you, wasn't sent: the terminal didn't answer."), "{}", dropped[0]);
        assert!(out.take_dropped().is_empty(), "taken once");
        let due = out.due(&free, at);
        assert_eq!(due.iter().map(|h| (h.to.as_str(), &h.by)).collect::<Vec<_>>(), [(TO, &By::Agent), (FROM, &By::Codealong)]);
        let notice = &due[1].text;
        assert!(notice.starts_with("Your message to “Fix the build” (claude:claude:to), sent "), "{notice}");
        // It goes as it is, without the line a held agent's message gets.
        assert_eq!(&due[1].text_at(at), notice);
        assert!(notice.ends_with("while it waited on its user to answer a prompt, wasn't sent: the terminal didn't answer. It began: “first”"), "{notice}");
    }

    #[test]
    fn a_message_held_a_day_is_dropped_and_its_sender_told_unless_it_has_none() {
        let mut out = Outbox::default();
        out.hold(held("old news", NOW));
        out.hold(Held { id: "nobody".into(), from: None, ..held("from no session", NOW) });
        out.hold(Held { id: "side".into(), by: By::Side, from: None, ..held("from its side", NOW) });
        let waiting = board(vec![session(TO, Status::Needs), session(FROM, Status::Idle)]);
        assert!(!out.expire(NOW + KEEP_MS));
        assert!(out.due(&waiting, NOW + KEEP_MS).is_empty());
        // Dropped, and one notice in their place: what's held changed though its count didn't.
        assert!(out.expire(NOW + KEEP_MS + 1));
        let due = out.due(&waiting, NOW + KEEP_MS + 1);
        assert_eq!(due.len(), 1);
        assert_eq!((due[0].to.as_str(), &due[0].by), (FROM, &By::Codealong));
        assert!(due[0].text.contains("wasn't sent: its user didn't answer the prompt it waits on within a day, so Codealong stopped holding it. It began: “old news”"), "{}", due[0].text);
        // All three are in the notice, told to their senders or not.
        assert_eq!(out.take_dropped().len(), 3);
        // Codealong's own word that doesn't go tells nobody in turn, but the notice.
        for _ in 0..TRIES {
            out.went(&due[0].id, Went::Failed("gone".into()), NOW);
            out.held.iter_mut().for_each(|h| h.next_at = 0);
        }
        assert!(out.held.is_empty());
        assert_eq!(out.take_dropped(), ["Codealong couldn't tell the session claude:claude2:from that a message it sent wasn't sent: gone."]);
    }

    #[test]
    fn a_drop_and_a_send_in_one_batch_leave_the_notice_up() {
        let mut out = Outbox::default();
        out.hold(Held { failures: TRIES - 1, ..held("first", NOW) });
        out.hold(Held { to: "claude:claude:else".into(), ..held("second", NOW) });
        let free = board(vec![session(TO, Status::Idle), session("claude:claude:else", Status::Idle)]);
        let due = out.due(&free, NOW + 1);
        out.went(&due[0].id, Went::Failed("the terminal didn't answer".into()), NOW + 2);
        out.went(&due[1].id, Went::Sent, NOW + 3);
        assert!(matches!(out.verdict(true), Some(Err(said)) if said.contains("wasn't sent: the terminal didn't answer.")));
        // A later batch that only sends clears it; one where nothing happened says nothing.
        assert_eq!(out.verdict(true), Some(Ok(())));
        assert_eq!(out.verdict(false), None);
    }

    #[test]
    fn a_sender_holding_all_it_may_is_still_told_its_message_was_dropped() {
        let mut out = Outbox::default();
        out.hold(held("old news", NOW));
        // Its sender has all it may held for it, sent later.
        for i in 0..MOST {
            assert_eq!(out.hold(Held { to: FROM.into(), from: Some(TO.into()), ..held(&format!("m{i}"), NOW + KEEP_MS) }), Holding::Held);
        }
        assert_eq!(out.hold(Held { to: FROM.into(), ..held("one more", NOW + KEEP_MS) }), Holding::Full);
        assert!(out.expire(NOW + KEEP_MS + 1));
        // The word that it was dropped is held past the limit.
        assert_eq!(out.held.iter().filter(|h| h.to == FROM).count(), MOST + 1);
        assert!(out.held.iter().any(|h| h.to == FROM && h.by == By::Codealong && h.text.contains("“old news”")));
    }

    #[test]
    fn a_held_message_goes_as_it_was_sent_and_says_it_was_held() {
        let h = held("Ship it", NOW);
        assert_eq!(h.sender(), Sender::Agent(Some(FROM.into())));
        assert_eq!(Held { by: By::Side, from: Some("1790-1".into()), ..h.clone() }.sender(), Sender::Side(Some("1790-1".into())));
        assert_eq!(Held { by: By::Side, from: None, ..h.clone() }.sender(), Sender::Side(None));
        assert!(sender_told(&By::Agent, &Some("claude:c:a".into())));
        assert!(!sender_told(&By::Agent, &None));
        assert!(!sender_told(&By::Side, &Some("1790-1".into())));
        assert_eq!(h.text_at(NOW + 2 * 60 * 60 * 1000), "Sent 2 hours ago; Codealong held it while you waited on your user to answer a prompt.\n\nShip it");
    }

    #[test]
    fn the_sender_is_told_its_message_is_held() {
        let said = held_words("Fix the build", Holding::Held, true).unwrap();
        assert_eq!(said, "“Fix the build” is waiting on its user to answer a prompt, so Codealong holds your message and sends it once they have, for up to a day. If it can't be sent by then, this session is told why. Don't send it again.");
        assert!(!held_words("Fix the build", Holding::Held, false).unwrap().contains("this session is told"));
        assert!(held_words("Fix the build", Holding::Already, true).unwrap().contains("wasn't held twice"));
        assert!(held_words("Fix the build", Holding::Full, true).unwrap_err().to_string().contains("nothing was sent"));
    }

    #[test]
    fn what_is_held_reads_back_as_it_was_written() {
        let h = Held { now: true, failures: 2, next_at: NOW + 5, ..held("Ship it", NOW) };
        let back: Vec<Held> = serde_json::from_str(&serde_json::to_string(&vec![h.clone(), held("plain", NOW)]).unwrap()).unwrap();
        assert_eq!(back, vec![h, held("plain", NOW)]);
        assert_eq!(serde_json::to_value(held("plain", NOW)).unwrap(), serde_json::json!({ "id": "plain@1800000000000", "to": TO, "title": "Fix the build", "by": "agent", "from": FROM, "text": "plain", "at": NOW }));
    }

    #[test]
    fn follow_retargets_held_messages_and_drops_untrusted_agent_mail_on_permission_escalation() {
        let copy = "codex:codex:copy";
        let make_outbox = || {
            let mut out = Outbox::default();
            out.hold(Held { failures: 2, next_at: NOW + 999, ..held("agent msg", NOW) });
            out.hold(Held { id: "side-1".into(), by: By::Side, from: Some("s1".into()), ..held("side msg", NOW + 1) });
            out.hold(Held { id: "ca-1".into(), by: By::Codealong, from: None, ..held("ca msg", NOW + 2) });
            // A message sent BY `TO` to someone else also updates its `from` key.
            out.hold(Held { id: "sent-by".into(), to: FROM.into(), from: Some(TO.into()), ..held("reply", NOW + 3) });
            out
        };

        // Without permission escalation, all messages retarget cleanly and reset retry backoff.
        // Sender move (`sent-by`) redirects `notify_to` ONLY, keeping original `h.from` immutable.
        let mut same_perm = make_outbox();
        assert!(same_perm.follow(TO, copy, Escalation::Safe, NOW + 10));
        assert!(same_perm.take_dropped().is_empty());
        assert_eq!(same_perm.held.iter().filter(|h| h.to == copy).count(), 3);
        let retargeted = same_perm.held.iter().find(|h| h.text == "agent msg").unwrap();
        assert_eq!((retargeted.to.as_str(), retargeted.failures, retargeted.next_at), (copy, 0, 0));
        let sent_by = same_perm.held.iter().find(|h| h.id == "sent-by").unwrap();
        assert_eq!(sent_by.from.as_deref(), Some(TO), "original sending identity must stay immutable");
        assert_eq!(sent_by.sender(), Sender::Agent(Some(TO.into())));
        assert_eq!(sent_by.notify_to.as_deref(), Some(copy), "drop notices redirect to moved sender copy");

        // With permission escalation (non-bypass -> bypass), pre-move `By::Agent` messages are
        // dropped with a notice to the sender while `By::Side` and `By::Codealong` still transfer.
        let mut out = make_outbox();
        assert!(out.follow(TO, copy, Escalation::Escalates, NOW + 10));
        assert_eq!(out.take_dropped().len(), 1);
        assert!(out.held.iter().all(|h| !(h.to == copy && h.by == By::Agent)));
        assert_eq!(out.held.iter().filter(|h| h.to == copy).count(), 2);
        assert!(out.held.iter().any(|h| h.to == FROM && h.by == By::Codealong && h.text.contains("bypass-permissions")));
    }

    #[test]
    fn held_messages_list_discard_and_claim_prevent_double_delivery() {
        let mut out = Outbox::default();
        let helper = Session { title: "Release helper".into(), ..session(FROM, Status::Idle) };
        let b = board(vec![session(TO, Status::Needs), helper]);
        assert_eq!(out.hold(held("Use canary rollout first", NOW)), Holding::Held);
        assert_eq!(out.hold(Held { id: "side-1".into(), by: By::Side, from: Some("s-42".into()), ..held("Side note", NOW + 1) }), Holding::Held);
        assert_eq!(out.hold(Held { id: "ca-1".into(), by: By::Codealong, from: None, ..held("Notice", NOW + 2) }), Holding::Held);

        let initial_stamp = out.stamp_for(TO).unwrap();
        let listed = out.for_session(&b, TO);
        assert_eq!(listed.len(), 3);
        assert_eq!((listed[0].from.as_str(), listed[0].from_key.as_deref(), listed[0].from_side.as_deref()), ("Release helper", Some(FROM), None));
        assert_eq!((listed[1].from.as_str(), listed[1].from_key.as_deref(), listed[1].from_side.as_deref()), ("Side conversation", None, Some("s-42")));
        assert_eq!((listed[2].from.as_str(), listed[2].from_key.as_deref(), listed[2].from_side.as_deref()), ("Codealong", None, None));

        // Claiming marks it in `sending` and `attempted`, hiding it from `stamp_for`,
        // `for_session`, `due`, and distinguishing `Discard::Sending` from `Discard::Missing`.
        let first_id = listed[0].id.clone();
        let claimed = out.claim(TO, &first_id).unwrap();
        assert_eq!(claimed.text, "Use canary rollout first");
        assert!(claimed.attempted);
        assert_ne!(out.stamp_for(TO).as_deref(), Some(initial_stamp.as_str()));
        assert!(out.for_session(&b, TO).iter().all(|m| m.id != first_id));
        assert_eq!(out.discard_at(TO, &first_id), Err(Discard::Sending));
        let idle = board(vec![session(TO, Status::Idle)]);
        assert!(out.due(&idle, NOW + 60_000).is_empty(), "claimed message blocks later ones from racing ahead");

        // Releasing a failed or timed-out claim restores `attempted = false` so the original entry
        // survives and is subsequently delivered once when the session clears.
        assert!(!out.finish_claim(&first_id, false));
        assert_eq!(out.stamp_for(TO).as_deref(), Some(initial_stamp.as_str()));
        assert!(!out.held.iter().find(|h| h.id == first_id).unwrap().attempted);
        let due_after_release = out.due(&idle, NOW + 61_000);
        assert_eq!(due_after_release[0].id, first_id);
        for h in &due_after_release {
            out.went(&h.id, Went::Waits, NOW + 62_000);
        }

        // Claiming and finishing with `remove: true` removes it cleanly.
        assert!(out.claim(TO, &first_id).is_some());
        assert!(out.finish_claim(&first_id, true));
        assert_eq!(out.for_session(&b, TO).len(), 2);
        assert!(out.for_session(&b, TO).iter().all(|m| m.id != first_id));

        // Discarding distinguishes wrong session/missing from an active send.
        assert_eq!(out.discard_at("other", "side-1"), Err(Discard::Missing));
        assert_eq!(out.discard_at(TO, "missing"), Err(Discard::Missing));
        let Ok((_, removed)) = out.discard_at(TO, "side-1") else { panic!("expected Removed") };
        assert_eq!(removed.text, "Side note");
        assert_eq!(out.for_session(&b, TO).len(), 1);
    }

    #[test]
    fn stamp_changes_on_same_count_replacement_and_failed_discard_preserves_order() {
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("first", NOW)), Holding::Held);
        let stamp_a = out.stamp_for(TO).unwrap();
        assert!(out.discard_at(TO, "first@1800000000000").is_ok());
        assert_eq!(out.hold(held("second", NOW + 1)), Holding::Held);
        let stamp_b = out.stamp_for(TO).unwrap();
        assert_ne!(stamp_a, stamp_b, "same-count replacement must change held_stamp");

        // Restoring a failed discard at its original index keeps FIFO delivery order intact.
        assert_eq!(out.hold(held("third", NOW + 2)), Holding::Held);
        let (idx, removed) = out.discard_at(TO, "second@1800000000001").unwrap();
        assert_eq!(idx, 0);
        out.held.insert(idx, removed);
        assert_eq!(out.held.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), vec!["second", "third"]);
    }

    #[test]
    fn restart_drops_attempted_entries_instead_of_double_delivering_after_failed_save() {
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("already delivered", NOW)), Holding::Held);
        assert_eq!(out.hold(held("still queued", NOW + 1)), Holding::Held);
        assert!(out.claim(TO, "already delivered@1800000000000").is_some());

        // Simulate a crash or failed save after delivery: disk still has both entries, with the
        // first marked `attempted: true`.
        let persisted: Vec<Held> = serde_json::from_str(&serde_json::to_string(&out.held).unwrap()).unwrap();
        let mut recovered = Outbox::new_at(persisted, NOW + 10_000);
        let dropped = recovered.take_dropped();
        assert_eq!(dropped.len(), 1);
        assert!(dropped[0].contains("already being sent") && dropped[0].contains("Check"), "{dropped:?}");
        assert!(!dropped[0].contains("wasn't sent"), "uncertain recovery must not claim it wasn't sent: {dropped:?}");
        // Notice queued to the sending agent tells it delivery is uncertain and to check before resending.
        let notice = recovered.held.iter().find(|h| h.to == FROM && h.by == By::Codealong).expect("expected notice to sender");
        assert!(notice.text.contains("delivery is uncertain") && notice.text.contains("Check"), "{}", notice.text);
        assert!(!notice.text.contains("wasn't sent"), "{}", notice.text);
        // Only the unattempted queued entry remains deliverable for `TO`.
        let idle = board(vec![session(TO, Status::Idle), session(FROM, Status::Idle)]);
        let to_due: Vec<String> = recovered.due(&idle, NOW + 10_000).into_iter().filter(|h| h.to == TO).map(|h| h.text).collect();
        assert_eq!(to_due, vec!["still queued"]);
    }

    #[test]
    fn send_due_skips_dropped_entries_and_aborts_on_failed_pre_send_save() {
        let idle = board(vec![session(TO, Status::Idle)]);

        // Case 1: entry is dropped concurrently (e.g. by permission-escalating `follow`) before
        // `send_due_with` starts delivering it -> sender must never be called.
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("untrusted pre-move", NOW)), Holding::Held);
        let due = out.due(&idle, NOW + 1_000);
        assert_eq!(due.len(), 1);
        assert!(out.follow(TO, "claude:bypass:copy", Escalation::Escalates, NOW + 1_500));
        let store = Mutex::new(out);
        let mut called = 0usize;
        let sent_any = send_due_with(&store, due, || NOW + 2_000, |_| Ok(()), |_, _| {
            called += 1;
            Went::Sent
        });
        assert!(!sent_any);
        assert_eq!(called, 0, "dropped entry must never be sent");
        assert!(store.lock().unwrap().sending.is_empty());

        // Case 2: pre-send save of `attempted: true` fails -> sender must never be called,
        // `attempted` and `sending` roll back, and a notice is recorded.
        let mut out2 = Outbox::default();
        assert_eq!(out2.hold(held("needs durable attempt", NOW)), Holding::Held);
        let due2 = out2.due(&idle, NOW + 1_000);
        let store2 = Mutex::new(out2);
        let mut called2 = 0usize;
        let sent_any2 = send_due_with(
            &store2,
            due2,
            || NOW + 2_000,
            |_| anyhow::bail!("disk full"),
            |_, _| {
                called2 += 1;
                Went::Sent
            },
        );
        assert!(!sent_any2);
        assert_eq!(called2, 0, "failed pre-send save must block delivery");
        let guard2 = store2.lock().unwrap();
        assert!(guard2.sending.is_empty());
        assert!(!guard2.held[0].attempted, "attempted must roll back when pre-send save fails");
        assert!(guard2.dropped.iter().any(|d| d.contains("disk full")), "{:?}", guard2.dropped);
    }

    #[test]
    fn failed_release_save_returns_error_and_disk_reload_treats_it_as_uncertain() {
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("timed out claim", NOW)), Holding::Held);
        let claimed = out.claim(TO, "timed out claim@1800000000000").unwrap();
        // Disk snapshot taken when claim succeeded (`attempted: true`).
        let on_disk: Vec<Held> = serde_json::from_str(&serde_json::to_string(&out.held).unwrap()).unwrap();
        assert!(claimed.attempted && on_disk[0].attempted);

        // Releasing the claim fails to persist to disk.
        let err = finish_claim_as_with(&mut out, &claimed.id, ClaimEnd::Release, NOW, |_| anyhow::bail!("read-only fs")).unwrap_err();
        assert!(!err.0);
        assert!(err.1.contains("requeueing") && err.1.contains("read-only fs"), "{}", err.1);

        // A restart reading the stale disk snapshot sees `attempted: true` and drops it with an
        // uncertain-delivery notice instead of silently replaying.
        let mut reloaded = Outbox::new_at(on_disk, NOW + 5_000);
        assert!(reloaded.held.iter().all(|h| h.to != TO));
        let notices = reloaded.take_dropped();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("Check"), "{notices:?}");
    }

    #[test]
    fn move_after_pre_send_save_cannot_forward_dropped_agent_mail_and_uncertain_suppresses_retry() {
        let idle = board(vec![session(TO, Status::Idle), session("claude:bypass:copy", Status::Idle)]);
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("pre-move helper note", NOW)), Holding::Held);
        let due = out.due(&idle, NOW + 1_000);
        let store = Mutex::new(out);

        // Simulate a permission-escalating move arriving AFTER the pre-send save releases the lock
        // and BEFORE delivery executes: `origins` now records `TO -> copy`, and `follow` drops the
        // untrusted agent message. Exact-recipient dispatch refuses to forward past the move, and
        // `Outbox::went` sees the entry was already dropped (no retry, no delivery to `copy`).
        let origins = Mutex::new(crate::origins::Store::default());
        let saved_once = AtomicBool::new(false);
        let mut delivered_to_copy = false;
        let sent_any = send_due_with(
            &store,
            due,
            || NOW + 2_000,
            |_| {
                if !saved_once.swap(true, Ordering::SeqCst) {
                    origins.lock().unwrap().chains.push(crate::origins::MoveChain {
                        legs: vec![
                            crate::origins::MoveLeg { key: TO.into(), at: 1, seen_through: None, escalates: None },
                            crate::origins::MoveLeg { key: "claude:bypass:copy".into(), at: 2, seen_through: None, escalates: Some(true) },
                        ],
                    });
                }
                Ok(())
            },
            |h, _| {
                // Move + follow happened right before dispatch: active attempted claim stays for
                // the worker to settle; exact-recipient dispatch rejects the move and returns `Went::Moved`.
                assert!(!store.lock().unwrap().follow(TO, "claude:bypass:copy", Escalation::Escalates, NOW + 1_800));
                let guard = origins.lock().unwrap();
                match crate::send::ensure_not_moved_exact(&guard, &idle, &h.to) {
                    Err(e) if e.is::<crate::send::SessionMoved>() => classify_send(Err(e), |_, _| Escalation::Unknown),
                    _ => {
                        delivered_to_copy = true;
                        Went::Sent
                    }
                }
            },
        );
        assert!(!sent_any && !delivered_to_copy, "dropped message must never forward onto bypass copy");
        let guard = store.lock().unwrap();
        assert!(guard.sending.is_empty());
        assert!(guard.held.iter().all(|h| h.to != TO && h.to != "claude:bypass:copy"));
        assert!(guard.dropped.iter().any(|d| d.contains("bypass-permissions")), "{:?}", guard.dropped);
        drop(guard);

        // Active claim write-succeeded race: if an escalating move runs AFTER the write succeeded
        // and BEFORE the worker settles `Went::Sent`, `follow` leaves the in-flight claim alone so
        // `Went::Sent` removes it cleanly with NO false "wasn't sent" notice to the sender.
        let mut out_sent = Outbox::default();
        assert_eq!(out_sent.hold(held("already wrote to terminal", NOW)), Holding::Held);
        let due_sent = out_sent.due(&idle, NOW + 1_000);
        let store_sent = Mutex::new(out_sent);
        let sent_ok = send_due_with(&store_sent, due_sent, || NOW + 2_000, |_| Ok(()), |_, _| {
            // Write succeeded; escalating move lands before worker records `Went::Sent`.
            assert!(!store_sent.lock().unwrap().follow(TO, "claude:bypass:copy", Escalation::Escalates, NOW + 1_900));
            Went::Sent
        });
        assert!(sent_ok);
        let guard_sent = store_sent.lock().unwrap();
        assert!(guard_sent.held.is_empty(), "no false failure notice should be queued to sender");
        assert!(guard_sent.dropped.is_empty(), "delivered message must not produce drop notice: {:?}", guard_sent.dropped);
        drop(guard_sent);

        // Uncertain ownership handoff (`Went::Uncertain`) removes the entry from `held-messages.json`
        // with an uncertain-delivery notice preserving the warning, and never retries.
        let mut out2 = Outbox::default();
        assert_eq!(out2.hold(held("rollback-failed msg", NOW)), Holding::Held);
        let due2 = out2.due(&idle, NOW + 1_000);
        let store2 = Mutex::new(out2);
        let sent_any2 = send_due_with(&store2, due2, || NOW + 2_000, |_| Ok(()), |_, _| Went::Uncertain("rollback failed".into()));
        assert!(!sent_any2);
        let guard2 = store2.lock().unwrap();
        assert!(guard2.held.iter().all(|h| h.to != TO), "uncertain entry must not remain retryable in outbox");
        assert!(guard2.dropped.iter().any(|d| d.contains("rollback failed") && d.contains("Check")), "{:?}", guard2.dropped);
    }

    #[test]
    fn late_hold_and_moved_outcome_reconcile_recipient_with_escalation_boundary() {
        let safe_copy = "codex:codex:safe";
        let bypass_copy = "codex:bypass:copy";

        // Safe move completes before `hold` inserts: `hold` immediately retargets to `safe_copy`.
        let mut safe_out = Outbox::default();
        assert!(!safe_out.follow(TO, safe_copy, Escalation::Safe, NOW));
        assert_eq!(safe_out.hold(held("late after safe move", NOW + 1)), Holding::Held);
        assert_eq!(safe_out.held.len(), 1);
        assert_eq!(safe_out.held[0].to, safe_copy);

        // Escalating move completes before `hold` inserts: untrusted `By::Agent` is rejected,
        // while `By::Side` still retargets safely.
        let mut esc_out = Outbox::default();
        assert!(!esc_out.follow(TO, bypass_copy, Escalation::Escalates, NOW));
        assert_eq!(esc_out.hold(held("late agent mail", NOW + 1)), Holding::DroppedOnEscalation);
        assert!(esc_out.held.is_empty());
        assert_eq!(esc_out.hold(Held { id: "side-1".into(), by: By::Side, from: Some("s1".into()), ..held("late side note", NOW + 2) }), Holding::Held);
        assert_eq!(esc_out.held[0].to, bypass_copy);

        // Round-trip `A -> B (bypass) -> A`: fresh agent mail addressed to active `A` is held
        // cleanly, while stale mail captured before the round trip (`seq_before`) is rejected.
        let mut rt_out = Outbox::default();
        let seq_before = rt_out.move_seq();
        assert!(!rt_out.follow(TO, bypass_copy, Escalation::Escalates, NOW));
        assert!(!rt_out.follow(bypass_copy, TO, Escalation::Safe, NOW + 5));
        let seq_after = rt_out.move_seq();
        assert_eq!(rt_out.hold_since(held("pre-round-trip mail", NOW + 1), seq_before), Holding::DroppedOnEscalation);
        assert_eq!(rt_out.hold_since(held("fresh mail to active A", NOW + 10), seq_after), Holding::Held);
        assert_eq!(rt_out.hold(held("fresh direct hold to active A", NOW + 11)), Holding::Held);
        assert_eq!(rt_out.held.len(), 2);
        assert!(rt_out.held.iter().all(|h| h.to == TO));

        // Unknown-permission move defers `By::Agent` forwarding (neither sent nor dropped) until
        // permissions become known (`resolve_deferred`), while `By::Side` transfers immediately.
        let idle = board(vec![session(TO, Status::Idle), session(safe_copy, Status::Idle), session(bypass_copy, Status::Idle)]);
        let mut defer_out = Outbox::default();
        assert_eq!(defer_out.hold(held("deferred agent msg", NOW)), Holding::Held);
        assert_eq!(defer_out.hold(Held { id: "side-d".into(), by: By::Side, from: Some("s1".into()), ..held("side msg", NOW + 1) }), Holding::Held);
        assert!(defer_out.follow(TO, safe_copy, Escalation::Unknown, NOW + 10));
        let due_unknown = defer_out.due(&idle, NOW + 20);
        assert_eq!(ids(&due_unknown), ["side-d"], "deferred agent mail must not dispatch while destination permissions are unknown");
        defer_out.went("side-d", Went::Sent, NOW + 25);
        assert!(defer_out.resolve_deferred(|_, _| Escalation::Safe, NOW + 30));
        assert_eq!(defer_out.held[0].to, safe_copy);
        assert_eq!(defer_out.held[0].deferred_to, None);
        assert_eq!(defer_out.due(&idle, NOW + 40).len(), 1);

        // Sender move (`FROM -> FROM_BYPASS`) with unchanged recipient `TO`: delivery sender stays
        // `FROM` (never gains `FROM_BYPASS` permissions), while a drop notice routes to `FROM_BYPASS`.
        let from_bypass = "claude:bypass:from-copy";
        let mut sender_out = Outbox::default();
        assert_eq!(sender_out.hold(held("from non-bypass", NOW)), Holding::Held);
        assert!(sender_out.follow(FROM, from_bypass, Escalation::Escalates, NOW + 10));
        assert_eq!(sender_out.held[0].to, TO, "recipient is unchanged");
        assert_eq!(sender_out.held[0].sender(), Sender::Agent(Some(FROM.into())), "sender identity stays original FROM");
        assert_eq!(sender_out.held[0].notify_to.as_deref(), Some(from_bypass));
        assert!(sender_out.expire(NOW + KEEP_MS + 1));
        assert!(sender_out.held.iter().any(|h| h.to == from_bypass && h.by == By::Codealong), "drop notice reaches moved sender copy");

        // `Went::Moved` reconciles entries dispatched before `follow` ran: safe moves retarget and
        // reset `attempted` (never falsely overridden), while escalating moves drop `By::Agent`.
        let mut out_safe = Outbox::default();
        assert_eq!(out_safe.hold(held("pre-move safe", NOW)), Holding::Held);
        let due_safe = out_safe.due(&idle, NOW + 100);
        out_safe.went(&due_safe[0].id, Went::Moved { from: TO.into(), copy: safe_copy.into(), escalation: Escalation::Safe }, NOW + 200);
        assert_eq!(out_safe.held.len(), 1);
        assert_eq!(out_safe.held[0].to, safe_copy);
        assert!(!out_safe.held[0].attempted);
        assert_eq!(out_safe.due(&idle, NOW + 300).len(), 1);

        let mut out_esc = Outbox::default();
        assert_eq!(out_esc.hold(held("pre-move esc", NOW)), Holding::Held);
        let due_esc = out_esc.due(&idle, NOW + 100);
        out_esc.went(&due_esc[0].id, Went::Moved { from: TO.into(), copy: bypass_copy.into(), escalation: Escalation::Escalates }, NOW + 200);
        assert!(out_esc.held.iter().all(|h| h.to != TO && h.to != bypass_copy));
        assert!(out_esc.take_dropped().iter().any(|d| d.contains("bypass-permissions")));
    }

    #[test]
    fn classify_send_preserves_uncertain_sent_warning_without_retry() {
        let uncertain = crate::send::Sent {
            uncertain: true,
            ..crate::send::sent("Typed into terminal, unconfirmed whether it took.".into())
        };
        assert_eq!(
            classify_send(Ok(uncertain), |_, _| Escalation::Safe),
            Went::Uncertain("Typed into terminal, unconfirmed whether it took.".into()),
        );
        assert_eq!(classify_send(Ok(crate::send::sent("Sent.".into())), |_, _| Escalation::Safe), Went::Sent);
        assert_eq!(
            classify_send(Err(anyhow::Error::new(crate::send::DeliveryUncertain("host rollback failed".into()))), |_, _| Escalation::Safe),
            Went::Uncertain("host rollback failed".into()),
        );
        // Authoritative `escalates: Some(false)` from handover overrides fallback guess!
        assert_eq!(
            classify_send(
                Err(anyhow::Error::new(crate::send::SessionMoved {
                    from: TO.into(),
                    to: "codex:codex:copy".into(),
                    message: "moved".into(),
                    escalates: Some(false),
                })),
                |_, _| Escalation::Escalates,
            ),
            Went::Moved { from: TO.into(), copy: "codex:codex:copy".into(), escalation: Escalation::Safe },
        );
        // `escalates: None` falls back to evaluator.
        assert_eq!(
            classify_send(
                Err(anyhow::Error::new(crate::send::SessionMoved {
                    from: TO.into(),
                    to: "codex:codex:copy".into(),
                    message: "moved".into(),
                    escalates: None,
                })),
                |_, _| Escalation::Escalates,
            ),
            Went::Moved { from: TO.into(), copy: "codex:codex:copy".into(), escalation: Escalation::Escalates },
        );

        // `finish_claim_as` with `ClaimEnd::Uncertain` removes the entry and preserves the warning
        // in both the notice and the Codealong message to the sender.
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("claimed uncertain", NOW)), Holding::Held);
        let claimed = out.claim(TO, "claimed uncertain@1800000000000").unwrap();
        assert!(out.finish_claim_as(&claimed.id, ClaimEnd::Uncertain("Typed unconfirmed.".into()), NOW + 1_000));
        assert!(out.held.iter().all(|h| h.to != TO));
        let notices = out.take_dropped();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("Typed unconfirmed.") && notices[0].contains("Check"), "{notices:?}");
        let agent_notice = out.held.iter().find(|h| h.to == FROM && h.by == By::Codealong).expect("expected notice to sender");
        assert!(agent_notice.text.contains("Typed unconfirmed."), "{}", agent_notice.text);
    }
}
