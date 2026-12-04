//! Where sessions came from, as Codealong saw it happen: a session whose agent ran `codealong
//! start` (with `--helper`, a helper of it: `Session::helper`, told of with `--report`), and a
//! fork made from Codealong. The harnesses write most forks down themselves (claude/registry.rs's
//! `Forks`, Codex's `forked_from_id`, OpenCode's `fork_session_id`), but nothing records which
//! session ran the command that started another, nor Claude Code's fork into a
//! terminal (`--resume --fork-session`), whose transcript doesn't say. Nor which session started
//! a headless run, which the engine finds by the run's process while it runs and notes here once
//! the run has ended (`ended_runs`). Kept in `origins.json` next to the config; the engine reads
//! it again when it changes (`current`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::support_dir;
use crate::model::{OriginHow, SessionOrigin};
use crate::store;
use crate::todos::Lanes;

/// How long a start whose session wasn't known waits for the next new session of its account in
/// its worktree.
const PENDING_MS: i64 = 30 * 60 * 1000;
/// How long after that a start with a prompt still waits for a session that opens with it, run by
/// a process that began as the start did. A terminal UI can stop on a screen of its own before it
/// makes its session, until you answer it: a Codex helper started in a terminal sat on one for 66
/// minutes and was never its session's (2026-10-14; codex.md has the screens). Its process began
/// two seconds before the start was noted, and that and the prompt say it's the one, however late.
const PROMPTED_MS: i64 = 24 * 60 * 60 * 1000;
/// How long after a start its harness's process can begin: the terminal opens a tab and its shell
/// starts first, slowly on a busy Mac. A stuck start's terminal is found by when its process began
/// too (starting.rs `process_of`).
pub(crate) const LAUNCH_MS: i64 = 5 * 60 * 1000;
/// How long a start in a terminal goes without its session before it's said to be stuck: its
/// harness's UI makes one within seconds of its prompt, unless it waits on a screen of its own.
pub(crate) const STUCK_MS: i64 = 3 * 60 * 1000;
/// A session that says it started a little before the start was asked for can still be it.
pub(crate) const PENDING_SLACK_MS: i64 = 60 * 1000;
/// Entries are kept this long. Claude Code deletes transcripts after about 30 days.
const KEEP_MS: i64 = 90 * 24 * 60 * 60 * 1000;

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of where sessions came from";

#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
pub struct Store {
    /// By the key of the session that came from another.
    #[serde(default)]
    pub sessions: BTreeMap<String, Entry>,
    /// Starts whose session's key wasn't known as they started (an app or OpenCode picks it),
    /// waiting for the first new session of theirs to show up (`resolve`).
    #[serde(default)]
    pub pending: Vec<Pending>,
    /// Helpers among `sessions` whose session was told they hadn't shown up (helpers.rs
    /// `News::Unseen`), so a server started since doesn't tell it again (`told_unseen`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub unseen: std::collections::BTreeSet<String>,
    /// Sessions created by a non-destructive handoff (`keep: true`): they stay linked to their
    /// source via `OriginHow::Fork`, without marking the source as moved or blocking sends to it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub kept: std::collections::BTreeSet<String>,
    /// Pending handoffs whose target harness picks its own session ID (keyed by `Pending::at`):
    /// once `resolve` matches the new session, either marks it kept or returns a `ResolvedHandover`
    /// so the engine transfers ownership from `from` to the new session.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub handovers: BTreeMap<i64, PendingHandover>,
    /// Ordered leg chains of moved sessions (borrowed from Orca's `providerHandleChain` / T3
    /// Code's `ProviderThread`): each chain's last leg is the active head, move-backs (`A → B → A`)
    /// append cleanly without cycles, same-account moves are represented directly, and an expired
    /// intermediate leg never breaks resolution to a live tail leg.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chains: Vec<MoveChain>,
    /// Next durable monotonic `MoveLeg::id` to allocate (`>= 1`).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub next_move_id: u64,
    /// Highest `MoveLeg::id` ever removed by `Store::prune`: any held message referencing a
    /// missing `leg_id <= pruned_through` belonged to an expired chain predating surviving chains,
    /// while `leg_id > pruned_through` indicates an older snapshot (`StaleSnapshot`).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub pruned_through: u64,
    /// Legacy side table from earlier builds before `MoveLeg::phase` unified the move lifecycle;
    /// migrated onto matching legs in `ensure_move_ids` and never serialized back.
    #[serde(default, rename = "committing_handovers", skip_serializing)]
    pub legacy_committing_handovers: Vec<ResolvedHandover>,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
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
    /// two `Transferring` states.
    fn advance_to(&mut self, next: MovePhase) -> bool {
        if let (
            Self::Transferring { was_pinned, only_here, awaiting_commit },
            Self::Transferring { was_pinned: nw, only_here: no, awaiting_commit: na },
        ) = (&mut *self, next)
        {
            let before = (*was_pinned, *only_here, *awaiting_commit);
            *was_pinned |= nw;
            *only_here |= no;
            *awaiting_commit &= na;
            return (*was_pinned, *only_here, *awaiting_commit) != before;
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
    pub from: String,
    pub copy: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub was_pinned: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_here: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Entry {
    pub from: String,
    pub how: OriginHow,
    pub at: i64,
    /// Started as a helper of `from` (`codealong start --helper`): it works for that session's
    /// agent, not for you.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper: bool,
    /// A helper whose session is told when its turn ends or it waits on its user
    /// (`codealong start --helper --report`, helpers.rs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// The start that made it said which session it made, so this is that session for sure;
    /// a pending start's match (`resolve`) is only likely. A helper's messages to its session
    /// skip that session's hold only when it is (send.rs `from_its_helper`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub known: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub from: String,
    pub how: OriginHow,
    /// The worktree it started in.
    pub lane: String,
    pub account: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper: bool,
    /// A helper whose session is told when its turn ends or it waits on its user
    /// (`codealong start --helper --report`, helpers.rs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// How its prompt opens, as a harness records a prompt (`opening`), when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
    /// Started in a terminal, whose UI can stop on a screen of its own before it makes its
    /// session (`stuck`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
}

impl Pending {
    /// How long it waits: a start in a terminal with a prompt waits a day, for a session that
    /// opens with it once its terminal UI's prompt is answered; any other start (a background
    /// service like `claude --bg`, a desktop app, or a blank terminal) waits half an hour.
    fn waits(&self) -> i64 {
        if self.terminal && self.opens.is_some() { PROMPTED_MS } else { PENDING_MS }
    }

    /// Started in a terminal with a prompt and still waited for: its UI can stop on a screen of
    /// its own before it makes its session, whose terminal is read for it (starting.rs
    /// `Screens`). One started without a prompt makes no session until someone types one.
    pub fn in_terminal(&self, now: i64) -> bool {
        self.terminal && self.opens.is_some() && now - self.at <= self.waits()
    }

    /// Waiting in a terminal (`in_terminal`) `STUCK_MS` or more without its session: its UI is
    /// likely on a screen of its own (Codex's review of a repo's hooks, its update offer, its
    /// question about its background server), which nobody sees in a terminal behind your
    /// windows, and which Codealong can't answer.
    pub fn stuck(&self, now: i64) -> bool {
        self.in_terminal(now) && now - self.at >= STUCK_MS
    }

    /// How many whole minutes ago it was started.
    pub fn minutes(&self, now: i64) -> i64 {
        (now - self.at).max(0) / 60_000
    }
}

/// How a prompt opens, as the harnesses' readers keep one (`Session::first_prompt`,
/// `last_prompt`): its first line, cut short.
pub fn opening(prompt: &str) -> Option<String> {
    Some(crate::util::one_line(prompt, 140)).filter(|o| !o.is_empty())
}

impl Store {
    /// Where the session with this key came from.
    pub fn origin_of(&self, key: &str) -> Option<SessionOrigin> {
        self.sessions.get(key).map(|e| SessionOrigin { key: e.from.clone(), how: e.how })
    }

    /// The session the session with this key is a helper of, when it was started as one (or
    /// forked from one), and whether that session is told what it does.
    pub fn helper_of(&self, key: &str) -> Option<(&str, bool)> {
        let mut at = key;
        let mut seen = HashSet::new();
        while seen.insert(at) {
            let e = self.sessions.get(at)?;
            if e.helper {
                return Some((e.from.as_str(), e.report));
            }
            if e.how != OriginHow::Fork {
                return None;
            }
            at = e.from.as_str();
        }
        None
    }

    /// The session the session with this key was started as a helper of (or forked from such a
    /// helper), when the start that made it said which session it made (`Entry::known`), not when
    /// it was only matched later. Made your own since, it's still noted here; the board says it
    /// helps no more.
    pub fn known_helper_of(&self, key: &str) -> Option<&str> {
        let mut at = key;
        let mut seen = HashSet::new();
        while seen.insert(at) {
            let e = self.sessions.get(at)?;
            if e.helper {
                return e.known.then_some(e.from.as_str());
            }
            if e.how != OriginHow::Fork || !e.known {
                return None;
            }
            at = e.from.as_str();
        }
        None
    }

    /// The session whose agent started the session with this key (`codealong start`, a helper or
    /// not), or the one it moved from (a move carries its start, `MoveIndex::carried_start`),
    /// when the start said which session it made (`Entry::known`). A session that isn't running
    /// is resumed for a message from one it started this way, or from the one that started it
    /// (send.rs `wakes`).
    pub fn known_starter_of(&self, key: &str) -> Option<&str> {
        let started = |k: &str| self.sessions.get(k).filter(|e| e.how == OriginHow::Started);
        let entry = started(key).or_else(|| self.move_index().aliases(key).into_iter().find_map(started))?;
        entry.known.then_some(entry.from.as_str())
    }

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
            let phase = MovePhase::Transferring { was_pinned: h.was_pinned, only_here: true, awaiting_commit: true };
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
    /// completed (`MovePhase::Transferring`), in chronological order.
    pub fn pending_handovers(&self) -> Vec<ResolvedHandover> {
        let mut out = Vec::new();
        for c in &self.chains {
            for i in 1..c.legs.len() {
                let dst = &c.legs[i];
                if dst.unpersisted {
                    continue;
                }
                if let MovePhase::Transferring { was_pinned, only_here, .. } = dst.phase {
                    out.push(ResolvedHandover {
                        leg_id: dst.id,
                        from: c.legs[i - 1].key.clone(),
                        copy: dst.key.clone(),
                        was_pinned,
                        only_here,
                    });
                }
            }
        }
        out
    }

    /// Whether any persisted move leg still needs ownership handover (`MovePhase::Transferring`).
    pub fn has_pending_handovers(&self) -> bool {
        self.chains.iter().any(|c| {
            c.legs.iter().skip(1).any(|l| !l.unpersisted && matches!(l.phase, MovePhase::Transferring { .. }))
        })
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

    /// Like `record_move_with`, also capturing whether `from` skipped permission prompts at
    /// departure time (`from_skips`) and advancing the leg to `phase` (e.g.
    /// `MovePhase::Transferring { awaiting_commit: false, .. }` during `hand_over_session`).
    #[allow(clippy::too_many_arguments)]
    pub fn record_move_with_source_phase(
        &mut self,
        from: &str,
        to: &str,
        at: i64,
        seen_through: Option<i64>,
        escalates: Option<bool>,
        from_skips: Option<bool>,
        phase: MovePhase,
    ) -> (bool, Option<u64>) {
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
        self.record_move_with_source_phase(from, to, at, seen_through, escalates, from_skips, MovePhase::Committed).0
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
    fn merge_unpersisted_move(&mut self, m: &UnpersistedMove, allocate_durable: bool) -> bool {
        if allocate_durable {
            self.ensure_move_ids();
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
                return backfill_leg_pair(&mut left[i], &mut right[0], m.seen_through, m.escalates, m.from_skips, m.phase);
            }
        }
        // 2. A later move starting from `m.to` (e.g. `B -> A` at `t2 >= m.at`) already persisted
        // while `m` (`A -> B` at `t1`) failed to write: prepend `A` before `B` (preserving
        // existing durable leg IDs on `B` and `A`).
        if let Some(ci) = self.chains.iter().rposition(|c| c.legs.first().is_some_and(|l| l.key == m.to && l.at >= m.at)) {
            let from_id = if allocate_durable { self.alloc_move_id() } else { 0 };
            let chain = &mut self.chains[ci];
            let mut from_leg = MoveLeg {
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
                backfill_leg_pair(&mut from_leg, first, None, m.escalates, m.from_skips, m.phase);
            }
            chain.legs.insert(0, from_leg);
            return true;
        }
        // 3. `m.from` is already the active head of a newer chain (`last.at > m.at`): never
        // fabricate a newer move back to `m.to`.
        if self.chains.iter().any(|c| c.legs.last().is_some_and(|l| l.key == m.from && l.at > m.at)) {
            return false;
        }
        self.record_move_inner(&m.from, &m.to, m.at, m.seen_through, m.escalates, m.from_skips, m.phase, allocate_durable).0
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

    /// Durable `MoveLeg::id` of the earliest occurrence of `key` in its latest chain that precedes
    /// an occurrence of `target` (used to migrate legacy `held-messages.json` entries carrying
    /// `deferredTo`).
    pub fn leg_id_before_target(&self, key: &str, target: &str) -> Option<u64> {
        let chain = self.latest_chain_for(key)?;
        let target_idx = chain.legs.iter().position(|l| l.key == target)?;
        chain.legs[..target_idx].iter().find(|l| l.key == key && !l.unpersisted && l.id > 0).map(|l| l.id)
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

    /// Notes where each headless run came from (`ended_runs`), unless something noted it
    /// already: a start that said which session it made knows better. Not `known`: the run's
    /// process said where it came from, not a start.
    fn note_runs(&mut self, runs: &[(String, String)], now: i64) -> bool {
        self.note_started(runs, false, now)
    }

    /// Notes inferred helper sessions (e.g. an Aside CLI/MCP session started by another agent)
    /// unless already noted in `origins.json`.
    fn note_helpers(&mut self, helpers: &[(String, String)], now: i64) -> bool {
        self.note_started(helpers, true, now)
    }

    fn note_started(&mut self, pairs: &[(String, String)], helper: bool, now: i64) -> bool {
        let mut changed = false;
        for (key, from) in pairs {
            if key != from && !key.is_empty() && !from.is_empty() && !self.sessions.contains_key(key) {
                self.sessions.insert(key.clone(), Entry { from: from.clone(), how: OriginHow::Started, at: now, helper, report: false, known: false });
                changed = true;
            }
        }
        changed
    }

    /// Notes `copy` as the start `key` was (`known_starter_of`), a helper and told of as `key`
    /// was, where its harness copied `key` as it went on (`carry_start`). Says whether it changed.
    fn carry_start(&mut self, copy: &str, key: &str, now: i64) -> bool {
        let Some(entry) = self.sessions.get(key).filter(|e| e.how == OriginHow::Started && e.known).cloned() else { return false };
        let entry = Entry { at: now, ..entry };
        copy != key && copy != entry.from && self.sessions.insert(copy.to_string(), entry.clone()).is_none_or(|old| Entry { at: now, ..old } != entry)
    }

    fn prune(&mut self, now: i64) {
        self.sessions.retain(|_, e| now - e.at < KEEP_MS);
        self.pending.retain(|p| now - p.at < p.waits());
        let sessions = &self.sessions;
        self.unseen.retain(|k| sessions.contains_key(k));
        self.kept.retain(|k| sessions.contains_key(k));
        let pending_at: HashSet<i64> = self.pending.iter().map(|p| p.at).collect();
        self.handovers.retain(|at, _| pending_at.contains(at));
        let mut kept_chains = Vec::with_capacity(self.chains.len());
        for c in std::mem::take(&mut self.chains) {
            if !c.legs.is_empty() && c.legs.last().is_some_and(|l| now - l.at < KEEP_MS) {
                kept_chains.push(c);
            } else {
                for l in &c.legs {
                    self.pruned_through = self.pruned_through.max(l.id);
                }
            }
        }
        self.chains = kept_chains;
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

/// A session on the board, as pending starts are matched against it.
pub struct Candidate<'a> {
    pub key: &'a str,
    /// The lane it's listed under as its own.
    pub lane: &'a str,
    pub account: &'a str,
    /// When it started, or its first activity.
    pub started: i64,
    /// When it started where its harness records that (`Session::started_at`): never a time it
    /// was active, which says nothing of when it began.
    pub created: Option<i64>,
    /// Its first prompt, else its latest, as its harness's reader keeps it.
    pub prompt: Option<&'a str>,
    /// When the process running it began, where one is running it (`procs::proc_start_ms`). Only
    /// as sure as the session's `pid`: a Codex thread's terminal UI is inferred
    /// (codex/terminals.rs `pair_terminals`, the newest terminal in a folder taking its newest
    /// thread), so two of them stuck in one folder and answered oldest first are swapped, and the
    /// older start's late session goes to the newer start (Codex's look, 2026-10-14).
    pub launched: Option<i64>,
}

/// Gives each pending start the first session of its account that started after it, in its
/// worktree, else in another worktree of the same repo (the apps can make their own), that came
/// from nowhere yet: one that opens with its prompt first. A session whose process began before
/// the start was asked for isn't its, however late the session showed. After `PENDING_MS`, only
/// one in its own worktree that opens with its prompt and whose process, or the session itself,
/// began as the start did (`LAUNCH_MS`), and that no other start waiting there could take so too:
/// helpers' prompts often open alike (a review's boilerplate), and a session you start later with
/// the same words isn't a stuck start's. Returns whether anything changed.
pub fn resolve(store: &mut Store, sessions: &[Candidate], lanes: &dyn Lanes, now: i64) -> bool {
    resolve_with_handovers(store, sessions, lanes, now).0
}

/// Like `resolve`, also returning any pending cross-provider moves (`Store::handovers` with
/// `!keep`) that just matched their target session so the engine can finish handing over todos,
/// labels, pins and schedules.
pub fn resolve_with_handovers(store: &mut Store, sessions: &[Candidate], lanes: &dyn Lanes, now: i64) -> (bool, Vec<ResolvedHandover>) {
    if store.pending.is_empty() {
        return (false, Vec::new());
    }
    let mut changed = false;
    let mut handovers = Vec::new();
    let mut taken: HashSet<String> = store.sessions.keys().cloned().collect();
    let mut waiting = Vec::new();
    let starts: Vec<Pending> = store.pending.iter().filter(|q| now - q.at <= q.waits()).cloned().collect();
    let opens = |q: &Pending, s: &Candidate| q.opens.is_some() && s.prompt.and_then(opening) == q.opens;
    // Its own, late: its process began as the start did; or, with no process left to say, the
    // session itself did by its harness's record, which the first half hour would have taken had
    // the board been looked at (the app closed meanwhile, say).
    let claims = |q: &Pending, s: &Candidate| {
        let soon = |t: i64| t >= q.at - PENDING_SLACK_MS && t <= q.at + LAUNCH_MS;
        s.launched.or(s.created).is_some_and(soon) && opens(q, s) && q.account == s.account && q.lane == s.lane && s.key != q.from
    };
    // Agents' starts first: one from no session notes no origin, and mustn't take the session of
    // an agent's that opens alike before that start does.
    let mut all = std::mem::take(&mut store.pending);
    all.sort_by_key(|p| p.from.is_empty());
    for p in all {
        if now - p.at > p.waits() {
            store.handovers.remove(&p.at);
            changed = true;
            continue;
        }
        let repo = lanes.repo_of(&p.lane);
        let late = now - p.at > PENDING_MS;
        let pick = sessions
            .iter()
            .filter(|s| s.account == p.account && s.started >= p.at - PENDING_SLACK_MS && s.key != p.from && !taken.contains(s.key))
            .filter(|s| s.launched.is_none_or(|l| l >= p.at - PENDING_SLACK_MS))
            .filter(|s| s.lane == p.lane || (repo.is_some() && lanes.repo_of(s.lane) == repo))
            // One from no session notes no origin, so it takes only one that opens with its
            // prompt, and never an agent's helper that shows first.
            .filter(|s| !p.from.is_empty() || opens(&p, s))
            .filter(|s| !late || (claims(&p, s) && starts.iter().filter(|q| claims(q, s)).count() == 1))
            .min_by_key(|s| (!opens(&p, s), s.lane != p.lane, s.started));
        match pick {
            Some(s) => {
                taken.insert(s.key.to_string());
                let ho = store.handovers.remove(&p.at);
                // A start from no session found its session, and has no origin to note.
                if !p.from.is_empty() {
                    let from = p.from.clone();
                    store.sessions.insert(s.key.to_string(), Entry { from: p.from, how: p.how, at: p.at, helper: p.helper, report: p.report, known: false });
                    if let Some(h) = ho {
                        if h.keep {
                            store.kept.insert(s.key.to_string());
                        } else {
                            let phase = MovePhase::Transferring { was_pinned: h.was_pinned, only_here: true, awaiting_commit: true };
                            let (_, leg_id) = store.record_move_phase(&from, s.key, p.at, h.seen_through, phase);
                            handovers.push(ResolvedHandover {
                                leg_id: leg_id.unwrap_or(0),
                                from,
                                copy: s.key.to_string(),
                                was_pinned: h.was_pinned,
                                only_here: true,
                            });
                        }
                    }
                }
                changed = true;
            }
            None => waiting.push(p),
        }
    }
    store.pending = waiting;
    (changed, handovers)
}

pub fn path() -> PathBuf {
    support_dir().join("origins.json")
}

/// Reads the file, changes it and writes it back in one step, unless `f` says nothing changed.
/// Under the file's own lock (`origins.json.lock`), since the `codealong` command notes starts
/// as the app does. A file that doesn't parse is an error and is left as it is: an older build
/// that doesn't know a newer one's way of starting must not write an empty list over it. In
/// the app nobody waits on these, so a failure is also a notice (`store::noted`).
fn change(f: impl FnOnce(&mut Store) -> bool) -> Result<()> {
    let p = path();
    store::noted(&p, change_in(&p, f))
}

fn change_in(path: &Path, f: impl FnOnce(&mut Store) -> bool) -> Result<()> {
    change_in_with_pending(path, &ORIGINS_IO, &UNPERSISTED_MOVES, f)
}

/// Serializes in-process `origins.json` read+overlay against write+retire so a reader can never
/// observe the pre-write file on disk paired with an already-retired `UNPERSISTED_MOVES` list.
static ORIGINS_IO: Mutex<()> = Mutex::new(());

/// Runs `f` under `sync` and `origins.json`'s file lock, merging any previously unpersisted
/// in-memory moves into their exact chronological positions before applying `f` and retiring them
/// before releasing `sync`.
fn change_in_with_pending(
    path: &Path,
    sync: &Mutex<()>,
    pending_lock: &Mutex<Vec<UnpersistedMove>>,
    f: impl FnOnce(&mut Store) -> bool,
) -> Result<()> {
    let _io = sync.lock().unwrap_or_else(|e| e.into_inner());
    let snapshot: Vec<UnpersistedMove> = pending_lock.lock().unwrap_or_else(|e| e.into_inner()).clone();
    store::change(path, WHAT, |s: &mut Store| {
        s.ensure_move_ids();
        let mut changed = false;
        for m in &snapshot {
            changed |= s.merge_unpersisted_move(m, true);
        }
        changed |= f(s);
        if changed {
            s.prune(crate::util::now_ms());
        }
        changed
    })?;
    if !snapshot.is_empty() {
        let mut mem = pending_lock.lock().unwrap_or_else(|e| e.into_inner());
        mem.retain(|m| !snapshot.iter().any(|s| s.from == m.from && s.to == m.to && s.at == m.at));
    }
    Ok(())
}

/// Notes that the session that started the helper `key` was told it hadn't shown up (helpers.rs
/// `News::Unseen`), once and for good.
pub fn told_unseen(key: &str) {
    if let Err(e) = change(|s| s.unseen.insert(key.to_string())) {
        eprintln!("Couldn't note that {key} was told of: {e:#}");
    }
}

/// Notes that the session `key` came from `from`. A session never comes from itself.
pub fn record(key: &str, from: &str, how: OriginHow) {
    if let Err(e) = write_as(key, from, how, false, false) {
        eprintln!("Couldn't note where {key} came from: {e:#}");
    }
}

/// Notes a handoff from `from` to `key`: when `moved` is true, `key` takes `from`'s place in the
/// explicit move chain (`chains`, `moved_to`) with `seen_through` (source `last_activity` in ms)
/// stamped on the outgoing leg. When `confirmed_launch` is true (hosted/background/handoff already
/// started), records `MovePhase::Transferring { was_pinned, only_here: false, awaiting_commit: true }`
/// so a restart before `hand_over_session` replays ownership transfer; when false (terminal not
/// yet opened), records `MovePhase::Launching` until `confirm_handoff` confirms launch (or
/// `origins::forget` rolls it back). When `moved` is false (`keep: true`), `key` is kept out of
/// `moved_to` so `from` stays open and sendable while staying linked in lineage.
pub fn write_handoff(
    key: &str,
    from: &str,
    moved: bool,
    seen_through: Option<i64>,
    confirmed_launch: bool,
    was_pinned: bool,
) -> Result<()> {
    if key == from || key.is_empty() || from.is_empty() {
        return Ok(());
    }
    let now = crate::util::now_ms();
    change(|s| {
        let entry = Entry { from: from.to_string(), how: OriginHow::Fork, at: now, helper: false, report: false, known: true };
        let mut changed = s.sessions.insert(key.to_string(), entry).is_none_or(|old| old.from != from || old.how != OriginHow::Fork || !old.known);
        if moved {
            changed |= s.kept.remove(key);
            let phase = if confirmed_launch {
                MovePhase::Transferring { was_pinned, only_here: false, awaiting_commit: true }
            } else {
                MovePhase::Launching
            };
            changed |= s.record_move_phase(from, key, now, seen_through, phase).0;
        } else {
            changed |= s.kept.insert(key.to_string());
        }
        changed
    })
}

/// Promotes a pre-launch (`MovePhase::Launching`) terminal move to confirmed
/// `MovePhase::Transferring { awaiting_commit: true }` once its terminal opens, so a server
/// restart between launch and `hand_over_session` still completes ownership handover.
pub fn confirm_handoff(from: &str, copy: &str, was_pinned: bool) {
    if from.is_empty() || copy.is_empty() || from == copy {
        return;
    }
    let now = crate::util::now_ms();
    let phase = MovePhase::Transferring { was_pinned, only_here: false, awaiting_commit: true };
    if let Err(e) = change(|s| s.record_move_phase(from, copy, now, None, phase).0) {
        eprintln!("Couldn't confirm handoff from {from} to {copy}: {e:#}");
    }
}

/// One move whose disk write to `origins.json` failed, kept in memory so `current_checked` still
/// enforces it until the next successful origins write merges and retires it under the file lock.
#[derive(Clone, Debug, PartialEq, Eq)]
struct UnpersistedMove {
    from: String,
    to: String,
    at: i64,
    seen_through: Option<i64>,
    escalates: Option<bool>,
    from_skips: Option<bool>,
    phase: MovePhase,
}

static UNPERSISTED_MOVES: Mutex<Vec<UnpersistedMove>> = Mutex::new(Vec::new());

/// Records handover's authoritative permission-escalation decision (`escalates`) and departing
/// source permission class (`from_skips`) on the move leg in `MovePhase::Transferring { awaiting_commit: false }`,
/// keeping the persisted recovery marker alive until `complete_handover` confirms all ownership
/// writes (`todos`, `seen`, `terminals`, `side`, `boards`, `schedules`) finished. Returns the
/// durable `MoveLeg::id` when persisted on disk (or `None` if retained in `UNPERSISTED_MOVES`).
#[allow(clippy::too_many_arguments)]
pub fn begin_handover_commit(
    from: &str,
    to: &str,
    seen_through: Option<i64>,
    escalates: Option<bool>,
    from_skips: Option<bool>,
    was_pinned: bool,
    only_here: bool,
) -> Option<u64> {
    if from.is_empty() || to.is_empty() || from == to {
        return None;
    }
    let now = crate::util::now_ms();
    let phase = MovePhase::Transferring { was_pinned, only_here, awaiting_commit: false };
    let mut leg_id = None;
    if let Err(e) = change(|s| {
        let (changed, id) = s.record_move_with_source_phase(from, to, now, seen_through, escalates, from_skips, phase);
        leg_id = id;
        changed
    }) {
        eprintln!("Couldn't note move from {from} to {to}: {e:#}");
        let _io = ORIGINS_IO.lock().unwrap_or_else(|e| e.into_inner());
        UNPERSISTED_MOVES.lock().unwrap_or_else(|e| e.into_inner()).push(UnpersistedMove {
            from: from.to_string(),
            to: to.to_string(),
            at: now,
            seen_through,
            escalates,
            from_skips,
            phase,
        });
        return None;
    }
    leg_id
}

/// Marks ownership handover complete (`MovePhase::Committed`) for the move leg identified by
/// `leg_id` (or matching tail `from -> to`) after all ownership stores have been written.
pub fn complete_handover(from: &str, to: &str, leg_id: Option<u64>) {
    if from.is_empty() || to.is_empty() || from == to {
        return;
    }
    if let Err(e) = change(|s| s.complete_handover_leg(from, to, leg_id)) {
        eprintln!("Couldn't mark handover complete for {from} -> {to}: {e:#}");
    }
}

/// Persists a newly resolved permission-escalation verdict (`Some(true)` or `Some(false)`) onto
/// the exact unresolved (`None`) hop occurrence `hop` in `origins.json` under the write lock
/// (first merging any `UNPERSISTED_MOVES` with durable IDs, then rechecking `hop_eligible` on that
/// exact `leg_id` without ever bulk-updating unpersisted moves by endpoint).
pub fn resolve_leg_escalation(hop: &UnresolvedHop, escalates: bool) {
    if let Err(e) = change(|s| s.update_leg_escalation(hop, escalates)) {
        eprintln!("Couldn't persist resolved move escalation for {} -> {}: {e:#}", hop.from, hop.to);
    }
}

/// Notes a pending handoff whose target harness picks its own session ID (Codex, Antigravity,
/// OpenCode in a terminal, or Claude app): once matched by `resolve_pending_handovers`, its
/// origin, move chain leg, and ownership handover settle atomically.
#[allow(clippy::too_many_arguments)]
pub fn pending_handoff(from: &str, lane: &str, account: &str, opens: Option<String>, terminal: bool, keep: bool, was_pinned: bool, seen_through: Option<i64>) {
    if from.is_empty() || account.is_empty() {
        return;
    }
    let mut at = crate::util::now_ms();
    if let Err(e) = change(|s| {
        while s.handovers.contains_key(&at) {
            at += 1;
        }
        s.pending.push(Pending { from: from.to_string(), how: OriginHow::Fork, lane: lane.to_string(), account: account.to_string(), at, helper: false, report: false, opens, terminal });
        s.handovers.insert(at, PendingHandover { keep, was_pinned, seen_through });
        true
    }) {
        eprintln!("Couldn't note pending handoff from {from} to {account}: {e:#}");
    }
}

/// Notes that `copy`, the copy its harness made of the session `key` as it went on for a message
/// from the session that started `key` (send.rs `wake`), carries on that start: the copy does the
/// work `key` was started for, so a later message from that session resumes it in turn, and a
/// helper's session goes on being told of it. Noted as a fork of `key` alone (start.rs `resume`),
/// it would be neither. Nothing where `key` wasn't such a start.
pub fn carry_start(copy: &str, key: &str) {
    if let Err(e) = change(|s| s.carry_start(copy, key, crate::util::now_ms())) {
        eprintln!("Couldn't note that {copy} carries on {key}'s start: {e:#}");
    }
}

/// `write`, noting whether it's a helper of `from`, and whether `from` is told what it does.
fn write_as(key: &str, from: &str, how: OriginHow, helper: bool, report: bool) -> Result<()> {
    if key == from || key.is_empty() || from.is_empty() {
        return Ok(());
    }
    let now = crate::util::now_ms();
    change(|s| {
        let entry = Entry { from: from.to_string(), how, at: now, helper, report, known: true };
        s.sessions.insert(key.to_string(), entry).is_none_or(|old| old.from != from || old.how != how || old.helper != helper || old.report != report || !old.known)
    })
}

/// The headless runs on the board that have outlived their process and aren't noted here yet,
/// each with the session the engine found had started it while it ran (`found`,
/// `engine::with_run_origins`). Nothing on disk says where a run came from, so once Codealong
/// starts again there's no process left to find its session by, and a run still listed has a
/// record of its own that keeps it on the board. One that keeps none (`claude -p
/// --no-session-persistence`) leaves the board as it ends, so an eval's thousand judge calls
/// aren't written down.
pub fn ended_runs(board: &crate::model::Board, found: &HashMap<String, String>, store: &Store) -> Vec<(String, String)> {
    board
        .lanes
        .iter()
        .flat_map(|l| l.sessions.iter().filter(|s| s.visitor.is_none()))
        .filter(|s| s.headless && !s.live && !store.sessions.contains_key(&s.key))
        .filter_map(|s| Some((s.key.clone(), found.get(&s.key)?.clone())))
        .collect()
}

/// Notes where the runs `ended_runs` gives came from, in one write.
pub fn record_runs(runs: &[(String, String)]) {
    let now = crate::util::now_ms();
    if let Err(e) = change(|s| s.note_runs(runs, now)) {
        eprintln!("Couldn't note where headless runs came from: {e:#}");
    }
}

/// Non-live helper sessions inferred from a caller's process or transcript (`aside::child::link`)
/// that aren't persisted in `origins.json` yet, so links survive restarts when kept on disk.
pub fn ended_helpers(board: &crate::model::Board, found: &HashMap<String, String>, store: &Store) -> Vec<(String, String)> {
    board
        .lanes
        .iter()
        .flat_map(|l| l.sessions.iter().filter(|s| s.visitor.is_none()))
        .filter(|s| !s.live && !store.sessions.contains_key(&s.key))
        .filter_map(|s| Some((s.key.clone(), found.get(&s.key)?.clone())))
        .collect()
}

/// Persists inferred helper origins (`ended_helpers`) in one write.
pub fn record_helpers(helpers: &[(String, String)]) {
    let now = crate::util::now_ms();
    if let Err(e) = change(|s| s.note_helpers(helpers, now)) {
        eprintln!("Couldn't note where helper sessions came from: {e:#}");
    }
}

/// Takes back the note of where `key` came from: a move whose copy didn't start.
pub fn forget(key: &str) -> Result<()> {
    change(|s| s.forget_key(key))
}

/// Stops waiting for the session of the start made `at`: it was stopped before it made one
/// (starting.rs `stop`), so nothing will.
pub fn forget_start(at: i64) -> Result<()> {
    change(|s| {
        let before = s.pending.len();
        s.pending.retain(|p| p.at != at);
        let removed_handover = s.handovers.remove(&at).is_some();
        s.pending.len() != before || removed_handover
    })
}

/// Notes where a start came from: the session that asked for it (`StartSpec::from`), by the new
/// session's key when the start knew it, else as a start waiting for its session (`Pending`,
/// `resolve`). `StartSpec::helper`: it was started as a helper of that session, which
/// `StartSpec::report` says is told what it does. A start in a terminal from no session (yours,
/// in Codealong) waits too, with no `from`, only so it's said when it's stuck (`stuck_notices`):
/// it notes no origin.
pub fn started(spec: &crate::start::StartSpec, key: Option<&str>, terminal: bool) {
    let from = spec.from.as_deref().unwrap_or_default();
    match key {
        Some(key) if !from.is_empty() => {
            if let Err(e) = write_as(key, from, OriginHow::Started, spec.helper, spec.report) {
                eprintln!("Couldn't note where {key} came from: {e:#}");
            }
        }
        Some(_) => {}
        // Yours waits only to be said if it's stuck, which takes a terminal and a prompt.
        None if from.is_empty() && !(terminal && opening(&spec.prompt).is_some()) => {}
        None => {
            let p = Pending { from: from.to_string(), how: OriginHow::Started, lane: spec.lane_id.clone(), account: spec.account.clone(), at: crate::util::now_ms(), helper: spec.helper && !from.is_empty(), report: spec.report && !from.is_empty(), opens: opening(&spec.prompt), terminal };
            if let Err(e) = change(|s| {
                s.pending.push(p);
                true
            }) {
                eprintln!("Couldn't note a start from {from}: {e:#}");
            }
        }
    }
}

/// A worktree's name on the board, or its path where the board has no such worktree.
pub fn place_of(board: &crate::model::Board, lane: &str) -> String {
    board.lanes.iter().find(|l| l.id == lane).map(|l| l.callsign.clone()).unwrap_or_else(|| crate::util::tilde(Path::new(lane)))
}

/// A notice for each start in a terminal that's stuck (`Pending::stuck`): it has no session on
/// the board yet, and its terminal may be behind your windows. What its terminal shows, where
/// that was read (`screen`, by the start's time: starting.rs `Screens`), goes with it; else it
/// guesses. Each has a key of its own (`start:` and when it was started), so dismissing one
/// doesn't hide the next, even in the same worktree, and goes once its session shows. One a
/// session on the board asked for has none while that session needs you, for it (starting.rs
/// `overlay`) or for something of its own, its line under the session answering it; one whose
/// session is taking a turn, which isn't laid over, or is put away, has its notice.
pub fn stuck_notices(pending: &[Pending], board: &crate::model::Board, word_of: impl Fn(&str) -> String, screen: impl Fn(i64) -> Option<String>, now: i64) -> Vec<crate::model::Notice> {
    let carried = |p: &Pending| board.session(&p.from).is_some_and(|(_, s)| !s.archived && s.status != crate::model::Status::Working);
    pending
        .iter()
        .filter(|p| p.stuck(now) && !carried(p))
        .map(|p| {
            let place = place_of(board, &p.lane);
            let word = word_of(&p.account);
            let asker = board.session(&p.from).map(|(_, s)| crate::send::quoted(&s.title)).unwrap_or_else(|| "another session".into());
            let by = match (p.from.is_empty(), p.helper) {
                (true, _) => String::new(),
                (false, true) => format!(" as a helper of {asker},"),
                (false, false) => format!(" by {asker},"),
            };
            let screen = screen(p.at);
            let waits = if screen.is_some() {
                "its terminal shows this, and waits on it to be answered before it starts"
            } else {
                "its terminal may be waiting on a screen of its own before it starts, such as an update offer or a question about its background server"
            };
            let text = format!(
                "{word} was started in {terminal} {mins} minutes ago, in {place},{by} and hasn't made its session yet: {waits}. Answer it in that tab; if you closed it, dismiss this.",
                terminal = board.apps.terminal,
                mins = p.minutes(now),
            );
            crate::model::Notice { key: format!("start:{}", p.at), title: format!("{word} hasn't started in {place}"), text, screen, ..Default::default() }
        })
        .collect()
}

/// The board's sessions as pending starts are matched against them, each its own lane's (not a
/// visitor), with when its process began asked only of the accounts a start waits on.
pub fn candidates<'a>(board: &'a crate::model::Board, pending: &[Pending]) -> Vec<Candidate<'a>> {
    let waited: HashSet<&str> = pending.iter().map(|p| p.account.as_str()).collect();
    let launched = |s: &crate::model::Session| s.pid.filter(|_| s.live && waited.contains(s.account.as_str())).and_then(crate::procs::proc_start_ms);
    board
        .lanes
        .iter()
        .flat_map(|l| {
            l.sessions.iter().filter(|s| s.visitor.is_none()).map(|s| Candidate {
                key: &s.key,
                lane: &l.id,
                account: &s.account,
                started: s.started_at.unwrap_or(s.last_activity),
                created: s.started_at,
                prompt: s.first_prompt.as_deref().or(s.last_prompt.as_deref()),
                launched: launched(s),
            })
        })
        .collect()
}

/// The starts still waiting for their session as of this board: what's pending, less what its
/// sessions settle (`resolve`, on a copy). The app writes that down as it publishes; a board
/// made without it (a snapshot with the app closed) would otherwise call a start stuck whose
/// session it lists.
pub fn waiting_for(board: &crate::model::Board, now: i64) -> Vec<Pending> {
    let current = current();
    if current.pending.is_empty() {
        return Vec::new();
    }
    let mut store = (*current).clone();
    let sessions = candidates(board, &store.pending);
    resolve(&mut store, &sessions, &crate::todos::LaneIndex::of(&board.lanes), now);
    let mut pending = std::mem::take(&mut store.pending);
    let moves = store.move_index();
    if !moves.is_empty() {
        for p in &mut pending {
            if !p.from.is_empty() {
                p.from = moves.follow(&p.from, |k| board.session(k).is_some());
            }
        }
    }
    pending
}

/// Matches pending starts to the sessions on the board, writes down what matched, and returns
/// any persisted `MovePhase::Transferring` handovers (including newly matched ones ONLY after
/// `origins.json` saves cleanly) whose ownership handover (`todos`, labels, pins, schedules)
/// should now run or resume.
pub fn resolve_pending_handovers(sessions: &[Candidate], lanes: &dyn Lanes, now: i64) -> (bool, Vec<ResolvedHandover>) {
    let snap = current();
    resolve_pending_handovers_with(&snap, sessions, lanes, now, |f| change(f))
}

fn resolve_pending_handovers_with(
    snap: &Store,
    sessions: &[Candidate],
    lanes: &dyn Lanes,
    now: i64,
    persist: impl FnOnce(&mut dyn FnMut(&mut Store) -> bool) -> Result<()>,
) -> (bool, Vec<ResolvedHandover>) {
    let existing = snap.pending_handovers();
    if snap.pending.is_empty() {
        return (false, existing);
    }
    let mut changed = false;
    let mut after_write = None;
    let mut apply = |s: &mut Store| {
        let (c, _) = resolve_with_handovers(s, sessions, lanes, now);
        changed = c;
        if c {
            after_write = Some(s.pending_handovers());
        }
        c
    };
    match persist(&mut apply) {
        Ok(()) => (changed, after_write.unwrap_or(existing)),
        Err(e) => {
            eprintln!("Couldn't note where new sessions came from: {e:#}");
            // Never return newly matched handovers if persisting `origins.json` failed:
            // otherwise the engine would archive the source while `pending` remains on disk.
            (false, existing)
        }
    }
}

/// Strict reader for exact-recipient dispatch and outbox reconciliation: returns `Err` when
/// `origins.json` is corrupt or unreadable (instead of pretending no moves happened), and overlays
/// any moves recorded in memory during this process whose disk persistence failed — synchronized
/// with write+retire under `ORIGINS_IO` so a reader can never miss a move being retired.
pub fn current_checked() -> Result<Arc<Store>> {
    current_checked_at(&path())
}

fn overlay_unpersisted_from(store: &mut Store, pending_lock: &Mutex<Vec<UnpersistedMove>>) {
    let mem = pending_lock.lock().unwrap_or_else(|e| e.into_inner());
    for m in mem.iter() {
        store.merge_unpersisted_move(m, false);
    }
}

pub(crate) fn current_checked_at(p: &Path) -> Result<Arc<Store>> {
    current_checked_at_with(p, &ORIGINS_IO, &UNPERSISTED_MOVES, || {})
}

fn current_checked_at_with(
    p: &Path,
    sync: &Mutex<()>,
    pending_lock: &Mutex<Vec<UnpersistedMove>>,
    after_disk_read: impl FnOnce(),
) -> Result<Arc<Store>> {
    let _io = sync.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = store::read::<Store>(p, WHAT)?.unwrap_or_default();
    store.ensure_move_ids();
    after_disk_read();
    overlay_unpersisted_from(&mut store, pending_lock);
    Ok(Arc::new(store))
}

/// The file as last read, read again when it changed on disk. One that doesn't parse shows
/// as no origins; only a change to it is turned away.
pub fn current() -> Arc<Store> {
    static CACHE: Mutex<Option<((i64, u64), Arc<Store>)>> = Mutex::new(None);
    let _io = ORIGINS_IO.lock().unwrap_or_else(|e| e.into_inner());
    let stamp = std::fs::metadata(path()).ok().map(|m| (crate::util::mtime_ms(&path()).unwrap_or(0), m.len())).unwrap_or((0, 0));
    let base = {
        let mut slot = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, store)) = slot.as_ref() {
            if *at == stamp {
                store.clone()
            } else {
                let mut store: Store = if stamp == (0, 0) { Store::default() } else { store::read_or_default(&path()) };
                store.ensure_move_ids();
                let store = Arc::new(store);
                *slot = Some((stamp, store.clone()));
                store
            }
        } else {
            let mut store: Store = if stamp == (0, 0) { Store::default() } else { store::read_or_default(&path()) };
            store.ensure_move_ids();
            let store = Arc::new(store);
            *slot = Some((stamp, store.clone()));
            store
        }
    };
    if UNPERSISTED_MOVES.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        base
    } else {
        let mut merged = (*base).clone();
        overlay_unpersisted_from(&mut merged, &UNPERSISTED_MOVES);
        Arc::new(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Board, Session, Status};

    struct Repos;
    impl Lanes for Repos {
        fn project_of(&self, _: &str) -> Option<String> {
            None
        }
        fn repo_of(&self, lane: &str) -> Option<String> {
            lane.strip_prefix("/r/").map(|l| l.split('-').next().unwrap_or(l).to_string())
        }
    }

    fn pending(from: &str, lane: &str, account: &str, at: i64) -> Pending {
        Pending { from: from.into(), how: OriginHow::Started, lane: lane.into(), account: account.into(), at, helper: false, report: false, opens: None, terminal: false }
    }

    #[test]
    fn a_session_moved_twice_goes_on_in_its_newest_copy_still_there() {
        let mut store = Store::default();
        let mut entry = |key: &str, at| store.sessions.insert(key.into(), Entry { from: "claude:claude:a".into(), how: OriginHow::Fork, at, helper: false, report: false, known: false });
        entry("claude:claude2:b", 10);
        entry("claude:claude3:c", 20);
        assert_eq!(store.moved_to("claude:claude:a", |_| true).as_deref(), Some("claude:claude3:c"));
        assert_eq!(store.moved_to("claude:claude:a", |k| k != "claude:claude3:c").as_deref(), Some("claude:claude2:b"));
        assert_eq!(store.moved_to("claude:claude:a", |k| k != "claude:claude2:b").as_deref(), Some("claude:claude3:c"));
    }

    #[test]
    fn a_session_moved_to_another_account_names_where_it_went() {
        let mut store = Store::default();
        let mut entry = |key: &str, from: &str, how, at| store.sessions.insert(key.into(), Entry { from: from.into(), how, at, helper: false, report: false, known: false });
        // Moved to claude2, forked there, and moved back.
        entry("claude:claude2:b", "claude:claude:a", OriginHow::Fork, 10);
        entry("claude:claude2:fork", "claude:claude2:b", OriginHow::Fork, 20);
        entry("claude:claude:c", "claude:claude2:b", OriginHow::Fork, 30);
        // A fork in its own account and a session its agent started aren't moves.
        entry("claude:claude:twin", "claude:claude:x", OriginHow::Fork, 10);
        entry("claude:claude2:helper", "claude:claude:y", OriginHow::Started, 10);
        let all = |_: &str| true;
        assert_eq!(store.moved_to("claude:claude:a", all).as_deref(), Some("claude:claude:c"));
        assert_eq!(store.moved_to("claude:claude2:b", all).as_deref(), Some("claude:claude:c"));
        assert_eq!(store.moved_to("claude:claude:c", all), None);
        assert_eq!((store.moved_to("claude:claude:x", all), store.moved_to("claude:claude:y", all)), (None, None));
        // A copy that's gone (closed before it was sent anything) leaves the session where it was.
        assert_eq!(store.moved_to("claude:claude:a", |k| k != "claude:claude:c").as_deref(), Some("claude:claude2:b"));
        assert_eq!(store.moved_to("claude:claude:a", |k| k != "claude:claude2:b"), None);
        // Every move, each after the one that made the session it moved from.
        assert_eq!(store.moves(), vec![("claude:claude:a".to_string(), "claude:claude2:b".to_string()), ("claude:claude2:b".to_string(), "claude:claude:c".to_string())]);
        assert!(is_move("claude:claude:a", "claude:claude2:b") && is_move("claude:claude:a", "codex:codex:b") && !is_move("claude:claude:a", "claude:claude:b"));

        // A cross-provider move follows `moved_to`, while a kept handoff copy (`kept`) does not.
        store.sessions.insert("codex:codex:m".into(), Entry { from: "claude:claude:c".into(), how: OriginHow::Fork, at: 40, helper: false, report: false, known: false });
        assert_eq!(store.moved_to("claude:claude:c", all).as_deref(), Some("codex:codex:m"));
        store.kept.insert("codex:codex:m".into());
        assert_eq!(store.moved_to("claude:claude:c", all), None);
    }

    /// A session that moved is marked with the copy it goes on as, followed on where that one
    /// moved, while the board has it. Not one handed off with the original kept open, nor one
    /// whose copy isn't on the board, nor the copy itself.
    #[test]
    fn sessions_that_moved_are_marked_with_their_copy() {
        let mut store = Store::default();
        let fork = |from: &str, at| Entry { from: from.into(), how: OriginHow::Fork, at, helper: false, report: false, known: true };
        store.sessions.insert("claude:claude:copy".into(), fork("claude:claude-work:moved", 10));
        store.sessions.insert("codex:codex:again".into(), fork("claude:claude:copy", 20));
        store.sessions.insert("codex:codex:kept".into(), fork("claude:claude:open", 10));
        store.kept.insert("codex:codex:kept".into());
        store.sessions.insert("claude:claude2:gone".into(), fork("claude:claude:left", 10));
        let keys = ["claude:claude-work:moved", "claude:claude:copy", "codex:codex:again", "claude:claude:open", "codex:codex:kept", "claude:claude:left"];
        let mut sessions: Vec<Session> = keys.iter().map(|k| crate::fixtures::session(k)).collect();
        store.mark_moves(&mut sessions);
        let marked: Vec<Option<&str>> = sessions.iter().map(|s| s.moved_to.as_deref()).collect();
        assert_eq!(marked, vec![Some("codex:codex:again"), Some("codex:codex:again"), None, None, None, None]);

        // With no moves noted, a mark left from before goes.
        Store::default().mark_moves(&mut sessions);
        assert!(sessions.iter().all(|s| s.moved_to.is_none()));
    }

    #[test]
    fn pending_handoffs_resolve_to_moved_handover_or_kept_copy() {
        let mut store = Store::default();
        store.pending.push(Pending { how: OriginHow::Fork, opens: opening("# Handoff from \"Fix\""), terminal: true, ..pending("claude:claude:src", "/r/app", "codex", 1_000) });
        store.handovers.insert(1_000, PendingHandover { keep: false, was_pinned: true, seen_through: Some(900) });
        store.pending.push(Pending { how: OriginHow::Fork, opens: opening("# Handoff from \"Keep\""), terminal: true, ..pending("claude:claude:src2", "/r/app", "antigravity", 1_001) });
        store.handovers.insert(1_001, PendingHandover { keep: true, was_pinned: false, seen_through: None });

        let c1 = Candidate { key: "codex:codex:new1", lane: "/r/app", account: "codex", started: 1_500, created: Some(1_500), prompt: Some("# Handoff from \"Fix\""), launched: Some(1_200) };
        let c2 = Candidate { key: "antigravity:antigravity:new2", lane: "/r/app", account: "antigravity", started: 1_600, created: Some(1_600), prompt: Some("# Handoff from \"Keep\""), launched: Some(1_300) };
        let (changed, handovers) = resolve_with_handovers(&mut store, &[c1, c2], &Repos, 2_000);
        assert!(changed);
        assert_eq!(
            handovers,
            vec![ResolvedHandover {
                leg_id: store.current_leg_id("codex:codex:new1"),
                from: "claude:claude:src".into(),
                copy: "codex:codex:new1".into(),
                was_pinned: true,
                only_here: true,
            }]
        );
        assert_eq!(store.moved_to("claude:claude:src", |_| true).as_deref(), Some("codex:codex:new1"));
        assert_eq!(store.prior_leg_for_account("codex:codex:new1", "claude", |_| true).and_then(|l| l.seen_through), Some(900));
        assert_eq!(store.moved_to("claude:claude:src2", |_| true), None, "kept copy does not mark source moved");
        assert!(store.origin_of("antigravity:antigravity:new2").is_some(), "kept copy still links to source in lineage");
    }

    /// A copy its harness made of a session as it went on for the session that started it is
    /// that session's start, helper and all, where a fork is noted as the resume noted it.
    #[test]
    fn a_copy_that_goes_on_for_its_starter_carries_its_start() {
        let mut store = Store::default();
        let entry = |from: &str, how, helper, known| Entry { from: from.into(), how, at: 10, helper, report: helper, known };
        store.sessions.insert("claude:claude2:job".into(), entry("claude:claude:boss", OriginHow::Started, true, true));
        // The resume noted the copy as a fork first (start.rs `resume`).
        store.sessions.insert("claude:claude2:copy".into(), entry("claude:claude2:job", OriginHow::Fork, false, true));
        assert!(store.carry_start("claude:claude2:copy", "claude:claude2:job", 20));
        assert_eq!(store.known_starter_of("claude:claude2:copy"), Some("claude:claude:boss"));
        assert_eq!(store.helper_of("claude:claude2:copy"), Some(("claude:claude:boss", true)));
        assert!(!store.carry_start("claude:claude2:copy", "claude:claude2:job", 30));
        // Not from a start matched afterwards, a fork, or a session nothing started.
        store.sessions.insert("claude:claude2:matched".into(), entry("claude:claude:boss", OriginHow::Started, false, false));
        store.sessions.insert("claude:claude2:fork".into(), entry("claude:claude:boss", OriginHow::Fork, false, true));
        for key in ["claude:claude2:matched", "claude:claude2:fork", "claude:claude2:alone"] {
            assert!(!store.carry_start("claude:claude2:other", key, 20), "{key}");
        }
        assert_eq!(store.origin_of("claude:claude2:other"), None);
    }

    /// A copy a move made goes on as the start of the session it left, moved on again or not,
    /// for a message from the session that started that one as for the windows; a fork made of
    /// it, or a handoff that kept it open, is work of its own.
    #[test]
    fn a_move_carries_its_start_and_a_fork_does_not() {
        let mut store = Store::default();
        let entry = |from: &str, how, known| Entry { from: from.into(), how, at: 10, helper: false, report: false, known };
        store.sessions.insert("claude:atlas:job".into(), entry("claude:atlas:boss", OriginHow::Started, true));
        store.sessions.insert("claude:kestrel:copy".into(), entry("claude:atlas:job", OriginHow::Fork, true));
        store.record_move("claude:atlas:job", "claude:kestrel:copy", 20, None);
        store.record_move("claude:kestrel:copy", "claude:kestrel:moved", 30, None);
        store.sessions.insert("claude:atlas:fork".into(), entry("claude:atlas:job", OriginHow::Fork, true));
        store.sessions.insert("codex:codex:kept".into(), entry("claude:atlas:job", OriginHow::Fork, true));
        store.kept.insert("codex:codex:kept".into());
        let carried = |key: &str| store.move_index().carried_start(key, |k| store.origin_of(k));
        for key in ["claude:kestrel:copy", "claude:kestrel:moved"] {
            assert_eq!(store.known_starter_of(key), Some("claude:atlas:boss"), "{key}");
            assert_eq!(carried(key), Some(SessionOrigin { key: "claude:atlas:boss".into(), how: OriginHow::Started }), "{key}");
        }
        for key in ["claude:atlas:fork", "codex:codex:kept", "claude:atlas:boss"] {
            assert_eq!(store.known_starter_of(key), None, "{key}");
            assert_eq!(carried(key), None, "{key}");
        }
        // Matched to its start afterwards, the job's start isn't known, nor then its copy's.
        store.sessions.insert("claude:atlas:job".into(), entry("claude:atlas:boss", OriginHow::Started, false));
        assert_eq!(store.known_starter_of("claude:kestrel:moved"), None);
    }

    #[test]
    fn a_fork_of_a_helper_stays_a_helper_of_its_parent() {
        let mut store = Store::default();
        let entry = |from: &str, how, helper, known| Entry { from: from.into(), how, at: 10, helper, report: helper, known };
        store.sessions.insert("claude:claude-work:helper".into(), entry("claude:claude2:boss", OriginHow::Started, true, true));
        store.sessions.insert("claude:claude-work:fork1".into(), entry("claude:claude-work:helper", OriginHow::Fork, false, true));
        store.sessions.insert("claude:claude-work:fork2".into(), entry("claude:claude-work:fork1", OriginHow::Fork, false, true));
        assert_eq!(store.helper_of("claude:claude-work:fork1"), Some(("claude:claude2:boss", true)));
        assert_eq!(store.helper_of("claude:claude-work:fork2"), Some(("claude:claude2:boss", true)));
        assert_eq!(store.known_helper_of("claude:claude-work:fork1"), Some("claude:claude2:boss"));
        // A fork of a non-helper stays non-helper, and cycles terminate safely.
        store.sessions.insert("claude:claude2:plain".into(), entry("claude:claude2:boss", OriginHow::Started, false, true));
        store.sessions.insert("claude:claude2:plain-fork".into(), entry("claude:claude2:plain", OriginHow::Fork, false, true));
        assert_eq!(store.helper_of("claude:claude2:plain-fork"), None);
        store.sessions.insert("claude:claude:cyc1".into(), entry("claude:claude:cyc2", OriginHow::Fork, false, true));
        store.sessions.insert("claude:claude:cyc2".into(), entry("claude:claude:cyc1", OriginHow::Fork, false, true));
        assert_eq!(store.helper_of("claude:claude:cyc1"), None);
        assert_eq!(store.known_helper_of("claude:claude:cyc1"), None);
    }

    #[test]
    fn a_pending_start_takes_the_first_new_session_of_its_account_in_its_worktree() {
        let mut store = Store { pending: vec![pending("claude:claude:boss", "/r/app", "opencode", 1_000_000)], ..Default::default() };
        let c = |key: &'static str, lane: &'static str, account: &'static str, started: i64| Candidate { key, lane, account, started, created: Some(started), prompt: None, launched: None };
        let sessions = [
            // Before the start, another account, and the one that asked: none of them.
            c("opencode:opencode:old", "/r/app", "opencode", 1_000_000 - 2 * PENDING_SLACK_MS),
            c("codex:codex:other", "/r/app", "codex", 1_000_100),
            c("claude:claude:boss", "/r/app", "opencode", 1_000_100),
            // In another worktree of the repo, and later in its own: its own wins.
            c("opencode:opencode:elsewhere", "/r/app-two", "opencode", 1_000_050),
            c("opencode:opencode:new", "/r/app", "opencode", 1_000_200),
        ];
        assert!(resolve(&mut store, &sessions, &Repos, 1_000_300));
        assert!(store.pending.is_empty());
        assert_eq!(store.origin_of("opencode:opencode:new"), Some(SessionOrigin { key: "claude:claude:boss".into(), how: OriginHow::Started }));
        assert_eq!(store.origin_of("opencode:opencode:elsewhere"), None);
        // A second start doesn't take the session the first did.
        store.pending.push(Pending { how: OriginHow::Fork, ..pending("claude:claude:boss", "/r/app", "opencode", 1_000_150) });
        assert!(resolve(&mut store, &sessions, &Repos, 1_000_300));
        assert_eq!(store.origin_of("opencode:opencode:new").map(|o| o.how), Some(OriginHow::Started));
        assert_eq!(store.origin_of("opencode:opencode:elsewhere").map(|o| o.how), Some(OriginHow::Fork));
        // Without one in its worktree, another worktree of the repo's.
        let mut store = Store { pending: vec![pending("claude:claude:boss", "/r/app", "opencode", 1_000_000)], ..Default::default() };
        assert!(resolve(&mut store, &sessions[..4], &Repos, 1_000_300));
        assert_eq!(store.origin_of("opencode:opencode:elsewhere").map(|o| o.key), Some("claude:claude:boss".into()));
    }

    #[test]
    fn a_helper_started_without_a_key_is_a_helper_once_found() {
        let helper = Pending { helper: true, report: true, ..pending("claude:claude:boss", "/r/app", "opencode", 1_000_000) };
        let mut store = Store { pending: vec![helper], ..Default::default() };
        let sessions = [Candidate { key: "opencode:opencode:new", lane: "/r/app", account: "opencode", started: 1_000_100, created: Some(1_000_100), prompt: None, launched: None }];
        assert!(resolve(&mut store, &sessions, &Repos, 1_000_300));
        assert_eq!(store.helper_of("opencode:opencode:new"), Some(("claude:claude:boss", true)));
        assert_eq!(store.origin_of("opencode:opencode:new").map(|o| o.how), Some(OriginHow::Started));
        // Matched, not known: it could be another session started about then.
        assert_eq!(store.known_helper_of("opencode:opencode:new"), None);
        store.sessions.get_mut("opencode:opencode:new").unwrap().known = true;
        assert_eq!(store.known_helper_of("opencode:opencode:new"), Some("claude:claude:boss"));
        // A session another started without it is no helper.
        store.sessions.insert("codex:codex:b".into(), Entry { from: "claude:claude:boss".into(), how: OriginHow::Started, at: 1, helper: false, report: false, known: false });
        assert_eq!(store.helper_of("codex:codex:b"), None);
        assert_eq!(store.known_starter_of("codex:codex:b"), None);
        store.sessions.get_mut("codex:codex:b").unwrap().known = true;
        assert_eq!(store.known_helper_of("codex:codex:b"), None);
        // Known, it and the helper were both started by the session; a fork wasn't.
        assert_eq!(store.known_starter_of("codex:codex:b"), Some("claude:claude:boss"));
        assert_eq!(store.known_starter_of("opencode:opencode:new"), Some("claude:claude:boss"));
        store.sessions.insert("codex:codex:copy".into(), Entry { from: "claude:claude:boss".into(), how: OriginHow::Fork, at: 1, helper: false, report: false, known: true });
        assert_eq!(store.known_starter_of("codex:codex:copy"), None);
        // Written down only when it is one.
        let json = serde_json::to_value(&store.sessions).unwrap();
        assert_eq!((json["opencode:opencode:new"]["helper"].as_bool(), json["codex:codex:b"].get("helper")), (Some(true), None));
    }

    #[test]
    fn a_pending_start_stops_waiting_after_a_while() {
        let mut store = Store { pending: vec![pending("claude:claude:boss", "/r/app", "opencode", 0)], ..Default::default() };
        assert!(resolve(&mut store, &[], &Repos, PENDING_MS + 1));
        assert!(store.pending.is_empty());
        let mut store = Store { pending: vec![pending("claude:claude:boss", "/r/app", "opencode", 0)], ..Default::default() };
        assert!(!resolve(&mut store, &[], &Repos, PENDING_MS - 1));
        assert_eq!(store.pending.len(), 1);
    }

    /// A Codex helper started in a terminal whose UI sat on a screen of its own for an hour
    /// before it made its session (2026-10-14), and the sessions and starts it isn't to be taken
    /// for: the next review's, and one you started with the same words.
    #[test]
    fn a_start_with_a_prompt_takes_the_session_its_process_runs_however_late() {
        const AT: i64 = 1_000_000;
        const PROMPT: &str = "Review the commits on this branch that origin/main doesn't have.\n\nCLAUDE.md has the rules.";
        let start = || Pending { helper: true, report: true, terminal: true, opens: opening(PROMPT), ..pending("claude:claude:boss", "/r/app", "codex", AT) };
        let late = AT + 66 * 60 * 1000;
        // Each session showed an hour on, its process begun when `launched` says.
        let c = |key: &'static str, prompt: Option<&'static str>, launched: i64| Candidate { key, lane: "/r/app", account: "codex", started: late, created: Some(late), prompt, launched: Some(launched) };
        // As Codex's reader keeps a prompt: its first line.
        let said = "Review the commits on this branch that origin/main doesn't have.";
        // Past the half hour, a session that opens otherwise isn't it, nor one with no prompt yet,
        // nor one with no process to say when it began; the start waits on.
        let mut store = Store { pending: vec![start()], ..Default::default() };
        let unproven = [c("codex:codex:other", Some("Fix the login bug"), AT - 2000), c("codex:codex:blank", None, AT - 2000), Candidate { launched: None, ..c("codex:codex:gone", Some(said), AT) }];
        assert!(!resolve(&mut store, &unproven, &Repos, late + 1000));
        // One that began as the start did and has finished since, its process gone, found only
        // now (the app was closed meanwhile): its own, and so not stuck.
        let mut finished = Store { pending: vec![start()], ..Default::default() };
        let done = Candidate { started: AT + 20_000, created: Some(AT + 20_000), launched: None, ..c("codex:codex:done", Some(said), AT) };
        assert!(resolve(&mut finished, &[done], &Repos, late + 1000));
        assert_eq!(finished.helper_of("codex:codex:done"), Some(("claude:claude:boss", true)));
        // Not one whose harness keeps no start time, and whose last activity only says it finished
        // then (Antigravity's): that's no sign of when it began.
        let mut finished = Store { pending: vec![start()], ..Default::default() };
        let unknown = Candidate { started: AT + 20_000, created: None, launched: None, ..c("codex:codex:unknown", Some(said), AT) };
        assert!(!resolve(&mut finished, &[unknown], &Repos, late + 1000));
        // Nor one you started an hour on with the same words.
        assert!(!resolve(&mut store, &[c("codex:codex:yours", Some(said), late)], &Repos, late + 1000));
        assert_eq!(store.pending.len(), 1);
        // The one its process runs (begun two seconds before the start was noted, as on
        // 2026-10-14) is its helper, told of as it asked.
        assert!(resolve(&mut store, &[c("codex:codex:yours", Some(said), late), c("codex:codex:review", Some(said), AT - 2000)], &Repos, late + 2000));
        assert!(store.pending.is_empty());
        assert_eq!(store.helper_of("codex:codex:review"), Some(("claude:claude:boss", true)));
        assert_eq!(store.origin_of("codex:codex:yours"), None);
        // Within the half hour it prefers that one too, over one that started first.
        let mut store = Store { pending: vec![start()], ..Default::default() };
        let sessions = [Candidate { started: AT + 100, ..c("codex:codex:yours", Some("Fix the login bug"), AT + 100) }, Candidate { started: AT + 200, ..c("codex:codex:review", Some(said), AT + 50) }];
        assert!(resolve(&mut store, &sessions, &Repos, AT + 300));
        assert_eq!(store.helper_of("codex:codex:review"), Some(("claude:claude:boss", true)));
        // Late, only in its own worktree, not another of the repo's.
        let mut store = Store { pending: vec![start()], ..Default::default() };
        assert!(!resolve(&mut store, &[Candidate { lane: "/r/app-two", ..c("codex:codex:review", Some(said), AT) }], &Repos, late + 1000));
        // Another session started a review with the same words a minute ago. The stuck one's
        // session is the stuck one's, its process begun before the newer start, and the newer
        // start's own is that start's, whichever shows first.
        let since = Pending { from: "claude:claude:other".into(), at: late - 60_000, ..start() };
        let (stuck, theirs) = (c("codex:codex:stuck", Some(said), AT + 1000), c("codex:codex:theirs", Some(said), late - 59_000));
        let mut store = Store { pending: vec![start(), since.clone()], ..Default::default() };
        assert!(resolve(&mut store, &[c("codex:codex:stuck", Some(said), AT + 1000)], &Repos, late + 1000));
        assert_eq!(store.helper_of("codex:codex:stuck"), Some(("claude:claude:boss", true)));
        assert_eq!(store.pending.iter().map(|p| p.from.as_str()).collect::<Vec<_>>(), ["claude:claude:other"]);
        let mut store = Store { pending: vec![start(), since], ..Default::default() };
        assert!(resolve(&mut store, &[theirs, stuck], &Repos, late + 1000));
        assert_eq!(store.helper_of("codex:codex:theirs"), Some(("claude:claude:other", true)));
        assert_eq!(store.helper_of("codex:codex:stuck"), Some(("claude:claude:boss", true)));
        // Two started at once with the same words: neither takes a late session it can't tell.
        let twin = Pending { from: "claude:claude:other".into(), at: AT + 1000, ..start() };
        let mut store = Store { pending: vec![start(), twin], ..Default::default() };
        assert!(!resolve(&mut store, &[c("codex:codex:stuck", Some(said), AT + 1000)], &Repos, late + 1000));
        // A process begun before a start was asked for runs no session of it, in its first half
        // hour too.
        let mut store = Store { pending: vec![pending("claude:claude:boss", "/r/app", "codex", late)], ..Default::default() };
        assert!(!resolve(&mut store, &[c("codex:codex:stuck", Some(said), AT + 1000)], &Repos, late + 1000));
        // It gives up after a day, and one without a prompt after the half hour.
        let mut store = Store { pending: vec![start(), pending("claude:claude:boss", "/r/app", "codex", AT)], ..Default::default() };
        assert!(resolve(&mut store, &[], &Repos, late));
        assert_eq!(store.pending.iter().map(|p| p.opens.is_some()).collect::<Vec<_>>(), vec![true]);
        assert!(resolve(&mut store, &[], &Repos, 1_000_000 + PROMPTED_MS + 1));
        assert!(store.pending.is_empty());
        // A background-service start (not in a terminal) with a prompt never marks itself stuck
        // and stops waiting after PENDING_MS instead of lingering for a full day.
        let bg = Pending { helper: true, report: true, terminal: false, opens: opening(PROMPT), ..pending("claude:claude:boss", "/r/app", "claude-work", AT) };
        assert!(!bg.stuck(AT + STUCK_MS));
        let mut bg_store = Store { pending: vec![bg], ..Default::default() };
        assert!(!resolve(&mut bg_store, &[], &Repos, AT + PENDING_MS - 1));
        assert!(resolve(&mut bg_store, &[], &Repos, AT + PENDING_MS + 1));
        assert!(bg_store.pending.is_empty());
        // A start without a prompt notes none.
        assert_eq!(opening("  \n "), None);
    }

    /// A Codex helper's terminal UI sat on a screen of its own for an hour, behind your windows,
    /// and nothing said so (2026-10-14).
    #[test]
    fn a_start_in_a_terminal_without_its_session_after_a_while_is_said_to_be_stuck() {
        const AT: i64 = 1_000_000;
        let start = Pending { helper: true, report: true, terminal: true, opens: opening("Review the branch"), ..pending("claude:claude:boss", "/r/app", "codex", AT) };
        assert!(!start.stuck(AT + STUCK_MS - 1));
        assert!(start.stuck(AT + STUCK_MS) && start.stuck(AT + 66 * 60_000));
        // Not once it stops waiting, nor a start in an app, which shows you its prompt, nor one
        // with no prompt, which waits for someone to type one.
        assert!(!start.stuck(AT + PROMPTED_MS + 1));
        assert!(!Pending { terminal: false, ..start.clone() }.stuck(AT + STUCK_MS));
        assert!(!Pending { opens: None, ..start.clone() }.stuck(AT + STUCK_MS));
        let boss = Session { title: "Dashboards".into(), ..crate::fixtures::session("claude:claude:boss") };
        let mut board = Board { lanes: vec![crate::fixtures::lane("/r/app", vec![boss.clone()])], ..Board::default() };
        board.apps.terminal = "Ghostty".into();
        let word = |_: &str| "Codex".to_string();
        let unread = |_: i64| None;
        // The session that asked is on the board, and needs you for it there: no notice.
        board.lanes[0].sessions[0].status = Status::Needs;
        assert!(stuck_notices(&[start.clone()], &board, word, unread, AT + 66 * 60_000).is_empty());
        // Taking a turn, it isn't laid over, so the notice says it; and put away, it's no longer
        // where you'd look.
        board.lanes[0].sessions[0].status = Status::Working;
        assert_eq!(stuck_notices(&[start.clone()], &board, word, unread, AT + 66 * 60_000).len(), 1);
        board.lanes[0].sessions[0].status = Status::Needs;
        board.lanes[0].sessions[0].archived = true;
        assert!(stuck_notices(&[start.clone()], &board, word, unread, AT + 60_000).is_empty());
        let said = stuck_notices(&[start.clone()], &board, word, unread, AT + 66 * 60_000);
        assert_eq!((said.len(), said[0].key.as_str(), said[0].title.as_str()), (1, "start:1000000", format!("Codex hasn't started in {}", board.lanes[0].callsign).as_str()));
        // Two stuck in one worktree are two notices, one dismissed apart from the other.
        let again = Pending { at: AT + 60_000, ..start.clone() };
        let two = stuck_notices(&[start.clone(), again], &board, word, unread, AT + 66 * 60_000);
        assert!(two.len() == 2 && two[0].key != two[1].key);
        assert!(said[0].text.starts_with(&format!("Codex was started in Ghostty 66 minutes ago, in {}, as a helper of “Dashboards”, and hasn't made its session yet: its terminal may be waiting on a screen of its own", board.lanes[0].callsign)), "{}", said[0].text);
        assert_eq!(said[0].screen, None);
        // Where its terminal was read, it says what that shows rather than guessing
        // (2026-11-15: Codex's review of a repo's hooks).
        let read = stuck_notices(&[start.clone()], &board, word, |at| (at == AT).then(|| "Hooks need review\n› 1. Review hooks".to_string()), AT + 5 * 60_000);
        assert_eq!(read[0].screen.as_deref(), Some("Hooks need review\n› 1. Review hooks"));
        assert!(read[0].text.ends_with("hasn't made its session yet: its terminal shows this, and waits on it to be answered before it starts. Answer it in that tab; if you closed it, dismiss this."), "{}", read[0].text);
        // Started by a session the board doesn't show, in a folder it doesn't either; and by you.
        let other = Pending { helper: false, lane: "/r/gone".into(), from: "claude:claude:gone".into(), ..start.clone() };
        assert!(stuck_notices(&[other], &board, word, unread, AT + STUCK_MS)[0].text.contains("in /r/gone, by another session, and hasn't"));
        let yours = Pending { helper: false, report: false, from: String::new(), ..start };
        let said = stuck_notices(&[yours.clone()], &board, word, unread, AT + STUCK_MS);
        assert!(said[0].text.contains(&format!("in {}, and hasn't made its session yet", board.lanes[0].callsign)), "{}", said[0].text);
        // Yours doesn't take an agent's helper that shows first, which its own start takes; it
        // takes its own, and notes no origin.
        let agents = Pending { from: "claude:claude:boss".into(), at: AT + 10, opens: opening("Check the migration"), ..yours.clone() };
        let mut store = Store { pending: vec![yours, agents], ..Default::default() };
        let helper = Candidate { key: "codex:codex:helper", lane: "/r/app", account: "codex", started: AT + 100, created: Some(AT + 100), prompt: Some("Check the migration"), launched: Some(AT + 20) };
        assert!(resolve(&mut store, &[helper], &Repos, AT + 200));
        assert_eq!(store.origin_of("codex:codex:helper").map(|o| o.key), Some("claude:claude:boss".into()));
        assert_eq!(store.pending.len(), 1);
        let mine = Candidate { key: "codex:codex:mine", lane: "/r/app", account: "codex", started: AT + 300, created: Some(AT + 300), prompt: Some("Review the branch"), launched: Some(AT + 50) };
        assert!(resolve(&mut store, &[mine], &Repos, AT + 400));
        assert!(store.pending.is_empty() && store.origin_of("codex:codex:mine").is_none());
        // Nor when it opens alike and was started first: the agent's start takes its helper.
        let yours = Pending { from: String::new(), helper: false, report: false, opens: opening("Review the branch"), ..pending("", "/r/app", "codex", AT) };
        let agents = Pending { from: "claude:claude:boss".into(), helper: true, report: true, at: AT + 10, ..yours.clone() };
        let mut store = Store { pending: vec![yours, agents], ..Default::default() };
        let helper = Candidate { key: "codex:codex:helper", lane: "/r/app", account: "codex", started: AT + 100, created: Some(AT + 100), prompt: Some("Review the branch"), launched: Some(AT + 20) };
        let other = Candidate { key: "codex:codex:other", prompt: Some("Fix the login bug"), started: AT + 150, ..helper };
        assert!(resolve(&mut store, &[helper, other], &Repos, AT + 200));
        assert_eq!(store.helper_of("codex:codex:helper"), Some(("claude:claude:boss", true)));
        assert_eq!(store.origin_of("codex:codex:other"), None);
    }

    #[test]
    fn a_headless_run_is_noted_once_it_has_outlived_its_process() {
        let run = |key: &str, live: bool| Session { headless: true, live, ..crate::fixtures::session(key) };
        let ended = run("claude:claude:ended", false);
        let visiting = Session { visitor: Some("worked here".into()), ..ended.clone() };
        let board = Board {
            lanes: vec![
                crate::fixtures::lane("/r/app", vec![crate::fixtures::session("claude:claude:boss"), ended, run("claude:claude:running", true), run("claude:claude:noted", false), run("claude:claude:unknown", false)]),
                crate::fixtures::lane("/r/app-two", vec![visiting]),
            ],
            ..Board::default()
        };
        let found: HashMap<String, String> = ["ended", "running", "noted"].iter().map(|k| (format!("claude:claude:{k}"), "claude:claude:boss".to_string())).collect();
        // A start that said which session it made named another.
        let mut store = Store::default();
        store.sessions.insert("claude:claude:noted".into(), Entry { from: "claude:claude:other".into(), how: OriginHow::Started, at: 5, helper: true, report: false, known: true });
        // Not one still running, which a later look finds again, nor one nobody found the
        // session of, and each once whatever lanes list it.
        let runs = ended_runs(&board, &found, &store);
        assert_eq!(runs, vec![("claude:claude:ended".to_string(), "claude:claude:boss".to_string())]);
        assert!(store.note_runs(&runs, 10));
        assert_eq!(store.origin_of("claude:claude:ended"), Some(SessionOrigin { key: "claude:claude:boss".into(), how: OriginHow::Started }));
        assert_eq!((store.helper_of("claude:claude:ended"), store.known_starter_of("claude:claude:ended")), (None, None));
        assert!(ended_runs(&board, &found, &store).is_empty());
        // What a start noted stays.
        assert!(!store.note_runs(&[("claude:claude:noted".to_string(), "claude:claude:boss".to_string())], 10));
        assert_eq!(store.helper_of("claude:claude:noted"), Some(("claude:claude:other", false)));

        // Inferred helpers (e.g. Aside sessions started by a coding agent) persist with helper=true.
        let mut h_board = Board::default();
        h_board.lanes.push(crate::fixtures::lane("/r", vec![
            Session { live: false, ..Session::new(crate::model::Harness::Aside, "aside", "a1") },
            Session { live: true, ..Session::new(crate::model::Harness::Aside, "aside", "a2") },
        ]));
        let h_found = HashMap::from([("aside:aside:a1".into(), "claude:claude:boss".into()), ("aside:aside:a2".into(), "claude:claude:boss".into())]);
        let helpers = ended_helpers(&h_board, &h_found, &store);
        assert_eq!(helpers, vec![("aside:aside:a1".to_string(), "claude:claude:boss".to_string())]);
        assert!(store.note_helpers(&helpers, 20));
        assert_eq!(store.helper_of("aside:aside:a1"), Some(("claude:claude:boss", false)));
        assert_eq!(store.origin_of("aside:aside:a1"), Some(SessionOrigin { key: "claude:claude:boss".into(), how: OriginHow::Started }));
    }

    #[test]
    fn old_entries_are_let_go() {
        let mut store = Store::default();
        store.sessions.insert("a".into(), Entry { from: "x".into(), how: OriginHow::Fork, at: 0, helper: false, report: false, known: false });
        store.sessions.insert("b".into(), Entry { from: "x".into(), how: OriginHow::Fork, at: KEEP_MS, helper: false, report: false, known: false });
        store.prune(KEEP_MS + 1);
        assert_eq!(store.sessions.keys().collect::<Vec<_>>(), vec!["b"]);
    }

    /// origins.json from a build that knows a way of starting this one doesn't: not an empty
    /// list to add to and write back.
    #[test]
    fn a_file_that_does_not_read_is_never_written_over() {
        let dir = crate::store::test_dir("origins-unreadable");
        let path = dir.join("origins.json");
        let note = |key: &'static str| {
            change_in(&path, move |s| s.sessions.insert(key.into(), Entry { from: "claude:claude:a".into(), how: OriginHow::Fork, at: crate::util::now_ms(), helper: false, report: false, known: false }).is_none())
        };
        // No file yet: the first note makes it.
        note("codex:codex:b").unwrap();
        assert_eq!(crate::store::read_or_default::<Store>(&path).origin_of("codex:codex:b").map(|o| o.how), Some(OriginHow::Fork));

        let newer = r#"{"sessions":{"codex:codex:b":{"from":"claude:claude:a","how":"teleported","at":5}}}"#;
        for bytes in [newer, r#"{"sessions":{"#] {
            std::fs::write(&path, bytes).unwrap();
            let e = note("codex:codex:c").unwrap_err().to_string();
            assert!(e.starts_with("origins.json doesn't read as a list of where sessions came from"), "{e}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
            // The board goes without.
            assert_eq!(crate::store::read_or_default::<Store>(&path), Store::default());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_what_older_and_newer_files_hold() {
        let store: Store = serde_json::from_str(r#"{"sessions":{"codex:codex:b":{"from":"claude:claude:a","how":"started","at":5}},"later":true}"#).unwrap();
        assert_eq!(store.origin_of("codex:codex:b"), Some(SessionOrigin { key: "claude:claude:a".into(), how: OriginHow::Started }));
        assert_eq!(serde_json::from_str::<Store>("{}").unwrap(), Store::default());
    }

    #[test]
    fn move_index_matches_store_moved_to() {
        let entry = |from: &str, how: OriginHow, at: i64| Entry { from: from.into(), how, at, helper: false, report: false, known: true };
        let mut store = Store::default();
        assert!(store.move_index().is_empty());
        // Multi-hop move (a -> b -> c), cycle back (c -> a), tie at same timestamp, missing copy,
        // same-account fork, and a non-fork start across accounts.
        store.sessions.insert("claude:two:b".into(), entry("claude:one:a", OriginHow::Fork, 10));
        store.sessions.insert("claude:three:c".into(), entry("claude:two:b", OriginHow::Fork, 20));
        store.sessions.insert("claude:one:a".into(), entry("claude:three:c", OriginHow::Fork, 30));
        store.sessions.insert("claude:two:older".into(), entry("claude:one:a", OriginHow::Fork, 5));
        store.sessions.insert("claude:four:gone".into(), entry("claude:three:c", OriginHow::Fork, 40));
        store.sessions.insert("claude:one:same".into(), entry("claude:one:a", OriginHow::Fork, 50));
        store.sessions.insert("claude:two:started".into(), entry("claude:one:a", OriginHow::Started, 60));
        store.sessions.insert("claude:two:tie1".into(), entry("claude:one:t", OriginHow::Fork, 10));
        store.sessions.insert("claude:two:tie2".into(), entry("claude:one:t", OriginHow::Fork, 10));

        let index = store.move_index();
        assert!(!index.is_empty());
        let exists = |k: &str| k != "claude:four:gone";
        for key in ["claude:one:a", "claude:two:b", "claude:three:c", "claude:one:t", "claude:one:none"] {
            assert_eq!(index.moved_to(key, exists), store.moved_to(key, exists), "mismatch for {key}");
        }
        assert_eq!(index.moved_to("claude:one:a", exists).as_deref(), Some("claude:three:c"));
        assert_eq!(index.moved_to("claude:one:a", |k| k == "claude:two:b").as_deref(), Some("claude:two:b"));
        assert_eq!(index.moved_to("claude:one:a", |_| false), None);
        assert_eq!(index.moved_to("claude:one:t", exists).as_deref(), Some("claude:two:tie2"));
        assert_eq!(index.follow("claude:one:a", exists), "claude:three:c");
        assert_eq!(index.follow("claude:one:none", exists), "claude:one:none");
        assert_eq!(store.follow_move("claude:one:a", exists), "claude:three:c");
        assert_eq!(store.follow_move("claude:one:none", exists), "claude:one:none");
    }

    #[test]
    fn explicit_move_chains_survive_expired_hops_move_backs_and_same_account_moves() {
        let mut store = Store::default();
        // Multi-hop move: Claude -> Codex -> Claude2, recording seen_through on each outgoing leg.
        assert!(store.record_move("claude:one:a", "codex:codex:b", 100, Some(95)));
        // Idempotent repeat does not add a duplicate leg or overwrite seen_through.
        assert!(!store.record_move("claude:one:a", "codex:codex:b", 105, Some(99)));
        assert!(store.record_move("codex:codex:b", "claude:two:c", 200, Some(190)));

        // Even when the middle leg `b` has aged off the board, `a` still resolves to `c`.
        let without_middle = |k: &str| k != "codex:codex:b";
        assert_eq!(store.moved_to("claude:one:a", without_middle).as_deref(), Some("claude:two:c"));
        assert_eq!(store.move_index().moved_to("claude:one:a", without_middle).as_deref(), Some("claude:two:c"));
        assert_eq!(store.moved_to("claude:two:c", without_middle), None);

        // Prior leg lookup finds `a` with its `seen_through` watermark when moving back to `one`.
        let prior = store.prior_leg_for_account("claude:two:c", "one", |_| true).unwrap();
        assert_eq!((prior.key.as_str(), prior.seen_through), ("claude:one:a", Some(95)));

        // Move back to `a` (A -> B -> C -> A): `a` is now the active head (no cycle!), while `b`
        // and `c` both resolve to `a`.
        assert!(store.record_move("claude:two:c", "claude:one:a", 300, Some(280)));
        let all_here = |_: &str| true;
        assert_eq!(store.moved_to("claude:one:a", all_here), None);
        assert_eq!(store.moved_to("codex:codex:b", all_here).as_deref(), Some("claude:one:a"));
        assert_eq!(store.moved_to("claude:two:c", all_here).as_deref(), Some("claude:one:a"));
        let idx = store.move_index();
        for key in ["claude:one:a", "codex:codex:b", "claude:two:c"] {
            assert_eq!(idx.moved_to(key, all_here), store.moved_to(key, all_here), "index mismatch for {key}");
        }

        // Same-account worktree/resume copy is also tracked explicitly.
        assert!(store.record_move("claude:one:work1", "claude:one:work2", 400, Some(390)));
        assert_eq!(store.moved_to("claude:one:work1", all_here).as_deref(), Some("claude:one:work2"));
        assert_eq!(store.move_index().moved_to("claude:one:work1", all_here).as_deref(), Some("claude:one:work2"));

        // JSON round-trip preserves explicit chains cleanly.
        let json = serde_json::to_string(&store).unwrap();
        let back: Store = serde_json::from_str(&json).unwrap();
        assert_eq!(back.chains, store.chains);
    }

    #[test]
    fn move_index_aliases_follows_only_incoming_predecessors() {
        let fork = |from: &str, at: i64| Entry { from: from.into(), how: OriginHow::Fork, at, helper: false, report: false, known: true };
        fn sorted(mut v: Vec<&str>) -> Vec<&str> {
            v.sort_unstable();
            v
        }

        // Legacy sibling forks (A -> B and A -> C): C's aliases include A, NOT sibling B.
        let mut store = Store::default();
        store.sessions.insert("codex:atlas:b".into(), fork("claude:northwind:a", 10));
        store.sessions.insert("claude:kestrel:c".into(), fork("claude:northwind:a", 20));
        // Multi-hop legacy (A -> C -> D): D's aliases include C and A, NOT sibling B.
        store.sessions.insert("codex:spruce:d".into(), fork("claude:kestrel:c", 30));
        // Mixed legacy + explicit chain (D -> E): E's aliases include D, C, A, NOT sibling B.
        store.record_move("codex:spruce:d", "claude:cedar:e", 40, None);
        let idx = store.move_index();
        assert_eq!(sorted(idx.aliases("claude:kestrel:c")), vec!["claude:northwind:a"]);
        assert_eq!(sorted(idx.aliases("codex:spruce:d")), vec!["claude:kestrel:c", "claude:northwind:a"]);
        assert_eq!(sorted(idx.aliases("claude:cedar:e")), vec!["claude:kestrel:c", "claude:northwind:a", "codex:spruce:d"]);

        // Dead forward chain leg ([X, Y, Z] with Y active): aliases(Y) includes X, NOT forward Z.
        let mut chain = Store::default();
        chain.record_move("claude:one:x", "claude:two:y", 100, None);
        chain.record_move("claude:two:y", "claude:three:z", 200, None);
        assert_eq!(sorted(chain.move_index().aliases("claude:two:y")), vec!["claude:one:x"]);

        // Move-back ([M, N, M]): M's latest occurrence is at index 2, so N is a predecessor.
        let mut back = Store::default();
        back.record_move("claude:one:m", "codex:two:n", 100, None);
        back.record_move("codex:two:n", "claude:one:m", 200, None);
        assert_eq!(sorted(back.move_index().aliases("claude:one:m")), vec!["codex:two:n"]);

        // Legacy cycle terminates cleanly.
        let mut cyc = Store::default();
        cyc.sessions.insert("codex:two:b".into(), fork("claude:one:a", 10));
        cyc.sessions.insert("claude:one:a".into(), fork("codex:two:b", 20));
        assert_eq!(sorted(cyc.move_index().aliases("claude:one:a")), vec!["codex:two:b"]);
    }

    #[test]
    fn unresolved_hop_resolution_targets_only_matching_leg_and_preserves_revisited_source_or_dest() {
        let mut store = Store::default();
        // A (id 1) -> B (id 2, Unknown) -> A (id 3, Safe) -> B (id 4, Unknown)
        store.record_move_with("claude:one:a", "claude:two:b", 100, None, None);
        store.record_move_with("claude:two:b", "claude:one:a", 200, None, Some(false));
        store.record_move_with("claude:one:a", "claude:two:b", 300, None, None);
        let id_a0 = store.chains[0].legs[0].id;
        let id_a2 = store.chains[0].legs[2].id;
        let id_b3 = store.chains[0].legs[3].id;

        // Only the latest visit to B (id_b3) is eligible to be resolved from current board state;
        // leg 1 (the superseded earlier visit to B) must NOT be yielded or cleared.
        let hops = store.unresolved_hops_from("claude:one:a", Some(id_a0));
        assert_eq!(
            hops,
            vec![UnresolvedHop { from: "claude:one:a".into(), to: "claude:two:b".into(), leg_id: id_b3, from_skips: None }]
        );
        assert!(store.update_leg_escalation(&hops[0], false));
        assert_eq!(store.chains[0].legs[3].escalates, Some(false));
        assert_eq!(store.chains[0].legs[1].escalates, None, "earlier visit to B must stay unresolved");
        // Pre-move mail from id_a0 still sees Unknown across the full tail (because leg 1 is None),
        // while mail from id_a2 (after returning to A) sees id_b3 as Safe.
        assert_eq!(
            store.moves_from("claude:one:a", Some(id_a0)),
            MoveResolution::Moved { target: "claude:two:b".into(), target_leg_id: Some(id_b3), escalates: None }
        );
        assert_eq!(
            store.moves_from("claude:one:a", Some(id_a2)),
            MoveResolution::Moved { target: "claude:two:b".into(), target_leg_id: Some(id_b3), escalates: Some(false) }
        );

        // Source-revisit protection (Finding 3): for `A -> B (Unknown) -> A`:
        // - Without `from_skips` captured at departure, returning to A invalidates resolving A -> B
        //   from A's new live permissions (both `unresolved_hops_from` and `update_leg_escalation` refuse).
        let mut no_src = Store::default();
        no_src.record_move_with("claude:one:a", "claude:two:b", 100, None, None);
        let id_b_nosrc = no_src.chains[0].legs[1].id;
        let stale_hop = UnresolvedHop { from: "claude:one:a".into(), to: "claude:two:b".into(), leg_id: id_b_nosrc, from_skips: None };
        no_src.record_move_with("claude:two:b", "claude:one:a", 200, None, Some(false));
        assert!(no_src.unresolved_hops_from("claude:one:a", Some(no_src.chains[0].legs[0].id)).is_empty(), "revisited source without departure from_skips must not be resolved");
        assert!(!no_src.update_leg_escalation(&stale_hop, false), "write-lock recheck must reject hop after source was revisited");

        // - WITH `from_skips: Some(false)` captured at departure, resolving A -> B stays eligible
        //   and carries `from_skips: Some(false)` so returned A's new bypass mode cannot clear it!
        let mut with_src = Store::default();
        with_src.record_move_with_source("claude:one:a", "claude:two:b", 100, None, None, Some(false));
        with_src.record_move_with_source("claude:two:b", "claude:one:a", 200, None, Some(false), Some(true));
        let src_hops = with_src.unresolved_hops_from("claude:one:a", Some(with_src.chains[0].legs[0].id));
        assert_eq!(src_hops.len(), 1);
        assert_eq!(src_hops[0].from_skips, Some(false));
    }

    #[test]
    fn unpersisted_move_recovery_merges_exact_occurrence_and_synchronizes_retirement_with_reads() {
        let dir = crate::store::test_dir("origins-unpersisted-recovery");
        let path = dir.join("origins.json");
        let sync = Mutex::new(());
        let t1 = crate::util::now_ms() - 3_000;
        let t2 = t1 + 500;
        let t3 = t2 + 500;
        let pending: Mutex<Vec<UnpersistedMove>> = Mutex::new(vec![UnpersistedMove {
            from: "claude:one:a".into(),
            to: "claude:two:b".into(),
            at: t1,
            seen_through: Some(t1 - 10),
            escalates: Some(true),
            from_skips: Some(false),
            phase: MovePhase::Committed,
        }]);

        // Case 1: Subsequent write `B -> A` runs through `change_in_with_pending`: pending `A -> B`
        // is merged BEFORE `B -> A` under the file lock and retired once written, so the chain on
        // disk is `[A, B(esc=true), A(esc=false)]` with `A` active (no fabricated 3rd move).
        change_in_with_pending(&path, &sync, &pending, |s| s.record_move_with("claude:two:b", "claude:one:a", t2, Some(t2 - 20), Some(false))).unwrap();
        assert!(pending.lock().unwrap().is_empty(), "persisted move must be retired from in-memory failover");
        let loaded = store::read::<Store>(&path, WHAT).unwrap().unwrap();
        let keys: Vec<&str> = loaded.chains[0].legs.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys, vec!["claude:one:a", "claude:two:b", "claude:one:a"]);
        assert_eq!(loaded.chains[0].legs[1].escalates, Some(true));
        assert_eq!(loaded.chains[0].legs[2].escalates, Some(false));
        assert_eq!(loaded.current_leg_id("claude:one:a"), loaded.chains[0].legs[2].id);

        // Case 2 (Finding 1): Disk already contains `A -> B (safe) -> A (safe)`, and a NEW 3rd hop
        // `A -> B (escalates=true)` at t3 fails to persist. Merging MUST append the 3rd hop with
        // its own escalation instead of matching the 1st `A -> B` and retiring with A still head!
        let path_third = dir.join("origins-third.json");
        let pending_third: Mutex<Vec<UnpersistedMove>> = Mutex::new(Vec::new());
        change_in_with_pending(&path_third, &sync, &pending_third, |s| {
            s.record_move_with("claude:one:a", "claude:two:b", t1, None, Some(false));
            s.record_move_with("claude:two:b", "claude:one:a", t2, None, Some(false))
        })
        .unwrap();
        pending_third.lock().unwrap().push(UnpersistedMove {
            from: "claude:one:a".into(),
            to: "claude:two:b".into(),
            at: t3,
            seen_through: None,
            escalates: Some(true),
            from_skips: Some(false),
            phase: MovePhase::Committed,
        });
        // Next unrelated write persists and retires the failed 3rd hop.
        change_in_with_pending(&path_third, &sync, &pending_third, |s| s.unseen.insert("other".into())).unwrap();
        assert!(pending_third.lock().unwrap().is_empty());
        let after_third = store::read::<Store>(&path_third, WHAT).unwrap().unwrap();
        let keys3: Vec<&str> = after_third.chains[0].legs.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys3, vec!["claude:one:a", "claude:two:b", "claude:one:a", "claude:two:b"]);
        assert_eq!(after_third.chains[0].legs[1].escalates, Some(false));
        assert_eq!(after_third.chains[0].legs[3].escalates, Some(true), "3rd hop must append with its own escalation verdict");

        // Case 3 (Finding 2): Synchronized read+overlay vs write+retire interleaving with a barrier:
        // a reader holding `sync` across disk read + overlay can NEVER observe pre-write disk paired
        // with post-retire empty `pending`.
        let path_race = dir.join("origins-race.json");
        let sync_race = Arc::new(Mutex::new(()));
        let pending_race = Arc::new(Mutex::new(vec![UnpersistedMove {
            from: "claude:one:r".into(),
            to: "claude:two:r2".into(),
            at: t1,
            seen_through: None,
            escalates: Some(true),
            from_skips: Some(false),
            phase: MovePhase::Committed,
        }]));
        let (writer_spawned_tx, writer_spawned_rx) = std::sync::mpsc::channel();
        let (writer_handle_tx, writer_handle_rx) = std::sync::mpsc::channel();
        let p_w = path_race.clone();
        let s_w = sync_race.clone();
        let pend_w = pending_race.clone();
        let snap = current_checked_at_with(&path_race, &sync_race, &pending_race, || {
            // Directly assert `sync_race` is locked across disk read + overlay so writer cannot retire yet.
            assert!(s_w.try_lock().is_err(), "sync must remain held between disk read and overlay");
            let h = std::thread::spawn(move || {
                writer_spawned_tx.send(()).unwrap();
                change_in_with_pending(&p_w, &s_w, &pend_w, |s| s.unseen.insert("flush".into())).unwrap();
            });
            writer_spawned_rx.recv().unwrap();
            writer_handle_tx.send(h).unwrap();
        })
        .unwrap();
        assert!(matches!(snap.moves_from("claude:one:r", Some(0)), MoveResolution::Moved { escalates: Some(true), .. }), "reader must observe move from pending before writer retires it");
        writer_handle_rx.recv().unwrap().join().unwrap();
        assert!(pending_race.lock().unwrap().is_empty());
        let after_retire = current_checked_at_with(&path_race, &sync_race, &pending_race, || {}).unwrap();
        assert!(matches!(after_retire.moves_from("claude:one:r", Some(0)), MoveResolution::Moved { escalates: Some(true), .. }), "reader after retirement must observe move from disk");

        // Case 4: Even if `B -> A` at t2 was already written directly to disk by another writer
        // before `A -> B` at t1 was overlaid, merging prepends `A` before `B` while preserving
        // `B` and `A`'s durable leg IDs!
        let mut disk_only = Store::default();
        disk_only.record_move_with("claude:two:b", "claude:one:a", t2, None, Some(false));
        let b_id_before = disk_only.chains[0].legs[0].id;
        let a_id_before = disk_only.chains[0].legs[1].id;
        let late_pending = Mutex::new(vec![UnpersistedMove {
            from: "claude:one:a".into(),
            to: "claude:two:b".into(),
            at: t1,
            seen_through: None,
            escalates: Some(true),
            from_skips: Some(false),
            phase: MovePhase::Committed,
        }]);
        overlay_unpersisted_from(&mut disk_only, &late_pending);
        let keys2: Vec<&str> = disk_only.chains[0].legs.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys2, vec!["claude:one:a", "claude:two:b", "claude:one:a"]);
        assert_eq!((disk_only.chains[0].legs[1].id, disk_only.chains[0].legs[2].id), (b_id_before, a_id_before), "prepending recovered leg must preserve existing durable leg IDs");
        assert_eq!(disk_only.chains[0].legs[1].escalates, Some(true));

        // Case 5 (Finding 1 & Finding 9): Repeated endpoints `A -> B (None) -> A (Safe) -> B (None)`
        // in `UNPERSISTED_MOVES`:
        // - In-memory overlay MUST NOT allocate ephemeral sequential IDs (`current_leg_id_checked`
        //   returns `None`, non-escalating `moves_from` returns `Provisional`, and `unresolved_hops_from`
        //   skips unpersisted legs).
        // - Once flushed to disk via `change_in_with_pending`, resolving ONLY the last visit's
        //   durable hop leaves the first visit's `None` untouched!
        let path_rep = dir.join("origins-repeated-unpersisted.json");
        let rep_pending: Mutex<Vec<UnpersistedMove>> = Mutex::new(vec![
            UnpersistedMove { from: "claude:one:a".into(), to: "claude:two:b".into(), at: t1, seen_through: None, escalates: None, from_skips: Some(false), phase: MovePhase::Committed },
            UnpersistedMove { from: "claude:two:b".into(), to: "claude:one:a".into(), at: t2, seen_through: None, escalates: Some(false), from_skips: Some(false), phase: MovePhase::Committed },
            UnpersistedMove { from: "claude:one:a".into(), to: "claude:two:b".into(), at: t3, seen_through: None, escalates: None, from_skips: Some(false), phase: MovePhase::Committed },
        ]);
        let overlaid = current_checked_at_with(&path_rep, &sync, &rep_pending, || {}).unwrap();
        assert_eq!(overlaid.current_leg_id_checked("claude:two:b"), None, "unpersisted overlay must never mint a fake durable ID");
        assert_eq!(overlaid.moves_from("claude:one:a", Some(0)), MoveResolution::Provisional, "unpersisted non-escalating move must not expose ephemeral target_leg_id");
        assert!(overlaid.unresolved_hops_from("claude:one:a", Some(0)).is_empty());
        // Flush to disk and resolve ONLY the last visit to B.
        change_in_with_pending(&path_rep, &sync, &rep_pending, |s| s.unseen.insert("flush-rep".into())).unwrap();
        assert!(rep_pending.lock().unwrap().is_empty());
        let flushed = store::read::<Store>(&path_rep, WHAT).unwrap().unwrap();
        let a0_id = flushed.chains[0].legs[0].id;
        let b1_id = flushed.chains[0].legs[1].id;
        let b3_id = flushed.chains[0].legs[3].id;
        let hops = flushed.unresolved_hops_from("claude:one:a", Some(a0_id));
        assert_eq!(hops.len(), 1);
        assert_eq!(hops[0].leg_id, b3_id);
        change_in_with_pending(&path_rep, &sync, &rep_pending, |s| s.update_leg_escalation(&hops[0], false)).unwrap();
        let after_res = store::read::<Store>(&path_rep, WHAT).unwrap().unwrap();
        assert_eq!(after_res.chains[0].legs[1].id, b1_id);
        assert_eq!(after_res.chains[0].legs[1].escalates, None, "resolving last visit must NOT clear first visit's unknown verdict");
        assert_eq!(after_res.chains[0].legs[3].escalates, Some(false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn durable_leg_id_handles_post_prune_moves_rollback_anchor_and_unified_move_phase_recovery() {
        let now = crate::util::now_ms();
        let old = now - KEEP_MS - 1_000;
        let mut store = Store::default();
        store.record_move_with("claude:one:a", "claude:two:b", old, None, Some(false));
        let b_id = store.current_leg_id("claude:two:b");
        assert!(b_id > 0);
        // Unknown newer leg_id (> pruned_through) on a stale snapshot -> StaleSnapshot.
        assert_eq!(store.moves_from("claude:one:a", Some(b_id + 10)), MoveResolution::StaleSnapshot);

        // Pruning the expired 90-day-old `A -> B` chain advances `pruned_through` so a fresh held
        // message anchored at `b_id` resolves as `Stayed` while no subsequent moves exist.
        store.prune(now);
        assert!(store.chains.is_empty());
        assert!(store.pruned_through >= b_id);
        assert_eq!(store.moves_from("claude:two:b", Some(b_id)), MoveResolution::Stayed, "pruned chain must not look like a stale snapshot");
        assert_eq!(store.moves_from("claude:two:b", Some(b_id + 1)), MoveResolution::StaleSnapshot, "id above pruned_through still detects stale snapshot");

        // Finding 4: A subsequent move recorded AFTER pruning (`B -> C`, or an escalating round
        // trip `B -> C (escalates=true) -> B (safe)`) MUST be resolved for mail anchored at `b_id`!
        let mut post_prune_move = store.clone();
        post_prune_move.record_move_with("claude:two:b", "claude:three:c", now, None, Some(false));
        let c_id = post_prune_move.current_leg_id("claude:three:c");
        assert_eq!(
            post_prune_move.moves_from("claude:two:b", Some(b_id)),
            MoveResolution::Moved { target: "claude:three:c".into(), target_leg_id: Some(c_id), escalates: Some(false) },
            "pruned b_id must resolve subsequent B -> C recorded after pruning"
        );
        let mut post_prune_rt = store.clone();
        post_prune_rt.record_move_with("claude:two:b", "claude:three:c", now, None, Some(true));
        post_prune_rt.record_move_with("claude:three:c", "claude:two:b", now + 10, None, Some(false));
        let b_returned_id = post_prune_rt.current_leg_id("claude:two:b");
        assert_eq!(
            post_prune_rt.moves_from("claude:two:b", Some(b_id)),
            MoveResolution::Moved { target: "claude:two:b".into(), target_leg_id: Some(b_returned_id), escalates: Some(true) },
            "pruned b_id must catch escalating round trip recorded after pruning"
        );

        // Finding 10: Mail held for A DURING a first provisional `A -> B` (`MovePhase::Launching`)
        // carries A's newly allocated nonzero `a_id`. Rolling back `B` via `forget_key` preserves
        // A's anchor so `moves_from(A, Some(a_id))` returns `Stayed` (NOT `StaleSnapshot`) and a
        // subsequent `A -> C` move is still detected!
        let mut rb_store = Store::default();
        assert!(rb_store.record_move_phase("claude:one:a", "claude:two:b", now, None, MovePhase::Launching).0);
        let a_during_launch = rb_store.current_leg_id("claude:one:a");
        assert!(a_during_launch > 0);
        assert_eq!(rb_store.moves_from("claude:one:a", Some(a_during_launch)), MoveResolution::Provisional);
        assert!(rb_store.pending_handovers().is_empty(), "unconfirmed terminal Launching move must NOT auto-replay handover on restart");
        assert!(rb_store.forget_key("claude:two:b"));
        rb_store.prune(now + 100);
        assert_eq!(rb_store.moves_from("claude:one:a", Some(a_during_launch)), MoveResolution::Stayed, "rolled-back provisional move must keep source leg anchor resolvable");
        rb_store.record_move_with("claude:one:a", "claude:three:c", now + 200, None, Some(true));
        assert!(
            matches!(rb_store.moves_from("claude:one:a", Some(a_during_launch)), MoveResolution::Moved { target, escalates: Some(true), .. } if target == "claude:three:c"),
            "subsequent move after rollback must still apply to mail held during the failed launch"
        );

        // Finding 7 & Finding 11: Unified `MovePhase` covers BOTH async-ID AND known-ID confirmed
        // launches, keeps `Transferring` persisted across `begin_handover_commit` until
        // `complete_handover_leg`, and never confuses unconfirmed `Launching` with confirmed moves.
        let mut known_store = Store::default();
        let (_, known_leg_id) = known_store.record_move_phase(
            "claude:one:src",
            "claude:two:dst",
            now,
            Some(now - 500),
            MovePhase::Transferring { was_pinned: true, only_here: false, awaiting_commit: true },
        );
        let known_leg_id = known_leg_id.unwrap();
        let mut reloaded_known: Store = serde_json::from_str(&serde_json::to_string(&known_store).unwrap()).unwrap();
        assert_eq!(reloaded_known.moves_from("claude:one:src", Some(0)), MoveResolution::Provisional);
        assert_eq!(
            reloaded_known.pending_handovers(),
            vec![ResolvedHandover { leg_id: known_leg_id, from: "claude:one:src".into(), copy: "claude:two:dst".into(), was_pinned: true, only_here: false }]
        );
        // Step 1 of `hand_over_session` (`begin_handover_commit`): commits escalation (`awaiting_commit: false`)
        // while KEEPING `Transferring` alive across a simulated restart before ownership writes!
        let (changed, commit_leg_id) = reloaded_known.record_move_with_source_phase(
            "claude:one:src",
            "claude:two:dst",
            now + 50,
            Some(now - 500),
            Some(false),
            Some(false),
            MovePhase::Transferring { was_pinned: true, only_here: false, awaiting_commit: false },
        );
        assert!(changed);
        assert_eq!(commit_leg_id, Some(known_leg_id));
        let mut crashed_mid_handover: Store = serde_json::from_str(&serde_json::to_string(&reloaded_known).unwrap()).unwrap();
        assert_eq!(
            crashed_mid_handover.moves_from("claude:one:src", Some(0)),
            MoveResolution::Moved { target: "claude:two:dst".into(), target_leg_id: Some(known_leg_id), escalates: Some(false) }
        );
        assert_eq!(
            crashed_mid_handover.pending_handovers().len(),
            1,
            "restart after recording leg and before ownership writes must still replay handover"
        );
        // Step 2: `complete_handover_leg` after ownership writes finish transitions to `Committed`.
        assert!(crashed_mid_handover.complete_handover_leg("claude:one:src", "claude:two:dst", Some(known_leg_id)));
        assert!(crashed_mid_handover.pending_handovers().is_empty());

        // Finding 8: `resolve_pending_handovers_with` MUST NOT return newly matched handovers when
        // persisting `origins.json` fails!
        let mut async_store = Store::default();
        async_store.pending.push(Pending {
            from: "claude:one:src".into(),
            how: OriginHow::Fork,
            lane: "/work".into(),
            account: "codex".into(),
            at: now - 1_000,
            helper: false,
            report: false,
            opens: None,
            terminal: false,
        });
        async_store.handovers.insert(now - 1_000, PendingHandover { keep: false, was_pinned: true, seen_through: Some(now - 2_000) });
        let cand = Candidate { key: "codex:codex:dst", lane: "/work", account: "codex", started: now - 500, created: None, prompt: None, launched: None };
        let (fail_changed, fail_handovers) = resolve_pending_handovers_with(&async_store, &[cand], &Repos, now, |apply| {
            let mut copy = async_store.clone();
            let _ = apply(&mut copy);
            anyhow::bail!("simulated disk full while saving origins.json")
        });
        assert!(!fail_changed);
        assert!(fail_handovers.is_empty(), "failed origins.json save must NEVER return newly matched handovers");
    }
}
