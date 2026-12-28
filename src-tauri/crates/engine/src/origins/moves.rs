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
/// - `Superseded`: an explicit unarchive or `B -> A` reactivation superseded retiring this leg's source.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveState {
    #[default]
    Pending,
    ArchivedInHarness,
    OnlyHere,
    Superseded,
}

impl ArchiveState {
    pub fn is_pending(self) -> bool {
        self == Self::Pending
    }

    pub fn effective_only_here(self, fallback: bool) -> bool {
        match self {
            Self::ArchivedInHarness | Self::Superseded => false,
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
        /// Canonical native-archive outcome (`Pending` until archived in harness or kept `OnlyHere`).
        #[serde(default)]
        archive: ArchiveState,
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
            archive,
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

    /// Monotonically advances `self` toward `Committed`, preserving transfer flags when merging
    /// two `Transferring` states (`archive` settles monotonically from `Pending` to its recorded
    /// `ArchivedInHarness` or `OnlyHere` outcome, and `awaiting_commit` clears once settled).
    pub(super) fn advance_to(&mut self, next: MovePhase) -> bool {
        if let (
            Self::Transferring { was_pinned, only_here, archive, awaiting_commit },
            Self::Transferring { was_pinned: nw, only_here: no, archive: narch, awaiting_commit: na },
        ) = (&mut *self, next)
        {
            let before = (*was_pinned, *only_here, *archive, *awaiting_commit);
            let merged_a = match (*archive, narch) {
                (ArchiveState::Pending, other) => other,
                (_, ArchiveState::Superseded) => ArchiveState::Superseded,
                (settled, _) => settled,
            };
            *was_pinned |= nw;
            *archive = merged_a;
            *only_here = merged_a.effective_only_here(*only_here || no);
            *awaiting_commit &= na;
            return (*was_pinned, *only_here, *archive, *awaiting_commit) != before;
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

/// Which endpoint supplied the evidence for a `Safe` (`escalates = Some(false)`) verdict, so the
/// write-lock revisit check can accept destination-proven safety (`!to_revisited`) even when
/// `from` was revisited with no recorded departure `from_skips`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeBasis {
    /// Source already skipped permission prompts at departure.
    Source,
    /// Unchanged destination demonstrably requires permission prompts (non-bypass).
    Destination,
}

/// A specific unresolved (`escalates == None`) hop `(from -> to)` identified by its durable
/// destination `leg_id` (plus departure `from_skips`, whether `from` was revisited later, and
/// whether `ArchivedIndex` evidence for `to` unambiguously belongs to this visit).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedHop {
    pub from: String,
    pub to: String,
    pub leg_id: u64,
    pub from_skips: Option<bool>,
    pub from_revisited: bool,
    pub allow_archived_copy: bool,
}

/// Departure and revisit context for an exact move leg (`Store::leg_escalation_context`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegEscalationContext {
    pub from_skips: Option<bool>,
    pub from_revisited: bool,
    pub to_revisited: bool,
    /// True ONLY when `copy` is no longer the active head and has neither an earlier nor a later
    /// visit in the chain, so `ArchivedIndex::get(copy)` unambiguously describes this exact visit.
    pub allow_archived_copy: bool,
}

/// Durable identity of an in-flight pre-launch terminal move (`MovePhase::Launching`), binding
/// late launch confirmation to BOTH the provisional destination leg (`leg_id`) and the departing
/// source occurrence (`source_leg_id`) so an expired launch can never supersede an intervening move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchLeg {
    pub source_leg_id: u64,
    pub leg_id: u64,
}

/// Outcome of confirming a pre-launch (`MovePhase::Launching`) terminal move once its terminal opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmHandoff {
    /// Move leg is durably confirmed (or already committed) with its exact durable ID.
    Confirmed(u64),
    /// Provisional launch was already superseded (expired and another move took over, or pruned);
    /// caller MUST NOT close the source or fall back to endpoint-based handover.
    Superseded,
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

/// Lookup result for an exact durable `leg_id` in `Store::chains`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegLookup {
    /// Active `Transferring` or `Launching` leg with its durable ID, archive state, and whether
    /// retiring/archiving `from` is still safe (`retire_source`).
    Active { leg_id: u64, archive: ArchiveState, retire_source: bool },
    /// Leg already reached `MovePhase::Committed`, was pruned, or was rolled back: caller must
    /// treat it as finished without creating a phantom move or rewriting `SeenState::only_here`.
    Finished,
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
                if let MovePhase::Transferring { was_pinned, only_here, archive, .. } = dst.phase {
                    let src_key = &c.legs[i - 1].key;
                    let retire_source = archive != ArchiveState::Superseded && !c.legs[i..].iter().any(|l| l.phase != MovePhase::Launching && &l.key == src_key);
                    out.push(ResolvedHandover {
                        leg_id: dst.id,
                        chain_idx: ci,
                        from: src_key.clone(),
                        copy: dst.key.clone(),
                        head: head.clone(),
                        was_pinned,
                        only_here: archive.effective_only_here(only_here),
                        archive,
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
                if matches!(c.legs[idx].phase, MovePhase::Transferring { archive: ArchiveState::Superseded, .. }) {
                    return false;
                }
                let src_key = &c.legs[idx - 1].key;
                return !c.legs[idx..].iter().any(|l| l.phase != MovePhase::Launching && &l.key == src_key);
            }
        }
        false
    }

    /// Exact lookup of durable `leg_id` in `Store::chains`: distinguishes an active
    /// `Launching`/`Transferring` leg from one already `Committed`, pruned, or rolled back without
    /// ever inferring identity from endpoints (so a delayed `BeginHandOver(A, B, Some(id))` after
    /// `A -> B -> A` committed never creates a phantom move or retires active `A`).
    pub fn leg_lookup_by_id(&self, leg_id: u64) -> LegLookup {
        if leg_id == 0 {
            return LegLookup::Finished;
        }
        for c in self.chains.iter().rev() {
            if let Some(i) = c.legs.iter().position(|l| !l.unpersisted && l.id == leg_id) {
                if i < 1 {
                    return LegLookup::Finished;
                }
                let src_key = &c.legs[i - 1].key;
                let dst = &c.legs[i];
                let retire_source = !c.legs[i..].iter().any(|l| l.phase != MovePhase::Launching && &l.key == src_key);
                return match dst.phase {
                    MovePhase::Committed => LegLookup::Finished,
                    MovePhase::Launching => LegLookup::Active { leg_id, archive: ArchiveState::Pending, retire_source },
                    MovePhase::Transferring { archive, .. } => {
                        LegLookup::Active { leg_id, archive, retire_source: retire_source && archive != ArchiveState::Superseded }
                    }
                };
            }
        }
        LegLookup::Finished
    }

    /// Latest confirmed (non-`Launching`) head of the latest chain containing `key`, if any.
    pub fn confirmed_head_for(&self, key: &str) -> Option<String> {
        let chain = self.latest_chain_for(key)?;
        chain.legs.iter().rev().find(|l| l.phase != MovePhase::Launching).map(|l| l.key.clone())
    }

    /// Departure and revisit context for exact leg `leg_id` so replaying an earlier leg never
    /// overwrites its departure evidence, uses a later revisit's mode, or reads an earlier
    /// archived visit of `copy` during a move-back (`A -> B -> A`).
    pub fn leg_escalation_context(&self, leg_id: u64) -> Option<LegEscalationContext> {
        for c in self.chains.iter().rev() {
            if let Some(idx) = c.legs.iter().position(|l| l.id == leg_id) {
                if idx < 1 {
                    return None;
                }
                let src = &c.legs[idx - 1];
                let dst = &c.legs[idx];
                let before = &c.legs[..idx];
                let after = &c.legs[idx + 1..];
                let from_revisited = after.iter().any(|l| l.key == src.key);
                let to_visited_before = before.iter().any(|l| l.key == dst.key);
                let to_revisited = after.iter().any(|l| l.key == dst.key);
                let to_is_head = after.iter().all(|l| l.phase == MovePhase::Launching);
                let allow_archived_copy = !to_is_head && !to_visited_before && !to_revisited;
                return Some(LegEscalationContext {
                    from_skips: dst.from_skips,
                    from_revisited,
                    to_revisited,
                    allow_archived_copy,
                });
            }
        }
        None
    }

    /// Durably marks any pending `MovePhase::Transferring` leg whose departing source is in `keys`
    /// as `ArchiveState::Superseded` (used when the user explicitly unarchives a session so
    /// neither retry backoff nor a server restart ever re-archives it).
    pub fn supersede_pending_archives_for(&mut self, keys: &[String]) -> bool {
        if keys.is_empty() {
            return false;
        }
        self.ensure_move_ids();
        let mut changed = false;
        for chain in &mut self.chains {
            for i in 1..chain.legs.len() {
                if !keys.iter().any(|k| k == &chain.legs[i - 1].key) {
                    continue;
                }
                if let MovePhase::Transferring { only_here, archive, .. } = &mut chain.legs[i].phase {
                    if *archive != ArchiveState::Superseded {
                        *archive = ArchiveState::Superseded;
                        *only_here = false;
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Looks up the departing source leg's durable ID immediately preceding `leg_id`.
    pub fn source_leg_id_of(&self, leg_id: u64) -> Option<u64> {
        for c in self.chains.iter().rev() {
            if let Some(idx) = c.legs.iter().position(|l| l.id == leg_id) {
                if idx >= 1 && c.legs[idx - 1].id > 0 {
                    return Some(c.legs[idx - 1].id);
                }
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

    /// Promotes a provisional `MovePhase::Launching` leg to confirmed `Transferring`, or if an
    /// external process already expired the provisional tail past `LAUNCHING_TIMEOUT_MS` while
    /// `in_terminal` was outstanding, re-records the confirmed `Transferring` leg ONLY while its
    /// original departing `source_leg_id` is STILL the chain head (rejecting with `Superseded` if
    /// an intervening move already took over or the leg was pruned).
    pub fn confirm_handoff_leg(
        &mut self,
        from: &str,
        copy: &str,
        launch: Option<LaunchLeg>,
        at: i64,
        seen_through: Option<i64>,
        was_pinned: bool,
    ) -> (bool, ConfirmHandoff) {
        let Some(launch) = launch.filter(|l| l.leg_id > 0) else {
            return (false, ConfirmHandoff::Superseded);
        };
        let phase = MovePhase::transferring(was_pinned, false, ArchiveState::Pending, true);
        let (changed, id) = self.record_move_with_source_phase(Some(launch.leg_id), from, copy, at, seen_through, None, None, false, phase);
        if let Some(existing) = id {
            return (changed, ConfirmHandoff::Confirmed(existing));
        }
        if launch.leg_id <= self.pruned_through || launch.source_leg_id == 0 {
            return (false, ConfirmHandoff::Superseded);
        }
        self.ensure_move_ids();
        let source_still_head = self.chains.iter().rev().any(|c| {
            c.legs.last().is_some_and(|last| last.id == launch.source_leg_id && last.key == from)
        });
        if !source_still_head {
            return (false, ConfirmHandoff::Superseded);
        }
        let entry = Entry { from: from.to_string(), how: OriginHow::Fork, at, helper: false, report: false, known: true };
        self.sessions.insert(copy.to_string(), entry);
        self.kept.remove(copy);
        let (re_changed, new_id) = self.record_move_phase(from, copy, at, seen_through, phase);
        match new_id {
            Some(id) => (re_changed || true, ConfirmHandoff::Confirmed(id)),
            None => (false, ConfirmHandoff::Superseded),
        }
    }

    /// Reconciles persisted `MovePhase::Launching` legs after a server stop between pre-launch
    /// note and `confirm_handoff`:
    /// - If `copy_exists(&copy)` is true (independent launch evidence on the board), promotes the
    ///   leg to `MovePhase::Transferring { archive: Pending, awaiting_commit: true }` so handover
    ///   finishes.
    /// - Otherwise, once `now - leg.at > LAUNCHING_TIMEOUT_MS`, rolls back ONLY an unconfirmed
    ///   chain tail (`i + 1 == chain.legs.len()`) with no dependent leg, preserving the source
    ///   leg's durable anchor and only removing `sessions`/`kept` when no other leg uses that key.
    #[cfg(test)]
    pub fn reconcile_launching(&mut self, copy_exists: impl Fn(&str) -> bool, now: i64) -> bool {
        self.reconcile_launching_with(copy_exists, |_| false, now)
    }

    pub fn reconcile_launching_with(
        &mut self,
        copy_exists: impl Fn(&str) -> bool,
        in_flight: impl Fn(u64) -> bool,
        now: i64,
    ) -> bool {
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
                } else if i + 1 == chain.legs.len() && !in_flight(chain.legs[i].id) && now - chain.legs[i].at > LAUNCHING_TIMEOUT_MS {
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
        safe_by_destination: bool,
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
                Some(false) if safe_by_destination => (!to_revisited).then_some(false),
                Some(false) if effective_from_skips == Some(false) => None,
                Some(false) if to_revisited && effective_from_skips != Some(true) => None,
                Some(false) if from_revisited && existing_from_skips != Some(true) => None,
                other => other,
            };
            let (left, right) = chain.legs.split_at_mut(idx);
            return Some(backfill_leg_pair(&mut left[idx - 1], &mut right[0], seen_through, safe_escalates, safe_from_skips, phase));
        }
        None
    }

    /// Like `record_move_with`, also capturing whether `from` skipped permission prompts at
    /// departure time (`from_skips`), whether a `Safe` verdict was proven by an unchanged
    /// non-bypass destination (`safe_by_destination`), and advancing the leg to `phase`.
    /// When `existing_leg_id` is `Some(id)`, updates that exact leg IN PLACE without duplicating.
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
        safe_by_destination: bool,
        phase: MovePhase,
    ) -> (bool, Option<u64>) {
        if let Some(id) = existing_leg_id {
            self.ensure_move_ids();
            return match self.update_exact_leg_revisit_safe(id, from, to, seen_through, escalates, from_skips, safe_by_destination, phase) {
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
        self.record_move_with_source_phase(None, from, to, at, seen_through, escalates, from_skips, false, MovePhase::Committed).0
    }

    /// Records the native-harness archive outcome (`ArchivedInHarness` or `OnlyHere`) on `leg_id`
    /// and aligns `only_here` with it so the next completion pass preserves the exact visibility.
    pub fn mark_handover_archived_leg(&mut self, leg_id: u64, state: ArchiveState) -> bool {
        self.ensure_move_ids();
        for chain in self.chains.iter_mut().rev() {
            if let Some(leg) = chain.legs.iter_mut().find(|l| l.id == leg_id) {
                if let MovePhase::Transferring { only_here, archive, .. } = &mut leg.phase {
                    if archive.is_pending() && !state.is_pending() {
                        *archive = state;
                        *only_here = state.effective_only_here(*only_here);
                        return true;
                    }
                }
                return false;
            }
        }
        false
    }

    /// Marks ownership handover complete (`MovePhase::Committed`) for exact durable `leg_id`.
    /// Never matches by endpoints so a transient write failure on an earlier leg can never commit
    /// a later move sharing the same endpoints (`A -> B -> A -> B`).
    pub fn complete_handover_leg(&mut self, leg_id: u64) -> bool {
        if leg_id == 0 {
            return false;
        }
        self.ensure_move_ids();
        for chain in self.chains.iter_mut().rev() {
            if let Some(leg) = chain.legs.iter_mut().find(|l| !l.unpersisted && l.id == leg_id) {
                return leg.phase.advance_to(MovePhase::Committed);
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
        changed |= self.seen.remove(key);
        changed |= self.unseen.remove(key);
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
            return match self.update_exact_leg_revisit_safe(id, &m.from, &m.to, m.seen_through, m.escalates, m.from_skips, m.safe_by_destination, m.phase) {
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

    /// A background resume can replace a session with a copy. A grant can follow it only
    /// when every copy's launcher named its key and ownership actually changed hands.
    /// Neither a fork alone nor a pending start matched by time proves both.
    pub(crate) fn confirmed_copy(&self, start: &str, current: &str) -> bool {
        let Some(chain) = self.latest_chain_for(start) else { return false };
        let legs = &chain.legs;
        legs.first().is_some_and(|l| l.key == start)
            && legs.last().is_some_and(|l| l.key == current)
            && legs.iter().all(|l| l.phase.is_committed() && !l.unpersisted && !self.deferred_sources.contains(&l.key))
            && legs.windows(2).all(|pair| {
                let (from, copy) = (&pair[0].key, &pair[1]);
                copy.escalates == Some(false) && !is_move(from, &copy.key)
                    && self.sessions.get(&copy.key).is_some_and(|e| e.known && e.how == OriginHow::Fork && e.from == *from)
            })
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
    /// `to` key was NOT revisited later (so even when `from` was revisited with `from_skips = None`,
    /// an unchanged destination `to` can still establish `Safe` by destination or `Escalates`).
    fn hop_eligible(chain: &MoveChain, i: usize) -> bool {
        let Some(dst) = chain.legs.get(i + 1) else { return false };
        if dst.is_provisional() || dst.unpersisted || dst.id == 0 || dst.escalates.is_some() {
            return false;
        }
        !chain.legs[i + 2..].iter().any(|later| later.key == dst.key)
    }

    /// Resolves every move recorded strictly after `(key, leg_id)` in `Store::chains`, combining
    /// the permission-escalation verdict across EVERY intervening leg so a safe second move can
    /// never clear an unresolved first move and an escalating round trip (`A -> B -> A`) is
    /// preserved for messages predating it while fresh messages at the returned head `A` stay
    /// unaffected.
    pub fn moves_from(&self, key: &str, leg_id: Option<u64>) -> MoveResolution {
        let (chain, idx) = match self.resolve_leg(key, leg_id) {
            Ok(Some(found)) => found,
            Ok(None) => {
                return if self.deferred_sources.contains(key) {
                    MoveResolution::StaleSnapshot
                } else {
                    MoveResolution::Stayed
                };
            }
            Err(res) => return res,
        };
        if chain.legs[idx..].iter().any(|l| self.deferred_sources.contains(&l.key)) {
            return MoveResolution::StaleSnapshot;
        }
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
            let src = &chain.legs[i];
            let dst = &chain.legs[i + 1];
            let from_revisited = chain.legs[i + 2..].iter().any(|later| later.key == src.key);
            let to_visited_before = chain.legs[..=i].iter().any(|prev| prev.key == dst.key);
            let to_is_head = chain.legs[i + 2..].iter().all(|later| later.phase == MovePhase::Launching);
            let allow_archived_copy = !to_is_head && !to_visited_before;
            hops.push(UnresolvedHop {
                from: src.key.clone(),
                to: dst.key.clone(),
                leg_id: dst.id,
                from_skips: dst.from_skips,
                from_revisited,
                allow_archived_copy,
            });
        }
        hops
    }

    /// Updates ONLY the exact unresolved (`escalates == None`, committed) leg identified by
    /// `hop.leg_id`, rechecking revisit eligibility under `origins.json`'s write lock so a
    /// concurrent move-back cannot let a source-based `Safe` verdict slip through while still
    /// accepting a destination-proven `Safe` verdict (`safe_by_destination`) when `to` is unchanged.
    pub fn update_leg_escalation(&mut self, hop: &UnresolvedHop, escalates: bool, safe_by_destination: bool) -> bool {
        self.ensure_move_ids();
        let mut changed = false;
        for chain in &mut self.chains {
            for i in 0..chain.legs.len().saturating_sub(1) {
                if chain.legs[i].key == hop.from
                    && chain.legs[i + 1].key == hop.to
                    && chain.legs[i + 1].id == hop.leg_id
                    && Self::hop_eligible(chain, i)
                {
                    let from_revisited = chain.legs[i + 2..].iter().any(|later| later.key == hop.from);
                    let recorded_from_skips = chain.legs[i + 1].from_skips;
                    if !escalates && !safe_by_destination && (recorded_from_skips == Some(false) || (from_revisited && recorded_from_skips != Some(true))) {
                        continue;
                    }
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

    /// The account a move of session `key` still waits to show its copy under (`pending_handoff`):
    /// a copy that names itself only once it has started (Codex). In a terminal that can be long
    /// after, its harness stopped on a screen of its own, and it's waited for as long as its start
    /// is: its line under the session offers to stop it, and one whose process ended is let go
    /// (starting.rs). Nothing says when any other start was given up on (the Claude app's, which
    /// waits for your Return), so one counts for its first moments only.
    pub fn moving_out(&self, key: &str, now: i64) -> Option<&str> {
        self.waiting()
            .filter(|p| p.from == key && self.handovers.get(&p.at).is_some_and(|h| !h.keep))
            .find(|p| p.in_terminal(now) || now - p.at < LAUNCHING_TIMEOUT_MS)
            .map(|p| p.account.as_str())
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
    #[cfg(test)]
    pub fn mark_moves(&self, sessions: &mut [crate::model::Session]) {
        let moves = self.move_index();
        let keys: HashSet<String> = if moves.is_empty() { HashSet::new() } else { sessions.iter().map(|s| s.key.clone()).collect() };
        Self::mark_moves_with(&moves, &keys, sessions);
    }

    /// Marks each session's `moved_to` using a prebuilt `MoveIndex` and key set.
    pub fn mark_moves_with(moves: &MoveIndex, keys: &HashSet<String>, sessions: &mut [crate::model::Session]) {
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

