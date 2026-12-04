//! Move-chain lifecycle and lookup for session origins (`Store::chains`, `MovePhase`, `MoveLeg`,
//! `MoveResolution`, `MoveIndex`): tracks ordered legs of conversations moved across accounts,
//! harnesses, or worktrees, durable leg IDs, permission-escalation verdicts, and alias lookup.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{is_zero_u64, Entry, Store, UnpersistedMove, LAUNCHING_TIMEOUT_MS};
use crate::model::{OriginHow, SessionOrigin};

/// Persisted native-harness archive outcome for a `MovePhase::Transferring` leg:
/// - `Pending`: source has not yet been archived in its native harness.
/// - `ArchivedInHarness`: native harness archived the source (`only_here = false`).
/// - `OnlyHere`: native harness kept the source (or has none), so Codealong archives it locally (`only_here = true`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveState {
    Pending,
    ArchivedInHarness,
    OnlyHere,
}

impl ArchiveState {
    pub fn is_pending(self) -> bool {
        self == Self::Pending
    }

    pub fn effective_only_here(self, fallback: bool) -> bool {
        match self {
            Self::ArchivedInHarness => false,
            Self::OnlyHere => true,
            Self::Pending => fallback,
        }
    }
}

/// Explicit persisted lifecycle of a destination leg in `Store::chains`:
/// - `Launching`: unconfirmed pre-launch note before a terminal opens (`write_handoff` with
///   `confirmed_launch = false`). Blocks outbox dispatch (`MoveResolution::Provisional`) without
///   retargeting/dropping, does NOT auto-replay handover on restart, and rolls back via
///   `origins::forget` while keeping the source leg anchor intact.
/// - `Transferring`: launch is confirmed (`write_handoff` after launch, `confirm_handoff`, or
///   `resolve_with_handovers`) or `begin_handover_commit` recorded the move leg's escalation
///   verdict, while ownership handover (`todos`, `seen`, `terminals`, `side`, `boards`,
///   `schedules`) has not completed yet. Persisted on the leg itself so a server restart replays
///   idempotent handover until `complete_handover` transitions it to `Committed`.
/// - `Committed`: both the move leg and ownership transfer are complete.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum MovePhase {
    Launching,
    Transferring {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        was_pinned: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        only_here: bool,
        /// Explicit native-archive outcome (`None` only when deserialized from pre-v0.42 dev
        /// builds that lacked `archive`; upgraded in `ensure_move_ids`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        archive: Option<ArchiveState>,
        /// Dev-build interim migration field for PR #512 (`needs_archive` in snake_case, which
        /// Serde omitted when false); remove after v0.42.0 ships.
        #[serde(default, alias = "needs_archive", alias = "needsArchive", skip_serializing)]
        legacy_needs_archive: Option<bool>,
        /// True until `begin_handover_commit` evaluates permission escalation and commits the leg
        /// for outbox routing (`MoveResolution::Provisional`); false once only ownership writes
        /// remain to finish.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        awaiting_commit: bool,
    },
    #[default]
    Committed,
}

impl MovePhase {
    pub fn transferring(was_pinned: bool, only_here: bool, archive: ArchiveState, awaiting_commit: bool) -> Self {
        Self::Transferring {
            was_pinned,
            only_here: archive.effective_only_here(only_here),
            archive: Some(archive),
            legacy_needs_archive: None,
            awaiting_commit,
        }
    }

    pub fn is_committed(&self) -> bool {
        matches!(self, Self::Committed)
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Launching => 0,
            Self::Transferring { awaiting_commit: true, .. } => 1,
            Self::Transferring { awaiting_commit: false, .. } => 2,
            Self::Committed => 3,
        }
    }

    /// Resolves the effective `ArchiveState` for a `Transferring` variant, preserving settled
    /// dev-build records (`awaiting_commit == false` with omitted `needs_archive: false`) while
    /// treating pre-commit recovery (`awaiting_commit == true` or `needs_archive: true`) as
    /// `ArchiveState::Pending`.
    fn normalized_archive(archive: Option<ArchiveState>, legacy: Option<bool>, only_here: bool, awaiting_commit: bool) -> ArchiveState {
        if let Some(a) = archive {
            return a;
        }
        match legacy {
            Some(true) => ArchiveState::Pending,
            Some(false) => if only_here { ArchiveState::OnlyHere } else { ArchiveState::ArchivedInHarness },
            None if awaiting_commit => ArchiveState::Pending,
            None => if only_here { ArchiveState::OnlyHere } else { ArchiveState::ArchivedInHarness },
        }
    }

    /// Monotonically advances `self` toward `Committed`, preserving transfer flags when merging
    /// two `Transferring` states (`archive` settles monotonically from `Pending` to its recorded
    /// `ArchivedInHarness` or `OnlyHere` outcome, and `awaiting_commit` clears once settled).
    pub(super) fn advance_to(&mut self, next: MovePhase) -> bool {
        if let (
            Self::Transferring { was_pinned, only_here, archive, legacy_needs_archive, awaiting_commit },
            Self::Transferring { was_pinned: nw, only_here: no, archive: narch, legacy_needs_archive: nleg, awaiting_commit: na },
        ) = (&mut *self, next)
        {
            let before = (*was_pinned, *only_here, *archive, *legacy_needs_archive, *awaiting_commit);
            let cur_a = Self::normalized_archive(*archive, *legacy_needs_archive, *only_here, *awaiting_commit);
            let next_a = Self::normalized_archive(narch, nleg, no, na);
            let merged_a = match (cur_a, next_a) {
                (ArchiveState::Pending, other) => other,
                (settled, _) => settled,
            };
            *was_pinned |= nw;
            *archive = Some(merged_a);
            *legacy_needs_archive = None;
            *only_here = merged_a.effective_only_here(*only_here || no);
            *awaiting_commit &= na;
            return (*was_pinned, *only_here, *archive, *legacy_needs_archive, *awaiting_commit) != before;
        }
        if next.rank() > self.rank() {
            *self = next;
            true
        } else {
            false
        }
    }
}

/// One leg in a session's move chain: a session key that carried the conversation, with its
/// durable monotonic occurrence identity, persisted lifecycle phase, when it took over, and the
/// source's last activity watermark when the conversation moved off it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MoveLeg {
    /// Durable monotonic occurrence identity assigned by `Store::alloc_move_id` (`>= 1` once
    /// persisted; `0` only on unpersisted in-memory overlays or legacy files before migration).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub id: u64,
    pub key: String,
    pub at: i64,
    /// Source session `last_activity` (ms) at the moment the conversation left this leg.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_through: Option<i64>,
    /// Authoritative permission-escalation decision recorded at handover for moving into this leg
    /// (`Some(true)` = escalated to bypass-permissions, `Some(false)` = safe, `None` = unknown or
    /// legacy entry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalates: Option<bool>,
    /// Whether the departing source leg skipped permission prompts at departure time, persisted so
    /// a later move-back to the source key with different permissions cannot invalidate deferred
    /// hop resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_skips: Option<bool>,
    /// Persisted move lifecycle phase (`Launching` → `Transferring` → `Committed`).
    #[serde(default, skip_serializing_if = "MovePhase::is_committed")]
    pub phase: MovePhase,
    /// Legacy `provisional` boolean from earlier builds; upgraded to `MovePhase` in
    /// `ensure_move_ids` and never serialized back.
    #[serde(default, rename = "provisional", skip_serializing)]
    pub legacy_provisional: bool,
    /// True only on in-memory failover overlays (`overlay_unpersisted_from`) whose leg has not yet
    /// been assigned a durable disk `id` under `origins.json`'s file lock.
    #[serde(skip)]
    pub unpersisted: bool,
}

impl MoveLeg {
    /// True while this leg blocks outbox dispatch without retargeting or dropping held mail.
    pub fn is_provisional(&self) -> bool {
        self.legacy_provisional || matches!(self.phase, MovePhase::Launching | MovePhase::Transferring { awaiting_commit: true, .. })
    }
}

/// Outcome of resolving a held message's `(key, leg_id)` position against `Store::chains`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveResolution {
    /// No move occurred after this message's leg position (or its chain was pruned with no newer
    /// moves recorded since).
    Stayed,
    /// A provisional or unpersisted non-escalating move is in flight after this message's leg:
    /// block dispatch without retargeting or persisting an ephemeral ID until the move lands.
    Provisional,
    /// The entry carries an explicit `leg_id > pruned_through` that does not exist in this
    /// snapshot (older snapshot read before a newer move): do not mutate or dispatch until a fresh
    /// snapshot is read.
    StaleSnapshot,
    /// Moved through one or more committed legs to `target` (now at durable `target_leg_id`, or
    /// `None` if the escalating tail leg is still unpersisted in memory), carrying the worst-case
    /// permission-escalation verdict across EVERY intervening leg (`Some(true)` if any leg
    /// escalated, `None` if any leg is unresolved, `Some(false)` only if every leg is safe).
    Moved {
        target: String,
        target_leg_id: Option<u64>,
        escalates: Option<bool>,
    },
}

/// A specific unresolved (`escalates == None`) hop `(from -> to)` identified by its durable
/// destination `leg_id` (plus the source's departure `from_skips` snapshot when recorded), so
/// resolving permissions updates only the exact occurrence the evidence describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedHop {
    pub from: String,
    pub to: String,
    pub leg_id: u64,
    pub from_skips: Option<bool>,
}

/// Ordered legs of one logical conversation moved across accounts, harnesses, or worktrees.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct MoveChain {
    pub legs: Vec<MoveLeg>,
}

/// Fills missing metadata (`seen_through`, `escalates`, `from_skips`) on an existing `(src -> dst)`
/// move occurrence and monotonically advances `dst.phase` toward `phase`.
fn backfill_leg_pair(
    src: &mut MoveLeg,
    dst: &mut MoveLeg,
    seen_through: Option<i64>,
    escalates: Option<bool>,
    from_skips: Option<bool>,
    phase: MovePhase,
) -> bool {
    let mut updated = false;
    if src.seen_through.is_none() && seen_through.is_some() {
        src.seen_through = seen_through;
        updated = true;
    }
    if dst.escalates.is_none() && escalates.is_some() {
        dst.escalates = escalates;
        updated = true;
    }
    if dst.from_skips.is_none() && from_skips.is_some() {
        dst.from_skips = from_skips;
        updated = true;
    }
    if dst.legacy_provisional {
        dst.legacy_provisional = false;
        updated = true;
    }
    if dst.phase.advance_to(phase) {
        updated = true;
    }
    updated
}

/// Extra state carried by a pending cross-provider handoff while waiting for its session ID.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingHandover {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub was_pinned: bool,
    /// Source session `last_activity` (ms) when the handoff began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_through: Option<i64>,
}

/// A move whose launch is confirmed and whose ownership handover (`todos`, labels, pins,
/// terminals, side conversations, boards, schedules) still needs to run or finish.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedHandover {
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub leg_id: u64,
    /// Chain index in `Store::chains` so the engine drains each chain's transfers strictly in order.
    #[serde(skip)]
    pub chain_idx: usize,
    pub from: String,
    pub copy: String,
    /// Current active head of this chain (`chain.legs.last().key`); equals `copy` in normal order,
    /// or the newest head if a later leg already landed so lagging writes never strand on dead legs.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub head: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub was_pinned: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_here: bool,
    #[serde(default = "default_pending_archive")]
    pub archive: ArchiveState,
    /// True only when `from` does NOT appear as a later confirmed leg in this chain (so retiring
    /// and archiving `from` cannot archive a currently active session on a round trip `A -> B -> A`).
    #[serde(default = "default_true")]
    pub retire_source: bool,
}

fn default_pending_archive() -> ArchiveState {
    ArchiveState::Pending
}

fn default_true() -> bool {
    true
}

/// Lookup result for the latest persisted leg matching `(from -> to)` when claiming handover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegArchiveLookup {
    /// Active `Transferring` or `Launching` leg with its durable ID, archive state, and whether
    /// retiring/archiving `from` is still safe (`retire_source`).
    Active { leg_id: u64, archive: ArchiveState, retire_source: bool },
    /// Leg already reached `MovePhase::Committed`; caller must treat it as finished without
    /// re-running ownership writes or rewriting `SeenState::only_here`.
    AlreadyCommitted(u64),
}

/// Outcome of merging one `UnpersistedMove` overlay against `Store::chains`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MergeOutcome {
    /// Mutated the store and should be persisted + retired once `origins.json` saves.
    Applied,
    /// Already reflected on disk (or permanently pruned); retire without re-writing.
    AlreadyReflected,
    /// Targeted an exact `existing_leg_id > pruned_through` absent from this older valid snapshot;
    /// keep retained in `UNPERSISTED_MOVES` for a later flush.
    Deferred,
}

impl ResolvedHandover {
    pub fn effective_target(&self) -> &str {
        if self.head.is_empty() { &self.copy } else { &self.head }
    }

    pub fn needs_archive(&self) -> bool {
        self.retire_source && self.archive.is_pending()
    }

    pub fn effective_only_here(&self) -> bool {
        self.archive.effective_only_here(self.only_here)
    }
}


impl Store {
    /// Whether session `key` with origin `e` is a move (replaces `e.from`): a fork into another
    /// account or harness that wasn't created with `keep: true` (`self.kept`).
    fn is_moved_entry(&self, key: &str, e: &Entry) -> bool {
        e.how == OriginHow::Fork && !self.kept.contains(key) && is_move(&e.from, key)
    }

    fn alloc_move_id(&mut self) -> u64 {
        let max_existing = self
            .chains
            .iter()
            .flat_map(|c| c.legs.iter())
            .map(|l| l.id)
            .max()
            .unwrap_or(0)
            .max(self.pruned_through);
        if self.next_move_id <= max_existing {
            self.next_move_id = max_existing + 1;
        }
        let id = self.next_move_id.max(1);
        self.next_move_id = id + 1;
        id
    }

    /// Backfills deterministic durable `MoveLeg::id` values on legacy chains loaded from disk
    /// whose legs predated durable move IDs (`id == 0`), and upgrades legacy `provisional` /
    /// `committing_handovers` fields onto `MoveLeg::phase`.
    pub fn ensure_move_ids(&mut self) {
        let legacy_handovers = std::mem::take(&mut self.legacy_committing_handovers);
        for ci in 0..self.chains.len() {
            for li in 0..self.chains[ci].legs.len() {
                let leg = &mut self.chains[ci].legs[li];
                if leg.legacy_provisional {
                    leg.legacy_provisional = false;
                    if leg.phase.is_committed() {
                        leg.phase = MovePhase::Launching;
                    }
                }
                if let MovePhase::Transferring { only_here, archive, legacy_needs_archive, awaiting_commit, .. } = &mut leg.phase {
                    if archive.is_none() {
                        let resolved = MovePhase::normalized_archive(*archive, *legacy_needs_archive, *only_here, *awaiting_commit);
                        *archive = Some(resolved);
                        *legacy_needs_archive = None;
                        *only_here = resolved.effective_only_here(*only_here);
                    }
                }
                if !leg.unpersisted && leg.id == 0 {
                    let id = self.alloc_move_id();
                    self.chains[ci].legs[li].id = id;
                }
            }
        }
        for h in legacy_handovers {
            let phase = MovePhase::transferring(h.was_pinned, true, ArchiveState::Pending, true);
            if let Some(chain) = self.chains.iter_mut().rev().find(|c| {
                c.legs.len() >= 2 && c.legs[c.legs.len() - 2].key == h.from && c.legs[c.legs.len() - 1].key == h.copy
            }) {
                if let Some(last) = chain.legs.last_mut() {
                    last.phase.advance_to(phase);
                }
            }
        }
    }

    /// All persisted move legs whose launch is confirmed and whose ownership handover has not yet
    /// completed (`MovePhase::Transferring`), grouped by chain in chronological chain order.
    /// Ownership targets the chain's latest CONFIRMED (non-`Launching`) leg so an unconfirmed
    /// terminal launch (`B -> C (Launching)`) can never receive A's cards/pins/todos and strand
    /// them if C fails to open; `retire_source` is false if `from` was revisited later in the chain.
    pub fn pending_handovers(&self) -> Vec<ResolvedHandover> {
        let mut out = Vec::new();
        for (ci, c) in self.chains.iter().enumerate() {
            let head = c
                .legs
                .iter()
                .rev()
                .find(|l| l.phase != MovePhase::Launching)
                .map(|l| l.key.clone())
                .unwrap_or_default();
            for i in 1..c.legs.len() {
                let dst = &c.legs[i];
                if dst.unpersisted {
                    continue;
                }
                if let MovePhase::Transferring { was_pinned, only_here, archive, legacy_needs_archive, awaiting_commit } = dst.phase {
                    let resolved = MovePhase::normalized_archive(archive, legacy_needs_archive, only_here, awaiting_commit);
                    let src_key = &c.legs[i - 1].key;
                    let retire_source = !c.legs[i..].iter().any(|l| l.phase != MovePhase::Launching && &l.key == src_key);
                    out.push(ResolvedHandover {
                        leg_id: dst.id,
                        chain_idx: ci,
                        from: src_key.clone(),
                        copy: dst.key.clone(),
                        head: head.clone(),
                        was_pinned,
                        only_here: resolved.effective_only_here(only_here),
                        archive: resolved,
                        retire_source,
                    });
                }
            }
        }
        out
    }

    /// Indexes every session key whose latest chain occurrence is still an unconfirmed
    /// `MovePhase::Launching` leg in one linear pass (for O(1) lookup in `claude::Reader::closed_copies`).
    pub fn launching_keys(&self) -> HashSet<&str> {
        let mut latest: HashMap<&str, (i64, bool)> = HashMap::new();
        for c in &self.chains {
            let head_at = c.legs.last().map_or(0, |l| l.at);
            for l in &c.legs {
                let is_launching = l.phase == MovePhase::Launching;
                let replace = latest.get(l.key.as_str()).is_none_or(|&(at, _)| head_at >= at);
                if replace {
                    latest.insert(l.key.as_str(), (head_at, is_launching));
                }
            }
        }
        latest.into_iter().filter_map(|(k, (_, is_l))| is_l.then_some(k)).collect()
    }

    /// Whether retiring/archiving the departing source of `leg_id` is still safe (i.e. `from` does
    /// NOT appear as a later confirmed leg in the chain, preventing round-trip `A -> B -> A` from
    /// archiving the currently active `A`).
    pub fn leg_retires_source(&self, leg_id: u64) -> bool {
        for c in self.chains.iter().rev() {
            if let Some(idx) = c.legs.iter().position(|l| l.id == leg_id) {
                if idx < 1 {
                    return false;
                }
                let src_key = &c.legs[idx - 1].key;
                return !c.legs[idx..].iter().any(|l| l.phase != MovePhase::Launching && &l.key == src_key);
            }
        }
        false
    }

    /// Latest durable leg matching `(from -> to)` in `Store::chains`, distinguishing an active
    /// `Launching`/`Transferring` leg from an already-`Committed` leg so a synchronous caller
    /// arriving after recovery finished never invents `ArchivedInHarness` or rewrites `only_here`.
    pub fn latest_leg_lookup(&self, from: &str, to: &str) -> Option<LegArchiveLookup> {
        for c in self.chains.iter().rev() {
            for i in (1..c.legs.len()).rev() {
                let dst = &c.legs[i];
                if !dst.unpersisted && dst.id > 0 && c.legs[i - 1].key == from && dst.key == to {
                    let retire_source = !c.legs[i..].iter().any(|l| l.phase != MovePhase::Launching && l.key == from);
                    return Some(match dst.phase {
                        MovePhase::Committed if retire_source => LegArchiveLookup::AlreadyCommitted(dst.id),
                        MovePhase::Committed => continue,
                        MovePhase::Launching => LegArchiveLookup::Active { leg_id: dst.id, archive: ArchiveState::Pending, retire_source },
                        MovePhase::Transferring { only_here, archive, legacy_needs_archive, awaiting_commit, .. } => {
                            let state = MovePhase::normalized_archive(archive, legacy_needs_archive, only_here, awaiting_commit);
                            LegArchiveLookup::Active { leg_id: dst.id, archive: state, retire_source }
                        }
                    });
                }
            }
        }
        None
    }

    /// Departure and revisit context for exact leg `leg_id`: returns
    /// `(recorded_from_skips, from_revisited_after, to_revisited_after)` so replaying an earlier
    /// leg never overwrites its departure evidence or uses a later revisit's mode.
    pub fn leg_escalation_context(&self, leg_id: u64) -> Option<(Option<bool>, bool, bool)> {
        for c in self.chains.iter().rev() {
            if let Some(idx) = c.legs.iter().position(|l| l.id == leg_id) {
                if idx < 1 {
                    return None;
                }
                let src = &c.legs[idx - 1];
                let dst = &c.legs[idx];
                let after = &c.legs[idx + 1..];
                let from_revisited = after.iter().any(|l| l.key == src.key);
                let to_revisited = after.iter().any(|l| l.key == dst.key);
                return Some((dst.from_skips, from_revisited, to_revisited));
            }
        }
        None
    }

    /// Whether any persisted move leg still needs ownership handover (`MovePhase::Transferring`).
    pub fn has_pending_handovers(&self) -> bool {
        self.chains.iter().any(|c| {
            c.legs.iter().skip(1).any(|l| !l.unpersisted && matches!(l.phase, MovePhase::Transferring { .. }))
        })
    }

    /// Whether any persisted move leg is still in pre-launch `MovePhase::Launching` waiting for
    /// terminal-open confirmation or restart reconciliation.
    pub fn has_launching_moves(&self) -> bool {
        self.chains.iter().any(|c| {
            c.legs.iter().skip(1).any(|l| !l.unpersisted && l.phase == MovePhase::Launching)
        })
    }

    /// Reconciles persisted `MovePhase::Launching` legs after a server stop between pre-launch
    /// note and `confirm_handoff`:
    /// - If `copy_exists(&copy)` is true (independent launch evidence on the board), promotes the
    ///   leg to `MovePhase::Transferring { archive: Pending, awaiting_commit: true }` so handover
    ///   finishes.
    /// - Otherwise, once `now - leg.at > LAUNCHING_TIMEOUT_MS`, rolls back ONLY an unconfirmed
    ///   chain tail (`i + 1 == chain.legs.len()`) with no dependent leg, preserving the source
    ///   leg's durable anchor and only removing `sessions`/`kept` when no other leg uses that key.
    pub fn reconcile_launching(&mut self, copy_exists: impl Fn(&str) -> bool, now: i64) -> bool {
        self.ensure_move_ids();
        let mut changed = false;
        let mut expired_keys = Vec::new();
        for chain in &mut self.chains {
            for i in (1..chain.legs.len()).rev() {
                if chain.legs[i].unpersisted || chain.legs[i].phase != MovePhase::Launching {
                    continue;
                }
                if copy_exists(&chain.legs[i].key) {
                    chain.legs[i].phase = MovePhase::transferring(false, false, ArchiveState::Pending, true);
                    changed = true;
                } else if i + 1 == chain.legs.len() && now - chain.legs[i].at > LAUNCHING_TIMEOUT_MS {
                    let removed = chain.legs.pop().unwrap();
                    if let Some(prev) = chain.legs.last_mut() {
                        prev.seen_through = None;
                    }
                    expired_keys.push(removed.key);
                    changed = true;
                }
            }
        }
        self.chains.retain(|c| !c.legs.is_empty());
        for key in expired_keys {
            let still_referenced = self.chains.iter().any(|c| c.legs.iter().any(|l| l.key == key));
            if !still_referenced {
                self.sessions.remove(&key);
                self.kept.remove(&key);
            }
        }
        changed
    }

    /// Records a destructive move `from -> to` in the explicit ordered leg chain (`chains`),
    /// stamping `seen_through` on the outgoing leg. Works for cross-account, cross-provider,
    /// same-account worktree/resume copies, and move-backs (`A -> B -> A`) without creating cycles.
    #[cfg(test)]
    pub fn record_move(&mut self, from: &str, to: &str, at: i64, seen_through: Option<i64>) -> bool {
        self.record_move_inner(from, to, at, seen_through, None, None, MovePhase::Committed, true).0
    }

    /// Records a pre-launch or confirmed-launch move leg in `phase` (`Launching` or
    /// `Transferring { awaiting_commit: true, .. }`), returning `(changed, leg_id)`.
    pub fn record_move_phase(&mut self, from: &str, to: &str, at: i64, seen_through: Option<i64>, phase: MovePhase) -> (bool, Option<u64>) {
        self.record_move_inner(from, to, at, seen_through, None, None, phase, true)
    }

    /// Records an unconfirmed provisional (`MovePhase::Launching`) move leg.
    #[cfg(test)]
    pub fn record_provisional_move(&mut self, from: &str, to: &str, at: i64, seen_through: Option<i64>) -> bool {
        self.record_move_phase(from, to, at, seen_through, MovePhase::Launching).0
    }

    /// Like `record_move`, attaching handover's authoritative permission-escalation decision
    /// (`escalates`) onto the destination leg in `MovePhase::Committed`.
    #[cfg(test)]
    pub fn record_move_with(&mut self, from: &str, to: &str, at: i64, seen_through: Option<i64>, escalates: Option<bool>) -> bool {
        self.record_move_inner(from, to, at, seen_through, escalates, None, MovePhase::Committed, true).0
    }

    /// Updates exact leg `id` (`from -> to`) in place while rechecking revisit eligibility under
    /// the origins write lock so a concurrent revisit to `from` or `to` can never let a stale
    /// replay backfill `Safe` or overwrite missing departure `from_skips` with today's board mode.
    /// Returns `Some(updated)` if the exact leg exists, or `None` if absent.
    #[allow(clippy::too_many_arguments)]
    fn update_exact_leg_revisit_safe(
        &mut self,
        id: u64,
        from: &str,
        to: &str,
        seen_through: Option<i64>,
        escalates: Option<bool>,
        from_skips: Option<bool>,
        phase: MovePhase,
    ) -> Option<bool> {
        for chain in self.chains.iter_mut().rev() {
            let Some(idx) = chain.legs.iter().position(|l| l.id == id && l.key == to) else {
                continue;
            };
            if idx < 1 || chain.legs[idx - 1].key != from {
                continue;
            }
            let after = &chain.legs[idx + 1..];
            let from_revisited = after.iter().any(|l| l.key == from);
            let to_revisited = after.iter().any(|l| l.key == to);
            let existing_from_skips = chain.legs[idx].from_skips;
            let safe_from_skips = (!from_revisited).then_some(from_skips).flatten();
            let effective_from_skips = existing_from_skips.or(safe_from_skips);
            let safe_escalates = match escalates {
                Some(true) => Some(true),
                Some(false) if to_revisited && effective_from_skips != Some(true) => None,
                Some(false) if from_revisited && existing_from_skips.is_none() => None,
                other => other,
            };
            let (left, right) = chain.legs.split_at_mut(idx);
            return Some(backfill_leg_pair(&mut left[idx - 1], &mut right[0], seen_through, safe_escalates, safe_from_skips, phase));
        }
        None
    }

    /// Like `record_move_with`, also capturing whether `from` skipped permission prompts at
    /// departure time (`from_skips`) and advancing the leg to `phase` (e.g.
    /// `MovePhase::Transferring { awaiting_commit: false, .. }` during `hand_over_session`).
    /// When `existing_leg_id` is `Some(id)`, updates that exact leg IN PLACE (even if subsequent
    /// moves like `B -> C` have already appended after it) without creating a duplicate chain.
    #[allow(clippy::too_many_arguments)]
    pub fn record_move_with_source_phase(
        &mut self,
        existing_leg_id: Option<u64>,
        from: &str,
        to: &str,
        at: i64,
        seen_through: Option<i64>,
        escalates: Option<bool>,
        from_skips: Option<bool>,
        phase: MovePhase,
    ) -> (bool, Option<u64>) {
        if let Some(id) = existing_leg_id {
            self.ensure_move_ids();
            return match self.update_exact_leg_revisit_safe(id, from, to, seen_through, escalates, from_skips, phase) {
                Some(updated) => (updated, Some(id)),
                // Exact leg ID was requested but is absent from this snapshot: defer instead of
                // falling through to endpoint-based insertion and duplicating a chain.
                None => (false, None),
            };
        }
        self.record_move_inner(from, to, at, seen_through, escalates, from_skips, phase, true)
    }

    /// Convenience wrapper for tests recording a committed move with `from_skips`.
    #[cfg(test)]
    pub fn record_move_with_source(
        &mut self,
        from: &str,
        to: &str,
        at: i64,
        seen_through: Option<i64>,
        escalates: Option<bool>,
        from_skips: Option<bool>,
    ) -> bool {
        self.record_move_with_source_phase(None, from, to, at, seen_through, escalates, from_skips, MovePhase::Committed).0
    }

    /// Records the native-harness archive outcome (`ArchivedInHarness` or `OnlyHere`) on `leg_id`
    /// and aligns `only_here` with it so the next completion pass preserves the exact visibility.
    pub fn mark_handover_archived_leg(&mut self, leg_id: u64, state: ArchiveState) -> bool {
        self.ensure_move_ids();
        for chain in self.chains.iter_mut().rev() {
            if let Some(leg) = chain.legs.iter_mut().find(|l| l.id == leg_id) {
                if let MovePhase::Transferring { only_here, archive, legacy_needs_archive, awaiting_commit, .. } = &mut leg.phase {
                    let cur = MovePhase::normalized_archive(*archive, *legacy_needs_archive, *only_here, *awaiting_commit);
                    if cur.is_pending() && !state.is_pending() {
                        *archive = Some(state);
                        *legacy_needs_archive = None;
                        *only_here = state.effective_only_here(*only_here);
                        return true;
                    }
                }
                return false;
            }
        }
        false
    }

    /// Marks the ownership transfer for leg `leg_id` (or the matching tail `(from -> to)`)
    /// complete (`MovePhase::Committed`).
    pub fn complete_handover_leg(&mut self, from: &str, to: &str, leg_id: Option<u64>) -> bool {
        self.ensure_move_ids();
        for chain in self.chains.iter_mut().rev() {
            if let Some(id) = leg_id {
                if let Some(leg) = chain.legs.iter_mut().find(|l| l.id == id && l.key == to) {
                    return leg.phase.advance_to(MovePhase::Committed);
                }
            } else if chain.legs.len() >= 2
                && chain.legs[chain.legs.len() - 2].key == from
                && chain.legs[chain.legs.len() - 1].key == to
            {
                if let Some(last) = chain.legs.last_mut() {
                    return last.phase.advance_to(MovePhase::Committed);
                }
            }
        }
        false
    }

    /// Removes a rolled-back destination leg `key` (e.g. a terminal launch that failed) while
    /// keeping the source leg's durable occurrence anchor in `chains` so messages held during the
    /// provisional move still resolve cleanly and track later moves.
    pub fn forget_key(&mut self, key: &str) -> bool {
        self.ensure_move_ids();
        let mut changed = self.sessions.remove(key).is_some();
        changed |= self.kept.remove(key);
        for c in &mut self.chains {
            if c.legs.last().is_some_and(|l| l.key == key) {
                c.legs.pop();
                if let Some(prev) = c.legs.last_mut() {
                    prev.seen_through = None;
                }
                changed = true;
            }
        }
        self.chains.retain(|c| !c.legs.is_empty());
        changed
    }

    #[allow(clippy::too_many_arguments)]
    fn record_move_inner(
        &mut self,
        from: &str,
        to: &str,
        at: i64,
        seen_through: Option<i64>,
        escalates: Option<bool>,
        from_skips: Option<bool>,
        phase: MovePhase,
        allocate_durable: bool,
    ) -> (bool, Option<u64>) {
        if from.is_empty() || to.is_empty() || from == to {
            return (false, None);
        }
        if allocate_durable {
            self.ensure_move_ids();
        }
        // Idempotent when the latest chain already ends with `from -> to`: advance phase and
        // backfill missing `seen_through` / `escalates` / `from_skips`.
        if let Some(chain) = self.chains.iter_mut().rev().find(|c| {
            c.legs.len() >= 2 && c.legs[c.legs.len() - 2].key == from && c.legs[c.legs.len() - 1].key == to
        }) {
            let prev_idx = chain.legs.len() - 2;
            let (left, right) = chain.legs.split_at_mut(prev_idx + 1);
            let updated = backfill_leg_pair(&mut left[prev_idx], &mut right[0], seen_through, escalates, from_skips, phase);
            let id = (!right[0].unpersisted && right[0].id > 0).then_some(right[0].id);
            return (updated, id);
        }
        let unpersisted = !allocate_durable;
        if let Some(ci) = self.chains.iter().rposition(|c| c.legs.last().is_some_and(|l| l.key == from)) {
            let id = if allocate_durable { self.alloc_move_id() } else { 0 };
            let chain = &mut self.chains[ci];
            if let Some(last) = chain.legs.last_mut() {
                if seen_through.is_some() {
                    last.seen_through = seen_through;
                }
            }
            chain.legs.push(MoveLeg {
                id,
                key: to.to_string(),
                at,
                seen_through: None,
                escalates,
                from_skips,
                phase,
                legacy_provisional: false,
                unpersisted,
            });
            return (true, allocate_durable.then_some(id));
        }
        let from_id = if allocate_durable { self.alloc_move_id() } else { 0 };
        let to_id = if allocate_durable { self.alloc_move_id() } else { 0 };
        self.chains.push(MoveChain {
            legs: vec![
                MoveLeg {
                    id: from_id,
                    key: from.to_string(),
                    at,
                    seen_through,
                    escalates: None,
                    from_skips: None,
                    phase: MovePhase::Committed,
                    legacy_provisional: false,
                    unpersisted,
                },
                MoveLeg {
                    id: to_id,
                    key: to.to_string(),
                    at,
                    seen_through: None,
                    escalates,
                    from_skips,
                    phase,
                    legacy_provisional: false,
                    unpersisted,
                },
            ],
        });
        (true, allocate_durable.then_some(to_id))
    }

    /// Merges an in-memory failover move (`UnpersistedMove`) into its exact chronological
    /// occurrence in `chains`: never conflates a failed newer `A -> B` hop with an earlier
    /// committed `A -> B` occurrence after `A -> B -> A`, and never fabricates a tail move if a
    /// subsequent move (`B -> A`) already persisted on disk. When `allocate_durable` is false
    /// (read-only memory overlay), newly added legs keep `id = 0, unpersisted = true` so the
    /// outbox never persists an ephemeral ID that could collide with another process's disk write.
    pub(super) fn merge_unpersisted_move(&mut self, m: &UnpersistedMove, allocate_durable: bool) -> MergeOutcome {
        if allocate_durable {
            self.ensure_move_ids();
        }
        // 0. Exact durable leg ID (from replaying an existing leg whose disk write failed):
        // update ONLY that exact leg in place; if absent and above `pruned_through`, return
        // `Deferred` so `change_in_with_pending` retains it for retry instead of dropping it.
        if let Some(id) = m.existing_leg_id {
            return match self.update_exact_leg_revisit_safe(id, &m.from, &m.to, m.seen_through, m.escalates, m.from_skips, m.phase) {
                Some(true) => MergeOutcome::Applied,
                Some(false) => MergeOutcome::AlreadyReflected,
                None if id <= self.pruned_through => MergeOutcome::AlreadyReflected,
                None => MergeOutcome::Deferred,
            };
        }
        // 1. Exact occurrence match: either the chain's TAIL is `(from -> to)` and provisional/same
        // timestamp, or an interior occurrence has the exact same `(from, to, at)`. Never match an
        // older committed `A -> B` when a newer `A -> B` commit failed after `A -> B -> A`!
        for chain in self.chains.iter_mut().rev() {
            let len = chain.legs.len();
            let hit = (0..len.saturating_sub(1)).rev().find(|&i| {
                let dst = &chain.legs[i + 1];
                let matches_time = dst.at == m.at || (i + 2 == len && dst.is_provisional());
                chain.legs[i].key == m.from && dst.key == m.to && matches_time
            });
            if let Some(i) = hit {
                let (left, right) = chain.legs.split_at_mut(i + 1);
                return if backfill_leg_pair(&mut left[i], &mut right[0], m.seen_through, m.escalates, m.from_skips, m.phase) {
                    MergeOutcome::Applied
                } else {
                    MergeOutcome::AlreadyReflected
                };
            }
        }
        // 2. A later move starting from `m.to` (e.g. `B -> A` at `t2 >= m.at`) already persisted
        // while `m` (`A -> B` at `t1`) failed to write: prepend `A` before `B` (preserving
        // existing durable leg IDs on `B` and `A`).
        if let Some(ci) = self.chains.iter().rposition(|c| c.legs.first().is_some_and(|l| l.key == m.to && l.at >= m.at)) {
            let from_id = if allocate_durable { self.alloc_move_id() } else { 0 };
            let chain = &mut self.chains[ci];
            let from_leg = MoveLeg {
                id: from_id,
                key: m.from.clone(),
                at: m.at,
                seen_through: m.seen_through,
                escalates: None,
                from_skips: None,
                phase: MovePhase::Committed,
                legacy_provisional: false,
                unpersisted: !allocate_durable,
            };
            if let Some(first) = chain.legs.first_mut() {
                // `first` was previously a chain root (placeholder `MovePhase::Committed` with no
                // incoming move): preserve its durable `id` and install the recovered move's phase
                // directly so pending ownership work (`MovePhase::Transferring`) is never discarded.
                if first.escalates.is_none() && m.escalates.is_some() {
                    first.escalates = m.escalates;
                }
                if first.from_skips.is_none() && m.from_skips.is_some() {
                    first.from_skips = m.from_skips;
                }
                first.legacy_provisional = false;
                first.phase = m.phase;
            }
            chain.legs.insert(0, from_leg);
            return MergeOutcome::Applied;
        }
        // 3. `m.from` is already the active head of a newer chain (`last.at > m.at`): never
        // fabricate a newer move back to `m.to`.
        if self.chains.iter().any(|c| c.legs.last().is_some_and(|l| l.key == m.from && l.at > m.at)) {
            return MergeOutcome::AlreadyReflected;
        }
        if self.record_move_inner(&m.from, &m.to, m.at, m.seen_through, m.escalates, m.from_skips, m.phase, allocate_durable).0 {
            MergeOutcome::Applied
        } else {
            MergeOutcome::AlreadyReflected
        }
    }

    /// The latest explicit move chain containing `key` (by its active head's timestamp).
    fn latest_chain_for(&self, key: &str) -> Option<&MoveChain> {
        self.chains
            .iter()
            .filter(|c| c.legs.iter().any(|l| l.key == key))
            .max_by_key(|c| c.legs.last().map_or(0, |l| l.at))
    }

    /// Most recent prior leg on `account` in `key`'s move chain that still satisfies `exists`
    /// (with its `seen_through` watermark), for returning to an earlier provider/account leg.
    #[cfg(test)]
    pub fn prior_leg_for_account(&self, key: &str, account: &str, exists: impl Fn(&str) -> bool) -> Option<&MoveLeg> {
        let chain = self.latest_chain_for(key)?;
        let idx = chain.legs.iter().rposition(|l| l.key == key)?;
        chain.legs[..idx]
            .iter()
            .rev()
            .find(|l| l.key != key && l.key.split(':').nth(1) == Some(account) && exists(&l.key))
    }

    /// Resolves `key` through explicit `chains` (`legs.len() >= 2`) when `key` belongs to one:
    /// `Some(Some(dest))` when a later live leg exists, `Some(None)` when `key` is already the
    /// active head (or no later leg exists), and `None` when `key` isn't in any multi-leg chain.
    fn chain_moved_to(&self, key: &str, exists: &impl Fn(&str) -> bool) -> Option<Option<String>> {
        let chain = self.latest_chain_for(key).filter(|c| c.legs.len() >= 2)?;
        let idx = chain.legs.iter().rposition(|l| l.key == key)?;
        let dest = chain.legs[idx + 1..]
            .iter()
            .rev()
            .find(|l| l.key != key && exists(&l.key))
            .map(|l| l.key.clone());
        Some(dest)
    }

    /// Durable move-occurrence ID of `key`'s latest visit in `chains`: `Some(0)` when `key` has
    /// not entered any chain yet, `Some(id)` when persisted on disk, and `None` when `key`'s
    /// latest leg exists only in an unpersisted in-memory overlay (not yet durable on disk).
    pub fn current_leg_id_checked(&self, key: &str) -> Option<u64> {
        let Some(leg) = self.latest_chain_for(key).and_then(|c| c.legs.iter().rev().find(|l| l.key == key)) else {
            return Some(0);
        };
        if leg.unpersisted || leg.id == 0 {
            None
        } else {
            Some(leg.id)
        }
    }

    /// Durable move-occurrence ID of `key`'s latest visit in `chains` (or `0` when `key` has not
    /// entered any move chain yet).
    pub fn current_leg_id(&self, key: &str) -> u64 {
        self.current_leg_id_checked(key).unwrap_or(0)
    }

    /// Durable `MoveLeg::id` of the earliest occurrence of `key` in its latest chain that is
    /// followed by an occurrence of `target` (used to migrate legacy `held-messages.json` entries
    /// carrying `deferredTo`, including return hops like `to: B, deferredTo: A` on `A -> B -> A`).
    pub fn leg_id_before_target(&self, key: &str, target: &str) -> Option<u64> {
        let chain = self.latest_chain_for(key)?;
        chain
            .legs
            .iter()
            .enumerate()
            .find(|&(i, l)| {
                l.key == key
                    && !l.unpersisted
                    && l.id > 0
                    && chain.legs[i + 1..].iter().any(|later| later.key == target)
            })
            .map(|(_, l)| l.id)
    }

    /// Durable `MoveLeg::id` corresponding to a legacy vector index `idx` on `key`'s chain (used
    /// to migrate `held-messages.json` entries from before durable move IDs).
    pub fn leg_id_at_index(&self, key: &str, idx: usize) -> Option<u64> {
        match self.latest_chain_for(key) {
            None if idx == 0 => Some(0),
            None => None,
            Some(chain) => chain.legs.get(idx).filter(|l| l.key == key && !l.unpersisted && l.id > 0).map(|l| l.id),
        }
    }

    /// Durable `MoveLeg::id` for a v0.41.0 legacy held entry lacking both `leg` and `deferredTo`,
    /// inferred conservatively from its held timestamp `at`:
    /// - No move history for `key` -> `Some(0)`.
    /// - Strictly before `chain.legs[0].at` -> `Some(0)` (so every move in the chain is checked).
    /// - Strictly after the latest leg's timestamp when `key` is the current head -> `Some(last.id)`.
    /// - Strictly inside a unique leg window `(legs[i].at < at < legs[i+1].at)` for `key` -> `Some(legs[i].id)`.
    /// - Ambiguous boundary or unpersisted leg -> `None` (caller defers conservatively).
    pub fn leg_id_at_time(&self, key: &str, at: i64) -> Option<u64> {
        let Some(chain) = self.latest_chain_for(key) else {
            return Some(0);
        };
        let first = chain.legs.first()?;
        if at < first.at {
            return Some(0);
        }
        let last = chain.legs.last()?;
        if last.key == key && at > last.at {
            return (!last.unpersisted && last.id > 0).then_some(last.id);
        }
        let mut found: Option<u64> = None;
        for (i, leg) in chain.legs.iter().enumerate() {
            if leg.key != key || leg.unpersisted || leg.id == 0 {
                continue;
            }
            let after_start = at > leg.at;
            let before_next = chain.legs.get(i + 1).is_none_or(|next| at < next.at);
            if after_start && before_next {
                if found.is_some() {
                    return None;
                }
                found = Some(leg.id);
            }
        }
        found
    }

    /// Resolves `(key, leg_id)` to `(chain, idx)` when this snapshot contains that exact durable
    /// occurrence.
    /// - `Some(0)` means held before `key` entered any chain: if `key` is now in a chain, starts
    ///   at `key`'s earliest occurrence in that chain; otherwise `Stayed`.
    /// - `Some(id)` (`id > 0`) looks up the unique leg matching `l.id == id && l.key == key`.
    ///   When absent: `id <= pruned_through` means its old chain expired before any surviving
    ///   chain, so resolve from `key`'s earliest occurrence in `latest_chain_for(key)` (catching
    ///   any subsequent moves recorded after pruning), or `Stayed` if none; `id > pruned_through`
    ///   means this snapshot predates `id` (`StaleSnapshot`).
    fn resolve_leg(&self, key: &str, leg_id: Option<u64>) -> std::result::Result<Option<(&MoveChain, usize)>, MoveResolution> {
        match leg_id {
            None => {
                let Some(chain) = self.latest_chain_for(key) else {
                    return Ok(None);
                };
                Ok(chain.legs.iter().rposition(|l| l.key == key).map(|i| (chain, i)))
            }
            Some(0) => {
                let Some(chain) = self.latest_chain_for(key) else {
                    return Ok(None);
                };
                Ok(chain.legs.iter().position(|l| l.key == key).map(|i| (chain, i)))
            }
            Some(id) => {
                for chain in self.chains.iter().rev() {
                    if let Some(i) = chain.legs.iter().position(|l| l.id == id && l.key == key) {
                        return Ok(Some((chain, i)));
                    }
                }
                if id <= self.pruned_through {
                    let Some(chain) = self.latest_chain_for(key) else {
                        return Ok(None);
                    };
                    Ok(chain.legs.iter().position(|l| l.key == key).map(|i| (chain, i)))
                } else {
                    Err(MoveResolution::StaleSnapshot)
                }
            }
        }
    }

    /// Whether hop `i -> i + 1` in `chain` is eligible for deferred permission resolution from
    /// live/archived board state: requires a durable, committed, unresolved destination leg whose
    /// `to` key was NOT revisited later AND either `from_skips` was durably captured at departure
    /// OR `from` was NOT revisited later (so a later visit to `from` with different permissions
    /// cannot misclassify this earlier departure).
    fn hop_eligible(chain: &MoveChain, i: usize) -> bool {
        let Some(prev) = chain.legs.get(i) else { return false };
        let Some(dst) = chain.legs.get(i + 1) else { return false };
        if dst.is_provisional() || dst.unpersisted || dst.id == 0 || dst.escalates.is_some() {
            return false;
        }
        if chain.legs[i + 2..].iter().any(|later| later.key == dst.key) {
            return false;
        }
        dst.from_skips.is_some() || chain.legs[i + 1..].iter().all(|later| later.key != prev.key)
    }

    /// Resolves every move recorded strictly after `(key, leg_id)` in `Store::chains`, combining
    /// the permission-escalation verdict across EVERY intervening leg so a safe second move can
    /// never clear an unresolved first move and an escalating round trip (`A -> B -> A`) is
    /// preserved for messages predating it while fresh messages at the returned head `A` stay
    /// unaffected.
    pub fn moves_from(&self, key: &str, leg_id: Option<u64>) -> MoveResolution {
        let (chain, idx) = match self.resolve_leg(key, leg_id) {
            Ok(Some(found)) => found,
            Ok(None) => return MoveResolution::Stayed,
            Err(res) => return res,
        };
        if idx + 1 >= chain.legs.len() {
            return MoveResolution::Stayed;
        }
        let tail = &chain.legs[idx + 1..];
        if tail.iter().any(MoveLeg::is_provisional) {
            return MoveResolution::Provisional;
        }
        let escalates = if tail.iter().any(|l| l.escalates == Some(true)) {
            Some(true)
        } else if tail.iter().any(|l| l.escalates.is_none()) {
            None
        } else {
            Some(false)
        };
        if tail.iter().any(|l| l.unpersisted) && escalates != Some(true) {
            return MoveResolution::Provisional;
        }
        let last = tail.last().expect("non-empty tail");
        let target = last.key.clone();
        let target_leg_id = (!last.unpersisted && last.id > 0).then_some(last.id);
        MoveResolution::Moved { target, target_leg_id, escalates }
    }

    /// Returns every eligible committed unresolved (`escalates == None`) hop after `(key, leg_id)`.
    pub fn unresolved_hops_from(&self, key: &str, leg_id: Option<u64>) -> Vec<UnresolvedHop> {
        let Ok(Some((chain, idx))) = self.resolve_leg(key, leg_id) else {
            return Vec::new();
        };
        if idx + 1 >= chain.legs.len() || chain.legs[idx + 1..].iter().any(MoveLeg::is_provisional) {
            return Vec::new();
        }
        let mut hops = Vec::new();
        for i in idx..chain.legs.len().saturating_sub(1) {
            if !Self::hop_eligible(chain, i) {
                continue;
            }
            let dst = &chain.legs[i + 1];
            hops.push(UnresolvedHop {
                from: chain.legs[i].key.clone(),
                to: dst.key.clone(),
                leg_id: dst.id,
                from_skips: dst.from_skips,
            });
        }
        hops
    }

    /// Updates ONLY the exact unresolved (`escalates == None`, committed) leg identified by
    /// `hop.leg_id`, rechecking eligibility (`hop_eligible`) under `origins.json`'s write lock so
    /// a concurrent move-back cannot invalidate the evidence.
    pub fn update_leg_escalation(&mut self, hop: &UnresolvedHop, escalates: bool) -> bool {
        self.ensure_move_ids();
        let mut changed = false;
        for chain in &mut self.chains {
            for i in 0..chain.legs.len().saturating_sub(1) {
                if chain.legs[i].key == hop.from
                    && chain.legs[i + 1].key == hop.to
                    && chain.legs[i + 1].id == hop.leg_id
                    && Self::hop_eligible(chain, i)
                {
                    chain.legs[i + 1].escalates = Some(escalates);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Legacy fork-move lookup (for entries written before explicit `chains`), filtered by `exists`.
    pub fn legacy_moved_to_recorded(&self, key: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        if self.latest_chain_for(key).is_some_and(|c| c.legs.len() >= 2) {
            return None;
        }
        self.legacy_moved_to(key, &exists)
    }

    /// The session `key` moved to (start.rs `move_to`, handoff.rs): checked against explicit
    /// ordered `chains` first (surviving expired intermediate hops and move-backs without cycles),
    /// then falling back to legacy `sessions` fork-move entries.
    pub fn moved_to(&self, key: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        if let Some(resolved) = self.chain_moved_to(key, &exists) {
            return match resolved {
                Some(dest) => Some(self.legacy_moved_to(&dest, &exists).unwrap_or(dest)),
                None => None,
            };
        }
        self.legacy_moved_to(key, &exists)
    }

    fn legacy_moved_to(&self, key: &str, exists: &impl Fn(&str) -> bool) -> Option<String> {
        let mut at = key.to_string();
        // Moved back again, a key comes round a second time.
        let mut seen = HashSet::from([at.clone()]);
        loop {
            let next = self.sessions.iter().filter(|(k, e)| e.from == at && self.is_moved_entry(k, e) && !seen.contains(*k) && exists(k)).max_by_key(|(_, e)| e.at);
            let Some((next, _)) = next else { break };
            seen.insert(next.clone());
            at = next.clone();
        }
        (at != key).then_some(at)
    }

    /// `key` followed to the copy it moved to when one satisfying `exists` is there, else `key`.
    pub fn follow_move(&self, key: &str, exists: impl Fn(&str) -> bool) -> String {
        self.moved_to(key, exists).unwrap_or_else(|| key.to_string())
    }

    /// Marks each of `sessions` that moved with the copy it goes on as among them
    /// (`Session::moved_to`), so the windows treat it as the engine does: neither sent to nor
    /// resumed, nor moved again.
    pub fn mark_moves(&self, sessions: &mut [crate::model::Session]) {
        let moves = self.move_index();
        let keys: HashSet<String> = if moves.is_empty() { HashSet::new() } else { sessions.iter().map(|s| s.key.clone()).collect() };
        for s in sessions.iter_mut() {
            s.moved_to = if moves.is_empty() { None } else { moves.moved_to(&s.key, |k| keys.contains(k)) };
        }
    }

    /// Every move (`chains` and legacy `is_moved_entry`), as the session it moved from and its
    /// copy, the oldest first, so one moved on again comes after the move that made it.
    pub fn moves(&self) -> Vec<(String, String)> {
        let mut moves: Vec<(i64, String, String)> = Vec::new();
        let mut seen: HashSet<(String, String)> = HashSet::new();
        for c in &self.chains {
            for pair in c.legs.windows(2) {
                if seen.insert((pair[0].key.clone(), pair[1].key.clone())) {
                    moves.push((pair[1].at, pair[0].key.clone(), pair[1].key.clone()));
                }
            }
        }
        for (k, e) in &self.sessions {
            if self.is_moved_entry(k, e) && seen.insert((e.from.clone(), k.clone())) {
                moves.push((e.at, e.from.clone(), k.clone()));
            }
        }
        moves.sort();
        moves.into_iter().map(|(_, from, to)| (from, to)).collect()
    }

    /// Indexes every move (`chains` and legacy `is_moved_entry`), so callers that follow many keys
    /// against one store don't scan `sessions` or `chains` on every lookup.
    pub fn move_index(&self) -> MoveIndex<'_> {
        let mut by_from: HashMap<&str, Vec<(&str, i64)>> = HashMap::new();
        for (k, e) in &self.sessions {
            if self.is_moved_entry(k, e) {
                by_from.entry(e.from.as_str()).or_default().push((k.as_str(), e.at));
            }
        }
        let mut chain_by_key: HashMap<&str, (usize, i64)> = HashMap::new();
        for (i, c) in self.chains.iter().enumerate() {
            if c.legs.len() < 2 {
                continue;
            }
            let head_at = c.legs.last().map_or(0, |l| l.at);
            for l in &c.legs {
                let replace = chain_by_key.get(l.key.as_str()).is_none_or(|&(_, at)| head_at >= at);
                if replace {
                    chain_by_key.insert(l.key.as_str(), (i, head_at));
                }
            }
        }
        MoveIndex { by_from, chains: &self.chains, chain_by_key }
    }

}

/// Moves out of each session (`Store::moved_to`), indexed by source key and explicit leg chain.
pub struct MoveIndex<'a> {
    by_from: HashMap<&'a str, Vec<(&'a str, i64)>>,
    chains: &'a [MoveChain],
    chain_by_key: HashMap<&'a str, (usize, i64)>,
}

impl<'a> MoveIndex<'a> {
    pub fn is_empty(&self) -> bool {
        self.by_from.is_empty() && self.chain_by_key.is_empty()
    }

    /// Same result as `Store::moved_to`, without scanning every origin on each lookup.
    pub fn moved_to(&self, key: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        if let Some(&(ci, _)) = self.chain_by_key.get(key) {
            let legs = &self.chains[ci].legs;
            let idx = legs.iter().rposition(|l| l.key == key)?;
            let dest = legs[idx + 1..]
                .iter()
                .rev()
                .find(|l| l.key != key && exists(&l.key))
                .map(|l| l.key.as_str());
            return match dest {
                Some(d) => Some(self.legacy_moved_to(d, &exists).unwrap_or_else(|| d.to_string())),
                None => None,
            };
        }
        self.legacy_moved_to(key, &exists)
    }

    fn legacy_moved_to(&self, key: &str, exists: &impl Fn(&str) -> bool) -> Option<String> {
        let first = self.by_from.get(key)?;
        let mut at = key;
        let mut seen: Option<HashSet<&str>> = None;
        let mut step = first;
        loop {
            let next = step.iter().filter(|&&(k, _)| k != key && seen.as_ref().is_none_or(|s| !s.contains(k)) && exists(k)).max_by_key(|&&(_, t)| t);
            let Some(&(next, _)) = next else { break };
            if at != key {
                seen.get_or_insert_with(|| HashSet::from([key, at])).insert(next);
            }
            at = next;
            match self.by_from.get(at) {
                Some(more) => step = more,
                None => break,
            }
        }
        (at != key).then(|| at.to_string())
    }

    /// `key` followed to the copy it moved to when one satisfying `exists` is there, else `key`.
    pub fn follow(&self, key: &str, exists: impl Fn(&str) -> bool) -> String {
        self.moved_to(key, exists).unwrap_or_else(|| key.to_string())
    }

    /// The start the session `key` goes on with when a move made it: the start of a session it
    /// moved from (`aliases`), as `origin` says how each came about. A move carries the work on,
    /// so what started the session it left started the copy too, as a copy a wake made carries
    /// its start (`Store::carry_start`). A fork you made, or a handoff that kept its session
    /// open, is work of its own and carries none.
    pub fn carried_start(&self, key: &str, origin: impl Fn(&str) -> Option<SessionOrigin>) -> Option<SessionOrigin> {
        self.aliases(key).into_iter().filter_map(|k| origin(k)).find(|o| o.how == OriginHow::Started)
    }

    /// Every predecessor session key that `moved_to` could forward into `key`: legs before `key`
    /// in the latest explicit chain containing it, plus incoming legacy fork-move hops (`by_from`).
    /// Used so helper report suppression (`helpers.rs`) recognizes messages sent to any alias that
    /// `moved_to` forwards from without matching sibling forks or dead forward legs.
    pub fn aliases(&self, key: &str) -> Vec<&'a str> {
        let mut seen: HashSet<&str> = HashSet::from([key]);
        let mut out: Vec<&'a str> = Vec::new();
        let mut queue: Vec<&str> = vec![key];
        while let Some(cur) = queue.pop() {
            if let Some(&(ci, _)) = self.chain_by_key.get(cur) {
                let legs = &self.chains[ci].legs;
                if let Some(idx) = legs.iter().rposition(|l| l.key == cur) {
                    for leg in &legs[..idx] {
                        let k = leg.key.as_str();
                        if seen.insert(k) {
                            out.push(k);
                            queue.push(k);
                        }
                    }
                }
            }
            for (&from, nexts) in &self.by_from {
                if nexts.iter().any(|&(to, _)| to == cur) && seen.insert(from) {
                    out.push(from);
                    queue.push(from);
                }
            }
        }
        out
    }
}

/// Whether a fork from session `from` to `to` is a move: into another account (same harness or
/// cross-provider). The windows tell it the same way (lineage.ts `kinHow`).
pub fn is_move(from: &str, to: &str) -> bool {
    fn whose(key: &str) -> (&str, &str) {
        let mut parts = key.splitn(3, ':');
        (parts.next().unwrap_or_default(), parts.next().unwrap_or_default())
    }
    let ((from_harness, from_account), (to_harness, to_account)) = (whose(from), whose(to));
    !from_harness.is_empty() && !from_account.is_empty() && !to_harness.is_empty() && !to_account.is_empty() && (from_harness != to_harness || from_account != to_account)
}

