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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::support_dir;
use crate::model::{Board, OriginHow, SessionOrigin};
use crate::store;
use crate::todos::Lanes;

mod moves;
pub use moves::*;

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
/// How long a pre-launch `MovePhase::Launching` terminal move waits for its copy to appear on
/// the board after a server stop before `reconcile_launching` rolls it back so held mail unblocks.
pub const LAUNCHING_TIMEOUT_MS: i64 = 2 * 60 * 1000;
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
    /// Starts among `pending` (by `Pending::at`) whose process ended without making their
    /// session (starting.rs `ended`), kept only until the session that asked for one, which waits
    /// on its report, is told (helpers.rs `News::Closed`, `told_closed`): one takes no session,
    /// and isn't waited for (`waiting_for`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub ended: std::collections::BTreeSet<i64>,
    /// Helpers among `sessions` whose session was told they hadn't shown up (helpers.rs
    /// `News::Unseen`), so a server started since doesn't tell it again (`told_unseen`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub unseen: std::collections::BTreeSet<String>,
    /// Helpers among `sessions` started with a known key that have shown up on the board (or in
    /// the archive), so a server started since doesn't report them as `News::Unseen` after they
    /// are archived or removed (`noted_seen`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub seen: std::collections::BTreeSet<String>,
    /// Sessions created by a non-destructive handoff (`keep: true`): they stay linked to their
    /// source via `OriginHow::Fork`, without marking the source as moved or blocking sends to it.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub kept: std::collections::BTreeSet<String>,
    /// Forks among `sessions` that copied nothing and began on a first message you wrote in place
    /// of the session's own (`ForkPoint::First`): their first prompt is yours, whatever started
    /// the session they're noted as forks of (passon.rs).
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub afresh: std::collections::BTreeSet<String>,
    /// Sessions that began incognito (incognito.rs), by key. Kept however old, with where the
    /// ones in their groups came from: a record outlasts `KEEP_MS`, and is still to be kept apart.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub incognito: std::collections::BTreeSet<String>,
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
    /// Sources of exact-ID `UnpersistedMove` overlays that returned `MergeOutcome::Deferred`
    /// against an older valid disk snapshot (`overlay_unpersisted_from`), so checked readers
    /// return `MoveResolution::StaleSnapshot` instead of `Stayed` for affected sessions.
    #[serde(skip)]
    pub(super) deferred_sources: HashSet<String>,
}

pub(super) fn is_zero_u64(n: &u64) -> bool {
    *n == 0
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
    /// Its session is incognito (`Store::incognito`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incognito: bool,
}

impl Pending {
    /// How long it waits: a start in a terminal with a prompt waits a day, for a session that
    /// opens with it once its terminal UI's prompt is answered; any other start (a background
    /// service like `claude --bg`, a desktop app, or a blank terminal) waits half an hour.
    fn waits(&self) -> i64 {
        if self.terminal && self.opens.is_some() { PROMPTED_MS } else { PENDING_MS }
    }

    /// Whether this pending start is still within its wait window (`waits`).
    pub fn active(&self, now: i64) -> bool {
        now - self.at <= self.waits()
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
    /// Forgets the start made `at`, with any handover and ended mark of its. Says whether it
    /// changed.
    fn forget_start(&mut self, at: i64) -> bool {
        let before = self.pending.len();
        self.pending.retain(|p| p.at != at);
        let removed_handover = self.handovers.remove(&at).is_some();
        let unmarked = self.ended.remove(&at);
        self.pending.len() != before || removed_handover || unmarked
    }

    /// The starts still waited for: `pending` less those whose process ended (`ended`).
    pub fn waiting(&self) -> impl Iterator<Item = &Pending> {
        self.pending.iter().filter(|p| !self.ended.contains(&p.at))
    }

    /// The start made `at` ended without making its session (`end_start`). Says whether it
    /// changed.
    fn end_start(&mut self, at: i64) -> bool {
        let Some(p) = self.pending.iter().find(|p| p.at == at) else { return false };
        if p.report && !p.from.is_empty() {
            self.ended.insert(at)
        } else {
            self.forget_start(at)
        }
    }

    /// Where the session with this key came from.
    pub fn origin_of(&self, key: &str) -> Option<SessionOrigin> {
        self.sessions.get(key).map(|e| SessionOrigin { key: e.from.clone(), how: e.how })
    }

    /// Whether `key` (or its `Fork` lineage, falling back to `origin` on the first hop when
    /// `self.sessions` has no entry for `key`) crossed into another account of the same harness.
    /// Used when resuming, forking, or moving a Claude Code session so its account-mismatch dialog
    /// stays suppressed (Claude Code preserves the original account's `session-owner` in moved
    /// transcripts across subsequent turns).
    pub fn moved_from_another_account(&self, key: &str, origin: Option<&SessionOrigin>) -> bool {
        fn same_harness_move(from: &str, to: &str) -> bool {
            let mut f = from.splitn(3, ':');
            let mut t = to.splitn(3, ':');
            let (fh, fa) = (f.next().unwrap_or_default(), f.next().unwrap_or_default());
            let (th, ta) = (t.next().unwrap_or_default(), t.next().unwrap_or_default());
            !fh.is_empty() && !fa.is_empty() && !ta.is_empty() && fh == th && fa != ta
        }
        let prev_in_chain = |k: &str| {
            self.chains.iter().find_map(|c| {
                let i = c.legs.iter().rposition(|l| l.key == k)?;
                i.checked_sub(1).map(|p| c.legs[p].key.as_str())
            })
        };
        let mut at = key;
        let mut seen = HashSet::new();
        let mut fallback = origin;
        while seen.insert(at) {
            let first = fallback.take();
            let from = self
                .sessions
                .get(at)
                .filter(|e| e.how == OriginHow::Fork)
                .map(|e| e.from.as_str())
                .or_else(|| prev_in_chain(at))
                .or_else(|| first.filter(|o| o.how == OriginHow::Fork).map(|o| o.key.as_str()));
            let Some(from) = from else {
                return false;
            };
            if same_harness_move(from, at) {
                return true;
            }
            at = from;
        }
        false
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
    /// (send/wake.rs `wakes`).
    pub fn known_starter_of(&self, key: &str) -> Option<&str> {
        let started = |k: &str| self.sessions.get(k).filter(|e| e.how == OriginHow::Started);
        let entry = started(key).or_else(|| self.move_index().aliases(key).into_iter().find_map(started))?;
        entry.known.then_some(entry.from.as_str())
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
        if self.incognito.contains(key) {
            self.incognito.insert(copy.to_string());
        }
        copy != key && copy != entry.from && self.sessions.insert(copy.to_string(), entry.clone()).is_none_or(|old| Entry { at: now, ..old } != entry)
    }

    fn prune(&mut self, now: i64) {
        let incognito = crate::incognito::members(self);
        self.sessions.retain(|k, e| now - e.at < KEEP_MS || incognito.contains(k));
        self.pending.retain(|p| now - p.at < p.waits());
        let sessions = &self.sessions;
        self.unseen.retain(|k| sessions.contains_key(k));
        self.seen.retain(|k| sessions.contains_key(k));
        self.kept.retain(|k| sessions.contains_key(k));
        self.afresh.retain(|k| sessions.contains_key(k));
        let pending_at: HashSet<i64> = self.pending.iter().map(|p| p.at).collect();
        self.handovers.retain(|at, _| pending_at.contains(at));
        self.ended.retain(|at| pending_at.contains(at));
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
    let starts: Vec<Pending> = store.pending.iter().filter(|q| now - q.at <= q.waits() && !store.ended.contains(&q.at)).cloned().collect();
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
        // Its process ended without making its session: a session that shows now is another's.
        if store.ended.contains(&p.at) {
            waiting.push(p);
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
                if p.incognito {
                    store.incognito.insert(s.key.to_string());
                }
                let ho = store.handovers.remove(&p.at);
                // A start from no session found its session, and has no origin to note.
                if !p.from.is_empty() {
                    let from = p.from.clone();
                    store.sessions.insert(s.key.to_string(), Entry { from: p.from, how: p.how, at: p.at, helper: p.helper, report: p.report, known: false });
                    if let Some(h) = ho {
                        if h.keep {
                            store.kept.insert(s.key.to_string());
                        } else {
                            let phase = MovePhase::transferring(h.was_pinned, true, ArchiveState::Pending, true);
                            let (_, leg_id) = store.record_move_phase(&from, s.key, p.at, h.seen_through, phase);
                            handovers.push(ResolvedHandover {
                                leg_id: leg_id.unwrap_or(0),
                                chain_idx: 0,
                                from,
                                copy: s.key.to_string(),
                                head: s.key.to_string(),
                                was_pinned: h.was_pinned,
                                only_here: true,
                                archive: ArchiveState::Pending,
                                retire_source: true,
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
    change_in_with_pending(path, &ORIGINS_IO, &UNPERSISTED_MOVES, f).map(|_| ())
}

/// Serializes in-process `origins.json` read+overlay against write+retire so a reader can never
/// observe the pre-write file on disk paired with an already-retired `UNPERSISTED_MOVES` list.
static ORIGINS_IO: Mutex<()> = Mutex::new(());

/// Monotonic revision bumped whenever `origins.json` or `UNPERSISTED_MOVES` mutates in this
/// process, enabling O(1) lock-free move-change detection inside latency-sensitive RPC writer guards.
static MOVES_REVISION: AtomicU64 = AtomicU64::new(0);

/// Current in-process origins mutation counter (for lock-free pre-write checks).
pub fn moves_revision() -> u64 {
    MOVES_REVISION.load(Ordering::Acquire)
}

/// Combined in-process (`moves_revision`) + on-disk (`origins.json` metadata/inode/tail) stamp so
/// lock-free pre-write guards detect both in-process overlays AND external process replacements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotStamp {
    pub rev: u64,
    pub disk: Option<(u64, u128, Option<(u64, u64)>, u64)>,
}

pub fn snapshot_stamp_at(p: &Path) -> SnapshotStamp {
    SnapshotStamp { rev: moves_revision(), disk: crate::util::file_stamp(p) }
}

/// Runs `f` under `sync` and `origins.json`'s file lock, merging any previously unpersisted
/// in-memory moves into their exact chronological positions before applying `f` and retiring
/// applied/reflected items (keeping `Deferred` exact-ID overlays for retry). Returns `Ok(true)`
/// when disk changed or any pending overlay retired, `Ok(false)` when nothing progressed.
fn change_in_with_pending(
    path: &Path,
    sync: &Mutex<()>,
    pending_lock: &Mutex<Vec<UnpersistedMove>>,
    f: impl FnOnce(&mut Store) -> bool,
) -> Result<bool> {
    let _io = sync.lock().unwrap_or_else(|e| e.into_inner());
    let snapshot: Vec<UnpersistedMove> = pending_lock.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut did_change = false;
    let mut retired: Vec<bool> = vec![false; snapshot.len()];
    store::change(path, WHAT, |s: &mut Store| {
        s.ensure_move_ids();
        let mut changed = false;
        for (i, m) in snapshot.iter().enumerate() {
            match s.merge_unpersisted_move(m, true) {
                MergeOutcome::Applied => {
                    changed = true;
                    retired[i] = true;
                }
                MergeOutcome::AlreadyReflected => {
                    retired[i] = true;
                }
                MergeOutcome::Deferred => {
                    retired[i] = false;
                }
            }
        }
        changed |= f(s);
        if changed {
            s.prune(crate::util::now_ms());
        }
        did_change = changed;
        changed
    })?;
    let mut retired_any = false;
    if !snapshot.is_empty() {
        let mut mem = pending_lock.lock().unwrap_or_else(|e| e.into_inner());
        let before = mem.len();
        mem.retain(|m| {
            !snapshot
                .iter()
                .enumerate()
                .any(|(i, s)| retired[i] && s.existing_leg_id == m.existing_leg_id && s.from == m.from && s.to == m.to && s.at == m.at)
        });
        retired_any = mem.len() != before;
    }
    let progressed = did_change || retired_any;
    if progressed {
        MOVES_REVISION.fetch_add(1, Ordering::AcqRel);
    }
    Ok(progressed)
}

/// Notes that the session that started the helper `key` was told it hadn't shown up (helpers.rs
/// `News::Unseen`), once and for good.
pub fn told_unseen(key: &str) {
    if let Err(e) = change(|s| s.unseen.insert(key.to_string())) {
        eprintln!("Couldn't note that {key} was told of: {e:#}");
    }
}

/// Notes that the known helper starts in `keys` have shown up on the board (or in the archive),
/// so a server started since doesn't tell their session they hadn't shown up (helpers.rs
/// `News::Unseen`) after they are archived or removed.
pub fn noted_seen(keys: &[String]) {
    if keys.is_empty() {
        return;
    }
    if let Err(e) = change(|s| {
        let mut changed = false;
        for k in keys {
            if s.sessions.contains_key(k) {
                changed |= s.seen.insert(k.clone());
            }
        }
        changed
    }) {
        eprintln!("Couldn't note that started helpers showed up: {e:#}");
    }
}

/// Notes that the session `key` came from `from`. A session never comes from itself.
pub fn record(key: &str, from: &str, how: OriginHow) {
    if let Err(e) = write_as(key, from, how, false, false) {
        eprintln!("Couldn't note where {key} came from: {e:#}");
    }
}

/// Notes that the fork `key` began on a first message you wrote (`Store::afresh`).
pub fn began_afresh(key: &str) {
    if let Err(e) = change(|s| s.afresh.insert(key.to_string())) {
        eprintln!("Couldn't note that {key} began on your message: {e:#}");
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
) -> Result<Option<u64>> {
    write_handoff_in(&path(), key, from, moved, seen_through, confirmed_launch, was_pinned)
}

pub(crate) fn write_handoff_in(
    path: &Path,
    key: &str,
    from: &str,
    moved: bool,
    seen_through: Option<i64>,
    confirmed_launch: bool,
    was_pinned: bool,
) -> Result<Option<u64>> {
    if key == from || key.is_empty() || from.is_empty() {
        return Ok(None);
    }
    let now = crate::util::now_ms();
    let mut leg_id = None;
    change_in(path, |s| {
        let entry = Entry { from: from.to_string(), how: OriginHow::Fork, at: now, helper: false, report: false, known: true };
        let mut changed = s.sessions.insert(key.to_string(), entry).is_none_or(|old| old.from != from || old.how != OriginHow::Fork || !old.known);
        if moved {
            changed |= s.kept.remove(key);
            let phase = if confirmed_launch {
                MovePhase::transferring(was_pinned, false, ArchiveState::Pending, true)
            } else {
                MovePhase::Launching
            };
            let (rec_changed, id) = s.record_move_phase(from, key, now, seen_through, phase);
            leg_id = id;
            changed |= rec_changed;
        } else {
            changed |= s.kept.insert(key.to_string());
        }
        changed
    })?;
    Ok(leg_id)
}

/// Like `write_handoff` with `confirmed_launch = false`, returning the durable `LaunchLeg`
/// (`source_leg_id` + provisional `leg_id`) so `confirm_handoff` binds late confirmation to the
/// original departing occurrence.
pub fn write_launching_handoff(
    key: &str,
    from: &str,
    moved: bool,
    seen_through: Option<i64>,
) -> Result<Option<LaunchLeg>> {
    if key == from || key.is_empty() || from.is_empty() {
        return Ok(None);
    }
    let now = crate::util::now_ms();
    let mut launch = None;
    change(|s| {
        let entry = Entry { from: from.to_string(), how: OriginHow::Fork, at: now, helper: false, report: false, known: true };
        let mut changed = s.sessions.insert(key.to_string(), entry).is_none_or(|old| old.from != from || old.how != OriginHow::Fork || !old.known);
        if moved {
            changed |= s.kept.remove(key);
            let (rec_changed, id) = s.record_move_phase(from, key, now, seen_through, MovePhase::Launching);
            if let Some(leg_id) = id {
                let source_leg_id = s.source_leg_id_of(leg_id).unwrap_or(0);
                launch = Some(LaunchLeg { source_leg_id, leg_id });
            }
            changed |= rec_changed;
        } else {
            changed |= s.kept.insert(key.to_string());
        }
        changed
    })?;
    Ok(launch)
}

/// Active in-process pre-launch terminal moves (`in_terminal` still running): protected from
/// `LAUNCHING_TIMEOUT_MS` expiry while the terminal launch is still outstanding.
static IN_FLIGHT_LAUNCHES: std::sync::LazyLock<Mutex<HashSet<u64>>> = std::sync::LazyLock::new(|| Mutex::new(HashSet::new()));

/// RAII guard keeping an in-flight terminal launch leg ID protected from timeout expiry until
/// `in_terminal` finishes (whether it succeeds, fails, or unwinds).
pub struct LaunchGuard(Option<u64>);

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        if let Some(id) = self.0.take() {
            IN_FLIGHT_LAUNCHES.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        }
    }
}

pub fn hold_launch(launch: Option<LaunchLeg>) -> LaunchGuard {
    if let Some(id) = launch.map(|l| l.leg_id).filter(|&id| id > 0) {
        IN_FLIGHT_LAUNCHES.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
        LaunchGuard(Some(id))
    } else {
        LaunchGuard(None)
    }
}

/// Promotes a pre-launch (`MovePhase::Launching`) terminal move to confirmed
/// `MovePhase::Transferring { archive: Pending, awaiting_commit: true }` once its terminal opens,
/// bound to `launch` (`source_leg_id` + `leg_id`). Returns `ConfirmHandoff::Superseded` if the
/// provisional launch expired and another move already took over (or was pruned), so the caller
/// never closes the source or falls back to endpoint-based handover.
pub fn confirm_handoff(from: &str, copy: &str, launch: Option<LaunchLeg>, seen_through: Option<i64>, was_pinned: bool) -> Result<ConfirmHandoff> {
    if from.is_empty() || copy.is_empty() || from == copy {
        return Ok(ConfirmHandoff::Superseded);
    }
    let now = crate::util::now_ms();
    let mut out = ConfirmHandoff::Superseded;
    change(|s| {
        let (changed, res) = s.confirm_handoff_leg(from, copy, launch, now, seen_through, was_pinned);
        out = res;
        changed
    })?;
    Ok(out)
}

/// Confirms a terminal move launch or returns a user-facing error before the source is closed.
pub fn confirm_handoff_or_bail(
    from: &str,
    copy: &str,
    launch: Option<LaunchLeg>,
    seen_through: Option<i64>,
    was_pinned: bool,
    to: &str,
    title: &str,
) -> Result<u64> {
    match confirm_handoff(from, copy, launch, seen_through, was_pinned) {
        Ok(ConfirmHandoff::Confirmed(id)) => Ok(id),
        Ok(ConfirmHandoff::Superseded) => anyhow::bail!(
            "Its copy started in a terminal under {to} ({copy}), but “{title}” had already moved on, so it stays where it is."
        ),
        Err(e) => anyhow::bail!(
            "Its copy started in a terminal under {to} ({copy}), but the move couldn't be confirmed, so “{title}” stays where it is: {e:#}"
        ),
    }
}

/// One move whose disk write to `origins.json` failed, kept in memory so `current_checked` still
/// enforces it until the next successful origins write merges and retires it under the file lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UnpersistedMove {
    pub(super) existing_leg_id: Option<u64>,
    pub(super) from: String,
    pub(super) to: String,
    pub(super) at: i64,
    pub(super) seen_through: Option<i64>,
    pub(super) escalates: Option<bool>,
    pub(super) from_skips: Option<bool>,
    pub(super) safe_by_destination: bool,
    pub(super) phase: MovePhase,
}

/// Result of attempting to flush `UNPERSISTED_MOVES` onto `origins.json`: distinguishes real
/// progress (`changed`) from deferred-only batches (`remaining && !changed`) so callers back off
/// instead of hot-looping on every publish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlushOutcome {
    pub changed: bool,
    pub remaining: bool,
}

/// Retry backoff between attempts to flush `UNPERSISTED_MOVES` to disk (shared across BOTH
/// `Engine::link_origins` and `outbox::send_due_on`).
const UNPERSISTED_FLUSH_BACKOFF: Duration = Duration::from_secs(2);

#[derive(Default)]
struct FlushPace {
    in_flight: bool,
    next_at: Option<Instant>,
}

static UNPERSISTED_MOVES: Mutex<Vec<UnpersistedMove>> = Mutex::new(Vec::new());
static UNPERSISTED_FLUSH_PACE: Mutex<FlushPace> = Mutex::new(FlushPace { in_flight: false, next_at: None });

/// Whether any move whose disk write failed is still waiting in memory (`UNPERSISTED_MOVES`)
/// for a persistence retry.
pub fn has_unpersisted() -> bool {
    !UNPERSISTED_MOVES.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// Single-owner paced retry of `UNPERSISTED_MOVES` shared by `Engine::link_origins` and
/// `outbox::send_due_on`: atomically reserves the flush attempt under `UNPERSISTED_FLUSH_PACE`
/// before doing I/O so overlapping callers and backed-off ticks skip `ORIGINS_IO` and disk reads.
pub fn flush_unpersisted_paced(now: Instant) -> FlushOutcome {
    flush_unpersisted_paced_in_with(&path(), &ORIGINS_IO, &UNPERSISTED_MOVES, &UNPERSISTED_FLUSH_PACE, now, || {})
}

fn flush_unpersisted_paced_in_with(
    path: &Path,
    sync: &Mutex<()>,
    pending_lock: &Mutex<Vec<UnpersistedMove>>,
    pace: &Mutex<FlushPace>,
    now: Instant,
    before_io: impl FnOnce(),
) -> FlushOutcome {
    {
        let mut p = pace.lock().unwrap_or_else(|e| e.into_inner());
        if pending_lock.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            p.next_at = None;
            return FlushOutcome { changed: false, remaining: false };
        }
        if p.in_flight || p.next_at.is_some_and(|at| now < at) {
            return FlushOutcome { changed: false, remaining: true };
        }
        p.in_flight = true;
    }
    struct InFlightGuard<'a>(&'a Mutex<FlushPace>, bool);
    impl Drop for InFlightGuard<'_> {
        fn drop(&mut self) {
            if self.1 {
                self.0.lock().unwrap_or_else(|e| e.into_inner()).in_flight = false;
            }
        }
    }
    let mut guard = InFlightGuard(pace, true);
    before_io();
    let outcome = flush_unpersisted_in(path, sync, pending_lock);
    let mut p = pace.lock().unwrap_or_else(|e| e.into_inner());
    p.in_flight = false;
    p.next_at = if outcome.remaining && !outcome.changed { Some(now + UNPERSISTED_FLUSH_BACKOFF) } else { None };
    guard.1 = false;
    outcome
}

fn flush_unpersisted_in(path: &Path, sync: &Mutex<()>, pending_lock: &Mutex<Vec<UnpersistedMove>>) -> FlushOutcome {
    if pending_lock.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
        return FlushOutcome { changed: false, remaining: false };
    }
    let changed = change_in_with_pending(path, sync, pending_lock, |_| false).unwrap_or(false);
    let remaining = !pending_lock.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
    FlushOutcome { changed, remaining }
}

/// Records handover's authoritative permission-escalation decision (`escalates`), departing
/// source permission class (`from_skips`), and whether a `Safe` verdict was proven by an unchanged
/// destination (`safe_by_destination`) on the move leg (`existing_leg_id` in place when replaying
/// an earlier leg) in `MovePhase::Transferring { awaiting_commit: false }`. Returns the durable
/// `MoveLeg::id` when persisted on disk (or `None` if retained in `UNPERSISTED_MOVES`).
#[allow(clippy::too_many_arguments)]
pub fn begin_handover_commit(
    existing_leg_id: Option<u64>,
    from: &str,
    to: &str,
    seen_through: Option<i64>,
    escalates: Option<bool>,
    from_skips: Option<bool>,
    safe_by_destination: bool,
    was_pinned: bool,
    only_here: bool,
    archive: ArchiveState,
) -> Option<u64> {
    if from.is_empty() || to.is_empty() || from == to {
        return None;
    }
    let now = crate::util::now_ms();
    let phase = MovePhase::transferring(was_pinned, only_here, archive, false);
    let mut leg_id = None;
    if let Err(e) = change(|s| {
        let (changed, id) = s.record_move_with_source_phase(existing_leg_id, from, to, now, seen_through, escalates, from_skips, safe_by_destination, phase);
        leg_id = id;
        changed
    }) {
        eprintln!("Couldn't note move from {from} to {to}: {e:#}");
        let _io = ORIGINS_IO.lock().unwrap_or_else(|e| e.into_inner());
        UNPERSISTED_MOVES.lock().unwrap_or_else(|e| e.into_inner()).push(UnpersistedMove {
            existing_leg_id,
            from: from.to_string(),
            to: to.to_string(),
            at: now,
            seen_through,
            escalates,
            from_skips,
            safe_by_destination,
            phase,
        });
        MOVES_REVISION.fetch_add(1, Ordering::AcqRel);
        UNPERSISTED_FLUSH_PACE.lock().unwrap_or_else(|e| e.into_inner()).next_at = None;
        return None;
    }
    leg_id
}

/// Durably marks any pending `MovePhase::Transferring` leg retiring a session in `keys` as
/// `ArchiveState::Superseded` when the user explicitly unarchives it.
pub fn supersede_pending_archives(keys: &[String]) -> bool {
    if keys.is_empty() {
        return false;
    }
    match change(|s| s.supersede_pending_archives_for(keys)) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Couldn't supersede pending handover archive for {:?}: {e:#}", keys);
            false
        }
    }
}

/// Persists native harness archiving completion (`ArchivedInHarness` or `OnlyHere`) for `leg_id`.
/// Returns `true` when `origins.json` saved cleanly so callers can retain retry backoff on I/O errors.
pub fn mark_handover_archived(leg_id: u64, state: ArchiveState) -> bool {
    if leg_id == 0 || state.is_pending() {
        return false;
    }
    match change(|s| s.mark_handover_archived_leg(leg_id, state)) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Couldn't record archive completion for move leg {leg_id}: {e:#}");
            false
        }
    }
}

/// Reconciles persisted pre-launch `MovePhase::Launching` legs against `board` at `now` (ms):
/// promotes copies that have independent launch evidence on the board (`!sess.synthetic_copy`,
/// never a synthetic stopped closed copy created by `claude::Reader::closed_copies`) to
/// `Transferring`, or rolls back unconfirmed tail copies that never launched after `LAUNCHING_TIMEOUT_MS`.
pub fn reconcile_launching_moves(board: &crate::model::Board, now: i64) -> bool {
    if board.loading {
        return false;
    }
    let mut changed = false;
    if let Err(e) = change(|s| {
        let in_flight = IN_FLIGHT_LAUNCHES.lock().unwrap_or_else(|e| e.into_inner()).clone();
        changed = s.reconcile_launching_with(|copy| board.session(copy).is_some_and(|(_, sess)| !sess.synthetic_copy), |id| in_flight.contains(&id), now);
        changed
    }) {
        eprintln!("Couldn't reconcile launching moves: {e:#}");
        return false;
    }
    changed
}

/// Marks ownership handover complete (`MovePhase::Committed`) for exact durable `leg_id` after
/// all ownership stores have been written. Returns `true` only when `leg_id > 0` and
/// `origins.json` persisted cleanly.
pub fn complete_handover(leg_id: u64) -> bool {
    if leg_id == 0 {
        return false;
    }
    match change(|s| s.complete_handover_leg(leg_id)) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Couldn't mark handover complete for leg {leg_id}: {e:#}");
            false
        }
    }
}

/// Persists a newly resolved permission-escalation verdict (`Some(true)` or `Some(false)`) onto
/// the exact unresolved (`None`) hop occurrence `hop` in `origins.json` under the write lock,
/// accepting destination-proven safety (`safe_by_destination`) even when `from` was revisited.
pub fn resolve_leg_escalation(hop: &UnresolvedHop, escalates: bool, safe_by_destination: bool) {
    if let Err(e) = change(|s| s.update_leg_escalation(hop, escalates, safe_by_destination)) {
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
        s.pending.push(Pending { from: from.to_string(), how: OriginHow::Fork, lane: lane.to_string(), account: account.to_string(), at, helper: false, report: false, opens, terminal, incognito: false });
        s.handovers.insert(at, PendingHandover { keep, was_pinned, seen_through });
        true
    }) {
        eprintln!("Couldn't note pending handoff from {from} to {account}: {e:#}");
    }
}

/// Notes that `copy`, the copy its harness made of the session `key` as it went on for a message
/// from the session that started `key` (send/wake.rs `wake`), carries on that start: the copy does the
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
    change(|s| s.forget_start(at))
}

/// Stops waiting for the session of the start made `at`, whose process ended without making one
/// (starting.rs `ended`): a helper whose session waits on its report is kept, hidden, until that
/// session is told (`Store::end_start`, `told_closed`); any other is forgotten.
pub fn end_start(at: i64) -> Result<()> {
    change(|s| s.end_start(at))
}

/// Forgets the ended start made `at` once the session that asked for it was told it ended
/// (helpers.rs `News::Closed`), so a server started since doesn't tell it again.
pub fn told_closed(at: i64) {
    if let Err(e) = change(|s| s.ended.contains(&at) && s.forget_start(at)) {
        eprintln!("Couldn't note that a helper's ended start was told of: {e:#}");
    }
}

/// Notes where a start came from: the session that asked for it (`StartSpec::from`), by the new
/// session's key when the start knew it, else as a start waiting for its session (`Pending`,
/// `resolve`). `StartSpec::helper`: it was started as a helper of that session, which
/// `StartSpec::report` says is told what it does. A start in a terminal from no session (yours,
/// in Codealong) waits too, with no `from`, only so it's said when it's stuck (`stuck_notices`):
/// it notes no origin.
pub fn started(spec: &crate::start::StartSpec, key: Option<&str>, terminal: bool) {
    let from = spec.from.as_deref().unwrap_or_default();
    if let Some(key) = key.filter(|_| spec.incognito) {
        if let Err(e) = change(|s| s.incognito.insert(key.to_string())) {
            eprintln!("Couldn't note that {key} is incognito: {e:#}");
        }
    }
    match key {
        Some(key) if !from.is_empty() => {
            if let Err(e) = write_as(key, from, OriginHow::Started, spec.helper, spec.report) {
                eprintln!("Couldn't note where {key} came from: {e:#}");
            }
        }
        Some(_) => {}
        // Yours waits only to be said if it's stuck, which takes a terminal and a prompt.
        None if from.is_empty() && !spec.incognito && !(terminal && opening(&spec.prompt).is_some()) => {}
        None => {
            let p = Pending { from: from.to_string(), how: OriginHow::Started, lane: spec.lane_id.clone(), account: spec.account.clone(), at: crate::util::now_ms(), helper: spec.helper && !from.is_empty(), report: spec.report && !from.is_empty(), opens: opening(&spec.prompt), terminal, incognito: spec.incognito };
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
/// sessions settle (`resolve`, on a copy) and those whose process ended (`Store::ended`). The app writes that down as it publishes; a board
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
    pending.retain(|p| !store.ended.contains(&p.at));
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
        if store.merge_unpersisted_move(m, false) == MergeOutcome::Deferred {
            store.deferred_sources.insert(m.from.clone());
        }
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

/// How long news for a session resumed as a copy (Claude Code background jobs) follows the copy
/// while the board and origin records catch up.
pub const COPY_MS: i64 = 10 * 60_000;

/// Recent unresolved move destination for `key` in `starts.chains`: selects the latest chain
/// containing `key` first (matching `origins::Store::latest_chain_for`), then checks whether its
/// head is pending (`now - head.at < COPY_MS`, `head.key != key`, and not yet on `board`).
pub(crate) fn pending_handover_head(starts: &Store, board: &Board, key: &str, now: i64) -> Option<String> {
    let chain = starts
        .chains
        .iter()
        .filter(|c| c.legs.iter().any(|l| l.key == key))
        .max_by_key(|c| c.legs.last().map_or(0, |l| l.at))?;
    let head = chain.legs.last()?;
    (chain.legs.len() >= 2 && now - head.at < COPY_MS && head.key != key && board.session(&head.key).is_none())
        .then(|| head.key.clone())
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
        Pending { from: from.into(), how: OriginHow::Started, lane: lane.into(), account: account.into(), at, helper: false, report: false, opens: None, terminal: false, incognito: false }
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
                chain_idx: 0,
                from: "claude:claude:src".into(),
                copy: "codex:codex:new1".into(),
                head: "codex:codex:new1".into(),
                was_pinned: true,
                only_here: true,
                archive: ArchiveState::Pending,
                retire_source: true,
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

    /// A start whose process ended without making its session (starting.rs `ended`): a reporting
    /// helper's is kept, waited for no more and taking no session, until its session is told; any
    /// other is forgotten (2026-12-16).
    #[test]
    fn a_start_whose_process_ended_is_kept_only_for_its_report() {
        let helper = Pending { helper: true, report: true, ..pending("claude:claude:boss", "/r/app", "opencode", 1_000_000) };
        let quiet = Pending { helper: true, ..pending("claude:claude:boss", "/r/app", "opencode", 1_000_010) };
        let yours = Pending { report: true, ..pending("", "/r/app", "opencode", 1_000_020) };
        let mut store = Store { pending: vec![helper.clone(), quiet, yours], ..Default::default() };
        store.handovers.insert(1_000_010, PendingHandover { keep: true, was_pinned: false, seen_through: None });
        assert!(store.end_start(1_000_000) && store.end_start(1_000_010) && store.end_start(1_000_020));
        assert!(!store.end_start(1_000_000), "already ended");
        assert!(!store.end_start(42), "no such start");
        assert_eq!(store.pending, [helper.clone()]);
        assert!(store.handovers.is_empty());
        assert_eq!(store.waiting().count(), 0);
        // It takes no session, not even one of its account that shows in its worktree right after.
        let sessions = [Candidate { key: "opencode:opencode:new", lane: "/r/app", account: "opencode", started: 1_000_100, created: Some(1_000_100), prompt: None, launched: None }];
        assert!(!resolve(&mut store, &sessions, &Repos, 1_000_300));
        assert_eq!((store.pending.len(), store.origin_of("opencode:opencode:new")), (1, None));
        // Written down, and gone with the start once that's forgotten, or once it's waited no more.
        assert_eq!(serde_json::to_value(&store).unwrap()["ended"], serde_json::json!([1_000_000]));
        let mut told = store.clone();
        assert!(told.forget_start(1_000_000));
        assert!(told.pending.is_empty() && told.ended.is_empty());
        store.pending.clear();
        store.prune(1_000_300);
        assert!(store.ended.is_empty());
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
    fn an_incognito_start_is_marked_once_it_has_its_session_and_stays_so() {
        let yours = Pending { opens: opening("Look at my accounts"), incognito: true, ..pending("", "/r/app", "codex", 1_000_000) };
        let mut store = Store { pending: vec![yours], ..Default::default() };
        let mine = Candidate { key: "codex:codex:mine", lane: "/r/app", account: "codex", started: 1_000_100, created: Some(1_000_100), prompt: Some("Look at my accounts"), launched: None };
        assert!(resolve(&mut store, &[mine], &Repos, 1_000_200));
        assert!(store.incognito.contains("codex:codex:mine") && store.pending.is_empty());
        // A copy that carries on the start of one is incognito as it was.
        let start = |from: &str| Entry { from: from.into(), how: OriginHow::Started, at: 0, helper: true, report: false, known: true };
        store.sessions.insert("codex:codex:asked".into(), start("claude:claude:boss"));
        store.incognito.insert("codex:codex:asked".into());
        assert!(store.carry_start("codex:codex:asked-2", "codex:codex:asked", 1));
        assert!(store.incognito.contains("codex:codex:asked-2"));
        // However old, its helper's start is kept: without it the helper would be out of its group.
        store.sessions.insert("codex:codex:helper".into(), start("codex:codex:mine"));
        store.sessions.insert("codex:codex:old".into(), start("claude:claude:boss"));
        store.prune(KEEP_MS + 1);
        assert!(store.sessions.contains_key("codex:codex:helper") && !store.sessions.contains_key("codex:codex:old"));
        assert_eq!(store.incognito.len(), 3);
    }

    #[test]
    fn old_entries_are_let_go() {
        let mut store = Store::default();
        store.sessions.insert("a".into(), Entry { from: "x".into(), how: OriginHow::Fork, at: 0, helper: false, report: false, known: false });
        store.sessions.insert("b".into(), Entry { from: "x".into(), how: OriginHow::Fork, at: KEEP_MS, helper: false, report: false, known: false });
        store.seen.insert("a".into());
        store.seen.insert("b".into());
        store.unseen.insert("a".into());
        store.prune(KEEP_MS + 1);
        assert_eq!(store.sessions.keys().collect::<Vec<_>>(), vec!["b"]);
        assert_eq!(store.seen.iter().collect::<Vec<_>>(), vec!["b"]);
        assert!(store.unseen.is_empty());
        assert!(store.forget_key("b"));
        assert!(store.seen.is_empty());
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
            vec![UnresolvedHop { from: "claude:one:a".into(), to: "claude:two:b".into(), leg_id: id_b3, from_skips: None, from_revisited: false, allow_archived_copy: false }]
        );
        assert!(store.update_leg_escalation(&hops[0], false, false));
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

        // Source-revisit protection (Finding 3, PR #502 & Finding 6, PR #516): for `A -> B (Unknown) -> A`:
        // - Without `from_skips` captured at departure, `unresolved_hops_from` marks `from_revisited: true`
        //   so callers MUST NOT read revisited `A`'s board mode, `update_leg_escalation(..., safe_by_destination = false)`
        //   REFUSES source-based `Safe`, while `update_leg_escalation(..., safe_by_destination = true)`
        //   ACCEPTS destination-proven `Safe` when unchanged `B` is demonstrably non-bypass!
        let mut no_src = Store::default();
        no_src.record_move_with("claude:one:a", "claude:two:b", 100, None, None);
        let id_b_nosrc = no_src.chains[0].legs[1].id;
        let stale_hop = UnresolvedHop { from: "claude:one:a".into(), to: "claude:two:b".into(), leg_id: id_b_nosrc, from_skips: None, from_revisited: true, allow_archived_copy: true };
        no_src.record_move_with("claude:two:b", "claude:one:a", 200, None, Some(false));
        let rev_hops = no_src.unresolved_hops_from("claude:one:a", Some(no_src.chains[0].legs[0].id));
        assert_eq!(rev_hops, vec![stale_hop.clone()], "unchanged B remains eligible with from_revisited: true");
        assert!(!no_src.update_leg_escalation(&stale_hop, false, false), "write-lock recheck must reject source-based Safe after source was revisited");
        assert!(no_src.update_leg_escalation(&stale_hop, false, true), "write-lock recheck must accept destination-proven Safe on unchanged non-bypass B");
        assert_eq!(no_src.chains[0].legs[1].escalates, Some(false));

        // - WITH `from_skips: Some(false)` captured at departure, resolving A -> B stays eligible
        //   and carries `from_skips: Some(false)` so returned A's new bypass mode cannot clear it!
        let mut with_src = Store::default();
        with_src.record_move_with_source("claude:one:a", "claude:two:b", 100, None, None, Some(false));
        with_src.record_move_with_source("claude:two:b", "claude:one:a", 200, None, Some(false), Some(true));
        let src_hops = with_src.unresolved_hops_from("claude:one:a", Some(with_src.chains[0].legs[0].id));
        assert_eq!(src_hops.len(), 1);
        assert_eq!(src_hops[0].from_skips, Some(false));
        assert!(src_hops[0].from_revisited);

        // Finding 1 (PR #520): Interleaved write test for BOTH `update_leg_escalation` and
        // `update_exact_leg_revisit_safe`: outbox reads `A -> B` while `from_skips == None`, then
        // another writer records `from_skips = Some(false)` on disk before the outbox takes the
        // lock. A stale source-based `Safe` (`safe_by_destination = false`) MUST be rejected both
        // before revisit and after revisit; destination-proven `Safe` (`safe_by_destination = true`)
        // still succeeds, and recorded `from_skips = Some(true)` still permits source-based `Safe`.
        let mut interleaved = Store::default();
        interleaved.record_move_with("claude:one:a", "claude:two:b", 100, None, None);
        let hop_before_writer = interleaved.unresolved_hops_from("claude:one:a", Some(interleaved.chains[0].legs[0].id)).pop().unwrap();
        assert_eq!(hop_before_writer.from_skips, None);
        // Intervening writer records non-bypass departure evidence (`from_skips = Some(false)`).
        interleaved.chains[0].legs[1].from_skips = Some(false);
        assert!(
            !interleaved.update_leg_escalation(&hop_before_writer, false, false),
            "recorded from_skips=Some(false) on disk must reject stale source-based Safe before revisit"
        );
        assert_eq!(interleaved.chains[0].legs[1].escalates, None);
        // Same after `B -> A` revisit (`from_revisited == true`):
        interleaved.record_move_with("claude:two:b", "claude:one:a", 200, None, Some(false));
        assert!(
            !interleaved.update_leg_escalation(&hop_before_writer, false, false),
            "recorded from_skips=Some(false) on disk must reject stale source-based Safe after revisit"
        );
        assert_eq!(interleaved.chains[0].legs[1].escalates, None);
        // Same via `record_move_with_source_phase` (`update_exact_leg_revisit_safe`):
        let leg_id_b = interleaved.chains[0].legs[1].id;
        interleaved.record_move_with_source_phase(
            Some(leg_id_b),
            "claude:one:a",
            "claude:two:b",
            250,
            None,
            Some(false),
            None,
            false,
            MovePhase::Committed,
        );
        assert_eq!(
            interleaved.chains[0].legs[1].escalates, None,
            "update_exact_leg_revisit_safe must reject source-based Safe when disk recorded from_skips=Some(false)"
        );
        // Destination-proven Safe still applies cleanly:
        assert!(interleaved.update_leg_escalation(&hop_before_writer, false, true));
        assert_eq!(interleaved.chains[0].legs[1].escalates, Some(false));
        // And `from_skips = Some(true)` still permits source-based Safe even after revisit:
        let mut src_skips_store = Store::default();
        src_skips_store.record_move_with_source("claude:one:a", "claude:two:b", 100, None, None, Some(true));
        src_skips_store.record_move_with("claude:two:b", "claude:one:a", 200, None, Some(false));
        let skips_hop = src_skips_store.unresolved_hops_from("claude:one:a", Some(src_skips_store.chains[0].legs[0].id)).pop().unwrap();
        assert!(src_skips_store.update_leg_escalation(&skips_hop, false, false));
        assert_eq!(src_skips_store.chains[0].legs[1].escalates, Some(false));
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
            existing_leg_id: None,
            from: "claude:one:a".into(),
            to: "claude:two:b".into(),
            at: t1,
            seen_through: Some(t1 - 10),
            escalates: Some(true),
            from_skips: Some(false),
            safe_by_destination: false,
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
            existing_leg_id: None,
            from: "claude:one:a".into(),
            to: "claude:two:b".into(),
            at: t3,
            seen_through: None,
            escalates: Some(true),
            from_skips: Some(false),
            safe_by_destination: false,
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
            existing_leg_id: None,
            from: "claude:one:r".into(),
            to: "claude:two:r2".into(),
            at: t1,
            seen_through: None,
            escalates: Some(true),
            from_skips: Some(false),
            safe_by_destination: false,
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
            existing_leg_id: None,
            from: "claude:one:a".into(),
            to: "claude:two:b".into(),
            at: t1,
            seen_through: None,
            escalates: Some(true),
            from_skips: Some(false),
            safe_by_destination: false,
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
            UnpersistedMove { existing_leg_id: None, from: "claude:one:a".into(), to: "claude:two:b".into(), at: t1, seen_through: None, escalates: None, from_skips: Some(false), safe_by_destination: false, phase: MovePhase::Committed },
            UnpersistedMove { existing_leg_id: None, from: "claude:two:b".into(), to: "claude:one:a".into(), at: t2, seen_through: None, escalates: Some(false), from_skips: Some(false), safe_by_destination: false, phase: MovePhase::Committed },
            UnpersistedMove { existing_leg_id: None, from: "claude:one:a".into(), to: "claude:two:b".into(), at: t3, seen_through: None, escalates: None, from_skips: Some(false), safe_by_destination: false, phase: MovePhase::Committed },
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
        change_in_with_pending(&path_rep, &sync, &rep_pending, |s| s.update_leg_escalation(&hops[0], false, true)).unwrap();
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
            MovePhase::transferring(true, false, ArchiveState::Pending, true),
        );
        let known_leg_id = known_leg_id.unwrap();
        let mut reloaded_known: Store = serde_json::from_str(&serde_json::to_string(&known_store).unwrap()).unwrap();
        assert_eq!(reloaded_known.moves_from("claude:one:src", Some(0)), MoveResolution::Provisional);
        assert_eq!(
            reloaded_known.pending_handovers(),
            vec![ResolvedHandover {
                leg_id: known_leg_id,
                chain_idx: 0,
                from: "claude:one:src".into(),
                copy: "claude:two:dst".into(),
                head: "claude:two:dst".into(),
                was_pinned: true,
                only_here: false,
                archive: ArchiveState::Pending,
                retire_source: true,
            }]
        );
        // Step 1 of `hand_over_leg` (`begin_handover_commit`): commits escalation (`awaiting_commit: false`)
        // while KEEPING `Transferring` (and `ArchiveState::Pending`) alive across a simulated restart!
        let (changed, commit_leg_id) = reloaded_known.record_move_with_source_phase(
            Some(known_leg_id),
            "claude:one:src",
            "claude:two:dst",
            now + 50,
            Some(now - 500),
            Some(false),
            Some(false),
            true,
            MovePhase::transferring(true, false, ArchiveState::Pending, false),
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
        assert!(crashed_mid_handover.pending_handovers()[0].needs_archive(), "known-ID restart must remember outstanding native archive");
        // Finding 1 (PR #507): Even if `dst -> third` lands BEFORE `src -> dst` finishes
        // transferring, replaying `Some(known_leg_id)` updates `known_leg_id` IN PLACE without
        // creating a duplicate `src -> dst` chain and leaves `third` as the head!
        crashed_mid_handover.record_move_with("claude:two:dst", "claude:three:third", now + 100, None, Some(false));
        assert!(crashed_mid_handover.mark_handover_archived_leg(known_leg_id, ArchiveState::ArchivedInHarness));
        assert!(!crashed_mid_handover.mark_handover_archived_leg(known_leg_id, ArchiveState::OnlyHere), "archive completion is one-shot");
        let (_, replayed_id) = crashed_mid_handover.record_move_with_source_phase(
            Some(known_leg_id),
            "claude:one:src",
            "claude:two:dst",
            now + 150,
            Some(now - 500),
            Some(false),
            Some(false),
            false,
            MovePhase::transferring(true, false, ArchiveState::ArchivedInHarness, false),
        );
        assert_eq!(replayed_id, Some(known_leg_id));
        assert_eq!(crashed_mid_handover.chains.len(), 1, "replay by leg_id must NOT create a second A -> B chain");
        assert_eq!(crashed_mid_handover.chains[0].legs.last().unwrap().key, "claude:three:third", "C must remain chain head");
        assert_eq!(crashed_mid_handover.pending_handovers()[0].head, "claude:three:third", "lagging Transferring leg must target current chain head C");

        // Finding 5 (PR #512): Preserving `existing_leg_id` in `UnpersistedMove` updates an interior
        // `A -> B` leg in place even with a newer retry timestamp, and defers (returns false without
        // creating a second chain) if that exact `existing_leg_id` is absent!
        let mut interior_overlay = crashed_mid_handover.clone();
        let exact_unpersisted = UnpersistedMove {
            existing_leg_id: Some(known_leg_id),
            from: "claude:one:src".into(),
            to: "claude:two:dst".into(),
            at: now + 999,
            seen_through: Some(now - 500),
            escalates: Some(false),
            from_skips: Some(false),
            safe_by_destination: false,
            phase: MovePhase::transferring(true, false, ArchiveState::ArchivedInHarness, false),
        };
        let _ = interior_overlay.merge_unpersisted_move(&exact_unpersisted, false);
        assert_eq!(interior_overlay.chains.len(), 1, "exact-leg overlay must NOT fabricate a second A -> B chain");
        let missing_id_unpersisted = UnpersistedMove { existing_leg_id: Some(999_999), ..exact_unpersisted };
        assert_eq!(
            interior_overlay.merge_unpersisted_move(&missing_id_unpersisted, true),
            MergeOutcome::Deferred,
            "absent existing_leg_id > pruned_through must return Deferred instead of inserting by endpoint"
        );
        assert_eq!(interior_overlay.chains.len(), 1);
        // Finding 3 (PR #513): An unconfirmed `Launching` tail `C` after `A -> B (Transferring)`
        // must NOT become `pending_handovers()[0].head` (otherwise `A`'s cards/todos would move
        // onto `C` and strand if `C` fails to open!).
        let mut launching_tail = Store::default();
        launching_tail.record_move_phase("claude:one:a", "claude:two:b", now, None, MovePhase::transferring(true, false, ArchiveState::Pending, false));
        launching_tail.record_move_phase("claude:two:b", "claude:three:c", now + 50, None, MovePhase::Launching);
        assert_eq!(
            launching_tail.pending_handovers()[0].head,
            "claude:two:b",
            "unconfirmed Launching tail C must NOT become pending handover head"
        );
        // Finding 1 & Finding 4 (PR #516): Exact `leg_lookup_by_id` and mandatory-ID
        // `complete_handover_leg(leg_id)` stay exact even after `A -> B -> A` returns to `A`.
        assert!(matches!(
            crashed_mid_handover.leg_lookup_by_id(known_leg_id),
            LegLookup::Active { leg_id, archive: ArchiveState::ArchivedInHarness, retire_source: true } if leg_id == known_leg_id
        ));
        assert!(crashed_mid_handover.complete_handover_leg(known_leg_id));
        assert!(crashed_mid_handover.pending_handovers().is_empty());
        assert_eq!(
            crashed_mid_handover.leg_lookup_by_id(known_leg_id),
            LegLookup::Finished,
            "completed leg must report Finished so delayed BeginHandOver never re-archives or rewrites only_here"
        );
        crashed_mid_handover.record_move_with("claude:three:third", "claude:one:src", now + 200, None, Some(false));
        assert_eq!(
            crashed_mid_handover.leg_lookup_by_id(known_leg_id),
            LegLookup::Finished,
            "even after src returns as active head, the original committed leg_id stays Finished"
        );

        // Finding 6 (PR #507): Recovering unpersisted `A -> B` (`Transferring`) ahead of persisted
        // `B -> C` must preserve B's durable ID AND install `Transferring` (not discard it!).
        let mut bc_store = Store::default();
        bc_store.record_move_with("claude:two:b", "claude:three:c", now, None, Some(false));
        let b_durable_id = bc_store.chains[0].legs[0].id;
        let pending_ab = UnpersistedMove {
            existing_leg_id: None,
            from: "claude:one:a".into(),
            to: "claude:two:b".into(),
            at: now - 500,
            seen_through: Some(now - 600),
            escalates: Some(false),
            from_skips: Some(false),
            safe_by_destination: false,
            phase: MovePhase::transferring(true, false, ArchiveState::Pending, false),
        };
        assert_eq!(bc_store.merge_unpersisted_move(&pending_ab, true), MergeOutcome::Applied);
        assert_eq!(bc_store.chains[0].legs[1].id, b_durable_id, "prepend must preserve B's durable ID");
        assert_eq!(
            bc_store.pending_handovers(),
            vec![ResolvedHandover {
                leg_id: b_durable_id,
                chain_idx: 0,
                from: "claude:one:a".into(),
                copy: "claude:two:b".into(),
                head: "claude:three:c".into(),
                was_pinned: true,
                only_here: false,
                archive: ArchiveState::Pending,
                retire_source: true,
            }],
            "prepended A -> B must keep its pending Transferring phase on B"
        );

        // Finding 7 (PR #507), Finding 11 (PR #512), Finding 9 (PR #513), & Findings 5 & 8 (PR #516):
        // - Flushing `UNPERSISTED_MOVES` returns `FlushOutcome { changed, remaining }` so a second
        //   deferred-only flush reports `changed: false, remaining: true` (backing off instead of
        //   hot-looping!).
        // - Checked reads (`overlay_unpersisted_from`) propagate `Deferred` sources so `moves_from`
        //   returns `StaleSnapshot` and outbox `due_with` defers delivery to old `from`!
        let flush_dir = crate::store::test_dir("origins-flush-unpersisted");
        let flush_path = flush_dir.join("origins.json");
        let flush_sync = Mutex::new(());
        let deferred_item = UnpersistedMove {
            existing_leg_id: Some(777_777),
            from: "claude:one:x".into(),
            to: "claude:two:y".into(),
            at: now,
            seen_through: None,
            escalates: Some(true),
            from_skips: Some(false),
            safe_by_destination: false,
            phase: MovePhase::transferring(false, false, ArchiveState::Pending, false),
        };
        let flush_pending = Mutex::new(vec![pending_ab, deferred_item]);
        let first_flush = flush_unpersisted_in(&flush_path, &flush_sync, &flush_pending);
        assert_eq!(first_flush, FlushOutcome { changed: true, remaining: true }, "Applied overlay retires while Deferred exact-ID overlay remains");
        // Second flush while exact leg 777_777 is still absent reports `changed: false, remaining: true`!
        let second_flush = flush_unpersisted_in(&flush_path, &flush_sync, &flush_pending);
        assert_eq!(second_flush, FlushOutcome { changed: false, remaining: true }, "deferred-only batch must report no progress so link_origins backs off");
        // Finding 9 (PR #520) & Finding 12 (PR #526): Single paced flush owner
        // (`flush_unpersisted_paced_in_with`) shared by `link_origins` and `outbox::send_due_on`:
        // atomically reserves the flush attempt under `FlushPace` BEFORE I/O so BOTH overlapping
        // concurrent callers AND repeated calls during `UNPERSISTED_FLUSH_BACKOFF` skip `sync`!
        let flush_pace = Arc::new(Mutex::new(FlushPace::default()));
        let t_flush = std::time::Instant::now();
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let fp_w = flush_path.clone();
        let fs_w = Arc::new(Mutex::new(()));
        let fs_main = Arc::clone(&fs_w);
        let fp_pending = Arc::new(Mutex::new(flush_pending.lock().unwrap().clone()));
        let fp_pending_main = Arc::clone(&fp_pending);
        let pace_w = Arc::clone(&flush_pace);
        let first_caller = std::thread::spawn(move || {
            flush_unpersisted_paced_in_with(&fp_w, &fs_w, &fp_pending, &pace_w, t_flush, || {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            })
        });
        entered_rx.recv().unwrap();
        {
            // While caller 1 is paused inside `before_io` (`in_flight == true`), hold `fs_main`:
            // overlapping caller 2 MUST return immediately without acquiring `fs_main`!
            let _held = fs_main.lock().unwrap();
            assert_eq!(
                flush_unpersisted_paced_in_with(&flush_path, &fs_main, &fp_pending_main, &flush_pace, t_flush, || {
                    panic!("overlapping caller must not enter I/O while flush is in flight");
                }),
                FlushOutcome { changed: false, remaining: true },
                "overlapping concurrent caller must skip file lock and disk read"
            );
        }
        release_tx.send(()).unwrap();
        assert_eq!(first_caller.join().unwrap(), FlushOutcome { changed: false, remaining: true });
        {
            // Backoff armed after deferred-only completion: subsequent caller inside backoff also skips `fs_main`.
            let _held = fs_main.lock().unwrap();
            assert_eq!(
                flush_unpersisted_paced_in_with(
                    &flush_path,
                    &fs_main,
                    &fp_pending_main,
                    &flush_pace,
                    t_flush + std::time::Duration::from_secs(1),
                    || panic!("backed-off caller must not enter I/O"),
                ),
                FlushOutcome { changed: false, remaining: true },
                "repeated board updates with a held message and deferred overlay must skip file lock during backoff"
            );
        }
        // Once backoff elapses, the next call resumes attempting disk flush.
        assert_eq!(
            flush_unpersisted_paced_in_with(
                &flush_path,
                &fs_main,
                &fp_pending_main,
                &flush_pace,
                t_flush + UNPERSISTED_FLUSH_BACKOFF,
                || {},
            ),
            FlushOutcome { changed: false, remaining: true }
        );
        // Checked read with remaining Deferred overlay MUST report `StaleSnapshot` for `claude:one:x`
        // and prevent outbox delivery to old `claude:one:x`!
        let checked_with_deferred = current_checked_at_with(&flush_path, &flush_sync, &flush_pending, || {}).unwrap();
        assert_eq!(
            checked_with_deferred.moves_from("claude:one:x", Some(0)),
            MoveResolution::StaleSnapshot,
            "deferred overlay must propagate StaleSnapshot to checked readers"
        );
        let mut outbox = crate::outbox::Outbox::default();
        outbox.hold(crate::outbox::Held {
            id: "h-deferred".into(),
            to: "claude:one:x".into(),
            title: "X".into(),
            by: crate::outbox::By::Agent,
            bounce: None,
            from: Some("claude:one:helper".into()),
            text: "hi".into(),
            now: false,
            fyi: false,
            at: now - 100,
            failures: 0,
            next_at: 0,
            attempted: false,
            leg_id: Some(0),
            legacy_leg: None,
            legacy_deferred_to: None,
        });
        let idle_x = crate::model::Board {
            lanes: vec![crate::fixtures::lane("/r", vec![crate::model::Session { live: true, status: crate::model::Status::Idle, ..crate::fixtures::session("claude:one:x") }])],
            ..crate::model::Board::default()
        };
        assert!(
            outbox.due_with(&checked_with_deferred, &idle_x, now + 10).is_empty(),
            "held message anchored at deferred source must NOT be eligible for delivery to old session"
        );
        let flushed_store = store::read::<Store>(&flush_path, WHAT).unwrap().unwrap();
        assert!(flushed_store.current_leg_id_checked("claude:two:b").is_some_and(|id| id > 0));
        let snap_before_ext = snapshot_stamp_at(&flush_path);
        // Simulate another process atomically replacing `origins.json` without touching `MOVES_REVISION`.
        store::save(&flush_path, &Store::default()).unwrap();
        let snap_after_ext = snapshot_stamp_at(&flush_path);
        assert_ne!(snap_before_ext, snap_after_ext, "external replacement of origins.json must invalidate SnapshotStamp");
        let _ = std::fs::remove_dir_all(&flush_dir);

        // Finding 8 (PR #507), Findings 1 & 7 (PR #512), & Findings 14 & 15 (PR #513):
        // Reconciling `MovePhase::Launching` uses explicit `Session::synthetic_copy` instead of a
        // `--fork-session` string heuristic, and `launching_keys()` builds an O(1) index.
        let synthetic_copy = crate::model::Session {
            synthetic_copy: true,
            ..crate::fixtures::session("claude:two:opened")
        };
        let real_copy = crate::model::Session {
            synthetic_copy: false,
            live: false,
            resume_command: Some("claude2 --resume /tmp/src.jsonl --fork-session --session-id opened".into()),
            ..crate::fixtures::session("claude:two:opened")
        };
        assert!(synthetic_copy.synthetic_copy && !real_copy.synthetic_copy);
        let mut launch_opened = Store::default();
        launch_opened.record_move_phase("claude:one:a", "claude:two:opened", now - 5_000, None, MovePhase::Launching);
        assert!(launch_opened.launching_keys().contains("claude:two:opened"));
        assert!(!launch_opened.launching_keys().contains("claude:one:a"));
        assert!(launch_opened.reconcile_launching(|k| k == "claude:two:opened" && !real_copy.synthetic_copy, now));
        assert!(!launch_opened.launching_keys().contains("claude:two:opened"));
        assert_eq!(launch_opened.pending_handovers().len(), 1);
        assert!(launch_opened.pending_handovers()[0].needs_archive());

        // - Unconfirmed tail copy that never launched rolls back after `LAUNCHING_TIMEOUT_MS`,
        //   UNLESS its terminal launch is still actively in flight (`in_flight(id) == true`).
        // - Finding 6 (PR #520) & Findings 8 & 9 (PR #526): Late `confirm_handoff_leg` after
        //   `LAUNCHING_TIMEOUT_MS` expiry recovers ONLY while `source_leg_id` is STILL the chain
        //   head; if an intervening `A -> C` move took over (or `leg_id <= pruned_through`), it
        //   returns `ConfirmHandoff::Superseded` without creating a second chain!
        let mut launch_never = Store::default();
        let (_, slow_id) = launch_never.record_move_phase("claude:one:a", "claude:two:never", now - LAUNCHING_TIMEOUT_MS - 1_000, None, MovePhase::Launching);
        let slow_id = slow_id.unwrap();
        let a_launch_id = launch_never.current_leg_id("claude:one:a");
        let launch_handle = LaunchLeg { source_leg_id: a_launch_id, leg_id: slow_id };
        assert!(
            !launch_never.reconcile_launching_with(|_| false, |id| id == slow_id, now),
            "in-flight terminal launch must NOT be expired past LAUNCHING_TIMEOUT_MS"
        );
        assert!(!launch_never.reconcile_launching(|_| false, now - LAUNCHING_TIMEOUT_MS));
        assert!(launch_never.reconcile_launching(|_| false, now));
        assert!(launch_never.pending_handovers().is_empty());
        assert_eq!(launch_never.moves_from("claude:one:a", Some(a_launch_id)), MoveResolution::Stayed, "rolled-back Launching move must unblock mail anchored at source");

        // Case A: Intervening move `A -> C` happened after expiry -> late confirmation of `A -> B`
        // MUST return `ConfirmHandoff::Superseded` and NEVER create a second chain rooted at `A`!
        let mut intervening = launch_never.clone();
        intervening.record_move_with("claude:one:a", "claude:three:c", now + 100, None, Some(false));
        let (int_changed, int_res) = intervening.confirm_handoff_leg("claude:one:a", "claude:two:never", Some(launch_handle), now + 500, None, true);
        assert!(!int_changed);
        assert_eq!(int_res, ConfirmHandoff::Superseded, "intervening A -> C must reject stale expired A -> B confirmation");
        assert_eq!(intervening.chains.len(), 1, "must NOT fabricate a second chain rooted at A");
        assert_eq!(
            intervening.chains[0].legs.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(),
            vec!["claude:one:a", "claude:three:c"]
        );

        // Case B: Pruned leg (`leg_id <= pruned_through`) -> `ConfirmHandoff::Superseded`!
        let mut pruned_launch = launch_never.clone();
        pruned_launch.pruned_through = slow_id;
        assert_eq!(
            pruned_launch.confirm_handoff_leg("claude:one:a", "claude:two:never", Some(launch_handle), now + 500, None, true).1,
            ConfirmHandoff::Superseded,
            "pruned leg must return Superseded instead of re-creating by endpoint"
        );

        // Case C: No intervening move -> `a_launch_id` is still chain head -> recovers cleanly!
        let (re_changed, re_res) = launch_never.confirm_handoff_leg("claude:one:a", "claude:two:never", Some(launch_handle), now + 500, None, true);
        let confirmed_id = match re_res {
            ConfirmHandoff::Confirmed(id) => id,
            other => panic!("expected Confirmed when source leg is still head, got {other:?}"),
        };
        assert!(re_changed && confirmed_id != slow_id);
        assert_eq!(launch_never.chains.len(), 1);
        assert_eq!(launch_never.pending_handovers().len(), 1);
        assert_eq!(launch_never.pending_handovers()[0].leg_id, confirmed_id);
        assert!(launch_never.pending_handovers()[0].was_pinned);
        assert!(matches!(launch_never.leg_lookup_by_id(confirmed_id), LegLookup::Active { leg_id, .. } if leg_id == confirmed_id));

        // - Finding 7 (PR #512): Expired INTERIOR `Launching` leg in `A -> B (Launching) -> C`
        //   MUST NOT be deleted (which would splice B -> C's verdict onto A -> C or drop B's entry)!
        let mut interior_launch = Store::default();
        interior_launch.sessions.insert("claude:two:b".into(), Entry { from: "claude:one:a".into(), how: OriginHow::Fork, at: now - LAUNCHING_TIMEOUT_MS - 2_000, helper: false, report: false, known: true });
        interior_launch.record_move_phase("claude:one:a", "claude:two:b", now - LAUNCHING_TIMEOUT_MS - 2_000, None, MovePhase::Launching);
        interior_launch.record_move_with("claude:two:b", "claude:three:c", now - 500, None, Some(false));
        let a_int_id = interior_launch.chains[0].legs[0].id;
        assert!(!interior_launch.reconcile_launching(|_| false, now), "expired interior Launching leg must NOT be deleted");
        assert_eq!(interior_launch.chains[0].legs.len(), 3);
        assert!(interior_launch.sessions.contains_key("claude:two:b"));
        assert_eq!(interior_launch.moves_from("claude:one:a", Some(a_int_id)), MoveResolution::Provisional, "held mail at A must stay blocked rather than inheriting B -> C's verdict");

        // - Finding 11 (PR #516): Canonical format round-trips (`Pending`, `ArchivedInHarness`,
        //   `OnlyHere`) cleanly on one `ArchiveState` representation, and released v0.41.0 records
        //   with no `phase` field default to `MovePhase::Committed`.
        let v41_json = r#"{"chains":[{"legs":[{"id":1,"key":"claude:one:a","at":100},{"id":2,"key":"codex:two:b","at":200}]}]}"#;
        let parsed_v41: Store = serde_json::from_str(v41_json).unwrap();
        assert!(parsed_v41.pending_handovers().is_empty(), "released v0.41.0 record with no phase defaults to Committed");

        let mut canonical = Store::default();
        let (_, canon_id) = canonical.record_move_phase("claude:one:a", "codex:two:b", 200, None, MovePhase::transferring(false, true, ArchiveState::Pending, true));
        let canon_id = canon_id.unwrap();
        let rt_pending: Store = serde_json::from_str(&serde_json::to_string(&canonical).unwrap()).unwrap();
        assert_eq!(rt_pending.pending_handovers()[0].archive, ArchiveState::Pending);
        assert!(canonical.mark_handover_archived_leg(canon_id, ArchiveState::ArchivedInHarness));
        let rt_harness: Store = serde_json::from_str(&serde_json::to_string(&canonical).unwrap()).unwrap();
        assert_eq!(rt_harness.pending_handovers()[0].archive, ArchiveState::ArchivedInHarness);
        assert!(!rt_harness.pending_handovers()[0].effective_only_here());

        // Finding 8 (PR #504): `resolve_pending_handovers_with` MUST NOT return newly matched handovers when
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
            incognito: false,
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

    #[test]
    fn moved_from_another_account_walks_same_harness_fork_and_chain_lineage() {
        let mut store = Store::default();
        // Direct same-harness cross-account move: A (claude-work) -> B (claude-work2).
        store.sessions.insert("claude:claude-work2:b".into(), Entry { from: "claude:claude-work:a".into(), how: OriginHow::Fork, at: 100, helper: false, report: false, known: true });
        // Same-account fork of B: B (claude-work2) -> B2 (claude-work2).
        store.sessions.insert("claude:claude-work2:b2".into(), Entry { from: "claude:claude-work2:b".into(), how: OriginHow::Fork, at: 200, helper: false, report: false, known: true });
        // Plain same-account fork with no prior move: X (claude) -> X2 (claude).
        store.sessions.insert("claude:claude:x2".into(), Entry { from: "claude:claude:x".into(), how: OriginHow::Fork, at: 200, helper: false, report: false, known: true });
        // Helper started from another account (fresh session, not a forked transcript).
        store.sessions.insert("claude:claude-work2:h".into(), Entry { from: "claude:claude-work:a".into(), how: OriginHow::Started, at: 200, helper: true, report: true, known: true });
        // Cross-provider handoff (fresh Claude transcript, no prior Claude session-owner).
        store.sessions.insert("claude:claude-work2:xp".into(), Entry { from: "codex:codex:c1".into(), how: OriginHow::Fork, at: 200, helper: false, report: false, known: true });
        // Move recorded in chains even when sessions entry carries a Started origin.
        store.sessions.insert("claude:claude-work2:c".into(), Entry { from: "claude:claude-work:boss".into(), how: OriginHow::Started, at: 300, helper: true, report: true, known: true });
        store.record_move("claude:claude-work:m1", "claude:claude-work2:c", 300, None);
        // Cycle guard.
        store.sessions.insert("claude:claude:cyc1".into(), Entry { from: "claude:claude:cyc2".into(), how: OriginHow::Fork, at: 400, helper: false, report: false, known: true });
        store.sessions.insert("claude:claude:cyc2".into(), Entry { from: "claude:claude:cyc1".into(), how: OriginHow::Fork, at: 400, helper: false, report: false, known: true });

        assert!(store.moved_from_another_account("claude:claude-work2:b", None));
        assert!(store.moved_from_another_account("claude:claude-work2:b2", None), "fork of moved session inherits original session-owner");
        assert!(store.moved_from_another_account("claude:claude-work2:c", Some(&SessionOrigin { key: "claude:claude-work:boss".into(), how: OriginHow::Started })), "chain move beats carried Started origin");
        assert!(!store.moved_from_another_account("claude:claude:x2", None));
        assert!(!store.moved_from_another_account("claude:claude-work2:h", None));
        assert!(!store.moved_from_another_account("claude:claude-work2:xp", None));
        assert!(!store.moved_from_another_account("claude:claude:cyc1", None));
        // Fallback to Session::origin when store has no entry for key.
        assert!(store.moved_from_another_account("claude:claude-work2:unlisted", Some(&SessionOrigin { key: "claude:claude-work:a".into(), how: OriginHow::Fork })));
        assert!(!store.moved_from_another_account("claude:claude-work2:unlisted", Some(&SessionOrigin { key: "claude:claude-work2:other".into(), how: OriginHow::Fork })));
    }
}
