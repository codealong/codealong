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

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::engine::{Escalation, Handle, Trouble};
use crate::model::Board;
use crate::origins::{MoveResolution, Store as Origins};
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
    /// Codealong itself: a message held while the target waited on its user
    /// (`send_or_hold_codealong`), or a bounce telling a sender why its held message wasn't sent
    /// (`bounce`).
    Codealong,
}

/// What a `By::Codealong` bounce queued by `dropped_with` / `dropped_uncertain_with` reports back
/// to the original sender, so a notice if the bounce itself drops describes it accurately instead
/// of claiming every `By::Codealong` message was an unsent-message bounce.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Bounce {
    Unsent,
    Uncertain,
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
    /// For `By::Codealong` bounces created when an earlier held message dropped or had uncertain
    /// delivery; `None` for ordinary Codealong messages held via `send_or_hold_codealong`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce: Option<Bounce>,
    /// Who sent it: for `By::Agent`, the ORIGINAL sending session's key (never rewritten when the
    /// sender moves, so permission checks in `send::Message::new` stay bound to the original
    /// sender while `origins` resolves the current reply/notice address); for `By::Side`, the side
    /// conversation's record id (`Side::id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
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
    /// Durable `origins::MoveLeg::id` of `to` when this message was held or last advanced (`0` =
    /// held before `to` entered any move chain), persisted so dispatch, release, pruning, and
    /// restart all agree on which move occurrence this message crossed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leg_id: Option<u64>,
    /// Legacy vector-index `leg` from earlier `held-messages.json` files: kept serialized while
    /// migration is deferred (e.g. `origins.json` unreadable at startup or ambiguous shifted index)
    /// and cleared once migrated to durable `leg_id`.
    #[serde(default, rename = "leg", skip_serializing_if = "Option::is_none")]
    pub(crate) legacy_leg: Option<usize>,
    /// Legacy `deferredTo` field from earlier `held-messages.json` files: kept serialized while
    /// migration is deferred and cleared once migrated to durable `leg_id`.
    #[serde(default, rename = "deferredTo", skip_serializing_if = "Option::is_none")]
    pub(crate) legacy_deferred_to: Option<String>,
}

fn is_zero<T: Default + PartialEq>(n: &T) -> bool {
    *n == T::default()
}

impl Held {
    /// True when this entry still carries legacy move anchors (`leg` / `deferredTo`) that have not
    /// been unambiguously resolved to a durable `leg_id` yet.
    fn is_legacy_unmigrated(&self) -> bool {
        self.leg_id.is_none() && (self.legacy_leg.is_some() || self.legacy_deferred_to.is_some())
    }
    /// The sender it goes as (always the original sending identity, never rewritten on move).
    pub(crate) fn sender(&self) -> Sender {
        match self.by {
            By::Agent if self.fyi => Sender::AgentFyi(self.from.clone()),
            By::Agent => Sender::Agent(self.from.clone()),
            By::Side => Sender::Side(self.from.clone()),
            By::Codealong => Sender::Codealong,
        }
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

/// Explicit delivery lifecycle phase of an entry in `Outbox`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeliveryPhase {
    /// Selected by `due()` for a worker batch, before `attempted: true` is persisted.
    QueuedForBatch,
    /// Actively claimed (`attempted: true` persisted by `mark_attempted` or `claim`), bound to the
    /// authoritative durable `origins::MoveLeg::id` captured at acquisition. Only the active claim
    /// may settle this entry; moves recorded meanwhile reconcile once the claim finishes without
    /// sending.
    Claimed { leg_id: u64 },
}

/// Result of preparing a batch-queued entry (`mark_attempted_with`) before delivery.
enum Prepared {
    /// Entry transitioned to `DeliveryPhase::Claimed` and is ready to deliver.
    Claimed(Held),
    /// Entry stayed or advanced to `recipient` without delivering in this batch (e.g. safe
    /// retarget or unresolved/provisional/stale move): keep later mail for `recipient` behind it.
    Deferred { recipient: String },
    /// Entry was dropped or already removed (does not block later mail).
    Gone,
}

/// Outcome of reconciling one held entry against `origins::Store`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reconcile {
    /// No move occurred; entry is at its current leg and eligible.
    Stayed,
    /// Advanced safely to a newer leg in `origins::Store`.
    Advanced,
    /// Crossed an unresolved (`Unknown`) leg for an untrusted `By::Agent` message; stay deferred
    /// at the original `(to, leg)` until every intervening leg resolves.
    Deferred,
    /// Crossed a permission-escalating leg for an untrusted `By::Agent` message; dropped with notice.
    Dropped,
}

/// The messages held for sessions, and the explicit delivery phase of any message currently in flight.
#[derive(Debug, Default)]
pub struct Outbox {
    held: Vec<Held>,
    phases: HashMap<String, DeliveryPhase>,
    /// Set when legacy `held-messages.json` entries (missing `leg_id` or carrying `leg`/`deferredTo`)
    /// were migrated on load so `start` persists the migrated shape.
    migrated: bool,
    /// True when legacy entries loaded while `origins.json` was unreadable still need migration on
    /// the next checked `origins` read (preserving `legacy_leg` and `legacy_deferred_to` meanwhile).
    needs_migration: bool,
    /// Why each message dropped since `take_dropped` was, for a notice.
    dropped: Vec<String>,
}

fn sender_notice_target(origins: &Origins, h: &Held) -> Option<String> {
    let (By::Agent, Some(from)) = (&h.by, &h.from) else { return None };
    let target = match origins.moves_from(from, None) {
        MoveResolution::Moved { target, .. } => target,
        _ => origins.legacy_moved_to_recorded(from, |_| true).unwrap_or_else(|| from.clone()),
    };
    Some(target)
}

impl Outbox {
    fn new(held: Vec<Held>) -> Outbox {
        Self::new_at(held, crate::util::now_ms())
    }

    /// Loads persisted held messages at `now` (ms): any entry marked `attempted` was mid-delivery
    /// when the previous server stopped or failed to save cleanup, so it is dropped with a notice
    /// rather than sent a second time. Defers legacy migration when `origins.json` cannot be read
    /// cleanly so legacy `deferredTo`/`leg` markers are preserved until a checked read succeeds.
    pub fn new_at(held: Vec<Held>, now: i64) -> Outbox {
        let origins = crate::origins::current_checked().ok();
        Self::new_at_checked(origins.as_deref(), held, now)
    }

    #[cfg(test)]
    pub fn new_at_with(origins: &Origins, held: Vec<Held>, now: i64) -> Outbox {
        Self::new_at_checked(Some(origins), held, now)
    }

    pub fn new_at_checked(origins: Option<&Origins>, held: Vec<Held>, now: i64) -> Outbox {
        let (attempted, kept): (Vec<Held>, Vec<Held>) = held.into_iter().partition(|h| h.attempted);
        let needs_migration = kept.iter().any(|h| h.leg_id.is_none() || h.legacy_leg.is_some() || h.legacy_deferred_to.is_some());
        let mut out = Outbox { held: kept, migrated: false, needs_migration, ..Outbox::default() };
        if let Some(o) = origins {
            if out.migrate_legacy_with(o) {
                out.migrated = true;
            }
        }
        let empty = Origins::default();
        for h in &attempted {
            out.dropped_uncertain_with(origins.unwrap_or(&empty), h, None, now);
        }
        out
    }

    /// Migrates any legacy `held-messages.json` entries (lacking durable `leg_id`, or carrying
    /// legacy `leg`/`deferredTo`) against a checked `origins` snapshot. Entries whose legacy
    /// vector index no longer matches `h.to` (e.g. after recovery prepended a leg) keep their
    /// legacy anchor and stay conservatively deferred rather than advancing to `current_leg_id`.
    /// Returns whether any entry changed.
    pub fn migrate_legacy_with(&mut self, origins: &Origins) -> bool {
        if !self.needs_migration {
            return false;
        }
        let mut changed = false;
        for h in &mut self.held {
            if h.leg_id.is_some() {
                if h.legacy_deferred_to.take().is_some() || h.legacy_leg.take().is_some() {
                    changed = true;
                }
                continue;
            }
            match (h.legacy_deferred_to.as_deref(), h.legacy_leg) {
                (Some(dest), _) => {
                    // Only resolve legacy `deferredTo` once `dest` is visible in `h.to`'s chain;
                    // if `origins` ends at `A -> B` without `B -> C` yet, keep `deferredTo`
                    // preserved and stay conservatively deferred instead of releasing to `B`.
                    if let Some(id) = origins.leg_id_before_target(&h.to, dest) {
                        h.leg_id = Some(id);
                        h.legacy_deferred_to = None;
                        h.legacy_leg = None;
                        changed = true;
                    }
                }
                (None, Some(idx)) => {
                    if let Some(id) = origins.leg_id_at_index(&h.to, idx) {
                        h.leg_id = Some(id);
                        h.legacy_leg = None;
                        changed = true;
                    }
                }
                (None, None) => {
                    // v0.41.0 legacy entries carry neither `leg` nor `deferredTo`: match the
                    // occurrence by held timestamp (`h.at`) so pre-round-trip mail never skips an
                    // intervening `A -> B -> A` move; ambiguous timestamps stay deferred.
                    if let Some(id) = origins.leg_id_at_time(&h.to, h.at) {
                        h.leg_id = Some(id);
                        changed = true;
                    }
                }
            }
        }
        self.needs_migration = self.held.iter().any(|h| h.leg_id.is_none() || h.legacy_leg.is_some() || h.legacy_deferred_to.is_some());
        changed
    }

    fn is_in_flight(&self, id: &str) -> bool {
        self.phases.contains_key(id)
    }

    fn is_claimed(&self, id: &str) -> bool {
        matches!(self.phases.get(id), Some(DeliveryPhase::Claimed { .. }))
    }

    /// Holds `h` for its session against an empty move history (test helper).
    #[cfg(test)]
    pub fn hold(&mut self, h: Held) -> Holding {
        self.hold_with(&Origins::default(), h)
    }

    /// Holds `h` for its session, reconciling `(h.to, h.leg)` against the single authoritative
    /// `origins` move history (retargeting safe moves, keeping `Unknown` moves deferred at their
    /// original `(to, leg)`, and rejecting escalating `By::Agent` moves).
    pub fn hold_with(&mut self, origins: &Origins, mut h: Held) -> Holding {
        self.migrate_legacy_with(origins);
        let check_leg = h.leg_id;
        match origins.moves_from(&h.to, check_leg) {
            MoveResolution::Stayed | MoveResolution::Provisional => {
                if h.leg_id.is_none() {
                    h.leg_id = origins.current_leg_id_checked(&h.to);
                }
            }
            MoveResolution::StaleSnapshot => {}
            MoveResolution::Moved { target, target_leg_id, escalates } => match Escalation::from_option(escalates) {
                Escalation::Escalates if h.by == By::Agent => return Holding::DroppedOnEscalation,
                Escalation::Unknown if h.by == By::Agent => {
                    // Keep original `(to, leg_id)` intact so EVERY intervening leg stays checked
                    // across subsequent moves and restarts until resolved.
                    if h.leg_id.is_none() {
                        h.leg_id = Some(0);
                    }
                }
                _ => {
                    if let Some(tl) = target_leg_id {
                        h.to = target;
                        h.leg_id = Some(tl);
                    } else if h.leg_id.is_none() {
                        h.leg_id = Some(0);
                    }
                }
            },
        }
        let theirs = || self.held.iter().filter(|o| o.to == h.to && o.leg_id.unwrap_or(0) == h.leg_id.unwrap_or(0));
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
    #[cfg(test)]
    pub fn expire(&mut self, now: i64) -> bool {
        self.expire_with(&Origins::default(), now)
    }

    pub fn expire_with(&mut self, origins: &Origins, now: i64) -> bool {
        let (stale, kept): (Vec<Held>, Vec<Held>) = std::mem::take(&mut self.held).into_iter().partition(|h| !self.is_in_flight(&h.id) && now - h.at > KEEP_MS);
        self.held = kept;
        for h in &stale {
            self.dropped_with(origins, h, "its user didn't answer the prompt it waits on within a day, so Codealong stopped holding it", now);
        }
        !stale.is_empty()
    }

    /// Reconciles one entry at index `i` against `origins` using `leg_override` (a claim's
    /// acquisition leg) or `self.held[i].leg`. Single canonical move rule shared by `reconcile_with`,
    /// `due_with`, `went_with`, and `finish_claim_as_with`.
    fn reconcile_entry(&mut self, origins: &Origins, i: usize, leg_override: Option<u64>, fallback: Option<(&str, &str, Escalation)>, now: i64) -> Reconcile {
        if leg_override.is_none() && (self.held[i].is_legacy_unmigrated() || (self.needs_migration && self.held[i].leg_id.is_none())) {
            return Reconcile::Deferred;
        }
        let effective_leg = leg_override.or(self.held[i].leg_id);
        let (resolution, requires_durable_leg) = match origins.moves_from(&self.held[i].to, effective_leg) {
            MoveResolution::Moved { target, target_leg_id, escalates } => {
                (Some((target, target_leg_id, Escalation::from_option(escalates))), true)
            }
            MoveResolution::Provisional | MoveResolution::StaleSnapshot => {
                // Provisional move not yet committed, or stale snapshot behind this entry's leg:
                // keep the entry untouched and block dispatch until history settles.
                if let Some(leg_id) = effective_leg {
                    self.held[i].leg_id = Some(leg_id);
                }
                return Reconcile::Deferred;
            }
            MoveResolution::Stayed => (fallback.map(|(_, copy, esc)| (copy.to_string(), None, esc)), false),
        };
        let Some((target, target_leg_id, esc)) = resolution else {
            return Reconcile::Stayed;
        };
        match esc {
            Escalation::Escalates if self.held[i].by == By::Agent => {
                let h = self.held.remove(i);
                self.dropped_with(origins, &h, "the session moved to a bypass-permissions copy after this message was held, so Codealong did not forward it automatically", now);
                Reconcile::Dropped
            }
            Escalation::Unknown if self.held[i].by == By::Agent => {
                // Keep `(h.to, h.leg_id)` untouched so every intervening leg stays fenced.
                if let Some(leg_id) = effective_leg {
                    self.held[i].leg_id = Some(leg_id);
                }
                Reconcile::Deferred
            }
            _ => {
                if requires_durable_leg && target_leg_id.is_none() {
                    if let Some(leg_id) = effective_leg {
                        self.held[i].leg_id = Some(leg_id);
                    }
                    return Reconcile::Deferred;
                }
                let h = &mut self.held[i];
                h.to = target;
                if let Some(tl) = target_leg_id {
                    h.leg_id = Some(tl);
                }
                h.failures = 0;
                h.next_at = 0;
                Reconcile::Advanced
            }
        }
    }

    /// Reconciles every non-claimed entry in `self.held` against `origins` (called on handover and
    /// before every `due` pass). Active `DeliveryPhase::Claimed` entries are left untouched so the
    /// active claim owns settling its actual delivery outcome.
    pub fn reconcile_with(&mut self, origins: &Origins, now: i64) -> bool {
        let mut changed = self.migrate_legacy_with(origins);
        let mut i = 0;
        while i < self.held.len() {
            if self.is_claimed(&self.held[i].id) {
                i += 1;
                continue;
            }
            match self.reconcile_entry(origins, i, None, None, now) {
                Reconcile::Dropped => {
                    changed = true;
                }
                Reconcile::Advanced => {
                    changed = true;
                    i += 1;
                }
                Reconcile::Stayed | Reconcile::Deferred => {
                    i += 1;
                }
            }
        }
        changed
    }

    /// Collects every unresolved committed hop currently blocking a held `By::Agent` entry.
    pub fn unresolved_hops(&self, origins: &Origins) -> Vec<crate::origins::UnresolvedHop> {
        let mut hops = Vec::new();
        for h in &self.held {
            if h.by != By::Agent || self.is_claimed(&h.id) {
                continue;
            }
            for hop in origins.unresolved_hops_from(&h.to, h.leg_id) {
                if !hops.contains(&hop) {
                    hops.push(hop);
                }
            }
        }
        hops
    }

    /// The messages to send now, as `board` shows the sessions at `now` (ms), against an empty
    /// move store (test helper).
    #[cfg(test)]
    pub fn due(&mut self, board: &Board, now: i64) -> Vec<Held> {
        self.due_with(&Origins::default(), board, now)
    }

    /// The messages to send now, reconciling moves first and skipping any entry whose intervening
    /// move legs are still `Escalation::Unknown`.
    pub fn due_with(&mut self, origins: &Origins, board: &Board, now: i64) -> Vec<Held> {
        if board.loading {
            return Vec::new();
        }
        let mut blocked: HashSet<&str> = HashSet::new();
        let mut out = Vec::new();
        for h in &self.held {
            if blocked.contains(h.to.as_str()) {
                continue;
            }
            // Skip any unmigrated entry or any entry that crossed an unresolved / provisional /
            // un-reconciled move leg.
            if h.is_legacy_unmigrated()
                || (self.needs_migration && h.leg_id.is_none())
                || !matches!(origins.moves_from(&h.to, h.leg_id), MoveResolution::Stayed)
            {
                blocked.insert(&h.to);
                continue;
            }
            let waits = board.session(&h.to).is_some_and(|(_, s)| send::waits_on_you(s));
            // One being sent, or waiting to be tried again, keeps the later ones back.
            if waits || self.is_in_flight(&h.id) || now < h.next_at {
                blocked.insert(&h.to);
                continue;
            }
            out.push(h.clone());
        }
        for h in &out {
            self.phases.insert(h.id.clone(), DeliveryPhase::QueuedForBatch);
        }
        out
    }

    /// How sending the held message `id` went, at `now` (ms), against an empty move store (test helper).
    #[cfg(test)]
    pub fn went(&mut self, id: &str, went: Went, now: i64) {
        self.went_with(&Origins::default(), id, went, now);
    }

    /// How sending the held message `id` went, reconciling non-delivered outcomes against `origins`
    /// using the leg position bound when the claim was acquired.
    pub fn went_with(&mut self, origins: &Origins, id: &str, went: Went, now: i64) {
        self.went_with_opt(Some(origins), id, went, now);
    }

    /// Like `went_with`, preserving the original `(to, leg)` untouched for every undelivered
    /// outcome when `origins` is `None` (failed settlement read of `origins.json`) so a fallback
    /// `Moved` verdict can never skip an unresolved intervening hop.
    pub fn went_with_opt(&mut self, origins: Option<&Origins>, id: &str, went: Went, now: i64) {
        let claim_leg = match self.phases.remove(id) {
            Some(DeliveryPhase::Claimed { leg_id }) => Some(leg_id),
            _ => None,
        };
        let Some(i) = self.held.iter().position(|h| h.id == id) else { return };
        match went {
            Went::Sent => {
                self.held.remove(i);
            }
            Went::Waits => {
                self.held[i].attempted = false;
                if let Some(origins) = origins {
                    self.reconcile_entry(origins, i, claim_leg, None, now);
                } else if let Some(leg_id) = claim_leg {
                    self.held[i].leg_id = Some(leg_id);
                }
            }
            Went::Moved { from, copy, escalation } => {
                self.held[i].attempted = false;
                if let Some(origins) = origins {
                    self.reconcile_entry(origins, i, claim_leg, Some((&from, &copy, escalation)), now);
                } else if let Some(leg_id) = claim_leg {
                    self.held[i].leg_id = Some(leg_id);
                }
            }
            Went::Failed(why) => {
                self.held[i].attempted = false;
                if let Some(origins) = origins {
                    if self.reconcile_entry(origins, i, claim_leg, None, now) != Reconcile::Stayed {
                        return;
                    }
                } else if let Some(leg_id) = claim_leg {
                    self.held[i].leg_id = Some(leg_id);
                }
                let h = &mut self.held[i];
                h.failures += 1;
                if h.failures < TRIES {
                    h.next_at = now + crate::automate::RetryBackoff::delay_ms(h.failures, RETRY_MS, None);
                } else {
                    let h = self.held.remove(i);
                    let empty = Origins::default();
                    self.dropped_with(origins.unwrap_or(&empty), &h, &why, now);
                }
            }
            Went::Uncertain(why) => {
                let h = self.held.remove(i);
                let empty = Origins::default();
                self.dropped_uncertain_with(origins.unwrap_or(&empty), &h, Some(&why), now);
            }
        }
    }

    /// Notes that `h` was dropped, and why, for a notice (`take_dropped`), and owes the session
    /// that sent it word of it, routing the `By::Codealong` notice to the sender's current copy in
    /// `origins` without ever rewriting `h.from`.
    fn dropped_with(&mut self, origins: &Origins, h: &Held, why: &str, now: i64) {
        let why = why.trim().trim_end_matches('.');
        let to = if h.title.trim().is_empty() { format!("the session {}", h.to) } else { quoted(&h.title) };
        let ago = crate::util::ago_words(h.at, now);
        eprintln!("Codealong dropped a message held for {} since {}: {why}", h.to, h.at);
        self.dropped.push(match (&h.by, h.bounce) {
            (By::Codealong, Some(Bounce::Unsent)) => format!("Codealong couldn't tell {to} that a message it sent wasn't sent: {why}."),
            (By::Codealong, Some(Bounce::Uncertain)) => format!("Codealong couldn't tell {to} that delivery of a message it sent was uncertain: {why}."),
            (By::Codealong, None) => format!("A message from Codealong for {to}, held from {ago} while it waited on you, wasn't sent: {why}."),
            _ => format!("A message for {to}, held from {ago} while it waited on you, wasn't sent: {why}."),
        });
        let Some(notify) = sender_notice_target(origins, h) else { return };
        let said = crate::util::clip(&h.text, 300);
        let text = format!("Your message to {to} ({}), sent {ago} while it waited on its user to answer a prompt, wasn't sent: {why}. It began: “{said}”", h.to);
        let leg_id = Some(origins.current_leg_id(&notify));
        self.held.push(Held { id: next_id(now), to: notify, title: String::new(), by: By::Codealong, bounce: Some(Bounce::Unsent), from: None, text, now: false, fyi: false, at: now, failures: 0, next_at: 0, attempted: false, leg_id, legacy_leg: None, legacy_deferred_to: None });
    }

    /// Like `dropped_with`, for a message already marked `attempted` when a previous server stopped
    /// or couldn't save, or whose delivery returned an uncertain confirmation.
    fn dropped_uncertain_with(&mut self, origins: &Origins, h: &Held, detail: Option<&str>, now: i64) {
        let to = if h.title.trim().is_empty() { format!("the session {}", h.to) } else { quoted(&h.title) };
        let ago = crate::util::ago_words(h.at, now);
        let detail = detail.map(str::trim).filter(|s| !s.is_empty());
        eprintln!("Codealong didn't resend an uncertain message held for {} since {}{}.", h.to, h.at, detail.map(|d| format!(": {d}")).unwrap_or_default());
        let notice = match detail {
            Some(d) => format!("Delivery of a held message for {to} (from {ago}) is uncertain: {d} Codealong didn't resend it. Check {to} before resending."),
            None => format!("A message for {to}, held from {ago}, was already being sent when the previous server stopped or couldn't save; Codealong didn't resend it. Check {to} before resending."),
        };
        self.dropped.push(notice);
        let Some(notify) = sender_notice_target(origins, h) else { return };
        let said = crate::util::clip(&h.text, 300);
        let text = match detail {
            Some(d) => format!("Your message to {to} ({}), sent {ago}, had uncertain delivery ({d}), so Codealong didn't send it a second time. Check {to} before resending. It began: “{said}”", h.to),
            None => format!("Your message to {to} ({}), sent {ago}, was already being sent when Codealong stopped or couldn't save, so delivery is uncertain and Codealong didn't send it a second time. Check {to} before resending. It began: “{said}”", h.to),
        };
        let leg_id = Some(origins.current_leg_id(&notify));
        self.held.push(Held { id: next_id(now), to: notify, title: String::new(), by: By::Codealong, bounce: Some(Bounce::Uncertain), from: None, text, now: false, fyi: false, at: now, failures: 0, next_at: 0, attempted: false, leg_id, legacy_leg: None, legacy_deferred_to: None });
    }

    /// What was dropped since it was last asked, a sentence each.
    pub fn take_dropped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }

    /// Fingerprint of the held messages waiting for `key` (excluding ones currently mid-send):
    /// changes whenever entries are added, discarded, reordered, or replaced at the same count.
    pub fn stamp_for(&self, key: &str) -> Option<String> {
        let mut count = 0u32;
        let mut hash: u64 = 0xcbf29ce484222325;
        for h in self.held.iter().filter(|h| h.to == key && !self.is_in_flight(&h.id)) {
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
            .filter(|h| h.to == key && !self.is_in_flight(&h.id))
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
        if self.is_in_flight(id) {
            return Err(Discard::Sending);
        }
        Ok((i, self.held.remove(i)))
    }

    /// Transitions a batch-queued entry to `DeliveryPhase::Claimed { leg_id }` just before
    /// delivering it, verifying against `origins` that no move occurred before claim acquisition
    /// and preserving the reconciled recipient when an undelivered entry advances or defers so
    /// later mail for that recipient stays ordered behind it.
    fn mark_attempted_with(&mut self, origins: &Origins, id: &str, now: i64) -> Prepared {
        self.migrate_legacy_with(origins);
        let Some(i) = self.held.iter().position(|h| h.id == id) else {
            return Prepared::Gone;
        };
        match self.reconcile_entry(origins, i, None, None, now) {
            Reconcile::Dropped => {
                self.phases.remove(id);
                return Prepared::Gone;
            }
            Reconcile::Advanced | Reconcile::Deferred => {
                self.phases.remove(id);
                return Prepared::Deferred { recipient: self.held[i].to.clone() };
            }
            Reconcile::Stayed => {}
        }
        let Some(leg_id) = self.held[i].leg_id.or_else(|| origins.current_leg_id_checked(&self.held[i].to)) else {
            self.phases.remove(id);
            return Prepared::Deferred { recipient: self.held[i].to.clone() };
        };
        self.held[i].leg_id = Some(leg_id);
        self.held[i].attempted = true;
        self.phases.insert(id.to_string(), DeliveryPhase::Claimed { leg_id });
        Prepared::Claimed(self.held[i].clone())
    }

    /// Claims held message `id` for `key` against an empty move store (test helper).
    #[cfg(test)]
    pub fn claim(&mut self, key: &str, id: &str) -> Option<Held> {
        self.claim_with(&Origins::default(), key, id, crate::util::now_ms())
    }

    /// Claims held message `id` for `key` while delivering it as a question answer, binding the
    /// active claim to its durable `origins::MoveLeg::id` and marking `attempted: true`.
    pub fn claim_with(&mut self, origins: &Origins, key: &str, id: &str, now: i64) -> Option<Held> {
        self.migrate_legacy_with(origins);
        if self.is_in_flight(id) {
            return None;
        }
        let i = self.held.iter().position(|h| h.to == key && h.id == id)?;
        if self.reconcile_entry(origins, i, None, None, now) != Reconcile::Stayed {
            return None;
        }
        let leg_id = self.held[i].leg_id.or_else(|| origins.current_leg_id_checked(&self.held[i].to))?;
        self.held[i].leg_id = Some(leg_id);
        self.held[i].attempted = true;
        let out = self.held[i].clone();
        self.phases.insert(id.to_string(), DeliveryPhase::Claimed { leg_id });
        Some(out)
    }

    /// Finishes a claimed delivery against an empty move store (test helper).
    #[cfg(test)]
    pub fn finish_claim_as(&mut self, id: &str, end: ClaimEnd, now: i64) -> bool {
        self.finish_claim_as_with_origins(&Origins::default(), id, end, now)
    }

    /// Finishes a claimed delivery using one canonical rule (`ClaimEnd`), reconciling non-delivered
    /// outcomes against `origins` from the claim's acquisition leg so an escalating round trip
    /// during the claim is never lost.
    pub fn finish_claim_as_with_origins(&mut self, origins: &Origins, id: &str, end: ClaimEnd, now: i64) -> bool {
        self.finish_claim_as_with_opt(Some(origins), id, end, now)
    }

    /// Like `finish_claim_as_with_origins`, preserving the original `(to, leg_id)` untouched for
    /// undelivered outcomes (`Moved`, `Release`) when `origins` is `None` (failed settlement read).
    pub fn finish_claim_as_with_opt(&mut self, origins: Option<&Origins>, id: &str, end: ClaimEnd, now: i64) -> bool {
        let claim_leg = match self.phases.remove(id) {
            Some(DeliveryPhase::Claimed { leg_id }) => Some(leg_id),
            _ => None,
        };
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
                    let empty = Origins::default();
                    self.dropped_uncertain_with(origins.unwrap_or(&empty), &h, Some(&why), now);
                    return true;
                }
                false
            }
            ClaimEnd::Moved { from, copy, escalation } => {
                if let Some(i) = self.held.iter().position(|h| h.id == id) {
                    self.held[i].attempted = false;
                    if let Some(origins) = origins {
                        return self.reconcile_entry(origins, i, claim_leg, Some((&from, &copy, escalation)), now) != Reconcile::Stayed;
                    }
                    if let Some(leg_id) = claim_leg {
                        self.held[i].leg_id = Some(leg_id);
                    }
                    return true;
                }
                false
            }
            ClaimEnd::Release => {
                if let Some(i) = self.held.iter().position(|h| h.id == id) {
                    self.held[i].attempted = false;
                    if let Some(origins) = origins {
                        return self.reconcile_entry(origins, i, claim_leg, None, now) != Reconcile::Stayed;
                    }
                    if let Some(leg_id) = claim_leg {
                        self.held[i].leg_id = Some(leg_id);
                    }
                    return true;
                }
                false
            }
        }
    }

    /// Compatibility helper for `finish_claim_as` with boolean `remove`.
    #[cfg(test)]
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
        if out.migrated || !out.dropped.is_empty() {
            out.migrated = false;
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
        if let Some(stamp) = out.stamp_for(&s.key) {
            s.held_stamp = Some(match &s.held_stamp {
                Some(existing) => format!("{existing}+{stamp}"),
                None => stamp,
            });
        }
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
    let origins = crate::origins::current_checked()?;
    let now = crate::util::now_ms();
    let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = out.claim_with(&origins, key, id, now) else {
        return Ok(None);
    };
    if let Err(e) = save(&out) {
        out.finish_claim_as_with_origins(&origins, id, ClaimEnd::Release, now);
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
    let origins = crate::origins::current_checked().ok();
    let result = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        let res = finish_claim_as_with(&mut out, origins.as_deref(), id, end, crate::util::now_ms(), save);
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

fn finish_claim_as_with(out: &mut Outbox, origins: Option<&Origins>, id: &str, end: ClaimEnd, now: i64, save_fn: impl FnOnce(&Outbox) -> Result<()>) -> std::result::Result<bool, (bool, String)> {
    let action = match &end {
        ClaimEnd::Remove | ClaimEnd::Uncertain(_) => "delivering",
        ClaimEnd::Moved { .. } | ClaimEnd::Release => "requeueing",
    };
    let changed = out.finish_claim_as_with_opt(origins, id, end, now);
    match save_fn(out) {
        Ok(()) => Ok(changed),
        Err(e) => Err((changed, format!("Couldn't update held-messages.json after {action} a held message: {e:#}"))),
    }
}

/// Reconciles unclaimed held messages against the single authoritative `origins::Store` after a
/// session handover, persisting any retargeted or dropped entries.
pub fn reconcile_moves() {
    if !RUNS.load(Ordering::SeqCst) {
        return;
    }
    let Ok(origins) = crate::origins::current_checked() else {
        return;
    };
    let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
    if out.reconcile_with(&origins, crate::util::now_ms()) {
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

/// Sends a `Sender::Codealong` notice (`send::tell`) and, when the target is live and waiting on
/// its user (`WaitsOnItsUser`), holds it in the outbox as `By::Codealong` so it is delivered once
/// the prompt clears.
pub(crate) fn send_or_hold_codealong(engine: &Handle, to: &str, text: &str) {
    // Nobody waits on a notice: one that couldn't go is dropped.
    let _ = send_or_hold_codealong_outcome(engine, to, text);
}

/// `send_or_hold_codealong`, saying whether it was sent or held, or why neither, for a message
/// whose sender is told which (letout.rs).
pub(crate) fn send_or_hold_codealong_outcome(engine: &Handle, to: &str, text: &str) -> Result<SendOutcome> {
    let before_origins = crate::origins::current_checked();
    let res = send::tell(engine, to, text);
    let waits = res.as_ref().err().and_then(|e| e.downcast_ref::<WaitsOnItsUser>()).map(|w| w.title.clone());
    let (Some(title), true) = (waits, RUNS.load(Ordering::SeqCst)) else { return res.map(SendOutcome::Sent) };
    let now_origins = crate::origins::current_checked()?;
    let held = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        hold_codealong_on_wait(&mut out, before_origins.ok().as_deref(), &now_origins, to, text, crate::util::now_ms(), &res, save)
    };
    if !held {
        return res.map(SendOutcome::Sent);
    }
    engine.hosted_changed();
    Ok(SendOutcome::Held(send::sent(format!("{} is waiting on its user to answer a prompt, so Codealong sends it once they have.", quoted(&title)))))
}

#[allow(clippy::too_many_arguments)]
fn hold_codealong_on_wait(
    out: &mut Outbox,
    before_origins: Option<&Origins>,
    now_origins: &Origins,
    to: &str,
    text: &str,
    at: i64,
    res: &Result<Sent>,
    save_fn: impl FnOnce(&Outbox) -> Result<()>,
) -> bool {
    let Err(e) = res else { return false };
    let Some(waits) = e.downcast_ref::<WaitsOnItsUser>() else { return false };
    let target = if waits.to.is_empty() { to.to_string() } else { waits.to.clone() };
    let leg_id = before_origins.and_then(|o| o.current_leg_id_checked(&target)).or_else(|| now_origins.current_leg_id_checked(&target));
    let h = Held { id: next_id(at), to: target, title: waits.title.clone(), by: By::Codealong, bounce: None, from: None, text: text.to_string(), now: false, fyi: false, at, failures: 0, next_at: 0, attempted: false, leg_id, legacy_leg: None, legacy_deferred_to: None };
    let holding = out.hold_with(now_origins, h);
    if holding == Holding::Held && save_fn(out).is_err() {
        out.held.pop();
        return false;
    }
    holding == Holding::Held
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
        Sender::Agent(_) | Sender::AgentFyi(_) | Sender::LinkedHelper { .. } => (Some(By::Agent), sender.agent_key().map(str::to_string)),
        Sender::Side(from) => (Some(By::Side), from.clone()),
        _ => (None, None),
    };
    let before_origins = crate::origins::current_checked();
    let sent = send::send_here(engine, key, text, sender, now);
    // An agent's message out of its boundary group waits for you to let it out (letout.rs).
    if let (Some(By::Agent), Some(from), true, Err(e)) = (&by, &from, crate::letout::runs(), &sent) {
        if let Some(out) = e.downcast_ref::<crate::letout::LeavesBoundary>() {
            return crate::letout::hold_send(engine, from, &out.to, &out.title, &out.group, text, fyi).map(SendOutcome::Held);
        }
    }
    if let (Some(By::Agent), true, Err(e)) = (&by, crate::wakeask::runs(), &sent) {
        if let Some(wake) = e.downcast_ref::<crate::wakeask::NeedsWakeApproval>() {
            let held = crate::wakeask::hold(engine, &wake.to, &wake.title, from, text, fyi, wake.escalates, wake.bot_slug.as_deref())?;
            return Ok(SendOutcome::Held(held));
        }
    }
    let (Some(by), true, Err(e)) = (by, RUNS.load(Ordering::SeqCst), &sent) else {
        return sent.map(SendOutcome::Sent);
    };
    let Some(waits) = e.downcast_ref::<WaitsOnItsUser>() else {
        return sent.map(SendOutcome::Sent);
    };
    let title = waits.title.clone();
    let to = if waits.to.is_empty() { key.to_string() } else { waits.to.clone() };
    let now_origins = crate::origins::current_checked().map_err(|e| {
        anyhow::anyhow!("{} is waiting on its user to answer a prompt, and Codealong couldn't verify session move history ({e:#}), so nothing was sent.", quoted(&title))
    })?;
    let leg_id = Some(initial_hold_leg_id(before_origins.as_ref().map(|o| o.as_ref()), &to, &title)?);
    let at = crate::util::now_ms();
    let told = sender_told(&by, &from);
    let h = Held { id: next_id(at), to: to.clone(), title: title.clone(), by, bounce: None, from, text: text.to_string(), now, fyi, at, failures: 0, next_at: 0, attempted: false, leg_id, legacy_leg: None, legacy_deferred_to: None };
    let holding = {
        let mut out = outbox().lock().unwrap_or_else(|e| e.into_inner());
        let holding = out.hold_with(&now_origins, h);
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

/// Establishes the starting durable `MoveLeg::id` for holding a message that hit `WaitsOnItsUser`:
/// requires the pre-send checked origins read so a round trip completed while `send_here` waited
/// can never be hidden by substituting the post-send leg.
fn initial_hold_leg_id(before_origins: std::result::Result<&Origins, &anyhow::Error>, to: &str, title: &str) -> Result<u64> {
    let before = before_origins.map_err(|e| {
        anyhow::anyhow!(
            "{} is waiting on its user to answer a prompt, and Codealong couldn't verify session move history before sending ({e:#}), so nothing was sent.",
            quoted(title)
        )
    })?;
    before.current_leg_id_checked(to).ok_or_else(|| {
        anyhow::anyhow!(
            "{} is waiting on its user to answer a prompt, and its latest session move hasn't persisted yet, so nothing was sent.",
            quoted(title)
        )
    })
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
    // Fast path: ordinary board updates with nothing held incur zero origins.json I/O.
    {
        let out = outbox_lock.lock().map_err(|_| POISONED_MSG.to_string())?;
        if out.held.is_empty() {
            return Ok(());
        }
    }
    if crate::origins::has_unpersisted() {
        let _ = crate::origins::flush_unpersisted_paced(std::time::Instant::now());
    }
    let mut origins = match crate::origins::current_checked() {
        Ok(o) => o,
        Err(e) => {
            // Keep held messages safely pending when `origins.json` cannot be read.
            let out = outbox_lock.lock().map_err(|_| POISONED_MSG.to_string())?;
            if !out.held.is_empty() {
                engine.went(Trouble::HeldMessages, Err(format!("Couldn't verify session moves before sending held messages: {e:#}.")));
            }
            return Ok(());
        }
    };
    let hops = {
        let mut out = outbox_lock.lock().map_err(|_| POISONED_MSG.to_string())?;
        if out.held.is_empty() {
            return Ok(());
        }
        if out.migrate_legacy_with(&origins) {
            let _ = save(&out);
        }
        out.unresolved_hops(&origins)
    };
    if !hops.is_empty() {
        if let Ok(cfg) = crate::config::current() {
            let (_, archived) = engine.snapshot();
            let mut resolved_any = false;
            for hop in hops {
                let source = match (hop.from_skips, hop.from_revisited) {
                    (Some(v), _) => crate::engine::SourceBypass::Known(v),
                    (None, true) => crate::engine::SourceBypass::RevisitUnknown,
                    (None, false) => crate::engine::SourceBypass::LookupBoard,
                };
                let (verdict, basis) = crate::engine::escalates_permissions_detailed(&cfg, board, &archived, &hop.from, source, &hop.to, hop.allow_archived_copy);
                match verdict {
                    Escalation::Safe => {
                        crate::origins::resolve_leg_escalation(&hop, false, basis == Some(crate::origins::SafeBasis::Destination));
                        resolved_any = true;
                    }
                    Escalation::Escalates => {
                        crate::origins::resolve_leg_escalation(&hop, true, false);
                        resolved_any = true;
                    }
                    Escalation::Unknown => {}
                }
            }
            if resolved_any {
                if let Ok(fresh) = crate::origins::current_checked() {
                    origins = fresh;
                }
            }
        }
    }
    let due = {
        let mut out = outbox_lock.lock().map_err(|_| POISONED_MSG.to_string())?;
        if out.held.is_empty() {
            return Ok(());
        }
        let mut changed = out.reconcile_with(&origins, now);
        changed |= out.expire_with(&origins, now);
        if changed {
            let _ = save(&out);
            engine.hosted_changed();
        }
        let due = out.due_with(&origins, board, now);
        // What expired or dropped is said now when nothing goes, else with how the batch went.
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
                        out.phases.remove(&id);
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
        crate::origins::current_checked,
        crate::util::now_ms,
        save,
        |h, text| {
            // Bound strictly to `(h.to, h.leg)` (`send_here_exact_from`): refuses to forward past
            // any recorded move or round trip after claim acquisition, and fails closed if
            // `origins.json` cannot be read.
            let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                send::send_here_exact_from(engine, &h.to, h.leg_id, text, h.sender(), h.now)
            }));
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

/// Core batch sender for `send_now`: verifies move ownership against `origins_fn` and persists
/// `attempted: true` + `DeliveryPhase::Claimed` before calling `deliver`.
fn send_due_with<O: std::borrow::Borrow<Origins>>(
    store: &Mutex<Outbox>,
    due: Vec<Held>,
    origins_fn: impl Fn() -> Result<O>,
    now_fn: impl Fn() -> i64,
    save_fn: impl Fn(&Outbox) -> Result<()>,
    mut deliver: impl FnMut(&Held, &str) -> Went,
) -> bool {
    let mut stopped: HashSet<String> = HashSet::new();
    let mut sent_any = false;
    for h in due {
        let prepared = {
            let mut out = store.lock().unwrap_or_else(|e| e.into_inner());
            let current_to = out.held.iter().find(|e| e.id == h.id).map(|e| e.to.clone());
            if stopped.contains(&h.to) || current_to.as_deref().is_some_and(|t| stopped.contains(t)) {
                if let Ok(o) = origins_fn() {
                    out.went_with(o.borrow(), &h.id, Went::Waits, now_fn());
                } else {
                    out.phases.remove(&h.id);
                }
                None
            } else {
                match origins_fn() {
                    Err(e) => {
                        out.phases.remove(&h.id);
                        out.dropped.push(format!("Couldn't verify session moves before sending a held message: {e:#}."));
                        stopped.insert(h.to.clone());
                        if let Some(cur) = current_to {
                            stopped.insert(cur);
                        }
                        None
                    }
                    Ok(origins) => match out.mark_attempted_with(origins.borrow(), &h.id, now_fn()) {
                        Prepared::Gone => {
                            out.phases.remove(&h.id);
                            let _ = save_fn(&out);
                            None
                        }
                        Prepared::Deferred { recipient } => {
                            out.phases.remove(&h.id);
                            // Keep later mail for BOTH the original and advanced recipient ordered
                            // behind this undelivered predecessor!
                            stopped.insert(h.to.clone());
                            stopped.insert(recipient);
                            let _ = save_fn(&out);
                            None
                        }
                        Prepared::Claimed(claimed) => {
                            if stopped.contains(&claimed.to) {
                                out.went_with(origins.borrow(), &h.id, Went::Waits, now_fn());
                                None
                            } else if let Err(e) = save_fn(&out) {
                                out.went_with(origins.borrow(), &h.id, Went::Waits, now_fn());
                                out.dropped.push(format!("Couldn't save held-messages.json before sending a held message: {e:#}."));
                                stopped.insert(h.to.clone());
                                stopped.insert(claimed.to.clone());
                                None
                            } else {
                                Some(claimed)
                            }
                        }
                    },
                }
            }
        };
        let Some(claimed) = prepared else {
            continue;
        };
        let now = now_fn();
        let text = claimed.text_at(now);
        let went = deliver(&claimed, &text);
        match &went {
            Went::Sent => eprintln!("Sent {} the message held for it since {}.", claimed.to, claimed.at),
            Went::Failed(why) => eprintln!("Couldn't send {} the message held for it: {why}", claimed.to),
            Went::Uncertain(why) => eprintln!("Uncertain delivery for {}'s held message: {why}", claimed.to),
            Went::Waits | Went::Moved { .. } => {}
        }
        if went == Went::Sent {
            sent_any = true;
        } else {
            stopped.insert(h.to.clone());
            stopped.insert(claimed.to.clone());
        }
        let settle_origins = origins_fn();
        let mut out = store.lock().unwrap_or_else(|e| e.into_inner());
        out.went_with_opt(settle_origins.as_ref().ok().map(std::borrow::Borrow::borrow), &claimed.id, went, now_fn());
        if let Err(e) = save_fn(&out) {
            out.dropped.push(format!("Couldn't update held-messages.json after handling a held message: {e:#}."));
        }
    }
    sent_any
}

/// What a dropped or uncertain outbox notice (`dropped_with`, `dropped_uncertain_with`) comes to
/// on its card in the conversation (glance.rs), linking to the target session.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    let rest = text.strip_prefix("Your message to ")?;
    let (head, after_sent) = rest.split_once("), sent ")?;
    let (to_raw, key) = head.rsplit_once(" (")?;
    if key.is_empty() || key.contains(char::is_whitespace) || !key.contains(':') {
        return None;
    }
    let title = to_raw
        .strip_prefix('“')
        .and_then(|s| s.strip_suffix('”'))
        .or_else(|| to_raw.strip_prefix("the session "))
        .unwrap_or(to_raw)
        .trim();
    let line = if let Some((_, why_rest)) = after_sent.split_once(", wasn't sent: ") {
        let why = why_rest.split_once(". It began: ").map_or(why_rest, |(w, _)| w).trim().trim_end_matches('.');
        if why.is_empty() { "message not sent".to_string() } else { format!("message not sent: {why}") }
    } else if after_sent.contains("had uncertain delivery") || after_sent.contains("so delivery is uncertain") {
        "delivery uncertain".to_string()
    } else {
        return None;
    };
    Some(crate::glance::Glance {
        about: crate::glance::About::Other,
        parts: vec![crate::glance::Part {
            session: Some(crate::glance::Named { key: key.to_string(), title: title.to_string() }),
            line: crate::glance::cut(&line),
            ..crate::glance::Part::default()
        }],
        ..crate::glance::Glance::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Session, Status};

    #[test]
    fn dropped_and_uncertain_notices_read_back_concisely_with_target_link() {
        let failed = "Your message to “Build” (claude:work:abc), sent 5m ago while it waited on its user to answer a prompt, wasn't sent: session gone. It began: “Check logs”";
        let g = glance(failed).unwrap();
        assert_eq!(g.about, crate::glance::About::Other);
        assert_eq!(g.parts[0].session, Some(crate::glance::Named { key: "claude:work:abc".into(), title: "Build".into() }));
        assert_eq!(g.parts[0].line, "message not sent: session gone");

        let uncertain = "Your message to “Build” (claude:work:abc), sent 2m ago, had uncertain delivery (pipe closed), so Codealong didn't send it a second time. Check “Build” before resending. It began: “Hello”";
        let gu = glance(uncertain).unwrap();
        assert_eq!(gu.parts[0].line, "delivery uncertain");
        assert_eq!(gu.parts[0].session.as_ref().map(|s| s.key.as_str()), Some("claude:work:abc"));

        let crashed = "Your message to the session codex:codex:s1 (codex:codex:s1), sent 1m ago, was already being sent when Codealong stopped or couldn't save, so delivery is uncertain and Codealong didn't send it a second time. Check the session codex:codex:s1 before resending. It began: “Hi”";
        let gc = glance(crashed).unwrap();
        assert_eq!(gc.parts[0].session, Some(crate::glance::Named { key: "codex:codex:s1".into(), title: "codex:codex:s1".into() }));
        assert_eq!(gc.parts[0].line, "delivery uncertain");

        assert_eq!(glance("Your message to “Build” (not-a-key), sent 1m ago, wasn't sent: oops."), None);
    }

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
        Held { id: format!("{text}@{at}"), to: TO.into(), title: "Fix the build".into(), by: By::Agent, bounce: None, from: Some(FROM.into()), text: text.into(), now: false, fyi: false, at, failures: 0, next_at: 0, attempted: false, leg_id: None, legacy_leg: None, legacy_deferred_to: None }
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
            // A message sent BY `TO` to someone else keeps original `from = TO` immutable while
            // drop notices route to `copy` through `origins`.
            out.hold(Held { id: "sent-by".into(), to: FROM.into(), from: Some(TO.into()), ..held("reply", NOW + 3) });
            out
        };

        // Without permission escalation, all messages retarget cleanly and reset retry backoff.
        let mut safe_origins = Origins::default();
        safe_origins.record_move_with(TO, copy, NOW + 10, None, Some(false));
        let mut same_perm = make_outbox();
        assert!(same_perm.reconcile_with(&safe_origins, NOW + 10));
        assert!(same_perm.take_dropped().is_empty());
        assert_eq!(same_perm.held.iter().filter(|h| h.to == copy).count(), 3);
        let retargeted = same_perm.held.iter().find(|h| h.text == "agent msg").unwrap();
        assert_eq!(
            (retargeted.to.as_str(), retargeted.leg_id, retargeted.failures, retargeted.next_at),
            (copy, Some(safe_origins.current_leg_id(copy)), 0, 0)
        );
        let sent_by = same_perm.held.iter().find(|h| h.id == "sent-by").unwrap();
        assert_eq!(sent_by.from.as_deref(), Some(TO), "original sending identity must stay immutable");
        assert_eq!(sent_by.sender(), Sender::Agent(Some(TO.into())));
        // Drop notice for `sent-by` resolves through `origins` to `copy`.
        assert!(same_perm.expire_with(&safe_origins, NOW + KEEP_MS + 100));
        assert!(same_perm.held.iter().any(|h| h.to == copy && h.by == By::Codealong && h.text.contains("reply")));

        // With permission escalation (non-bypass -> bypass), pre-move `By::Agent` messages are
        // dropped with a notice to the sender while `By::Side` and `By::Codealong` still transfer.
        let mut esc_origins = Origins::default();
        esc_origins.record_move_with(TO, copy, NOW + 10, None, Some(true));
        let mut out = make_outbox();
        assert!(out.reconcile_with(&esc_origins, NOW + 10));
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

        // Case 1: entry is dropped concurrently by escalating move before `send_due_with` starts
        // delivering it -> sender must never be called.
        let mut origins_esc = Origins::default();
        let mut out = Outbox::default();
        assert_eq!(out.hold_with(&origins_esc, held("untrusted pre-move", NOW)), Holding::Held);
        let due = out.due_with(&origins_esc, &idle, NOW + 1_000);
        assert_eq!(due.len(), 1);
        origins_esc.record_move_with(TO, "claude:bypass:copy", NOW + 1_500, None, Some(true));
        assert!(out.reconcile_with(&origins_esc, NOW + 1_500));
        let store = Mutex::new(out);
        let mut called = 0usize;
        let sent_any = send_due_with(&store, due, || Ok(origins_esc.clone()), || NOW + 2_000, |_| Ok(()), |_, _| {
            called += 1;
            Went::Sent
        });
        assert!(!sent_any);
        assert_eq!(called, 0, "dropped entry must never be sent");
        assert!(store.lock().unwrap().phases.is_empty());

        // Case 2: pre-send save of `attempted: true` fails -> sender must never be called,
        // `attempted` and `phases` roll back, and a notice is recorded.
        let mut out2 = Outbox::default();
        assert_eq!(out2.hold(held("needs durable attempt", NOW)), Holding::Held);
        let due2 = out2.due(&idle, NOW + 1_000);
        let store2 = Mutex::new(out2);
        let mut called2 = 0usize;
        let sent_any2 = send_due_with(
            &store2,
            due2,
            || Ok(Origins::default()),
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
        assert!(guard2.phases.is_empty());
        assert!(!guard2.held[0].attempted, "attempted must roll back when pre-send save fails");
        assert!(guard2.dropped.iter().any(|d| d.contains("disk full")), "{:?}", guard2.dropped);

        // Case 3: `origins_fn` fails (corrupt/unreadable `origins.json`) -> sender must never be
        // called and the entry stays safely pending without being dropped.
        let mut out3 = Outbox::default();
        assert_eq!(out3.hold(held("needs verified origins", NOW)), Holding::Held);
        let due3 = out3.due(&idle, NOW + 1_000);
        let store3 = Mutex::new(out3);
        let mut called3 = 0usize;
        let sent_any3 = send_due_with(
            &store3,
            due3,
            || Err::<Origins, _>(anyhow::anyhow!("corrupt origins.json")),
            || NOW + 2_000,
            |_| Ok(()),
            |_, _| {
                called3 += 1;
                Went::Sent
            },
        );
        assert!(!sent_any3 && called3 == 0, "unreadable origins.json must block exact delivery");
        let guard3 = store3.lock().unwrap();
        assert_eq!(guard3.held.len(), 1);
        assert!(!guard3.held[0].attempted);
        assert!(guard3.phases.is_empty());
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
        let err = finish_claim_as_with(&mut out, Some(&Origins::default()), &claimed.id, ClaimEnd::Release, NOW, |_| anyhow::bail!("read-only fs")).unwrap_err();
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
        let origins = Mutex::new(Origins::default());
        assert_eq!(out.hold_with(&origins.lock().unwrap(), held("pre-move helper note", NOW)), Holding::Held);
        let due = out.due_with(&origins.lock().unwrap(), &idle, NOW + 1_000);
        let store = Mutex::new(out);

        let saved_once = AtomicBool::new(false);
        let mut delivered_to_copy = false;
        let sent_any = send_due_with(
            &store,
            due,
            || Ok(origins.lock().unwrap().clone()),
            || NOW + 2_000,
            |_| {
                if !saved_once.swap(true, Ordering::SeqCst) {
                    origins.lock().unwrap().record_move_with(TO, "claude:bypass:copy", 2, None, Some(true));
                }
                Ok(())
            },
            |h, _| {
                // Active claimed entry stays for the worker to settle; exact-recipient dispatch
                // rejects the move and returns `Went::Moved`.
                let guard = origins.lock().unwrap();
                assert!(!store.lock().unwrap().reconcile_with(&guard, NOW + 1_800));
                match crate::send::ensure_not_moved_exact_from(&guard, &idle, &h.to, h.leg_id) {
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
        assert!(guard.phases.is_empty());
        assert!(guard.held.iter().all(|h| h.to != TO && h.to != "claude:bypass:copy"));
        assert!(guard.dropped.iter().any(|d| d.contains("bypass-permissions")), "{:?}", guard.dropped);
        drop(guard);

        // Active claim write-succeeded race: if an escalating move runs AFTER the write succeeded
        // and BEFORE the worker settles `Went::Sent`, `reconcile_with` leaves the active claim
        // alone so `Went::Sent` removes it cleanly with NO false "wasn't sent" notice.
        let origins_sent = Mutex::new(Origins::default());
        let mut out_sent = Outbox::default();
        assert_eq!(out_sent.hold_with(&origins_sent.lock().unwrap(), held("already wrote to terminal", NOW)), Holding::Held);
        let due_sent = out_sent.due_with(&origins_sent.lock().unwrap(), &idle, NOW + 1_000);
        let store_sent = Mutex::new(out_sent);
        let sent_ok = send_due_with(
            &store_sent,
            due_sent,
            || Ok(origins_sent.lock().unwrap().clone()),
            || NOW + 2_000,
            |_| Ok(()),
            |_, _| {
                origins_sent.lock().unwrap().record_move_with(TO, "claude:bypass:copy", 2, None, Some(true));
                assert!(!store_sent.lock().unwrap().reconcile_with(&origins_sent.lock().unwrap(), NOW + 1_900));
                Went::Sent
            },
        );
        assert!(sent_ok);
        let guard_sent = store_sent.lock().unwrap();
        assert!(guard_sent.held.is_empty(), "no false failure notice should be queued to sender");
        assert!(guard_sent.dropped.is_empty(), "delivered message must not produce drop notice: {:?}", guard_sent.dropped);
        drop(guard_sent);

        // Active claim across an escalating round trip (`A -> B (bypass) -> A (safe)`): claim on A
        // at leg 0, record both moves while claimed, then release -> MUST drop on release, NOT
        // become eligible on A again!
        let mut rt_origins = Origins::default();
        let mut out_rt = Outbox::default();
        assert_eq!(out_rt.hold_with(&rt_origins, held("claimed before round trip", NOW)), Holding::Held);
        let claimed = out_rt.claim_with(&rt_origins, TO, "claimed before round trip@1800000000000", NOW + 100).unwrap();
        assert_eq!(claimed.leg_id, Some(0));
        rt_origins.record_move_with(TO, "claude:bypass:copy", NOW + 200, None, Some(true));
        rt_origins.record_move_with("claude:bypass:copy", TO, NOW + 300, None, Some(false));
        // Active claim is left untouched by reconcile while in flight.
        assert!(!out_rt.reconcile_with(&rt_origins, NOW + 350));
        // Releasing the claim checks EVERY intervening leg since leg 0 and drops the agent mail!
        assert!(out_rt.finish_claim_as_with_origins(&rt_origins, &claimed.id, ClaimEnd::Release, NOW + 400));
        assert!(out_rt.held.iter().all(|h| h.to != TO), "pre-round-trip mail must NOT become eligible on A after release");
        assert!(out_rt.take_dropped().iter().any(|d| d.contains("bypass-permissions")));

        // Uncertain ownership handoff (`Went::Uncertain`) removes the entry from `held-messages.json`
        // with an uncertain-delivery notice preserving the warning, and never retries.
        let mut out2 = Outbox::default();
        assert_eq!(out2.hold(held("rollback-failed msg", NOW)), Holding::Held);
        let due2 = out2.due(&idle, NOW + 1_000);
        let store2 = Mutex::new(out2);
        let sent_any2 = send_due_with(&store2, due2, || Ok(Origins::default()), || NOW + 2_000, |_| Ok(()), |_, _| Went::Uncertain("rollback failed".into()));
        assert!(!sent_any2);
        let guard2 = store2.lock().unwrap();
        assert!(guard2.held.iter().all(|h| h.to != TO), "uncertain entry must not remain retryable in outbox");
        assert!(guard2.dropped.iter().any(|d| d.contains("rollback failed") && d.contains("Check")), "{:?}", guard2.dropped);
    }

    #[test]
    fn late_hold_and_moved_outcome_reconcile_recipient_with_escalation_boundary() {
        let safe_copy = "codex:codex:safe";
        let bypass_copy = "codex:bypass:copy";
        let third_copy = "codex:bypass:third";

        // Safe move completes before `hold_with` inserts: immediately retargets to `safe_copy`.
        let mut safe_origins = Origins::default();
        safe_origins.record_move_with(TO, safe_copy, NOW, None, Some(false));
        let safe_leg_id = safe_origins.current_leg_id(safe_copy);
        let mut safe_out = Outbox::default();
        assert_eq!(safe_out.hold_with(&safe_origins, Held { leg_id: Some(0), ..held("late after safe move", NOW + 1) }), Holding::Held);
        assert_eq!(safe_out.held.len(), 1);
        assert_eq!((safe_out.held[0].to.as_str(), safe_out.held[0].leg_id), (safe_copy, Some(safe_leg_id)));

        // Escalating move completes before `hold_with` inserts: untrusted `By::Agent` is rejected,
        // while `By::Side` still retargets safely.
        let mut esc_origins = Origins::default();
        esc_origins.record_move_with(TO, bypass_copy, NOW, None, Some(true));
        let mut esc_out = Outbox::default();
        assert_eq!(esc_out.hold_with(&esc_origins, Held { leg_id: Some(0), ..held("late agent mail", NOW + 1) }), Holding::DroppedOnEscalation);
        assert!(esc_out.held.is_empty());
        assert_eq!(
            esc_out.hold_with(&esc_origins, Held { id: "side-1".into(), by: By::Side, from: Some("s1".into()), leg_id: Some(0), ..held("late side note", NOW + 2) }),
            Holding::Held
        );
        assert_eq!(esc_out.held[0].to, bypass_copy);

        // Round-trip `A -> B (bypass) -> A`: fresh agent mail addressed to active `A` is held
        // cleanly, while stale mail captured before the round trip (`leg_before`) is rejected.
        let mut rt_origins = Origins::default();
        let leg_before = rt_origins.current_leg_id(TO);
        rt_origins.record_move_with(TO, bypass_copy, NOW, None, Some(true));
        rt_origins.record_move_with(bypass_copy, TO, NOW + 5, None, Some(false));
        let leg_after = rt_origins.current_leg_id(TO);
        assert_eq!(leg_before, 0);
        assert!(leg_after > 0);
        let mut rt_out = Outbox::default();
        assert_eq!(rt_out.hold_with(&rt_origins, Held { leg_id: Some(leg_before), ..held("pre-round-trip mail", NOW + 1) }), Holding::DroppedOnEscalation);
        assert_eq!(rt_out.hold_with(&rt_origins, Held { leg_id: Some(leg_after), ..held("fresh mail to active A", NOW + 10) }), Holding::Held);
        assert_eq!(rt_out.hold_with(&rt_origins, held("fresh direct hold to active A", NOW + 11)), Holding::Held);
        assert_eq!(rt_out.held.len(), 2);
        assert!(rt_out.held.iter().all(|h| h.to == TO && h.leg_id == Some(leg_after)));

        // Two-move `A -> B (Unknown) -> C (Safe)`: safe second move MUST NOT clear the unresolved
        // first move, both before AND after reloading persisted `held-messages.json`!
        let idle = board(vec![session(TO, Status::Idle), session(safe_copy, Status::Idle), session(bypass_copy, Status::Idle), session(third_copy, Status::Idle)]);
        let mut two_origins = Origins::default();
        let mut two_out = Outbox::default();
        assert_eq!(two_out.hold_with(&two_origins, held("two-move agent msg", NOW)), Holding::Held);
        assert_eq!(two_out.hold_with(&two_origins, Held { id: "side-d".into(), by: By::Side, from: Some("s1".into()), ..held("side msg", NOW + 1) }), Holding::Held);
        // Move 1: A -> B (Unknown)
        two_origins.record_move_with(TO, bypass_copy, NOW + 10, None, None);
        let b_leg_id = two_origins.current_leg_id(bypass_copy);
        assert!(two_out.reconcile_with(&two_origins, NOW + 10)); // side transfers; agent stays deferred at (A, leg 0)
        assert_eq!(ids(&two_out.due_with(&two_origins, &idle, NOW + 15)), ["side-d"]);
        two_out.went_with(&two_origins, "side-d", Went::Sent, NOW + 16);
        // Move 2: B -> C (Safe, e.g. bypass -> bypass)
        two_origins.record_move_with(bypass_copy, third_copy, NOW + 20, None, Some(false));
        assert!(!two_out.reconcile_with(&two_origins, NOW + 20), "safe second move must not advance past unresolved first hop");
        assert!(two_out.due_with(&two_origins, &idle, NOW + 25).is_empty(), "agent mail must stay deferred before reload");
        let hops = two_out.unresolved_hops(&two_origins);
        assert_eq!(
            hops,
            vec![crate::origins::UnresolvedHop { from: TO.to_string(), to: bypass_copy.to_string(), leg_id: b_leg_id, from_skips: None, from_revisited: false, allow_archived_copy: true }]
        );
        // Reload from disk (`held-messages.json` + `origins.json`): still deferred!
        let persisted: Vec<Held> = serde_json::from_str(&serde_json::to_string(&two_out.held).unwrap()).unwrap();
        let mut reloaded = Outbox::new_at_with(&two_origins, persisted, NOW + 30);
        assert!(!reloaded.reconcile_with(&two_origins, NOW + 30));
        assert!(reloaded.due_with(&two_origins, &idle, NOW + 35).is_empty(), "agent mail must stay deferred after reload too");
        // Once A -> B resolves as Escalates, agent mail drops with notice instead of dispatching on C!
        assert!(two_origins.update_leg_escalation(&hops[0], true, false));
        assert!(reloaded.reconcile_with(&two_origins, NOW + 40));
        assert!(reloaded.held.iter().all(|h| h.to != TO && h.to != third_copy));
        assert!(reloaded.take_dropped().iter().any(|d| d.contains("bypass-permissions")));

        // `Went::Moved` reconciles entries dispatched before `reconcile_with` ran.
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

    #[test]
    fn failed_settlement_read_preserves_recipient_and_leg_instead_of_applying_safe_fallback() {
        let mid_b = "claude:two:b";
        let final_c = "claude:three:c";
        let idle = board(vec![session(TO, Status::Idle), session(mid_b, Status::Idle), session(final_c, Status::Idle)]);
        let mut origins = Origins::default();
        let mut out = Outbox::default();
        assert_eq!(out.hold_with(&origins, held("chain msg", NOW)), Holding::Held);
        let due = out.due_with(&origins, &idle, NOW + 1_000);
        let store = Mutex::new(out);

        // Pre-send read succeeds; settlement read fails while delivery returned `Went::Moved { A -> C, Safe }`.
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let sent_any = send_due_with(
            &store,
            due,
            || {
                if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                    Ok(origins.clone())
                } else {
                    Err(anyhow::anyhow!("origins.json unreadable at settlement"))
                }
            },
            || NOW + 2_000,
            |_| Ok(()),
            |_, _| Went::Moved { from: TO.into(), copy: final_c.into(), escalation: Escalation::Safe },
        );
        assert!(!sent_any);
        let mut guard = store.lock().unwrap();
        assert_eq!(guard.held.len(), 1);
        assert_eq!((guard.held[0].to.as_str(), guard.held[0].leg_id), (TO, Some(0)), "must preserve original (A, leg_id 0) on settlement read error");
        // Once origins recovers with `A -> B (Unknown) -> C (Safe)`, reconciliation sees `Unknown` and keeps it fenced!
        origins.record_move_with(TO, mid_b, NOW + 1_500, None, None);
        origins.record_move_with(mid_b, final_c, NOW + 1_600, None, Some(false));
        assert!(!guard.reconcile_with(&origins, NOW + 3_000));
        assert!(guard.due_with(&origins, &idle, NOW + 3_100).is_empty(), "must NOT release onto C across unresolved A -> B");
        drop(guard);

        // Same guarantee for `finish_claim_as_with` when settlement read fails (`origins: None`).
        let mut out_claim = Outbox::default();
        assert_eq!(out_claim.hold_with(&Origins::default(), held("claimed chain", NOW)), Holding::Held);
        let claimed = out_claim.claim_with(&Origins::default(), TO, "claimed chain@1800000000000", NOW + 100).unwrap();
        finish_claim_as_with(
            &mut out_claim,
            None,
            &claimed.id,
            ClaimEnd::Moved { from: TO.into(), copy: final_c.into(), escalation: Escalation::Safe },
            NOW + 200,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!((out_claim.held[0].to.as_str(), out_claim.held[0].leg_id), (TO, Some(0)), "claim settlement error must preserve original (A, leg_id 0)");
    }

    #[test]
    fn provisional_move_blocks_dispatch_without_retargeting_or_dropping_and_stale_snapshot_never_mutates() {
        let bypass_copy = "claude:bypass:copy";
        let idle = board(vec![session(TO, Status::Idle), session(bypass_copy, Status::Idle)]);
        let mut out = Outbox::default();
        assert_eq!(out.hold(held("agent msg", NOW)), Holding::Held);
        assert_eq!(out.hold(Held { id: "side-1".into(), by: By::Side, from: Some("s1".into()), ..held("side msg", NOW + 1) }), Holding::Held);

        // Provisional move (terminal launch not yet succeeded): blocks dispatch, does NOT retarget
        // side mail or drop agent mail.
        let mut prov_origins = Origins::default();
        prov_origins.record_provisional_move(TO, bypass_copy, NOW + 10, None);
        assert!(!out.reconcile_with(&prov_origins, NOW + 15));
        assert!(out.due_with(&prov_origins, &idle, NOW + 20).is_empty(), "provisional move must pause dispatch");
        assert!(out.held.iter().all(|h| h.to == TO), "provisional move must not retarget side or drop agent mail");
        assert!(out.take_dropped().is_empty());

        // Rolling back origins (`forget`) restores normal delivery for both entries on `TO`.
        let rolled_back = Origins::default();
        assert_eq!(ids(&out.due_with(&rolled_back, &idle, NOW + 25)), ["agent msg@1800000000000", "side-1"]);
        out.went_with(&rolled_back, "agent msg@1800000000000", Went::Waits, NOW + 26);
        out.went_with(&rolled_back, "side-1", Went::Waits, NOW + 26);

        // Stale snapshot `[A, B(esc=true)]` encountering fresh mail held at `(A, leg_id=returned_id)`
        // after `B -> A` must NOT fall back to leg 0 or drop the fresh mail.
        let mut fresh_out = Outbox::default();
        let mut full_origins = Origins::default();
        full_origins.record_move_with(TO, bypass_copy, NOW + 5, None, Some(true));
        full_origins.record_move_with(bypass_copy, TO, NOW + 10, None, Some(false));
        let returned_id = full_origins.current_leg_id(TO);
        assert_eq!(fresh_out.hold_with(&full_origins, held("fresh after return", NOW + 15)), Holding::Held);
        assert_eq!(fresh_out.held[0].leg_id, Some(returned_id));
        let mut stale_origins = Origins::default();
        stale_origins.record_move_with(TO, bypass_copy, NOW + 5, None, Some(true));
        assert!(!fresh_out.reconcile_with(&stale_origins, NOW + 20), "stale snapshot must not mutate newer leg");
        assert!(fresh_out.due_with(&stale_origins, &idle, NOW + 20).is_empty(), "stale snapshot must not dispatch");
        assert_eq!(fresh_out.held.len(), 1);
        assert_eq!((fresh_out.held[0].to.as_str(), fresh_out.held[0].leg_id), (TO, Some(returned_id)));
        assert!(fresh_out.take_dropped().is_empty());
    }

    #[test]
    fn legacy_held_messages_json_defers_migration_when_origins_unreadable_and_deduplicates_once_recovered() {
        let mid_b = "claude:two:b";
        let final_c = "claude:three:c";
        let idle = board(vec![session(TO, Status::Idle), session(mid_b, Status::Idle), session(final_c, Status::Idle)]);
        let mut origins = Origins::default();
        origins.record_move_with(TO, mid_b, NOW + 5, None, None);
        origins.record_move_with(mid_b, TO, NOW + 10, None, Some(false));
        let a_first_id = origins.chains[0].legs[0].id;

        // Literal JSON from the previous version: `deferredTo` present, no `leg_id` field.
        let legacy_json = format!(
            r#"[{{"id":"legacy-1","to":"{TO}","title":"Fix","by":"agent","from":"{FROM}","text":"pre-move note","at":{NOW},"deferredTo":"{mid_b}"}}]"#
        );
        let parsed: Vec<Held> = serde_json::from_str(&legacy_json).unwrap();
        let mut migrated = Outbox::new_at_with(&origins, parsed, NOW + 20);
        assert!(migrated.migrated);
        assert_eq!(migrated.held[0].leg_id, Some(a_first_id), "deferredTo must pin migrated leg_id to A's first occurrence before A -> B -> A");
        assert!(!migrated.reconcile_with(&origins, NOW + 25));
        assert!(migrated.due_with(&origins, &idle, NOW + 25).is_empty(), "migrated deferred entry must NOT release after A -> B -> A");

        // Finding 2 (PR #504): Saving `held-messages.json` while `origins` is unavailable (e.g.
        // when a sibling `attempted` entry is dropped or another entry is discarded) MUST preserve
        // `leg` and `deferredTo` on disk across a second restart!
        let mut abc_origins = Origins::default();
        abc_origins.record_move_with(TO, mid_b, NOW + 5, None, Some(false));
        abc_origins.record_move_with(mid_b, final_c, NOW + 10, None, Some(false));
        let b_id = abc_origins.chains[0].legs[1].id;
        let c_id = abc_origins.chains[0].legs[2].id;
        let bc_with_attempted = format!(
            r#"[{{"id":"legacy-bc","to":"{mid_b}","title":"Fix B","by":"agent","from":"{FROM}","text":"deferred from B to C","at":{NOW},"deferredTo":"{final_c}"}},{{"id":"legacy-leg-0","to":"{TO}","title":"Fix A","by":"agent","from":"{FROM}","text":"at leg 0","at":{NOW},"leg":0}},{{"id":"was-attempted","to":"{TO}","title":"Fix A","by":"agent","from":"{FROM}","text":"mid-flight","at":{NOW},"attempted":true}}]"#
        );
        let parsed_bc: Vec<Held> = serde_json::from_str(&bc_with_attempted).unwrap();
        let deferred_mig = Outbox::new_at_checked(None, parsed_bc, NOW + 15);
        assert!(deferred_mig.needs_migration);
        // Serialize back to JSON (simulating saving `held-messages.json` after dropping `attempted`)
        // and reload a SECOND time while `origins` is STILL unavailable.
        let saved_json = serde_json::to_string(&deferred_mig.held).unwrap();
        assert!(saved_json.contains("\"deferredTo\""), "save during deferred migration must preserve deferredTo: {saved_json}");
        assert!(saved_json.contains("\"leg\":0"), "save during deferred migration must preserve leg: {saved_json}");
        let reloaded_parsed: Vec<Held> = serde_json::from_str(&saved_json).unwrap();
        let mut second_reload = Outbox::new_at_checked(None, reloaded_parsed, NOW + 16);
        assert!(second_reload.needs_migration);
        let leg0_entry = second_reload.held.iter().find(|h| h.id == "legacy-leg-0").unwrap();
        assert_eq!((leg0_entry.leg_id, leg0_entry.legacy_leg), (None, Some(0)));
        let bc_entry = second_reload.held.iter().find(|h| h.id == "legacy-bc").unwrap();
        assert_eq!((bc_entry.leg_id, bc_entry.legacy_deferred_to.as_deref()), (None, Some(final_c)));
        // Once origins recovers (`A -> B (Safe) -> C (Safe)`), both migrate cleanly and clear legacy fields!
        assert!(second_reload.reconcile_with(&abc_origins, NOW + 20));
        assert!(!second_reload.needs_migration);
        let bc_after = second_reload.held.iter().find(|h| h.id == "legacy-bc").unwrap();
        assert_eq!((bc_after.to.as_str(), bc_after.leg_id, &bc_after.legacy_deferred_to), (final_c, Some(c_id), &None));
        assert_ne!(b_id, 0);

        // Finding 3 (PR #504): If recovery prepended `X` to `B -> A (escalates=true) -> B (safe)`,
        // legacy `(B, leg: 0)` no longer matches `legs[0] == X`! Migration MUST NOT silently fall
        // back to `current_leg_id(B)` and skip the intervening escalation — it preserves `legacy_leg`
        // and defers delivery conservatively!
        let mut shifted_origins = Origins::default();
        shifted_origins.record_move_with("claude:zero:x", mid_b, NOW + 1, None, Some(false));
        shifted_origins.record_move_with(mid_b, TO, NOW + 5, None, Some(true));
        shifted_origins.record_move_with(TO, mid_b, NOW + 10, None, Some(false));
        let shifted_json = format!(
            r#"[{{"id":"shifted-b","to":"{mid_b}","title":"Fix B","by":"agent","from":"{FROM}","text":"pre-escalation","at":{NOW},"leg":0}}]"#
        );
        let shifted_parsed: Vec<Held> = serde_json::from_str(&shifted_json).unwrap();
        let mut shifted_out = Outbox::new_at_with(&shifted_origins, shifted_parsed, NOW + 20);
        assert_eq!(shifted_out.held[0].leg_id, None, "mismatched legacy index must NOT advance to current_leg_id");
        assert_eq!(shifted_out.held[0].legacy_leg, Some(0), "must preserve unresolved legacy anchor");
        assert!(shifted_out.due_with(&shifted_origins, &idle, NOW + 25).is_empty(), "unresolved legacy index must defer delivery");
        assert!(shifted_out.claim_with(&shifted_origins, mid_b, "shifted-b", NOW + 25).is_none());

        // Finding 10 (PR #507): Legacy `to: B, deferredTo: C` against a readable `origins` ending
        // in `A -> B` (without `B -> C` yet) MUST preserve `deferredTo` and NOT release mail to B!
        let mut ab_only = Origins::default();
        ab_only.record_move_with(TO, mid_b, NOW + 5, None, Some(false));
        let bc_defer_json = format!(
            r#"[{{"id":"defer-bc","to":"{mid_b}","title":"Fix B","by":"agent","from":"{FROM}","text":"waiting on B->C","at":{NOW},"deferredTo":"{final_c}"}}]"#
        );
        let bc_defer_parsed: Vec<Held> = serde_json::from_str(&bc_defer_json).unwrap();
        let mut bc_defer_out = Outbox::new_at_with(&ab_only, bc_defer_parsed, NOW + 10);
        assert_eq!(bc_defer_out.held[0].leg_id, None, "must not assign leg 0 before B -> C is visible");
        assert_eq!(bc_defer_out.held[0].legacy_deferred_to.as_deref(), Some(final_c));
        assert!(bc_defer_out.due_with(&ab_only, &idle, NOW + 15).is_empty(), "must NOT release to B before B -> C is verified");

        // Finding 12 (PR #512): Legacy return-hop `to: B, deferredTo: A` against `A -> B -> A`
        // must resolve to B's leg before `B -> A` (not get stuck because A appeared at index 0)!
        let mut aba_safe = Origins::default();
        aba_safe.record_move_with(TO, mid_b, NOW + 5, None, Some(false));
        aba_safe.record_move_with(mid_b, TO, NOW + 10, None, Some(false));
        let b_leg_id = aba_safe.chains[0].legs[1].id;
        let a_return_id = aba_safe.chains[0].legs[2].id;
        let ba_defer_json = format!(
            r#"[{{"id":"defer-ba","to":"{mid_b}","title":"Fix B","by":"agent","from":"{FROM}","text":"return hop B->A","at":{NOW},"deferredTo":"{TO}"}}]"#
        );
        let ba_defer_parsed: Vec<Held> = serde_json::from_str(&ba_defer_json).unwrap();
        let mut ba_defer_out = Outbox::new_at_with(&aba_safe, ba_defer_parsed, NOW + 15);
        assert_eq!(ba_defer_out.held[0].leg_id, Some(b_leg_id), "return-hop deferredTo must resolve to B's occurrence before B -> A");
        assert_eq!(ba_defer_out.held[0].legacy_deferred_to, None);
        assert!(ba_defer_out.reconcile_with(&aba_safe, NOW + 20));
        assert_eq!((ba_defer_out.held[0].to.as_str(), ba_defer_out.held[0].leg_id), (TO, Some(a_return_id)));

        // Finding 11 (PR #507): v0.41.0 held entry (neither `leg` nor `deferredTo`) held at `NOW`
        // BEFORE an escalating `A -> B -> A` round trip (`NOW + 5` / `NOW + 10`) MUST anchor at
        // `Some(0)` (by timestamp) and drop on escalation instead of jumping to latest `A`!
        let mut rt_esc = Origins::default();
        rt_esc.record_move_with(TO, mid_b, NOW + 5, None, Some(true));
        rt_esc.record_move_with(mid_b, TO, NOW + 10, None, Some(false));
        let v041_json = format!(
            r#"[{{"id":"v041-pre","to":"{TO}","title":"Fix","by":"agent","from":"{FROM}","text":"before round trip","at":{NOW}}},{{"id":"v041-ambig","to":"{TO}","title":"Fix","by":"agent","from":"{FROM}","text":"at boundary","at":{}}}]"#,
            NOW + 5
        );
        let v041_parsed: Vec<Held> = serde_json::from_str(&v041_json).unwrap();
        let mut v041_out = Outbox::new_at_with(&rt_esc, v041_parsed, NOW + 20);
        let pre = v041_out.held.iter().find(|h| h.id == "v041-pre").unwrap();
        assert_eq!(pre.leg_id, Some(0), "pre-round-trip v0.41.0 entry must anchor before A -> B -> A");
        let ambig = v041_out.held.iter().find(|h| h.id == "v041-ambig").unwrap();
        assert_eq!(ambig.leg_id, None, "ambiguous boundary timestamp must stay deferred");
        assert!(v041_out.reconcile_with(&rt_esc, NOW + 25));
        assert!(!v041_out.held.iter().any(|h| h.id == "v041-pre"), "pre-round-trip agent mail must drop across escalating A -> B -> A");
        assert!(
            !v041_out.due_with(&rt_esc, &idle, NOW + 25).iter().any(|h| h.id == "v041-ambig"),
            "ambiguous v0.41.0 entry must stay deferred"
        );
        assert!(v041_out.held.iter().any(|h| h.id == "v041-ambig" && h.leg_id.is_none()));

        // Without any move, a restored legacy entry migrates to `Some(0)` so it deduplicates and
        // shares `MOST` with newly enqueued `Some(0)` entries.
        let plain_legacy = format!(
            r#"[{{"id":"legacy-2","to":"{TO}","title":"Fix","by":"agent","from":"{FROM}","text":"same note","at":{NOW}}}]"#
        );
        let parsed_plain: Vec<Held> = serde_json::from_str(&plain_legacy).unwrap();
        let mut plain_out = Outbox::new_at_with(&Origins::default(), parsed_plain, NOW + 20);
        assert_eq!(plain_out.held[0].leg_id, Some(0));
        assert_eq!(plain_out.hold_with(&Origins::default(), held("same note", NOW + 30)), Holding::Already);
        for n in 1..MOST {
            assert_eq!(plain_out.hold_with(&Origins::default(), held(&format!("msg {n}"), NOW + 30 + n as i64)), Holding::Held);
        }
        assert_eq!(plain_out.hold_with(&Origins::default(), held("overflow", NOW + 100)), Holding::Full);
    }

    #[test]
    fn stopped_recipient_blocks_second_message_retargeted_between_due_and_preparation() {
        let safe_copy = "claude:two:safe";
        let idle = board(vec![session(TO, Status::Idle), session(safe_copy, Status::Idle)]);
        let mut origins = Origins::default();
        let mut out = Outbox::default();
        assert_eq!(out.hold_with(&origins, held("first", NOW)), Holding::Held);
        assert_eq!(out.hold_with(&origins, held("second", NOW + 1)), Holding::Held);
        // `due` selects both while both are addressed to `TO`.
        let due = out.due_with(&origins, &idle, NOW + 100);
        assert_eq!(due.len(), 2);
        // Case 1: Both entries are retargeted to `safe_copy` before preparation and `first` fails.
        origins.record_move_with(TO, safe_copy, NOW + 110, None, Some(false));
        assert!(out.reconcile_with(&origins, NOW + 110));
        assert!(out.held.iter().all(|h| h.to == safe_copy));

        let store = Mutex::new(out);
        let mut delivered = Vec::new();
        let sent_any = send_due_with(
            &store,
            due,
            || Ok(origins.clone()),
            || NOW + 120,
            |_| Ok(()),
            |h, _| {
                delivered.push((h.id.clone(), h.to.clone()));
                Went::Failed("temporary error".into())
            },
        );
        assert!(!sent_any);
        assert_eq!(delivered, vec![("first@1800000000000".to_string(), safe_copy.to_string())], "second message must NOT jump ahead of failed first message after safe retarget");
        assert!(store.lock().unwrap().phases.is_empty());

        // Case 2 (Finding 13): `first2` starts at `TO` and `second2` is ALREADY addressed directly
        // to `safe_copy`. Both are selected by `due_with`, then `TO -> safe_copy` (safe) happens
        // before `first2` prepares: `mark_attempted_with` advances `first2` to `safe_copy` as
        // `Prepared::Deferred { recipient: safe_copy }` without delivering it, so `stopped.insert(recipient)`
        // MUST keep `second2` (addressed to `safe_copy`, NOT `TO`) from jumping ahead of `first2`!
        let mut origins2 = Origins::default();
        let mut out2 = Outbox::default();
        assert_eq!(out2.hold_with(&origins2, held("first2", NOW)), Holding::Held);
        assert_eq!(out2.hold_with(&origins2, Held { to: safe_copy.into(), ..held("second2", NOW + 1) }), Holding::Held);
        let due2 = out2.due_with(&origins2, &idle, NOW + 100);
        assert_eq!(due2.len(), 2);
        origins2.record_move_with(TO, safe_copy, NOW + 110, None, Some(false));
        let store2 = Mutex::new(out2);
        let mut delivered2 = Vec::new();
        let sent_any2 = send_due_with(
            &store2,
            due2,
            || Ok(origins2.clone()),
            || NOW + 120,
            |_| Ok(()),
            |h, _| {
                delivered2.push((h.id.clone(), h.to.clone()));
                Went::Sent
            },
        );
        assert!(!sent_any2);
        assert!(delivered2.is_empty(), "second2 at safe_copy must NOT jump ahead of first2 advanced to safe_copy: {delivered2:?}");
        assert!(store2.lock().unwrap().phases.is_empty());
    }

    #[test]
    fn initial_hold_leg_id_rejects_missing_pre_send_origins_snapshot() {
        let err = initial_hold_leg_id(Err(&anyhow::anyhow!("corrupt origins.json")), TO, "Fix").unwrap_err();
        assert!(err.to_string().contains("before sending"), "{err:#}");
        let mut origins = Origins::default();
        origins.record_move_with(TO, "claude:two:b", NOW, None, Some(false));
        origins.record_move_with("claude:two:b", TO, NOW + 1, None, Some(false));
        let returned_id = origins.current_leg_id(TO);
        assert_eq!(initial_hold_leg_id(Ok(&origins), TO, "Fix").unwrap(), returned_id);
        assert!(returned_id > 0);
    }

    #[test]
    fn codealong_notice_holds_while_live_sender_waits_and_delivers_once_cleared() {
        let origins = Origins::default();
        let mut out = Outbox::default();
        let waits = Err(WaitsOnItsUser { to: TO.into(), title: "Sender".into(), agent: false }.into());
        assert!(hold_codealong_on_wait(&mut out, Some(&origins), &origins, TO, "Declined.", NOW, &waits, |_| Ok(())));
        assert_eq!(out.held.len(), 1);
        assert_eq!(out.held[0].by, By::Codealong);
        assert_eq!(out.held[0].sender(), Sender::Codealong);
        // Stays held while target waits on its user, then becomes due once idle.
        let waiting = board(vec![Session { key: TO.into(), status: Status::Needs, excerpt: Some("Bash · `ls`".into()), ..crate::fixtures::session(TO) }]);
        let idle = board(vec![Session { key: TO.into(), status: Status::Idle, ..crate::fixtures::session(TO) }]);
        assert!(out.due_with(&origins, &waiting, NOW + 10).is_empty());
        let due = out.due_with(&origins, &idle, NOW + 20);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].text, "Declined.");
    }

    #[test]
    fn dropped_codealong_message_distinguishes_bounces_from_held_notices() {
        let origins = Origins::default();
        let mut out = Outbox::default();
        let waits = Err(WaitsOnItsUser { to: TO.into(), title: "Watcher".into(), agent: false }.into());
        assert!(hold_codealong_on_wait(&mut out, Some(&origins), &origins, TO, "Your user let your message out: it was sent.", NOW, &waits, |_| Ok(())));
        let id = out.held[0].id.clone();
        for _ in 0..TRIES {
            out.went_with(&origins, &id, Went::Failed("gone".into()), NOW + 1_000);
            out.held.iter_mut().for_each(|h| h.next_at = 0);
        }
        let dropped = out.take_dropped();
        assert_eq!(dropped.len(), 1);
        assert!(dropped[0].starts_with("A message from Codealong for “Watcher”, held from "), "{dropped:?}");
        assert!(dropped[0].ends_with(" while it waited on you, wasn't sent: gone."), "{dropped:?}");
        assert!(!dropped[0].contains("that a message it sent wasn't sent"), "{dropped:?}");

        // An uncertain-delivery bounce that later fails says delivery was uncertain, not unsent.
        out.hold_with(&origins, held("deploy check", NOW));
        let agent_id = out.held[0].id.clone();
        out.went_with(&origins, &agent_id, Went::Uncertain("pipe closed".into()), NOW + 1_000);
        let _ = out.take_dropped();
        let bounce_id = out.held[0].id.clone();
        for _ in 0..TRIES {
            out.went_with(&origins, &bounce_id, Went::Failed("gone".into()), NOW + 2_000);
            out.held.iter_mut().for_each(|h| h.next_at = 0);
        }
        assert_eq!(out.take_dropped(), ["Codealong couldn't tell the session claude:claude2:from that delivery of a message it sent was uncertain: gone."]);
    }
}
