//! Unified session handover when a session moves to another account, harness, or worktree
//! (`Msg::BeginHandOver` / `Msg::FinishHandoverArchive` for synchronous moves and
//! `drain_pending_handovers` for async-ID handoffs and recovery — one Engine owner per durable
//! move leg).
//!
//! Every session-keyed store is transferred in one place so a move never strands state on the
//! archived source: todos (links + primary), `SeenState` (pin slot order, labels, quiet, own,
//! talking, active snooze, archive), side conversations (`sides.json`), Kanban/Canvas cards
//! (`boards.json`), held outbox messages (`held-messages.json`, fenced against permission
//! escalation), Codealong terminals (`terminals.rs`), and schedules (`schedules/runner.rs`).

use super::*;

/// Permission-escalation verdict for moving a session `from -> copy`, used to fence pre-move
/// untrusted agent messages (`By::Agent`) in the outbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Escalation {
    /// Confirmed safe: either `from` already skipped permissions or `copy` is confirmed not to.
    Safe,
    /// Confirmed escalation from non-bypass to bypass (or unknown custom ACP launcher).
    Escalates,
    /// Destination's permission mode is not yet known (e.g. `copy` not on the board and launch
    /// config unavailable): defer forwarding untrusted agent mail until it can be established.
    Unknown,
}

impl Escalation {
    pub(crate) fn to_option(self) -> Option<bool> {
        match self {
            Escalation::Safe => Some(false),
            Escalation::Escalates => Some(true),
            Escalation::Unknown => None,
        }
    }

    pub(crate) fn from_option(v: Option<bool>) -> Self {
        match v {
            Some(false) => Escalation::Safe,
            Some(true) => Escalation::Escalates,
            None => Escalation::Unknown,
        }
    }
}

fn session_effective_skips(cfg: &Config, s: &Session) -> Option<bool> {
    if s.accept_all {
        return Some(true);
    }
    let adapter = harness::adapter(s.harness);
    if let Some(acct) = cfg.accounts.iter().find(|a| a.name == s.account) {
        adapter.effective_skips_permissions(&harness::Ctx::of(acct), s)
    } else {
        // Account removed from `config.toml`: never synthesize a relative/empty home path that
        // could walk the server's working directory; use only session-local evidence.
        adapter.effective_skips_permissions_without_account(s)
    }
}

/// Effective bypass classification of the departing `from` session at handover time, persisted on
/// the move leg so a later move-back to `from` with different permissions cannot invalidate
/// deferred hop classification.
pub(crate) fn source_effective_skips(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
) -> Option<bool> {
    board
        .session(from)
        .or_else(|| archived.get(from))
        .and_then(|(_, s)| session_effective_skips(cfg, s))
}

/// How `escalates_permissions_checked` resolves the departing source's bypass state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceBypass {
    /// Durably recorded departure bypass classification (`from_skips = Some(v)`).
    Known(bool),
    /// Not recorded yet and `from` has not been revisited: look up `from` on the board/archive.
    LookupBoard,
    /// Not recorded at departure AND `from` was revisited later in the chain (`A -> B -> A`):
    /// today's board mode on `from` belongs to the later visit, so NEVER consult the board.
    RevisitUnknown,
}

/// Evaluates whether moving `from -> copy` escalates permissions using each harness's effective
/// permission classification (`Adapter::effective_skips_permissions`) from the published `board`,
/// `archived` sessions, and `cfg`.
pub(crate) fn escalates_permissions(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    copy: &str,
) -> Escalation {
    escalates_permissions_checked(cfg, board, archived, from, SourceBypass::LookupBoard, copy)
}

/// Like `escalates_permissions`, preferring a durably captured departure `from_skips_override`
/// over `from`'s current board mode when present (so a later visit to `from` with bypass
/// permissions cannot retroactively clear an earlier departure).
#[cfg(test)]
pub(crate) fn escalates_permissions_with_source(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    from_skips_override: Option<bool>,
    copy: &str,
) -> Escalation {
    let source = match from_skips_override {
        Some(v) => SourceBypass::Known(v),
        None => SourceBypass::LookupBoard,
    };
    escalates_permissions_checked(cfg, board, archived, from, source, copy)
}

/// Evaluates whether moving `from -> copy` escalates permissions using explicit `SourceBypass`
/// provenance so an unrecorded departure whose `from` was later revisited (`RevisitUnknown`) never
/// reads today's revisited `from` mode from the board.
pub(crate) fn escalates_permissions_checked(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    source: SourceBypass,
    copy: &str,
) -> Escalation {
    escalates_permissions_detailed(cfg, board, archived, from, source, copy, false).0
}

/// Like `escalates_permissions_checked`, also reporting which endpoint supplied the evidence for a
/// `Safe` verdict (`SafeBasis::Source` vs `SafeBasis::Destination`). Only consults `archived.get(copy)`
/// when `allow_archived_copy` is true (i.e., `copy` is a departed interior leg that has neither an
/// earlier nor a later visit in the chain, so archived metadata unambiguously describes that visit).
pub(crate) fn escalates_permissions_detailed(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    source: SourceBypass,
    copy: &str,
    allow_archived_copy: bool,
) -> (Escalation, Option<crate::origins::SafeBasis>) {
    let from_skips = match source {
        SourceBypass::Known(v) => Some(v),
        SourceBypass::LookupBoard => source_effective_skips(cfg, board, archived, from),
        SourceBypass::RevisitUnknown => None,
    };
    if from_skips == Some(true) {
        return (Escalation::Safe, Some(crate::origins::SafeBasis::Source));
    }

    let copy_session = board.session(copy).or_else(|| allow_archived_copy.then(|| archived.get(copy)).flatten());
    let copy_acct_name = copy_session.map(|(_, s)| s.account.as_str()).or_else(|| copy.split(':').nth(1));
    let copy_acct = copy_acct_name.and_then(|name| cfg.accounts.iter().find(|a| a.name == name));

    let copy_skips: Option<bool> = if let Some((_, s)) = copy_session {
        let custom_acp = s.hosted && copy_acct.is_some_and(|acct| acct.acp.as_deref().is_some_and(|c| !c.trim().is_empty()));
        if custom_acp {
            Some(true)
        } else if let Some(verdict) = session_effective_skips(cfg, s) {
            Some(verdict)
        } else if s.mode.is_some() {
            // Unrecognized `ModeKind::Other`, Codex `Plan` without rollout evidence, or
            // `expected: true`: never guess `Safe`.
            None
        } else if let Some(acct) = copy_acct {
            let place = if s.hosted { crate::start::Place::Codealong } else { crate::start::Place::Terminal };
            if s.cwd.is_empty() {
                None
            } else {
                harness::of(acct).map(|a| a.starts_skipping_permissions(acct, std::path::Path::new(&s.cwd), place))
            }
        } else {
            None
        }
    } else if let Some(dst_acct) = copy_acct {
        // Destination is not yet published on the board, so its actual worktree folder and
        // worktree-level overrides aren't known. Only report `Escalates` for a custom ACP launcher
        // or an unconditional CLI launcher flag (`unconditionally_skips_permissions`) — never read
        // relative config files against server CWD or overridable account defaults.
        let place = if crate::acp::hosts(copy) { crate::start::Place::Codealong } else { crate::start::Place::Terminal };
        if (place == crate::start::Place::Codealong && dst_acct.acp.as_deref().is_some_and(|c| !c.trim().is_empty()))
            || harness::of(dst_acct).is_some_and(|a| a.unconditionally_skips_permissions(dst_acct, place))
        {
            Some(true)
        } else {
            None
        }
    } else {
        None
    };

    match copy_skips {
        Some(false) => (Escalation::Safe, Some(crate::origins::SafeBasis::Destination)),
        Some(true) => (Escalation::Escalates, None),
        None => (Escalation::Unknown, None),
    }
}

/// Retry backoff between handover recovery attempts when an ownership store write or native
/// archive/unarchive operation fails.
const HANDOVER_RETRY_BACKOFF: Duration = Duration::from_secs(5);

/// Maximum number of concurrent background recovery archive/unarchive workers spawned from a
/// backlog on publish (synchronous `BeginHandOver` calls always run on their own caller thread).
const MAX_IN_FLIGHT_ARCHIVE_OPS: usize = 4;

/// Tracks per-leg drain backoff and per-key active/backed-off `ArchiveIntent` operations so
/// neither publishes nor `Handle::hand_over_leg` spawn duplicate native workers for the same key.
#[derive(Default)]
pub(super) struct HandoverTracker {
    retry_after: HashMap<u64, Instant>,
    in_flight_ops: HashMap<String, u64>,
    op_retry_after: HashMap<String, Instant>,
}

impl HandoverTracker {
    pub(super) fn should_retry(&self, leg_id: u64, now: Instant) -> bool {
        self.retry_after.get(&leg_id).is_none_or(|&at| now >= at)
    }

    pub(super) fn note_pending(&mut self, leg_id: u64, now: Instant) {
        if leg_id != 0 {
            self.retry_after.insert(leg_id, now + HANDOVER_RETRY_BACKOFF);
        }
    }

    pub(super) fn note_completed(&mut self, leg_id: u64) {
        self.retry_after.remove(&leg_id);
    }

    pub(super) fn clear_retry(&mut self, leg_id: u64) {
        self.retry_after.remove(&leg_id);
    }

    #[cfg(test)]
    pub(super) fn in_flight_count(&self) -> usize {
        self.in_flight_ops.len()
    }

    /// Claims in-flight execution of durable `op_id` for `key`. When `bounded` is true (background
    /// recovery drain), caps concurrency at `MAX_IN_FLIGHT_ARCHIVE_OPS` and honors per-key retry
    /// backoff; synchronous `BeginHandOver` passes `bounded = false`.
    pub(super) fn try_start_op(&mut self, key: &str, op_id: u64, now: Instant, bounded: bool) -> bool {
        if op_id == 0 || self.in_flight_ops.contains_key(key) {
            return false;
        }
        if bounded {
            if self.in_flight_ops.len() >= MAX_IN_FLIGHT_ARCHIVE_OPS {
                return false;
            }
            if self.op_retry_after.get(key).is_some_and(|&at| now < at) {
                return false;
            }
        }
        self.in_flight_ops.insert(key.to_string(), op_id);
        true
    }

    /// Releases an in-flight claim matching `op_id`: clears backoff on settled success or arms
    /// `HANDOVER_RETRY_BACKOFF` on failure/abort so a persistent error never hot-loops.
    pub(super) fn finish_op(&mut self, key: &str, op_id: u64, settled_ok: bool, now: Instant) {
        if self.in_flight_ops.get(key) == Some(&op_id) {
            self.in_flight_ops.remove(key);
        }
        if settled_ok {
            self.op_retry_after.remove(key);
        } else {
            self.op_retry_after.insert(key.to_string(), now + HANDOVER_RETRY_BACKOFF);
        }
    }
}

/// Reply to `Msg::BeginHandOver` telling synchronous `Handle::hand_over_leg` whether it owns
/// executing the durable `ArchiveIntent` for `key`, or whether everything runnable now is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandOverStart {
    RunOp { key: String, intent: crate::state::ArchiveIntent },
    Done(i64),
}

/// Result of executing one serialized durable `ArchiveIntent` under `ARCHIVE_LOCKS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveOpOutcome {
    /// Handover archive settled (`ArchivedInHarness` or `OnlyHere`).
    Settled(crate::origins::ArchiveState),
    /// Native `archive_in_harness(key, true)` succeeded (`Ok(None)`), but post-check `origins.json`
    /// was unreadable: persist `native_archived = true` on the durable intent and retry later.
    NativeArchivedUnverified,
    /// Pending unarchive (`archived: false`) confirmed `Ok(None)` by the native harness.
    Unarchived,
    /// Leg no longer retires source (and any native archive was confirmed unarchived).
    Superseded,
    /// Leg superseded after native archive, and compensating unarchive failed or was declined.
    NeedsUnarchive,
    /// Operation `op_id` was already superseded before touching the native harness.
    Stale,
    /// Transient harness or pre-check read error; keep the durable intent and retry after backoff.
    Retry,
}

/// Per-session-key lock table serializing native harness archive/unarchive calls together with
/// their Engine state completion. Reclaims unused lock entries on entry and exit (matching
/// `send::at_the_box`); all operation ordering lives durably in `SeenState::archive_ops`.
#[derive(Default)]
pub(super) struct ArchiveKeyLocks {
    locks: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
}

pub(super) static ARCHIVE_LOCKS: std::sync::LazyLock<ArchiveKeyLocks> =
    std::sync::LazyLock::new(ArchiveKeyLocks::default);

impl ArchiveKeyLocks {
    #[cfg(test)]
    pub(super) fn active_lock_count(&self) -> usize {
        self.locks.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    fn reclaim_unused(&self) {
        self.locks.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, b| Arc::strong_count(b) > 1);
    }

    pub(super) fn with_key_lock<T>(&self, key: &str, f: impl FnOnce() -> T) -> T {
        let held = {
            let mut map = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            map.retain(|_, b| Arc::strong_count(b) > 1);
            map.entry(key.to_string()).or_default().clone()
        };
        let guard = held.lock().unwrap_or_else(|e| e.into_inner());
        let out = f();
        drop(guard);
        drop(held);
        self.reclaim_unused();
        out
    }

    pub(super) fn with_keys_locked<T>(&self, keys: &[String], f: impl FnOnce() -> T) -> T {
        let mut sorted: Vec<String> = keys.to_vec();
        sorted.sort();
        sorted.dedup();
        let held: Vec<Arc<Mutex<()>>> = {
            let mut map = self.locks.lock().unwrap_or_else(|e| e.into_inner());
            map.retain(|_, b| Arc::strong_count(b) > 1);
            sorted.iter().map(|k| map.entry(k.clone()).or_default().clone()).collect()
        };
        let guards: Vec<_> = held.iter().map(|m| m.lock().unwrap_or_else(|e| e.into_inner())).collect();
        let out = f();
        drop(guards);
        drop(held);
        self.reclaim_unused();
        out
    }

    /// Executes one durable `ArchiveIntent` AND invokes `commit` while holding `with_key_lock(key)`
    /// so native harness state and Engine `SeenState` remain strictly ordered against concurrent
    /// explicit archive/unarchive and `B -> A` reactivations.
    pub(super) fn run_archive_op(
        &self,
        key: &str,
        intent: &crate::state::ArchiveIntent,
        verify_op: &dyn Fn(&str, u64) -> bool,
        check_retire: &dyn Fn(u64) -> Result<bool>,
        run_archive: &dyn Fn(&str, bool) -> Result<Option<String>>,
        commit: impl FnOnce(ArchiveOpOutcome),
    ) -> ArchiveOpOutcome {
        self.with_key_lock(key, || {
            let outcome = self.execute_op_locked(key, intent, verify_op, check_retire, run_archive);
            commit(outcome);
            outcome
        })
    }

    fn execute_op_locked(
        &self,
        key: &str,
        intent: &crate::state::ArchiveIntent,
        verify_op: &dyn Fn(&str, u64) -> bool,
        check_retire: &dyn Fn(u64) -> Result<bool>,
        run_archive: &dyn Fn(&str, bool) -> Result<Option<String>>,
    ) -> ArchiveOpOutcome {
        if !verify_op(key, intent.op_id) {
            return ArchiveOpOutcome::Stale;
        }
        if !intent.archived {
            return match run_archive(key, false) {
                Ok(None) => ArchiveOpOutcome::Unarchived,
                Ok(Some(_)) | Err(_) => ArchiveOpOutcome::Retry,
            };
        }
        let Some(leg_id) = intent.leg_id else {
            return ArchiveOpOutcome::Stale;
        };
        if intent.native_archived {
            return self.reconcile_native_archive_locked(key, leg_id, intent.op_id, verify_op, check_retire, run_archive);
        }
        match check_retire(leg_id) {
            Err(_) => return ArchiveOpOutcome::Retry,
            Ok(false) => return ArchiveOpOutcome::Superseded,
            Ok(true) => {}
        }
        match run_archive(key, true) {
            Ok(None) => self.reconcile_native_archive_locked(key, leg_id, intent.op_id, verify_op, check_retire, run_archive),
            Ok(Some(_)) => ArchiveOpOutcome::Settled(crate::origins::ArchiveState::OnlyHere),
            Err(e) => {
                eprintln!("Moved {key}, but couldn't archive it in its harness: {e:#}");
                ArchiveOpOutcome::Retry
            }
        }
    }

    fn reconcile_native_archive_locked(
        &self,
        key: &str,
        leg_id: u64,
        op_id: u64,
        verify_op: &dyn Fn(&str, u64) -> bool,
        check_retire: &dyn Fn(u64) -> Result<bool>,
        run_archive: &dyn Fn(&str, bool) -> Result<Option<String>>,
    ) -> ArchiveOpOutcome {
        let still_owns = verify_op(key, op_id);
        let superseded = if !still_owns {
            true
        } else {
            match check_retire(leg_id) {
                Err(_) => return ArchiveOpOutcome::NativeArchivedUnverified,
                Ok(true) => false,
                Ok(false) => true,
            }
        };
        if !superseded {
            return ArchiveOpOutcome::Settled(crate::origins::ArchiveState::ArchivedInHarness);
        }
        match run_archive(key, false) {
            Ok(None) => ArchiveOpOutcome::Superseded,
            Ok(Some(why)) => {
                eprintln!("Reactivated {key} during handover archive, and its harness kept it archived ({why}); will retry unarchive.");
                ArchiveOpOutcome::NeedsUnarchive
            }
            Err(e) => {
                eprintln!("Reactivated {key} during handover archive, but couldn't unarchive it in its harness: {e:#}");
                ArchiveOpOutcome::NeedsUnarchive
            }
        }
    }
}

/// Outcome of draining one handover leg in `hand_over_leg_with`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LegDrain {
    Completed(Option<u64>),
    Incomplete(Option<u64>),
    CommitFailed(Option<u64>),
}

/// Side-effect boundary for handover execution so the real production `on_begin_hand_over_with`,
/// `on_finish_archive_op_with`, `on_set_archived_with`, `drain_pending_handovers_with`, and
/// `drain_archive_ops_with` state machine can be exercised end-to-end against real disk stores
/// (`origins.json`, `state.json`, `boards.json`, `todos.json`) and simulated restarts in tests.
pub(super) trait HandoverIo {
    fn origins_current(&self) -> Arc<crate::origins::Store>;
    #[allow(clippy::too_many_arguments)]
    fn begin_commit(
        &mut self,
        existing_leg_id: Option<u64>,
        from: &str,
        copy: &str,
        seen_through: Option<i64>,
        escalates: Option<bool>,
        from_skips: Option<bool>,
        safe_by_destination: bool,
        was_pinned: bool,
        only_here: bool,
        archive: crate::origins::ArchiveState,
    ) -> Option<u64>;
    fn mark_archived(&mut self, leg_id: u64, state: crate::origins::ArchiveState) -> bool;
    fn supersede_pending_archives(&mut self, keys: &[String]) -> bool;
    fn complete_handover(&mut self, leg_id: u64) -> bool;
    fn hand_over_todos(&mut self, engine: &mut Engine, lanes: &todos::LaneIndex, from: &str, target: &str, now: i64) -> bool;
    fn save_state(&mut self, engine: &mut Engine) -> bool;
    fn close_acp_when_idle(&mut self, from: &str);
    fn follow_terminals(&mut self, from: &str, target: &str);
    fn follow_bot_grants(&mut self, from: &str, target: &str);
    fn follow_side(&mut self, from: &str, target: &str) -> bool;
    fn follow_boards(&mut self, from: &str, target: &str) -> bool;
    fn reconcile_outbox(&mut self);
    fn follow_schedules(&mut self, board: &Board, from: &str, target: &str) -> bool;
    fn refresh_archive_caches(&mut self, engine: &mut Engine, from: &str);
    fn can_spawn_archive(&self) -> bool;
    fn spawn_archive_op_worker(&mut self, tx: Sender<Msg>, key: String, intent: crate::state::ArchiveIntent);
}

pub(super) struct LiveHandoverIo;

impl HandoverIo for LiveHandoverIo {
    fn origins_current(&self) -> Arc<crate::origins::Store> {
        crate::origins::current()
    }

    fn begin_commit(
        &mut self,
        existing_leg_id: Option<u64>,
        from: &str,
        copy: &str,
        seen_through: Option<i64>,
        escalates: Option<bool>,
        from_skips: Option<bool>,
        safe_by_destination: bool,
        was_pinned: bool,
        only_here: bool,
        archive: crate::origins::ArchiveState,
    ) -> Option<u64> {
        crate::origins::begin_handover_commit(
            existing_leg_id,
            from,
            copy,
            seen_through,
            escalates,
            from_skips,
            safe_by_destination,
            was_pinned,
            only_here,
            archive,
        )
    }

    fn mark_archived(&mut self, leg_id: u64, state: crate::origins::ArchiveState) -> bool {
        crate::origins::mark_handover_archived(leg_id, state)
    }

    fn supersede_pending_archives(&mut self, keys: &[String]) -> bool {
        crate::origins::supersede_pending_archives(keys)
    }

    fn complete_handover(&mut self, leg_id: u64) -> bool {
        crate::origins::complete_handover(leg_id)
    }

    fn hand_over_todos(&mut self, engine: &mut Engine, lanes: &todos::LaneIndex, from: &str, target: &str, now: i64) -> bool {
        engine.hand_over_todos(lanes, from, target, now)
    }

    fn save_state(&mut self, engine: &mut Engine) -> bool {
        engine.save_state();
        !engine.state_unreadable && engine.trouble(Trouble::State).is_none()
    }

    fn close_acp_when_idle(&mut self, from: &str) {
        crate::acp::close_when_idle(from);
    }

    fn follow_terminals(&mut self, from: &str, target: &str) {
        crate::terminals::follow(from, target);
    }

    fn follow_bot_grants(&mut self, from: &str, target: &str) {
        crate::letout::transfer_bot_grants(from, target);
    }

    fn follow_side(&mut self, from: &str, target: &str) -> bool {
        crate::side::follow(from, target).is_ok()
    }

    fn follow_boards(&mut self, from: &str, target: &str) -> bool {
        crate::boards::follow(from, target).is_ok()
    }

    fn reconcile_outbox(&mut self) {
        crate::outbox::reconcile_moves();
    }

    fn follow_schedules(&mut self, board: &Board, from: &str, target: &str) -> bool {
        match crate::schedules::runner::copy_takes_place(board, from, target) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("Moved {from}, but couldn't send its schedules' runs to {target}: {e:#}");
                false
            }
        }
    }

    fn refresh_archive_caches(&mut self, engine: &mut Engine, from: &str) {
        let look = Engine::look(&engine.seen, &engine.processes, &engine.scheduled_targets);
        if let Some(h) = from.split(':').next().and_then(harness::named).map(|a| a.harness()) {
            for r in engine.readers.iter_mut().filter(|r| r.harness() == h) {
                r.archives_changed(&harness::accounts_of(&engine.cfg, r.harness()), &look);
            }
        }
    }

    fn can_spawn_archive(&self) -> bool {
        !crate::os::in_tests()
    }

    fn spawn_archive_op_worker(&mut self, tx: Sender<Msg>, key: String, intent: crate::state::ArchiveIntent) {
        let op_id = intent.op_id;
        let key_work = key.clone();
        let tx_work = tx.clone();
        crate::throttle::background(
            "archive-op",
            move || {
                ARCHIVE_LOCKS.run_archive_op(
                    &key_work,
                    &intent,
                    &|k, id| {
                        let (vtx, vrx) = channel();
                        tx_work.send(Msg::VerifyArchiveOp { key: k.to_string(), op_id: id, reply: vtx }).is_ok()
                            && vrx.recv_timeout(Duration::from_secs(5)).unwrap_or(false)
                    },
                    &|id| crate::origins::current_checked().map(|s| s.leg_retires_source(id)),
                    &handle::archive_in_harness,
                    |outcome| {
                        let (rtx, rrx) = channel();
                        if tx_work
                            .send(Msg::FinishArchiveOp { key: key_work.clone(), op_id, outcome, publish_now: false, reply: Some(rtx) })
                            .is_ok()
                        {
                            let _ = rrx.recv_timeout(Duration::from_secs(5));
                        }
                    },
                );
            },
            move |done: Option<()>| {
                // Panic or thread-spawn failure before `FinishArchiveOp`: always release the
                // in-flight claim and schedule backoff so the key never stalls permanently.
                if done.is_none() {
                    let _ = tx.send(Msg::ReleaseArchiveOp { key, op_id });
                }
            },
        );
    }
}

/// Whether every handover hop from `from -> copy -> … -> target` has a launcher-confirmed origin
/// (`known`), matching `origins::Store::confirmed_copy`: inferred matches by account/repo/time
/// must never inherit a bot's boundary grant lest an unrelated protected session be opened up.
fn confirmed_grant_transfer(origins: &crate::origins::Store, from: &str, copy: &str, target: &str) -> bool {
    let mut cur = target;
    let mut seen = std::collections::HashSet::new();
    while seen.insert(cur) {
        let Some(entry) = origins.sessions.get(cur) else { return false };
        if !entry.known {
            return false;
        }
        if cur == copy {
            return entry.from == from;
        }
        cur = entry.from.as_str();
    }
    false
}

impl Engine {
    /// Checks whether `op_id` is still the current durable `ArchiveIntent` for `key`.
    pub(super) fn on_verify_archive_op(&self, key: &str, op_id: u64) -> bool {
        self.seen.archive_ops.get(key).is_some_and(|cur| cur.op_id == op_id)
    }

    /// Releases an in-flight archive-op claim after worker panic or spawn failure and arms retry backoff.
    pub(super) fn on_release_archive_op(&mut self, key: &str, op_id: u64) {
        self.handovers.finish_op(key, op_id, false, Instant::now());
    }

    /// Applies an explicit user archive/unarchive (`Msg::SetArchived`): updates `SeenState`,
    /// supersedes any queued durable `ArchiveIntent`, and on explicit unarchive durably marks any
    /// pending handover leg retiring those keys as `ArchiveState::Superseded` so neither retry
    /// backoff nor a restart ever re-archives them.
    pub(super) fn on_set_archived_with(
        &mut self,
        io: &mut dyn HandoverIo,
        keys: &[String],
        archived: bool,
        only_here: &HashSet<String>,
    ) -> bool {
        let now = now_ms();
        let mut unarchived_keys = Vec::new();
        for key in keys {
            let is_only_here = only_here.contains(key);
            self.seen.set_archived(key, archived, now, is_only_here);
            if archived || !is_only_here {
                self.seen.supersede_archive_op(key);
                if !archived {
                    unarchived_keys.push(key.clone());
                }
            }
        }
        if !unarchived_keys.is_empty() {
            let _ = io.supersede_pending_archives(&unarchived_keys);
        }
        io.save_state(self)
    }

    /// Handles `Msg::BeginHandOver`: looks up exact durable `leg_id` when carried from launch,
    /// persists or updates the leg FIRST, drains the chain in order, publishes, and replies with
    /// `HandOverStart::RunOp { key, intent }` or `Done(at)`. Releases the claim if `reply` drops.
    pub(super) fn on_begin_hand_over(&mut self, from: &str, copy: &str, leg_id: Option<u64>, was_pinned: bool, reply: Sender<HandOverStart>) {
        let now_inst = Instant::now();
        let (start, should_publish) = self.on_begin_hand_over_with(&mut LiveHandoverIo, from, copy, leg_id, was_pinned, now_inst);
        if should_publish {
            self.publish_for("handover");
        }
        let msg = match start {
            HandOverStart::RunOp { key, intent } => HandOverStart::RunOp { key, intent },
            HandOverStart::Done(_) => HandOverStart::Done(self.published_at()),
        };
        let claimed = match &msg {
            HandOverStart::RunOp { key, intent } => Some((key.clone(), intent.op_id)),
            HandOverStart::Done(_) => None,
        };
        if reply.send(msg).is_err() {
            if let Some((key, op_id)) = claimed {
                self.handovers.finish_op(&key, op_id, false, now_inst);
            }
        }
    }

    pub(super) fn on_begin_hand_over_with(
        &mut self,
        io: &mut dyn HandoverIo,
        from: &str,
        copy: &str,
        requested_leg_id: Option<u64>,
        was_pinned: bool,
        now_inst: Instant,
    ) -> (HandOverStart, bool) {
        if from.is_empty() || copy.is_empty() || from == copy {
            return (HandOverStart::Done(self.published_at()), false);
        }
        let store_before = io.origins_current();
        let existing_leg_id = if let Some(id) = requested_leg_id {
            match store_before.leg_lookup_by_id(id) {
                crate::origins::LegLookup::Finished => {
                    return (HandOverStart::Done(self.published_at()), false);
                }
                crate::origins::LegLookup::Active { leg_id, .. } => Some(leg_id),
            }
        } else {
            None
        };
        let prev_head = store_before.confirmed_head_for(copy);
        let (board, archived) = self
            .published
            .read()
            .map(|p| (Arc::clone(&p.board), Arc::clone(&p.archived)))
            .unwrap_or_default();
        let lanes = todos::LaneIndex::of(&board.lanes);
        let seen_through = board.session(from).map(|(_, s)| s.last_activity);
        let effective_was_pinned = was_pinned || self.seen.pinned.iter().any(|k| k == from);
        let (from_skips, escalation, safe_by_destination) = self.leg_permission_verdict(io, &board, &archived, existing_leg_id, from, copy);
        let new_leg_id = io.begin_commit(
            existing_leg_id,
            from,
            copy,
            seen_through,
            escalation.to_option(),
            from_skips,
            safe_by_destination,
            effective_was_pinned,
            true,
            crate::origins::ArchiveState::Pending,
        );
        let Some(leg_id) = new_leg_id else {
            if let Some(id) = existing_leg_id {
                self.handovers.note_pending(id, now_inst);
            }
            return (HandOverStart::Done(self.published_at()), false);
        };
        let store = io.origins_current();
        let pending = store.pending_handovers();
        let Some(entry) = pending.iter().find(|h| h.leg_id == leg_id).cloned() else {
            return (HandOverStart::Done(0), true);
        };
        // Only reactivate `copy` when `copy` genuinely became the new confirmed head of its chain
        // (never on a delayed `BeginHandOver` for an interior unfinished leg like `A -> B` after `B -> C`).
        if entry.head == copy && prev_head.as_deref() != Some(copy) && self.seen.on_session_reactivated(copy) {
            let _ = io.save_state(self);
        }
        // Queue and claim synchronous native-archive ownership BEFORE draining so
        // `drain_pending_handovers_with` won't spawn a competing background worker for this key.
        let claimed = if entry.retire_source && entry.needs_archive() {
            let (intent, changed) = self.seen.queue_archive_op(from, true, Some(leg_id));
            let saved = !changed || io.save_state(self);
            if saved && self.handovers.try_start_op(from, intent.op_id, now_inst, false) {
                Some(intent)
            } else {
                None
            }
        } else {
            None
        };
        self.handovers.clear_retry(leg_id);
        let chain_legs: Vec<crate::origins::ResolvedHandover> = pending.into_iter().filter(|h| h.chain_idx == entry.chain_idx).collect();
        self.drain_pending_handovers_with(io, &board, &lanes, &chain_legs, now_inst);
        match claimed {
            Some(intent) => (HandOverStart::RunOp { key: from.to_string(), intent }, true),
            None => (HandOverStart::Done(0), true),
        }
    }

    /// Handles `Msg::FinishArchiveOp` from BOTH synchronous `Handle::hand_over_leg` and background
    /// recovery workers under one owner while the caller still holds `with_key_lock(key)`.
    pub(super) fn on_finish_archive_op(
        &mut self,
        key: &str,
        op_id: u64,
        outcome: ArchiveOpOutcome,
        publish_now: bool,
        reply: Option<Sender<i64>>,
    ) {
        let changed = self.on_finish_archive_op_with(&mut LiveHandoverIo, key, op_id, outcome, Instant::now());
        if publish_now {
            self.publish_for("handover");
        } else if changed {
            self.mark_dirty("archive op finished");
        }
        if let Some(tx) = reply {
            let _ = tx.send(self.published_at());
        }
    }

    pub(super) fn on_finish_archive_op_with(
        &mut self,
        io: &mut dyn HandoverIo,
        key: &str,
        op_id: u64,
        outcome: ArchiveOpOutcome,
        now_inst: Instant,
    ) -> bool {
        let current = self.seen.archive_ops.get(key).cloned();
        let owns_op = current.as_ref().is_some_and(|c| c.op_id == op_id);
        let leg_id = current.as_ref().and_then(|c| c.leg_id);
        let (settled_ok, refresh, drain_leg) = match outcome {
            ArchiveOpOutcome::Stale => (true, false, None),
            ArchiveOpOutcome::Retry => (false, false, None),
            ArchiveOpOutcome::NativeArchivedUnverified => {
                if owns_op && self.seen.mark_archive_op_native_archived(key, op_id) {
                    let _ = io.save_state(self);
                }
                (false, false, None)
            }
            ArchiveOpOutcome::Unarchived => self.finish_unarchive_op_with(io, key, owns_op),
            ArchiveOpOutcome::Settled(state) => self.finish_settled_archive_op_with(io, key, op_id, owns_op, leg_id, state),
            ArchiveOpOutcome::Superseded => self.finish_superseded_archive_op_with(io, key, op_id, owns_op, leg_id),
            ArchiveOpOutcome::NeedsUnarchive => self.finish_needs_unarchive_op_with(io, key, leg_id),
        };
        self.handovers.finish_op(key, op_id, settled_ok, now_inst);
        if refresh {
            io.refresh_archive_caches(self, key);
        }
        if let Some(id) = drain_leg {
            self.drain_chain_for_leg_with(io, id, now_inst);
        }
        settled_ok && (refresh || drain_leg.is_some())
    }

    fn finish_unarchive_op_with(&mut self, io: &mut dyn HandoverIo, key: &str, owns_op: bool) -> (bool, bool, Option<u64>) {
        if !owns_op {
            return (true, false, None);
        }
        let saved_op = self.seen.archive_ops.remove(key);
        let prev_archived = self.seen.archived.clone();
        // Clear any handover-local retirement marker (`only_here = true`) now that `key` is
        // confirmed active (cannot undo an explicit Archive, which already superseded `op_id`).
        self.seen.archived.retain(|a| a.key != key);
        if io.save_state(self) {
            (true, true, None)
        } else {
            if let Some(op) = saved_op {
                self.seen.archive_ops.insert(key.to_string(), op);
            }
            self.seen.archived = prev_archived;
            (false, false, None)
        }
    }

    fn finish_settled_archive_op_with(
        &mut self,
        io: &mut dyn HandoverIo,
        key: &str,
        op_id: u64,
        owns_op: bool,
        leg_id: Option<u64>,
        state: crate::origins::ArchiveState,
    ) -> (bool, bool, Option<u64>) {
        if !owns_op {
            // `B -> A` reactivated `key` between post-check and `FinishArchiveOp` while we still
            // held `with_key_lock(key)` (so no explicit Archive could run yet): if native harness
            // already archived `key`, queue a durable unarchive intent so recovery restores it!
            if state == crate::origins::ArchiveState::ArchivedInHarness && self.seen.archived_at(key).is_none() {
                let _ = self.seen.queue_archive_op(key, false, None);
                let _ = io.save_state(self);
            }
            return (true, false, None);
        }
        let arch_ok = leg_id.is_none_or(|id| io.mark_archived(id, state));
        if !arch_ok {
            return (false, false, None);
        }
        let _ = self.seen.clear_archive_op_if(key, op_id);
        let store = io.origins_current();
        let leg_still_pending = leg_id.is_some_and(|id| store.pending_handovers().iter().any(|h| h.leg_id == id));
        if !leg_still_pending && leg_id.is_some_and(|id| store.leg_retires_source(id)) {
            self.seen.set_archived(key, true, now_ms(), state == crate::origins::ArchiveState::OnlyHere);
        }
        let _ = io.save_state(self);
        (true, true, leg_id.filter(|_| leg_still_pending))
    }

    fn finish_superseded_archive_op_with(
        &mut self,
        io: &mut dyn HandoverIo,
        key: &str,
        op_id: u64,
        owns_op: bool,
        leg_id: Option<u64>,
    ) -> (bool, bool, Option<u64>) {
        if owns_op {
            let _ = self.seen.clear_archive_op_if(key, op_id);
            self.seen.archived.retain(|a| a.key != key);
            let _ = io.save_state(self);
        }
        let arch_ok = leg_id.is_none_or(|id| io.mark_archived(id, crate::origins::ArchiveState::Superseded));
        (arch_ok, true, leg_id.filter(|_| arch_ok))
    }

    fn finish_needs_unarchive_op_with(&mut self, io: &mut dyn HandoverIo, key: &str, leg_id: Option<u64>) -> (bool, bool, Option<u64>) {
        // Persist the durable unarchive intent in `state.json` FIRST before retiring the leg in
        // `origins.json`, so a restart cannot drop the outstanding unarchive.
        if self.seen.archived_at(key).is_none() || self.seen.archive_ops.contains_key(key) {
            let _ = self.seen.queue_archive_op(key, false, None);
        }
        let state_ok = io.save_state(self);
        let arch_ok = state_ok && leg_id.is_none_or(|id| io.mark_archived(id, crate::origins::ArchiveState::Superseded));
        (arch_ok, false, leg_id.filter(|_| arch_ok))
    }

    fn drain_chain_for_leg_with(&mut self, io: &mut dyn HandoverIo, leg_id: u64, now_inst: Instant) {
        let store = io.origins_current();
        let pending = store.pending_handovers();
        if let Some(ci) = pending.iter().find(|h| h.leg_id == leg_id).map(|h| h.chain_idx) {
            let board = self.published.read().map(|p| Arc::clone(&p.board)).unwrap_or_default();
            let lanes = todos::LaneIndex::of(&board.lanes);
            let chain_legs: Vec<crate::origins::ResolvedHandover> = pending.into_iter().filter(|h| h.chain_idx == ci).collect();
            self.drain_pending_handovers_with(io, &board, &lanes, &chain_legs, now_inst);
        }
    }

    /// Retries any durable `SeenState::archive_ops` entries (both unarchive recoveries and
    /// unverified/pending handover archives) bounded by `MAX_IN_FLIGHT_ARCHIVE_OPS`.
    pub(super) fn drain_archive_ops(&mut self, now_inst: Instant) {
        self.drain_archive_ops_with(&mut LiveHandoverIo, now_inst);
    }

    pub(super) fn drain_archive_ops_with(&mut self, io: &mut dyn HandoverIo, now_inst: Instant) {
        if !io.can_spawn_archive() || self.seen.archive_ops.is_empty() {
            return;
        }
        let ops: Vec<(String, crate::state::ArchiveIntent)> =
            self.seen.archive_ops.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (key, intent) in ops {
            if self.handovers.try_start_op(&key, intent.op_id, now_inst, true) {
                io.spawn_archive_op_worker(self.tx.clone(), key, intent);
            }
        }
    }

    /// Drains pending `MovePhase::Transferring` legs grouped by chain in strict chronological
    /// chain order: stops advancing a chain on the first incomplete or backed-off leg so a later
    /// hop (`B -> C`) never commits ahead of an earlier failed hop (`A -> B`), and transfers every
    /// leg's ownership to the chain's active confirmed head (`h.effective_target()`).
    pub(super) fn drain_pending_handovers(
        &mut self,
        board: &Board,
        lanes: &todos::LaneIndex,
        handovers: &[crate::origins::ResolvedHandover],
        now_inst: Instant,
    ) {
        self.drain_pending_handovers_with(&mut LiveHandoverIo, board, lanes, handovers, now_inst);
    }

    pub(super) fn drain_pending_handovers_with(
        &mut self,
        io: &mut dyn HandoverIo,
        board: &Board,
        lanes: &todos::LaneIndex,
        handovers: &[crate::origins::ResolvedHandover],
        now_inst: Instant,
    ) {
        let mut blocked_chains: HashSet<usize> = HashSet::new();
        for h in handovers {
            if blocked_chains.contains(&h.chain_idx) {
                continue;
            }
            if h.leg_id != 0 && !self.handovers.should_retry(h.leg_id, now_inst) {
                blocked_chains.insert(h.chain_idx);
                continue;
            }
            let existing = (h.leg_id != 0).then_some(h.leg_id);
            let target = h.effective_target();
            match self.hand_over_leg_with(
                io,
                board,
                lanes,
                existing,
                &h.from,
                &h.copy,
                target,
                h.was_pinned,
                h.effective_only_here(),
                h.archive,
                true,
                h.retire_source,
            ) {
                LegDrain::Completed(leg_id) => {
                    self.handovers.note_completed(leg_id.unwrap_or(h.leg_id));
                }
                LegDrain::CommitFailed(leg_id) => {
                    // Never queue or dispatch native archiving when `begin_commit` failed!
                    self.handovers.note_pending(leg_id.unwrap_or(h.leg_id), now_inst);
                    blocked_chains.insert(h.chain_idx);
                }
                LegDrain::Incomplete(leg_id) => {
                    let track_id = leg_id.unwrap_or(h.leg_id);
                    self.handovers.note_pending(track_id, now_inst);
                    if h.retire_source && h.needs_archive() {
                        let (intent, changed) = self.seen.queue_archive_op(&h.from, true, Some(track_id));
                        let saved = !changed || io.save_state(self);
                        if saved && io.can_spawn_archive() && self.handovers.try_start_op(&h.from, intent.op_id, now_inst, true) {
                            io.spawn_archive_op_worker(self.tx.clone(), h.from.clone(), intent);
                        }
                    }
                    blocked_chains.insert(h.chain_idx);
                }
            }
        }
    }

    /// Transfers todos from `from` to `target` under the shared `todos.json` file lock after
    /// reloading fresh disk state (matching `change_todos`) so an intervening CLI edit made after
    /// an earlier failed save is never overwritten on retry.
    pub(super) fn hand_over_todos(&mut self, lanes: &todos::LaneIndex, from: &str, target: &str, now: i64) -> bool {
        let Ok(_lock) = self.lock_todos() else { return false };
        self.reload_todos();
        if self.todos_unreadable {
            return false;
        }
        let todos_changed = self.apply_todo_handover(lanes, from, target, now);
        if todos_changed || self.trouble(Trouble::Todos).is_some() {
            self.save_todos();
        }
        !self.todos_unreadable && self.trouble(Trouble::Todos).is_none()
    }

    fn apply_todo_handover(&mut self, lanes: &todos::LaneIndex, from: &str, target: &str, now: i64) -> bool {
        let mut todos_changed = false;
        let matching: Vec<(String, bool)> = self
            .todos
            .todos
            .iter()
            .filter(|t| t.sessions.iter().any(|s| s == from))
            .map(|t| (t.id.clone(), t.primary.as_ref().is_some_and(|p| p.session == from)))
            .collect();
        for (id, is_primary) in matching {
            let op = if is_primary {
                todos::TodoOp::Primary { id, session: Some(target.to_string()) }
            } else {
                todos::TodoOp::Link { id, worktree: None, session: Some(target.to_string()), linked: true }
            };
            if self.todos.apply(op, lanes, now).unwrap_or(false) {
                todos_changed = true;
            }
        }
        todos_changed
    }

    /// Transfers all in-engine state (todos, `SeenState`, archive) from `from` to `copy`. Pure
    /// with respect to global file stores so unit tests can verify handover without touching disk.
    #[cfg(test)]
    pub(super) fn hand_over_engine_state(&mut self, lanes: &todos::LaneIndex, from: &str, copy: &str, was_pinned: bool, only_here: bool, now: i64) -> (bool, bool) {
        let todos_changed = self.apply_todo_handover(lanes, from, copy, now);
        let _ = self.seen.hand_over(from, copy, was_pinned, now);
        self.seen.set_archived(from, true, now, only_here);
        // Close the old session's ACP worker when idle (or as soon as its turn ends), matching
        // `Handle::set_archived`, so a synchronously moved hosted session doesn't stay live.
        crate::acp::close_when_idle(from);
        (todos_changed, true)
    }

    /// Evaluates `(from_skips, escalation, safe_by_destination)` for a leg handover: when
    /// replaying an existing `leg_id`, preserves the leg's recorded departure `from_skips` and
    /// passes `SourceBypass::RevisitUnknown` when `from` was revisited with no recorded departure
    /// mode so today's board mode on `from` can never retroactively clear an earlier hop while an
    /// unchanged non-bypass destination still proves `Safe` (`safe_by_destination = true`).
    fn leg_permission_verdict(
        &self,
        io: &dyn HandoverIo,
        board: &Board,
        archived: &crate::archived::ArchivedIndex,
        existing_leg_id: Option<u64>,
        from: &str,
        copy: &str,
    ) -> (Option<bool>, Escalation, bool) {
        if let Some(id) = existing_leg_id {
            let store = io.origins_current();
            if let Some(ctx) = store.leg_escalation_context(id) {
                let source = match (ctx.from_skips, ctx.from_revisited) {
                    (Some(v), _) => SourceBypass::Known(v),
                    (None, true) => SourceBypass::RevisitUnknown,
                    (None, false) => SourceBypass::LookupBoard,
                };
                let from_skips = match source {
                    SourceBypass::Known(v) => Some(v),
                    SourceBypass::LookupBoard => source_effective_skips(&self.cfg, board, archived, from),
                    SourceBypass::RevisitUnknown => None,
                };
                let (escalation, basis) = if from_skips == Some(true) {
                    (Escalation::Safe, Some(crate::origins::SafeBasis::Source))
                } else if ctx.to_revisited {
                    (Escalation::Unknown, None)
                } else {
                    escalates_permissions_detailed(&self.cfg, board, archived, from, source, copy, ctx.allow_archived_copy)
                };
                return (from_skips, escalation, basis == Some(crate::origins::SafeBasis::Destination));
            }
        }
        let from_skips = source_effective_skips(&self.cfg, board, archived, from);
        let source = from_skips.map_or(SourceBypass::LookupBoard, SourceBypass::Known);
        let (escalation, basis) = escalates_permissions_detailed(&self.cfg, board, archived, from, source, copy, false);
        (from_skips, escalation, basis == Some(crate::origins::SafeBasis::Destination))
    }

    /// Single authoritative handover for one move leg `(from -> copy)` whose ownership targets the
    /// chain's active confirmed head `target`: moves every session-keyed store, updates
    /// `existing_leg_id` in place when replaying, retires/archives `from` ONLY when `retire_source`
    /// is true (never archiving an active revisited source on `A -> B -> A`), and marks completion
    /// ONLY once `begin_commit` persisted that exact durable `leg_id`, EVERY ownership store and
    /// archive requirement succeeded, AND `complete_handover(leg_id)` persisted cleanly.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn hand_over_leg_with(
        &mut self,
        io: &mut dyn HandoverIo,
        board: &Board,
        lanes: &todos::LaneIndex,
        existing_leg_id: Option<u64>,
        from: &str,
        copy: &str,
        target: &str,
        was_pinned: bool,
        only_here: bool,
        archive: crate::origins::ArchiveState,
        commit_leg: bool,
        retire_source: bool,
    ) -> LegDrain {
        if from.is_empty() || copy.is_empty() || from == copy {
            return LegDrain::Completed(existing_leg_id);
        }
        let now = now_ms();
        let effective_only_here = archive.effective_only_here(only_here);
        let (leg_id, commit_ok) = if commit_leg {
            let seen_through = board.session(from).map(|(_, s)| s.last_activity);
            let archived = self.published.read().unwrap_or_else(|e| e.into_inner()).archived.clone();
            let (from_skips, escalation, safe_by_destination) = self.leg_permission_verdict(io, board, &archived, existing_leg_id, from, copy);
            let persisted = io.begin_commit(
                existing_leg_id,
                from,
                copy,
                seen_through,
                escalation.to_option(),
                from_skips,
                safe_by_destination,
                was_pinned,
                effective_only_here,
                archive,
            );
            (persisted.or(existing_leg_id), persisted.is_some())
        } else {
            (existing_leg_id, existing_leg_id.is_some())
        };
        // Stop BEFORE any ownership writes, archiving, ACP close, or native-archive dispatch if the
        // exact leg could not be confirmed/persisted on `origins.json`.
        if !commit_ok {
            return LegDrain::CommitFailed(leg_id);
        }
        let (todos_ok, side_ok, boards_ok, schedules_ok) = if from != target {
            let todos_ok = io.hand_over_todos(self, lanes, from, target, now);
            let _ = self.seen.hand_over(from, target, was_pinned, now);
            let origins = io.origins_current();
            if confirmed_grant_transfer(&origins, from, copy, target) {
                io.follow_bot_grants(from, target);
            }
            // Terminals must follow before any close of `from`.
            io.follow_terminals(from, target);
            let side_ok = io.follow_side(from, target);
            let boards_ok = io.follow_boards(from, target);
            let schedules_ok = io.follow_schedules(board, from, target);
            (todos_ok, side_ok, boards_ok, schedules_ok)
        } else {
            (true, true, true, true)
        };
        if retire_source {
            self.seen.set_archived(from, true, now, effective_only_here);
            io.close_acp_when_idle(from);
        }
        let state_ok = io.save_state(self);
        io.reconcile_outbox();
        let archive_ok = !retire_source || !archive.is_pending();
        let ready = commit_ok && todos_ok && state_ok && side_ok && boards_ok && schedules_ok && archive_ok;
        let completed = match leg_id.filter(|&id| id > 0) {
            Some(id) if ready => io.complete_handover(id),
            _ => false,
        };

        // Refresh archive cache on the source harness when retiring `from`.
        if retire_source {
            io.refresh_archive_caches(self, from);
        }
        if completed {
            LegDrain::Completed(leg_id)
        } else {
            LegDrain::Incomplete(leg_id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModeKind, SessionMode};

    #[test]
    fn hand_over_engine_state_transfers_todos_and_all_seen_marks_and_archives_source() {
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let from = "claude:claude2:old";
        let copy = "claude:claude:new";
        let now = 1_800_000_000_000;

        // Populate every per-session mark on `from` plus a todo owned by `from`.
        engine.seen.set_pinned(vec!["claude:claude:first".into(), from.into(), "claude:claude:last".into()]);
        engine.seen.label(from, &["l-release".into()], &[]);
        engine.seen.set_quiet(from, true);
        engine.seen.raise(from, Raised { at: now - 7_000, kind: RaisedAs::Urgent, agent: true, note: Some("The release waits on it".into()), ..Default::default() });
        engine.seen.raise(from, Raised { at: now - 8_000, kind: RaisedAs::Loud, ..Default::default() });
        engine.seen.make_own(from);
        engine.seen.set_talking(from, true);
        engine.seen.snooze(from, now - 10_000, now + 60_000);
        let todo: crate::todos::Todo = serde_json::from_value(serde_json::json!({
            "id": "t-1",
            "project": "Northwind",
            "title": "Ship release",
            "sessions": [from],
            "primary": { "session": from, "since": now - 5_000 }
        }))
        .unwrap();
        engine.todos.todos.push(todo);

        let lanes = todos::LaneIndex::of(&[]);
        let (todos_changed, state_changed) = engine.hand_over_engine_state(&lanes, from, copy, false, false, now);
        assert!(todos_changed && state_changed);
        // Pin slot order is preserved in place and `from` is archived.
        assert_eq!(engine.seen.pinned, vec!["claude:claude:first", copy, "claude:claude:last"]);
        assert!(engine.seen.archived_at(from).is_some());
        assert_eq!(engine.seen.labels_of(copy), &["l-release".to_string()]);
        assert!(engine.seen.is_quiet(copy));
        assert!(matches!(engine.seen.raises_of(copy)[..], [u, l] if u.raised.kind == RaisedAs::Urgent && u.raised.note.is_some() && l.raised.kind == RaisedAs::Loud) && engine.seen.raises_of(from).is_empty());
        assert!(engine.seen.is_own(copy));
        assert!(engine.seen.is_talking(copy));
        assert!(engine.seen.snoozed.iter().any(|z| z.key == copy && z.until == now + 60_000));
        // Replaying `hand_over_engine_state` (e.g. after a restart before `complete_handover`)
        // must be idempotent without duplicating pins, labels, or todos.
        let (todos_replay, _) = engine.hand_over_engine_state(&lanes, from, copy, false, false, now + 100);
        assert!(!todos_replay);
        assert_eq!(engine.seen.pinned, vec!["claude:claude:first", copy, "claude:claude:last"]);
        assert_eq!(engine.seen.labels_of(copy), &["l-release".to_string()]);
        assert_eq!(engine.todos.todos[0].primary.as_ref().map(|p| p.session.as_str()), Some(copy));

        // Finding 2 (PR #507): Unsaved `Trouble::Todos` or `todos_unreadable` (even with an empty
        // in-memory list where `todos_changed == false`) MUST keep handover incomplete until clear!
        engine.set_trouble(Trouble::Todos, Some("disk full".into()));
        assert!(engine.trouble(Trouble::Todos).is_some());
        let mut unreadable_engine = Engine::new(Box::new(|_| {}), channel().0, Arc::default());
        unreadable_engine.todos_unreadable = true;
        let (empty_changed, _) = unreadable_engine.hand_over_engine_state(&lanes, from, copy, false, false, now + 200);
        assert!(!empty_changed);
        let todos_ok_when_unreadable = !unreadable_engine.todos_unreadable && unreadable_engine.trouble(Trouble::Todos).is_none();
        assert!(!todos_ok_when_unreadable, "unreadable todos.json must never pass handover completion even when todos_changed is false");

        // Finding 4 (PR #507), Finding 13 (PR #512), & Finding 11 (PR #526): `HandoverTracker`
        // enforces single per-key in-flight claim, bounded concurrent recovery (`MAX_IN_FLIGHT_ARCHIVE_OPS`),
        // and retry backoff on failure or panic/abort.
        let mut tracker = HandoverTracker::default();
        let t0 = Instant::now();
        assert!(tracker.try_start_op(from, 1, t0, true));
        assert!(!tracker.try_start_op(from, 1, t0, true), "second publish must not start a duplicate op for same key");
        tracker.note_pending(42, t0);
        assert!(!tracker.should_retry(42, t0 + Duration::from_secs(1)), "must back off before HANDOVER_RETRY_BACKOFF");
        assert!(tracker.should_retry(42, t0 + HANDOVER_RETRY_BACKOFF));
        tracker.finish_op(from, 1, false, t0);
        assert!(!tracker.try_start_op(from, 1, t0 + Duration::from_millis(10), true), "failed/aborted op must retain backoff");
        assert!(tracker.try_start_op(from, 1, t0 + HANDOVER_RETRY_BACKOFF, true));
        tracker.finish_op(from, 1, true, t0);
        assert!(tracker.try_start_op(from, 2, t0 + Duration::from_millis(10), true), "settled op clears backoff");
        tracker.finish_op(from, 2, true, t0);
        tracker.note_completed(42);
    }

    #[test]
    fn ordered_chain_handover_archive_outcomes_revisit_verdict_and_todo_reload() {
        // 1. Overarching chain-ordered handover + Finding 8 (archive visibility):
        // Suppose `A -> B` failed while `A` had a pin & todo, and then `B -> C` landed on the
        // same chain (`head = C`). Draining `A -> B` and `B -> C` in chain order moves A's pin,
        // todo, and cards directly onto `C` (never stranding on dead intermediate `B`), archives
        // `A` and `B` with their recorded `only_here` visibility, and leaves `C` pinned & active!
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let a = "claude:one:chain-a";
        let b = "codex:two:chain-b";
        let c = "claude:three:chain-c";
        let now = 1_800_000_000_000;
        engine.seen.set_pinned(vec![a.into()]);
        let todo: crate::todos::Todo = serde_json::from_value(serde_json::json!({
            "id": "t-chain",
            "project": "Northwind",
            "title": "Follow chain",
            "sessions": [a],
            "primary": { "session": a, "since": now - 1_000 }
        }))
        .unwrap();
        engine.todos.todos.push(todo);

        let mut store = crate::origins::Store::default();
        let (_, ab_id) = store.record_move_phase(a, b, now - 2_000, None, crate::origins::MovePhase::transferring(true, true, crate::origins::ArchiveState::Pending, false));
        let ab_id = ab_id.unwrap();
        let (_, bc_id) = store.record_move_phase(b, c, now - 1_000, None, crate::origins::MovePhase::transferring(false, false, crate::origins::ArchiveState::Pending, false));
        let bc_id = bc_id.unwrap();
        // Native archive finishes for `A -> B` (`ArchivedInHarness` -> clears `only_here` to false!)
        // and for `B -> C` (`OnlyHere` -> sets `only_here` to true even though known-ID started false!).
        assert!(store.mark_handover_archived_leg(ab_id, crate::origins::ArchiveState::ArchivedInHarness));
        assert!(store.mark_handover_archived_leg(bc_id, crate::origins::ArchiveState::OnlyHere));
        let pending = store.pending_handovers();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].chain_idx, pending[1].chain_idx);
        assert_eq!(pending[0].effective_target(), c, "lagging A -> B must target current chain head C");
        assert!(!pending[0].effective_only_here(), "ArchivedInHarness must clear only_here on next pass");
        assert!(pending[1].effective_only_here(), "OnlyHere must set only_here even when known-ID started false");

        // Apply ordered chain transfers to engine state and a temp `boards.json`!
        let bdir = crate::store::test_dir("handover-chain-boards");
        let bpath = bdir.join("boards.json");
        std::fs::write(
            &bpath,
            serde_json::to_string(&serde_json::json!({
                "boards": [{ "id": "b1", "name": "Sprint", "project": "Northwind", "added": [format!("session:{a}")], "order": [format!("session:{a}")] }]
            }))
            .unwrap(),
        )
        .unwrap();
        let lanes = todos::LaneIndex::of(&[]);
        for h in &pending {
            let target = h.effective_target();
            let _ = engine.hand_over_engine_state(&lanes, &h.from, target, h.was_pinned, h.effective_only_here(), now);
            crate::boards::follow_in(&bpath, &h.from, target).unwrap();
        }
        assert_eq!(engine.seen.pinned, vec![c], "pin must land on final chain head C");
        assert_eq!(engine.todos.todos[0].primary.as_ref().map(|p| p.session.as_str()), Some(c));
        assert_eq!(engine.seen.archived.iter().find(|x| x.key == a).map(|x| x.only_here), Some(false), "A archived in harness");
        assert_eq!(engine.seen.archived.iter().find(|x| x.key == b).map(|x| x.only_here), Some(true), "B archived only_here");
        assert!(engine.seen.archived_at(c).is_none(), "C remains active unarchived head");
        let boards_after: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&bpath).unwrap()).unwrap();
        assert_eq!(boards_after["boards"][0]["added"], serde_json::json!([format!("session:{c}")]), "card must land on final chain head C, never stranded on B");
        let _ = std::fs::remove_dir_all(&bdir);

        // 2. Finding 4 (PR #512): Replaying exact leg `A -> B` (`from_skips = Some(false)`) after
        // `A` was later revisited (`A -> B -> A`) with bypass enabled (`Skips`) preserves the
        // recorded `from_skips = Some(false)` and does NOT retroactively mark the old hop `Safe`!
        let mut revisit_store = crate::origins::Store::default();
        let (_, rev_ab_id) = revisit_store.record_move_with_source_phase(
            None,
            a,
            b,
            now - 2_000,
            None,
            None,
            Some(false),
            false,
            crate::origins::MovePhase::transferring(false, false, crate::origins::ArchiveState::Pending, false),
        );
        let rev_ab_id = rev_ab_id.unwrap();
        revisit_store.record_move_with(b, a, now - 1_000, None, Some(false));
        let rev_ctx = revisit_store.leg_escalation_context(rev_ab_id).unwrap();
        assert_eq!(rev_ctx.from_skips, Some(false));
        assert!(rev_ctx.from_revisited && !rev_ctx.to_revisited && rev_ctx.allow_archived_copy);
        let a_now_bypass = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: false }),
            ..Session::new(Harness::Claude, "one", "chain-a")
        };
        let b_bypass = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: false }),
            ..Session::new(Harness::Codex, "two", "chain-b")
        };
        let revisit_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![a_now_bypass, b_bypass])], ..Board::default() };
        assert_eq!(
            escalates_permissions_with_source(&Config::default(), &revisit_board, &crate::archived::ArchivedIndex::default(), a, rev_ctx.from_skips, b),
            Escalation::Escalates,
            "replaying exact leg A -> B must use recorded from_skips=false even after A revisited with bypass"
        );

        // 3. Finding 9 (PR #512): Single per-key claim prevents `Handle::hand_over_leg` from
        // running a duplicate archive call when a publish recovery worker already owns the key.
        let t_claim = Instant::now();
        assert!(engine.handovers.try_start_op(a, 1, t_claim, false));
        assert!(!engine.handovers.try_start_op(a, 1, t_claim, true), "concurrent publish must see key already owned");

        // 4. Finding 6 (PR #512): Applying todo handover against a freshly reloaded disk store
        // preserves an intervening CLI edit made between initial failure and retry!
        let tdir = crate::store::test_dir("handover-todos-reload");
        let tpath = tdir.join("todos.json");
        let initial_todo = serde_json::json!({
            "todos": [{ "id": "t-1", "project": "Northwind", "title": "Original", "sessions": [a], "primary": { "session": a, "since": now - 5_000 } }]
        });
        std::fs::write(&tpath, serde_json::to_string(&initial_todo).unwrap()).unwrap();
        // Simulate an intervening CLI edit adding `t-cli` on disk before retry reloads.
        let cli_edited = serde_json::json!({
            "todos": [
                { "id": "t-1", "project": "Northwind", "title": "Original", "sessions": [a], "primary": { "session": a, "since": now - 5_000 } },
                { "id": "t-cli", "project": "Northwind", "title": "Added by CLI", "sessions": [] }
            ]
        });
        std::fs::write(&tpath, serde_json::to_string(&cli_edited).unwrap()).unwrap();
        let reloaded: TodoStore = crate::store::read(&tpath, "todos").unwrap().unwrap();
        engine.todos = reloaded;
        assert!(engine.apply_todo_handover(&lanes, a, c, now));
        crate::store::save(&tpath, &engine.todos).unwrap();
        let final_todos: TodoStore = crate::store::read(&tpath, "todos").unwrap().unwrap();
        assert!(final_todos.todos.iter().any(|t| t.id == "t-cli"), "intervening CLI edit must survive todo handover retry");
        assert_eq!(final_todos.todos.iter().find(|t| t.id == "t-1").unwrap().primary.as_ref().map(|p| p.session.as_str()), Some(c));
        let _ = std::fs::remove_dir_all(&tdir);
    }

    #[test]
    fn production_handover_owner_enforces_order_revisit_safety_backoff_and_single_archive_claim() {
        // Real production-path test exercising `on_begin_hand_over_with`,
        // `on_finish_archive_op_with`, `on_set_archived_with`, `drain_pending_handovers_with`,
        // `drain_archive_ops_with`, and simulated restarts against real temporary disk stores
        // (`origins.json`, `state.json`, `boards.json`, `todos.json`)!
        struct TestHandoverIo {
            origins_path: PathBuf,
            state_path: PathBuf,
            boards_path: PathBuf,
            todos_path: PathBuf,
            fail_begin_commit: bool,
            fail_complete: bool,
            fail_save_state: bool,
            spawned_ops: Vec<(String, crate::state::ArchiveIntent)>,
            closed_acp: Vec<String>,
        }

        impl TestHandoverIo {
            fn load_origins(&self) -> crate::origins::Store {
                crate::store::read::<crate::origins::Store>(&self.origins_path, "origins")
                    .ok()
                    .flatten()
                    .unwrap_or_default()
            }
            fn save_origins(&self, s: &crate::origins::Store) -> bool {
                crate::store::save(&self.origins_path, s).is_ok()
            }
            fn restart_engine(&self) -> Engine {
                let (tx, _rx) = channel();
                let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
                e.seen = SeenState::load_from(&self.state_path).unwrap();
                e
            }
        }

        impl HandoverIo for TestHandoverIo {
            fn origins_current(&self) -> Arc<crate::origins::Store> {
                Arc::new(self.load_origins())
            }
            fn begin_commit(
                &mut self,
                existing_leg_id: Option<u64>,
                from: &str,
                copy: &str,
                seen_through: Option<i64>,
                escalates: Option<bool>,
                from_skips: Option<bool>,
                safe_by_destination: bool,
                was_pinned: bool,
                only_here: bool,
                archive: crate::origins::ArchiveState,
            ) -> Option<u64> {
                if self.fail_begin_commit {
                    return None;
                }
                let mut s = self.load_origins();
                let (_, leg_id) = s.record_move_with_source_phase(
                    existing_leg_id,
                    from,
                    copy,
                    now_ms(),
                    seen_through,
                    escalates,
                    from_skips,
                    safe_by_destination,
                    crate::origins::MovePhase::transferring(was_pinned, only_here, archive, false),
                );
                self.save_origins(&s).then_some(leg_id).flatten()
            }
            fn mark_archived(&mut self, leg_id: u64, state: crate::origins::ArchiveState) -> bool {
                let mut s = self.load_origins();
                let _ = s.mark_handover_archived_leg(leg_id, state);
                self.save_origins(&s)
            }
            fn supersede_pending_archives(&mut self, keys: &[String]) -> bool {
                let mut s = self.load_origins();
                let _ = s.supersede_pending_archives_for(keys);
                self.save_origins(&s)
            }
            fn complete_handover(&mut self, leg_id: u64) -> bool {
                if self.fail_complete {
                    return false;
                }
                let mut s = self.load_origins();
                let _ = s.complete_handover_leg(leg_id);
                self.save_origins(&s)
            }
            fn hand_over_todos(&mut self, engine: &mut Engine, lanes: &todos::LaneIndex, from: &str, target: &str, now: i64) -> bool {
                let Ok(reloaded) = crate::store::read::<TodoStore>(&self.todos_path, "todos") else { return false };
                engine.todos = reloaded.unwrap_or_default();
                let changed = engine.apply_todo_handover(lanes, from, target, now);
                if changed {
                    crate::store::save(&self.todos_path, &engine.todos).is_ok()
                } else {
                    true
                }
            }
            fn save_state(&mut self, engine: &mut Engine) -> bool {
                if self.fail_save_state {
                    return false;
                }
                engine.seen.save_to(&self.state_path).is_ok()
            }
            fn close_acp_when_idle(&mut self, from: &str) {
                self.closed_acp.push(from.to_string());
            }
            fn follow_terminals(&mut self, _from: &str, _target: &str) {}
            fn follow_bot_grants(&mut self, _from: &str, _target: &str) {}
            fn follow_side(&mut self, _from: &str, _target: &str) -> bool {
                true
            }
            fn follow_boards(&mut self, from: &str, target: &str) -> bool {
                crate::boards::follow_in(&self.boards_path, from, target).is_ok()
            }
            fn reconcile_outbox(&mut self) {}
            fn follow_schedules(&mut self, _board: &Board, _from: &str, _target: &str) -> bool {
                true
            }
            fn refresh_archive_caches(&mut self, _engine: &mut Engine, _from: &str) {}
            fn can_spawn_archive(&self) -> bool {
                true
            }
            fn spawn_archive_op_worker(&mut self, _tx: Sender<Msg>, key: String, intent: crate::state::ArchiveIntent) {
                self.spawned_ops.push((key, intent));
            }
        }

        let dir = crate::store::test_dir("prod-handover-owner");
        let origins_path = dir.join("origins.json");
        let state_path = dir.join("state.json");
        let boards_path = dir.join("boards.json");
        let todos_path = dir.join("todos.json");
        let a = "claude:one:prod-a";
        let b = "codex:two:prod-b";
        let c = "claude:three:prod-c";
        let now = 1_800_000_000_000;

        // Seed todos.json and a CORRUPT boards.json so leg 1 (`A -> B`) fails its boards write!
        std::fs::write(
            &todos_path,
            serde_json::to_string(&serde_json::json!({
                "todos": [{ "id": "t-1", "project": "Northwind", "title": "Chain", "sessions": [a], "primary": { "session": a, "since": now } }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(&boards_path, "{corrupt boards").unwrap();

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.seen.set_pinned(vec![a.into()]);
        let mut io = TestHandoverIo {
            origins_path: origins_path.clone(),
            state_path: state_path.clone(),
            boards_path: boards_path.clone(),
            todos_path: todos_path.clone(),
            fail_begin_commit: false,
            fail_complete: false,
            fail_save_state: false,
            spawned_ops: Vec::new(),
            closed_acp: Vec::new(),
        };
        let t0 = Instant::now();

        // 1. Finding 6 (PR #513): Synchronous `on_begin_hand_over_with(A, B, None)` persists
        //    durable `ab_leg` and `archive_ops[A]` FIRST and claims execution so a concurrent
        //    publish cannot spawn a competing background archive worker!
        let (start_ab, should_pub) = engine.on_begin_hand_over_with(&mut io, a, b, None, false, t0);
        assert!(should_pub);
        let (ab_leg, ab_intent) = match start_ab {
            HandOverStart::RunOp { key, intent } => {
                assert_eq!(key, a);
                let lid = intent.leg_id.expect("handover op must carry leg_id");
                assert!(lid > 0 && intent.archived);
                (lid, intent)
            }
            other => panic!("expected RunOp claim for persisted leg, got {other:?}"),
        };
        assert!(io.spawned_ops.is_empty(), "drain inside BeginHandOver must NOT spawn a competing archive worker");
        // Concurrent publish recovery while sync archive runs must NOT spawn a second worker!
        let board = Board::default();
        let lanes = todos::LaneIndex::of(&[]);
        let pending = io.load_origins().pending_handovers();
        engine.drain_pending_handovers_with(&mut io, &board, &lanes, &pending, t0 + HANDOVER_RETRY_BACKOFF);
        engine.drain_archive_ops_with(&mut io, t0 + HANDOVER_RETRY_BACKOFF);
        assert!(io.spawned_ops.is_empty(), "concurrent publish must respect sync archive claim");

        // 2. Finding 4 (PR #513) & Finding 5 (PR #526): While `A -> B` is still archiving
        //    (`boards.json` still corrupt!), `B -> C` begins on the same chain (`head = C`).
        //    Then a DELAYED `on_begin_hand_over_with(A, B, Some(ab_leg))` for the interior
        //    unfinished leg MUST NOT supersede or drop `B`'s `archive_ops[B]`!
        let (start_bc, _) = engine.on_begin_hand_over_with(&mut io, b, c, None, false, t0 + Duration::from_millis(50));
        let (bc_leg, bc_intent) = match start_bc {
            HandOverStart::RunOp { key, intent } => {
                assert_eq!(key, b);
                let lid = intent.leg_id.unwrap();
                assert_ne!(lid, ab_leg);
                (lid, intent)
            }
            other => panic!("expected RunOp claim for B -> C, got {other:?}"),
        };
        // Delayed BeginHandOver for interior unfinished `A -> B` while `B -> C` owns `archive_ops[B]`:
        let _ = engine.on_begin_hand_over_with(&mut io, a, b, Some(ab_leg), false, t0 + Duration::from_millis(55));
        assert!(
            engine.on_verify_archive_op(b, bc_intent.op_id),
            "delayed BeginHandOver for interior unfinished A -> B MUST NOT invalidate B -> C's archive op (Finding 5)"
        );
        // Delayed sync archive finishes for `A -> B` AFTER `B -> C` already landed!
        assert!(engine.on_finish_archive_op_with(&mut io, a, ab_intent.op_id, ArchiveOpOutcome::Settled(crate::origins::ArchiveState::ArchivedInHarness), t0 + Duration::from_millis(60)));
        assert!(engine.on_finish_archive_op_with(&mut io, b, bc_intent.op_id, ArchiveOpOutcome::Settled(crate::origins::ArchiveState::OnlyHere), t0 + Duration::from_millis(70)));
        assert!(engine.seen.archive_ops.is_empty(), "settled archive ops must be reclaimed from state.json (Finding 13)");
        assert_eq!(io.load_origins().chains.len(), 1, "delayed A -> B archive reply must NOT create duplicate chain");
        assert_eq!(io.load_origins().chains[0].legs.last().unwrap().key, c, "C must remain chain head");
        assert_eq!(io.load_origins().pending_handovers().len(), 2, "corrupt boards.json keeps both legs pending in order");

        // 3. Repair `boards.json` (with `A`'s card), inject `complete_handover` failure -> blocks
        //    until it succeeds, then commits both legs in order!
        std::fs::write(
            &boards_path,
            serde_json::to_string(&serde_json::json!({
                "boards": [{ "id": "b1", "name": "Sprint", "project": "Northwind", "added": [format!("session:{a}")], "order": [format!("session:{a}")] }]
            }))
            .unwrap(),
        )
        .unwrap();
        io.fail_complete = true;
        let t1 = t0 + HANDOVER_RETRY_BACKOFF + Duration::from_secs(1);
        let pending = io.load_origins().pending_handovers();
        engine.drain_pending_handovers_with(&mut io, &board, &lanes, &pending, t1);
        assert_eq!(io.load_origins().pending_handovers().len(), 2, "failed complete_handover must keep leg Transferring");
        assert!(!engine.handovers.should_retry(ab_leg, t1 + Duration::from_secs(1)), "failed complete_handover must retain backoff");

        io.fail_complete = false;
        let t2 = t1 + HANDOVER_RETRY_BACKOFF;
        let pending = io.load_origins().pending_handovers();
        engine.drain_pending_handovers_with(&mut io, &board, &lanes, &pending, t2);
        assert!(io.load_origins().pending_handovers().is_empty(), "both legs should commit once stores & complete_handover succeed");
        assert_eq!(engine.seen.pinned, vec![c], "pin landed on chain head C");
        assert_eq!(engine.seen.archived.iter().find(|x| x.key == a).map(|x| x.only_here), Some(false), "A archived in harness");
        assert_eq!(engine.seen.archived.iter().find(|x| x.key == b).map(|x| x.only_here), Some(true), "B archived only_here");
        let boards_final: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&boards_path).unwrap()).unwrap();
        assert_eq!(boards_final["boards"][0]["added"], serde_json::json!([format!("session:{c}")]), "card landed directly on C");
        let todos_final: TodoStore = crate::store::read(&todos_path, "todos").unwrap().unwrap();
        assert_eq!(todos_final.todos[0].primary.as_ref().map(|p| p.session.as_str()), Some(c), "todo landed on C");

        // 4. Late synchronous `on_begin_hand_over_with(B, C, Some(bc_leg))` after `B -> C` committed
        //    returns `HandOverStart::Done` without re-archiving or rewriting `only_here`!
        let (late_bc, pub_late) = engine.on_begin_hand_over_with(&mut io, b, c, Some(bc_leg), false, t2 + Duration::from_secs(1));
        assert!(matches!(late_bc, HandOverStart::Done(_)));
        assert!(!pub_late);
        assert_eq!(engine.seen.archived.iter().find(|x| x.key == b).map(|x| x.only_here), Some(true), "AlreadyCommitted must preserve only_here");

        // 5. Finding 5 (PR #513) & Finding 11 (PR #526): Dropping reply receiver OR worker panic
        //    (`on_release_archive_op`) releases the claim and arms backoff; backlog drain is bounded
        //    by `MAX_IN_FLIGHT_ARCHIVE_OPS`.
        let (drop_tx, drop_rx) = channel::<HandOverStart>();
        drop(drop_rx);
        let dummy_intent = crate::state::ArchiveIntent { op_id: 999, archived: true, leg_id: Some(999), native_archived: false };
        assert!(engine.handovers.try_start_op(a, 999, t2, false));
        if drop_tx.send(HandOverStart::RunOp { key: a.into(), intent: dummy_intent }).is_err() {
            engine.handovers.finish_op(a, 999, false, t2);
        }
        assert!(engine.handovers.try_start_op(a, 999, t2 + HANDOVER_RETRY_BACKOFF, true), "abandoned reply must release op claim after backoff");
        engine.on_release_archive_op(a, 999);
        assert_eq!(engine.handovers.in_flight_count(), 0, "panic/spawn-failure callback must release in-flight claim");
        assert!(!engine.handovers.try_start_op(a, 999, Instant::now(), true), "panic/spawn-failure callback must arm retry backoff");

        // Bounded concurrency for backlog of durable `archive_ops`:
        let mut backlog_engine = io.restart_engine();
        backlog_engine.seen.archive_ops.clear();
        for i in 0..(MAX_IN_FLIGHT_ARCHIVE_OPS + 2) {
            let _ = backlog_engine.seen.queue_archive_op(&format!("codex:two:backlog-{i}"), false, None);
        }
        io.spawned_ops.clear();
        backlog_engine.drain_archive_ops_with(&mut io, t2);
        assert_eq!(io.spawned_ops.len(), MAX_IN_FLIGHT_ARCHIVE_OPS, "background recovery drain must cap concurrency");
        assert_eq!(backlog_engine.handovers.in_flight_count(), MAX_IN_FLIGHT_ARCHIVE_OPS);
        io.spawned_ops.clear();

        // 6a. Finding 1 (PR #516): Delayed `BeginHandOver(A, B, Some(orig_ab))` after `A -> B -> A`
        //     committed leaves chain and active `A` intact.
        let mut phantom_store = crate::origins::Store::default();
        let (_, orig_ab) = phantom_store.record_move_phase(a, b, now, None, crate::origins::MovePhase::Committed);
        let orig_ab = orig_ab.unwrap();
        phantom_store.record_move_with(b, a, now + 100, None, Some(false));
        io.save_origins(&phantom_store);
        engine.seen.set_archived(a, false, now + 200, false);
        engine.seen.set_pinned(vec![a.into()]);
        let (delayed_ab, delayed_pub) = engine.on_begin_hand_over_with(&mut io, a, b, Some(orig_ab), false, t2 + Duration::from_secs(1));
        assert!(matches!(delayed_ab, HandOverStart::Done(_)));
        assert!(!delayed_pub);
        let after_delayed = io.load_origins();
        assert_eq!(after_delayed.chains.len(), 1);
        assert_eq!(after_delayed.chains[0].legs.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), vec![a, b, a]);
        assert!(engine.seen.archived_at(a).is_none());
        assert_eq!(engine.seen.pinned, vec![a]);

        // 6b. Unified durable `ArchiveIntent` + `ArchiveKeyLocks` tests covering PR #526 Findings
        //     2, 3, 4, 7, 13 through REAL `state.json` persistence and simulated restarts!
        let locks = Arc::new(ArchiveKeyLocks::default());

        // - Finding 2 (PR #526): Explicit unarchive between retry attempts AND followed by a
        //   simulated server restart: `A -> B` starts, initial archive fails (`Retry`), user
        //   explicitly unarchives `A` (`on_set_archived_with(&[A], false)`), then server restarts
        //   and reloads `state.json` + `origins.json` -> MUST NOT re-archive `A`!
        let _ = std::fs::remove_file(&origins_path);
        let _ = std::fs::remove_file(&state_path);
        let mut e_exp = io.restart_engine();
        let (start_exp, _) = e_exp.on_begin_hand_over_with(&mut io, a, b, None, false, t2);
        let exp_intent = match start_exp {
            HandOverStart::RunOp { intent, .. } => intent,
            other => panic!("expected RunOp, got {other:?}"),
        };
        // Initial archive attempt fails -> stays in retry backoff.
        assert!(!e_exp.on_finish_archive_op_with(&mut io, a, exp_intent.op_id, ArchiveOpOutcome::Retry, t2 + Duration::from_millis(10)));
        assert!(e_exp.seen.archive_ops.contains_key(a));
        // User explicitly unarchives A while A -> B is in retry backoff!
        assert!(e_exp.on_set_archived_with(&mut io, &[a.to_string()], false, &HashSet::new()));
        assert!(!e_exp.seen.archive_ops.contains_key(a), "explicit unarchive must clear durable archive op");
        assert!(e_exp.seen.archived_at(a).is_none());
        // Simulate a server RESTART from disk `state.json` + `origins.json`!
        let mut e_after_restart = io.restart_engine();
        assert!(e_after_restart.seen.archive_ops.is_empty(), "cleared archive op must persist across restart");
        io.spawned_ops.clear();
        let pending_after_restart = io.load_origins().pending_handovers();
        e_after_restart.drain_pending_handovers_with(&mut io, &board, &lanes, &pending_after_restart, t2 + HANDOVER_RETRY_BACKOFF + Duration::from_secs(1));
        e_after_restart.drain_archive_ops_with(&mut io, t2 + HANDOVER_RETRY_BACKOFF + Duration::from_secs(1));
        assert!(io.spawned_ops.is_empty(), "restart after explicit unarchive must NEVER spawn a new archive worker for A");
        assert!(e_after_restart.seen.archived_at(a).is_none(), "restart after explicit unarchive must keep A unarchived");
        assert!(io.load_origins().pending_handovers().is_empty(), "superseded A -> B leg finishes cleanly on restart");

        // - Finding 3 (PR #526): Post-check read error after native `run_archive(A, true)` ->
        //   persists `native_archived = true` in real `state.json` -> restart -> `origins.json`
        //   repaired WITH `B -> A` move-back -> retry worker sees `native_archived == true` and
        //   `leg_retires_source == false`, runs compensating `run_archive(A, false)` -> final
        //   harness state and `SeenState` BOTH have `A` unarchived!
        let _ = std::fs::remove_file(&origins_path);
        let _ = std::fs::remove_file(&state_path);
        let mut e_post = io.restart_engine();
        let (start_post, _) = e_post.on_begin_hand_over_with(&mut io, a, b, None, false, t2);
        let post_intent = match start_post {
            HandOverStart::RunOp { intent, .. } => intent,
            other => panic!("expected RunOp, got {other:?}"),
        };
        let harness_post = std::sync::atomic::AtomicBool::new(false);
        let post_check_n = std::sync::atomic::AtomicUsize::new(0);
        let out_post_err = locks.run_archive_op(
            a,
            &post_intent,
            &|k, id| e_post.on_verify_archive_op(k, id),
            &|_| {
                if post_check_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    Ok(true)
                } else {
                    Err(anyhow::anyhow!("origins.json unreadable after native archive"))
                }
            },
            &|_, archived| {
                harness_post.store(archived, std::sync::atomic::Ordering::SeqCst);
                Ok(None)
            },
            |_| {},
        );
        assert_eq!(out_post_err, ArchiveOpOutcome::NativeArchivedUnverified);
        assert!(harness_post.load(std::sync::atomic::Ordering::SeqCst), "harness IS archived after run_archive(true)");
        assert!(!e_post.on_finish_archive_op_with(&mut io, a, post_intent.op_id, out_post_err, t2 + Duration::from_millis(10)));
        // Simulate server RESTART, repair origins.json WITH `B -> A` move-back!
        let mut e_post_restarted = io.restart_engine();
        let reloaded_intent = e_post_restarted.seen.archive_ops.get(a).cloned().expect("native_archived intent must survive restart in state.json");
        assert!(reloaded_intent.native_archived && reloaded_intent.op_id == post_intent.op_id);
        let mut repaired = io.load_origins();
        repaired.record_move_with(b, a, now + 50, None, Some(false));
        io.save_origins(&repaired);
        // Drain on restart spawns recovery worker with persisted `native_archived == true`!
        io.spawned_ops.clear();
        e_post_restarted.drain_archive_ops_with(&mut io, t2 + HANDOVER_RETRY_BACKOFF);
        assert_eq!(io.spawned_ops.len(), 1);
        let (rk, r_intent) = io.spawned_ops.pop().unwrap();
        assert_eq!(rk, a);
        assert!(r_intent.native_archived);
        let called_archive_true_again = std::sync::atomic::AtomicBool::new(false);
        let out_recovered = locks.run_archive_op(
            &rk,
            &r_intent,
            &|k, id| e_post_restarted.on_verify_archive_op(k, id),
            &|id| Ok(io.load_origins().leg_retires_source(id)),
            &|_, archived| {
                if archived {
                    called_archive_true_again.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                harness_post.store(archived, std::sync::atomic::Ordering::SeqCst);
                Ok(None)
            },
            |_| {},
        );
        assert_eq!(out_recovered, ArchiveOpOutcome::Superseded);
        assert!(!called_archive_true_again.load(std::sync::atomic::Ordering::SeqCst), "recovery with native_archived=true must NOT archive again");
        assert!(!harness_post.load(std::sync::atomic::Ordering::SeqCst), "recovery after move-back MUST unarchive A in harness");
        assert!(e_post_restarted.on_finish_archive_op_with(&mut io, &rk, r_intent.op_id, out_recovered, t2 + HANDOVER_RETRY_BACKOFF + Duration::from_secs(1)));
        assert!(e_post_restarted.seen.archive_ops.is_empty());
        assert!(e_post_restarted.seen.archived_at(a).is_none(), "SeenState must keep reactivated A unarchived");
        assert_eq!(locks.active_lock_count(), 0);

        // - Finding 4 (PR #526): Recovery unarchive request preserves its ORIGINAL `op_id`!
        //   If publish spawns a recovery unarchive worker carrying `orig_op_id`, and an explicit
        //   Archive (`on_set_archived_with(&[A], true)`) completes BEFORE the worker acquires
        //   `with_key_lock(A)`, `verify_op(A, orig_op_id)` returns `false` -> worker returns
        //   `Stale` WITHOUT touching the harness, leaving A archived in BOTH harness & SeenState!
        let _ = std::fs::remove_file(&state_path);
        let mut e_gen = io.restart_engine();
        let (unarch_intent, _) = e_gen.seen.queue_archive_op(a, false, None);
        assert!(io.save_state(&mut e_gen));
        io.spawned_ops.clear();
        e_gen.drain_archive_ops_with(&mut io, t2);
        let (gk, g_intent) = io.spawned_ops.pop().unwrap();
        assert_eq!(g_intent.op_id, unarch_intent.op_id, "drain must pass persisted original op_id");
        // Explicit Archive completes before the queued recovery worker runs:
        let harness_gen = std::sync::atomic::AtomicBool::new(true);
        assert!(e_gen.on_set_archived_with(&mut io, &[a.to_string()], true, &HashSet::new()));
        let stale_touched_harness = std::sync::atomic::AtomicBool::new(false);
        let stale_out = locks.run_archive_op(
            &gk,
            &g_intent,
            &|k, id| e_gen.on_verify_archive_op(k, id),
            &|_| Ok(false),
            &|_, archived| {
                stale_touched_harness.store(true, std::sync::atomic::Ordering::SeqCst);
                harness_gen.store(archived, std::sync::atomic::Ordering::SeqCst);
                Ok(None)
            },
            |_| {},
        );
        assert_eq!(stale_out, ArchiveOpOutcome::Stale, "explicit Archive must invalidate queued recovery unarchive");
        assert!(!stale_touched_harness.load(std::sync::atomic::Ordering::SeqCst), "stale recovery worker must never unarchive an explicitly archived session");
        assert!(harness_gen.load(std::sync::atomic::Ordering::SeqCst));
        assert!(e_gen.seen.archived_at(a).is_some(), "SeenState must keep explicit Archive");
        assert!(e_gen.seen.archive_ops.is_empty());

        // - Finding 7 (PR #526): Start with a REAL `on_begin_hand_over_with(A, B)` that creates
        //   `seen.archived[A]` (`only_here = true`) -> `B -> A` + failed compensating unarchive
        //   (`NeedsUnarchive`) -> recovery pass confirms `Unarchived` -> BOTH `archive_ops` AND
        //   the local `seen.archived[A]` `only_here` marker are cleared (persisted to `state.json`)!
        let _ = std::fs::remove_file(&origins_path);
        let _ = std::fs::remove_file(&state_path);
        let mut e_comp = io.restart_engine();
        let (start_comp, _) = e_comp.on_begin_hand_over_with(&mut io, a, b, None, false, t2);
        let comp_intent = match start_comp {
            HandOverStart::RunOp { intent, .. } => intent,
            other => panic!("expected RunOp, got {other:?}"),
        };
        assert_eq!(e_comp.seen.archived.iter().find(|x| x.key == a).map(|x| x.only_here), Some(true), "real BeginHandOver must create local only_here marker");
        // Compensating unarchive fails (both Err and Ok(Some("busy")) map to NeedsUnarchive):
        for declined in [false, true] {
            let check_n = std::sync::atomic::AtomicUsize::new(0);
            let res = locks.run_archive_op(
                a,
                &comp_intent,
                &|_, _| true,
                &|_| Ok(check_n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0),
                &|_, archived| {
                    if archived {
                        Ok(None)
                    } else if declined {
                        Ok(Some("busy".into()))
                    } else {
                        Err(anyhow::anyhow!("codex down"))
                    }
                },
                |_| {},
            );
            assert_eq!(res, ArchiveOpOutcome::NeedsUnarchive);
        }
        // `B -> A` commits externally in origins.json, then NeedsUnarchive settles leg A -> B:
        let mut comp_origins = io.load_origins();
        comp_origins.record_move_with(b, a, now + 50, None, Some(false));
        io.save_origins(&comp_origins);
        assert!(e_comp.on_finish_archive_op_with(&mut io, a, comp_intent.op_id, ArchiveOpOutcome::NeedsUnarchive, t2 + Duration::from_secs(1)));
        // Reload from disk to prove durability of the unarchive intent across restart!
        let mut e_comp_restarted = io.restart_engine();
        let rec_op = e_comp_restarted.seen.archive_ops.get(a).cloned().expect("NeedsUnarchive must persist durable archived=false op in state.json");
        assert!(!rec_op.archived);
        // First recovery attempt fails -> stays queued and respects backoff.
        io.spawned_ops.clear();
        let tu0 = t2 + Duration::from_secs(2);
        e_comp_restarted.drain_archive_ops_with(&mut io, tu0);
        assert_eq!(io.spawned_ops.len(), 1);
        let (uk, u_int) = io.spawned_ops.pop().unwrap();
        assert!(!e_comp_restarted.on_finish_archive_op_with(&mut io, &uk, u_int.op_id, ArchiveOpOutcome::Retry, tu0 + Duration::from_millis(10)));
        e_comp_restarted.drain_archive_ops_with(&mut io, tu0 + Duration::from_secs(1));
        assert!(io.spawned_ops.is_empty(), "failed recovery unarchive must respect backoff");
        // Second recovery attempt succeeds -> clears BOTH `archive_ops[A]` AND local `seen.archived[A]`!
        let tu1 = tu0 + HANDOVER_RETRY_BACKOFF + Duration::from_secs(1);
        e_comp_restarted.drain_archive_ops_with(&mut io, tu1);
        assert_eq!(io.spawned_ops.len(), 1);
        let (uk2, u_int2) = io.spawned_ops.pop().unwrap();
        assert!(e_comp_restarted.on_finish_archive_op_with(&mut io, &uk2, u_int2.op_id, ArchiveOpOutcome::Unarchived, tu1 + Duration::from_millis(10)));
        let e_comp_final = io.restart_engine();
        assert!(e_comp_final.seen.archive_ops.is_empty(), "confirmed unarchive must clear durable archive_ops");
        assert!(e_comp_final.seen.archived_at(a).is_none(), "confirmed unarchive must clear local only_here retirement marker in state.json (Finding 7)");
        locks.with_keys_locked(&[a.to_string(), b.to_string()], || {});
        assert_eq!(locks.active_lock_count(), 0, "all lock entries must reclaim (Finding 13)");

        // 6c. Finding 3 (PR #516) & Finding 6 (PR #526): `origins.json` write failure
        //     (`fail_begin_commit = true`) on a retiring `ArchiveState::Pending` leg MUST NOT
        //     move pins/todos/boards, archive `from`, close ACP, queue `archive_ops`, OR spawn
        //     any native archive worker!
        let mut rt_store = crate::origins::Store::default();
        let (_, rt_ab) = rt_store.record_move_with_source_phase(
            None,
            a,
            b,
            now,
            None,
            None,
            None,
            false,
            crate::origins::MovePhase::transferring(true, true, crate::origins::ArchiveState::Pending, true),
        );
        let rt_ab = rt_ab.unwrap();
        io.save_origins(&rt_store);
        let _ = std::fs::remove_file(&state_path);
        let mut e_fail = io.restart_engine();
        e_fail.seen.set_pinned(vec![a.into()]);
        io.closed_acp.clear();
        io.spawned_ops.clear();
        io.fail_begin_commit = true;
        let retiring_pending = io.load_origins().pending_handovers();
        assert!(retiring_pending[0].retire_source && retiring_pending[0].needs_archive());
        e_fail.drain_pending_handovers_with(&mut io, &board, &lanes, &retiring_pending, t2 + Duration::from_secs(2));
        io.fail_begin_commit = false;
        assert!(io.spawned_ops.is_empty(), "failed begin_commit on retiring Pending leg MUST NOT dispatch native archive worker (Finding 6)");
        assert!(e_fail.seen.archive_ops.is_empty(), "failed begin_commit must NOT queue archive_ops");
        assert_eq!(e_fail.seen.pinned, vec![a], "failed begin_commit must NOT move pin");
        assert!(e_fail.seen.archived_at(a).is_none(), "failed begin_commit must NOT archive source");
        assert!(io.closed_acp.is_empty(), "failed begin_commit must NOT close ACP");

        // Now add `B -> A` onto `rt_store` for the round-trip permission tests below.
        rt_store.record_move_with(b, a, now + 100, None, Some(false));
        let ba_leg_id = rt_store.chains[0].legs[2].id;
        io.save_origins(&rt_store);
        engine.seen.set_archived(a, false, now + 200, false);
        engine.seen.set_pinned(vec![a.into()]);
        io.closed_acp.clear();
        io.fail_begin_commit = true;
        let (fail_res, fail_pub) = engine.on_begin_hand_over_with(&mut io, a, b, Some(rt_ab), false, t2 + Duration::from_secs(2));
        assert!(matches!(fail_res, HandOverStart::Done(_)));
        assert!(!fail_pub);
        assert_eq!(engine.seen.pinned, vec![a]);
        assert!(engine.seen.archived_at(a).is_none());
        assert!(!io.closed_acp.iter().any(|k| k == a));
        io.fail_begin_commit = false;

        // 6d. Finding 4 (PR #516) & Finding 5 (PR #520): On `A -> B (leg_1, archived) -> A -> B (leg_2, pending archive)`,
        //     a transient `begin_commit` failure while replaying `leg_1` MUST NOT drop `leg_1`,
        //     commit `leg_2` by endpoints, OR apply ANY ownership/archive/ACP side effects!
        let mut abab = crate::origins::Store::default();
        let (_, ab1) = abab.record_move_phase(a, b, now, None, crate::origins::MovePhase::transferring(false, false, crate::origins::ArchiveState::ArchivedInHarness, false));
        let ab1 = ab1.unwrap();
        abab.record_move_with(b, a, now + 100, None, Some(false));
        let (_, ab2) = abab.record_move_phase(a, b, now + 200, None, crate::origins::MovePhase::transferring(false, false, crate::origins::ArchiveState::Pending, false));
        let ab2 = ab2.unwrap();
        io.save_origins(&abab);
        engine.seen.set_pinned(vec![a.into()]);
        engine.seen.set_archived(a, false, now + 210, false);
        std::fs::write(
            &boards_path,
            serde_json::to_string(&serde_json::json!({
                "boards": [{ "id": "b1", "name": "Sprint", "project": "Northwind", "added": [format!("session:{a}")], "order": [format!("session:{a}")] }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            &todos_path,
            serde_json::to_string(&serde_json::json!({
                "todos": [{ "id": "t-abab", "project": "Northwind", "title": "Stay on A", "sessions": [a], "primary": { "session": a, "since": now } }]
            }))
            .unwrap(),
        )
        .unwrap();
        io.closed_acp.clear();
        io.spawned_ops.clear();
        io.fail_begin_commit = true;
        let abab_pending = io.load_origins().pending_handovers();
        assert_eq!(abab_pending.len(), 2);
        engine.drain_pending_handovers_with(&mut io, &board, &lanes, &abab_pending, t2 + Duration::from_secs(20));
        io.fail_begin_commit = false;
        let abab_after = io.load_origins().pending_handovers();
        assert_eq!(abab_after.len(), 2, "failed begin_commit on leg 1 must NEVER commit leg 2 by endpoints");
        assert_eq!(abab_after[0].leg_id, ab1);
        assert_eq!(abab_after[1].leg_id, ab2);
        assert!(io.spawned_ops.is_empty());
        assert_eq!(engine.seen.pinned, vec![a]);
        assert!(engine.seen.archived_at(a).is_none());
        assert!(io.closed_acp.is_empty());
        let boards_untouched: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&boards_path).unwrap()).unwrap();
        assert_eq!(boards_untouched["boards"][0]["added"], serde_json::json!([format!("session:{a}")]));
        let todos_untouched: TodoStore = crate::store::read(&todos_path, "todos").unwrap().unwrap();
        assert_eq!(todos_untouched.todos[0].primary.as_ref().map(|p| p.session.as_str()), Some(a));

        // 6e. Finding 1 (PR #513), Finding 6 (PR #516), Finding 8 (PR #520), & Finding 1 (PR #526):
        //     Round trip `A -> B -> A`:
        //     - For `A -> B` (`rt_ab`), departed interior `B` (never visited before/after) in
        //       `ArchivedIndex` with `ModeKind::Asks` resolves `Safe` with `safe_by_destination = true`.
        //     - For `B -> A` (`ba_leg_id` OR fresh `None`), before returning `A` (which now skips!)
        //       is published on `board.lanes`, stale archived first-visit `A` (`ModeKind::Asks`) in
        //       `ArchivedIndex` MUST NOT be consulted -> returns `Escalation::Unknown` (NEVER `Safe`)!
        io.save_origins(&rt_store);
        let a_asks_old = Session {
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Asks".into(), detail: String::new(), id: "asks".into(), expected: false }),
            ..Session::new(Harness::Claude, "one", "prod-a")
        };
        let a_bypass = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: false }),
            ..Session::new(Harness::Claude, "one", "prod-a")
        };
        let b_asks = Session {
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Asks".into(), detail: String::new(), id: "asks".into(), expected: false }),
            ..Session::new(Harness::Codex, "two", "prod-b")
        };
        let board_only_b_asks = Board { lanes: vec![crate::fixtures::lane("/r", vec![b_asks.clone()])], ..Board::default() };
        let archived_with_old_a_asks = crate::archived::ArchivedIndex::from_board(&Board {
            lanes: vec![crate::fixtures::lane("/r", vec![Session { archived: true, ..a_asks_old }])],
            ..Board::default()
        });
        let (_, ba_esc_existing, ba_by_dst) = engine.leg_permission_verdict(&io, &board_only_b_asks, &archived_with_old_a_asks, Some(ba_leg_id), b, a);
        assert_eq!(ba_esc_existing, Escalation::Unknown, "B -> A MUST NOT reuse stale archived first-visit A before returning A is published (Finding 1)");
        assert!(!ba_by_dst);
        let (_, ba_esc_fresh, _) = engine.leg_permission_verdict(&io, &board_only_b_asks, &archived_with_old_a_asks, None, b, a);
        assert_eq!(ba_esc_fresh, Escalation::Unknown, "fresh B -> A MUST NOT reuse stale archived A");

        let rt_asks_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![a_bypass.clone(), b_asks.clone()])], ..Board::default() };
        let (asks_from_skips, asks_esc, asks_by_dst) = engine.leg_permission_verdict(&io, &rt_asks_board, &crate::archived::ArchivedIndex::default(), Some(rt_ab), a, b);
        assert_eq!(asks_from_skips, None);
        assert_eq!(asks_esc, Escalation::Safe);
        assert!(asks_by_dst);
        let rt_board_only_a = Board { lanes: vec![crate::fixtures::lane("/r", vec![a_bypass.clone()])], ..Board::default() };
        let archived_with_b_asks = crate::archived::ArchivedIndex::from_board(&Board {
            lanes: vec![crate::fixtures::lane("/r", vec![Session { archived: true, ..b_asks }])],
            ..Board::default()
        });
        let (arch_from_skips, arch_esc, arch_by_dst) = engine.leg_permission_verdict(&io, &rt_board_only_a, &archived_with_b_asks, Some(rt_ab), a, b);
        assert_eq!(arch_from_skips, None);
        assert_eq!(arch_esc, Escalation::Safe, "archived non-bypass interior B in ArchivedIndex still resolves A -> B Safe");
        assert!(arch_by_dst);
        let mut dst_safe_store = rt_store.clone();
        dst_safe_store.record_move_with_source_phase(Some(rt_ab), a, b, now + 150, None, Some(false), None, true, crate::origins::MovePhase::transferring(true, true, crate::origins::ArchiveState::Pending, false));
        assert_eq!(dst_safe_store.chains[0].legs.iter().find(|l| l.id == rt_ab).unwrap().escalates, Some(false));
        let mut src_safe_store = rt_store.clone();
        src_safe_store.record_move_with_source_phase(Some(rt_ab), a, b, now + 150, None, Some(false), None, false, crate::origins::MovePhase::transferring(true, true, crate::origins::ArchiveState::Pending, false));
        assert_eq!(src_safe_store.chains[0].legs.iter().find(|l| l.id == rt_ab).unwrap().escalates, None);

        let b_bypass = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: false }),
            ..Session::new(Harness::Codex, "two", "prod-b")
        };
        let rt_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![a_bypass, b_bypass])], ..Board::default() };
        engine.published.write().unwrap().board = Arc::new(rt_board.clone());
        let (rt_from_skips, rt_esc, rt_by_dst) = engine.leg_permission_verdict(&io, &rt_board, &crate::archived::ArchivedIndex::default(), Some(rt_ab), a, b);
        assert_eq!(rt_from_skips, None);
        assert_eq!(rt_esc, Escalation::Escalates);
        assert!(!rt_by_dst);

        engine.seen.set_archived(a, false, now + 200, false);
        engine.seen.set_pinned(vec![a.into()]);
        io.closed_acp.clear();
        io.spawned_ops.clear();
        let rt_pending = io.load_origins().pending_handovers();
        assert_eq!(rt_pending.len(), 1);
        assert!(!rt_pending[0].retire_source);
        assert!(!rt_pending[0].needs_archive());
        // Delayed archive completion arriving after `B -> A` must NOT archive active `A`!
        let _ = engine.on_finish_archive_op_with(&mut io, a, 777_777, ArchiveOpOutcome::Settled(crate::origins::ArchiveState::ArchivedInHarness), t2 + Duration::from_secs(25));
        assert!(engine.seen.archived_at(a).is_none(), "delayed archive reply for A -> B must NOT archive currently active A");
        // And because it was stale after `B -> A` with `ArchivedInHarness`, it queued a durable unarchive!
        assert!(engine.seen.archive_ops.get(a).is_some_and(|op| !op.archived));
        let _ = engine.seen.archive_ops.remove(a);
        let rt_pending_after = io.load_origins().pending_handovers();
        engine.drain_pending_handovers_with(&mut io, &rt_board, &lanes, &rt_pending_after, t2 + Duration::from_secs(35));
        assert!(io.load_origins().pending_handovers().is_empty());
        assert!(engine.seen.archived_at(a).is_none());
        assert_eq!(engine.seen.pinned, vec![a]);
        assert!(!io.closed_acp.iter().any(|k| k == a));
        assert!(io.spawned_ops.is_empty());
        let rt_final = io.load_origins();
        let leg_b = rt_final.chains[0].legs.iter().find(|l| l.id == rt_ab).unwrap();
        assert_eq!(leg_b.from_skips, None);
        assert_eq!(leg_b.escalates, Some(true));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hand_over_engine_state_closes_source_acp_worker() {
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let acct = "test-handover-acp-close";
        let from = "claude:test-handover-acp-close:old";
        let copy = "claude:claude2:new";
        let lanes = todos::LaneIndex::of(&[]);
        let closed = crate::acp::with_held_running_for_test(acct, from, || {
            let _ = engine.hand_over_engine_state(&lanes, from, copy, false, false, 1_800_000_000_000);
            true
        });
        assert!(closed, "handing over a hosted session must request ACP close for the moved source");
    }

    #[test]
    fn escalates_permissions_detects_non_bypass_to_bypass_transitions_and_missing_ends() {
        let with_mode = |acct: &str, id: &str, kind: ModeKind| Session {
            mode: Some(SessionMode { kind, label: String::new(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Claude, acct, id)
        };
        let a = with_mode("safe", "a", ModeKind::Asks);
        let b = with_mode("bypass", "b", ModeKind::Skips);
        let c = with_mode("bypass", "c", ModeKind::Skips);
        let d = with_mode("safe", "d", ModeKind::Edits);
        let board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), b.clone(), c.clone(), d.clone()])],
            ..Board::default()
        };
        let empty_archived = crate::archived::ArchivedIndex::default();
        let mut cfg = Config::default();
        cfg.accounts.push(crate::config::AccountCfg { name: "safe".into(), harness: "claude".into(), home: "/tmp/no-home-safe".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        cfg.accounts.push(crate::config::AccountCfg { name: "bypass".into(), harness: "claude".into(), home: "/tmp/no-home-bypass".into(), command: Some("claude --dangerously-skip-permissions".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });

        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, &b.key), Escalation::Escalates);
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &b.key, &c.key), Escalation::Safe);
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &b.key, &d.key), Escalation::Safe);
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, &d.key), Escalation::Safe);

        // Missing destination on Claude account even with `--dangerously-skip-permissions` stays
        // `Unknown` until published because `disableBypassPermissionsMode: "disable"` in account,
        // managed, or destination-worktree settings can turn off the CLI bypass flag.
        let unpublished_bypass = "claude:bypass:not-published-yet";
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, unpublished_bypass), Escalation::Unknown);

        // Unpublished Terminal Codex with `--dangerously-bypass-approvals-and-sandbox` -> Escalates;
        // unpublished Hosted Codex (`codex-acp` ignores terminal `account.command`) -> Unknown!
        cfg.accounts.push(crate::config::AccountCfg {
            name: "cx-yolo".into(),
            harness: "codex".into(),
            home: "/tmp/no-home-cx-yolo".into(),
            command: Some("codex --dangerously-bypass-approvals-and-sandbox".into()),
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, "codex:cx-yolo:term-unpub"), Escalation::Escalates);
        let hosted_cx_key = "codex:cx-yolo:hosted-unpub";
        let _ = crate::acp::with_held_running_for_test("cx-yolo", hosted_cx_key, || {
            assert_eq!(
                escalates_permissions(&cfg, &board, &empty_archived, &a.key, hosted_cx_key),
                Escalation::Unknown,
                "hosted codex-acp ignores terminal command bypass flag"
            );
            true
        });

        // Missing destination whose target account is unknown -> Unknown (defers forwarding).
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, "claude:unknown-acct:new"), Escalation::Unknown);

        // Removed Codex account in `Plan` mode (Finding 9): must stay `Unknown` without walking
        // relative `sessions/` under the server's CWD.
        let removed_acct_plan = Session {
            mode: Some(SessionMode { kind: ModeKind::Plan, label: "Plan".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Codex, "deleted-cx-acct", "plan-no-acct")
        };
        let removed_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), removed_acct_plan.clone()])], ..Board::default() };
        assert_eq!(escalates_permissions(&cfg, &removed_board, &empty_archived, &a.key, &removed_acct_plan.key), Escalation::Unknown);

        // Hosted Antigravity in ACP `default` mode (`ModeKind::Asks`) with `toolPermission:
        // "always-proceed"` auto-allows tool calls, so moving into it MUST classify as Escalates!
        let agy_dir = crate::store::test_dir("handover-agy-default");
        let agy_cli = agy_dir.join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&agy_cli).unwrap();
        std::fs::write(agy_cli.join("settings.json"), r#"{"toolPermission":"always-proceed"}"#).unwrap();
        cfg.accounts.push(crate::config::AccountCfg {
            name: "agy-auto".into(),
            harness: "antigravity".into(),
            home: agy_cli.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        let agy_hosted_default = Session {
            hosted: true,
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Default".into(), detail: String::new(), id: "default".into(), expected: false }),
            ..Session::new(Harness::Antigravity, "agy-auto", "hosted-default")
        };
        // Finding 6 (PR #504): Hosted Antigravity whose `ModeKind::Asks` came from the session
        // record (missing ACP mode option: `mode.id == ""` and no `"mode"` in `acp` options):
        // `acp::auto_allows` requires `mode == Some("default")`, so it asks; moving FROM it into
        // bypass `b` MUST classify as `Escalates` (NOT `Safe`)!
        let agy_hosted_missing_opt = Session {
            hosted: true,
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Request review".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Antigravity, "agy-auto", "hosted-no-opt")
        };
        let agy_board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), b.clone(), agy_hosted_default.clone(), agy_hosted_missing_opt.clone()])],
            ..Board::default()
        };
        assert_eq!(
            escalates_permissions(&cfg, &agy_board, &empty_archived, &a.key, &agy_hosted_default.key),
            Escalation::Escalates,
            "hosted Antigravity default mode with always-proceed must escalate"
        );
        assert_eq!(
            escalates_permissions(&cfg, &agy_board, &empty_archived, &agy_hosted_missing_opt.key, &b.key),
            Escalation::Escalates,
            "hosted Antigravity without confirmed ACP default option asks, so moving to bypass must escalate"
        );
        let _ = crate::acp::with_held_running_for_test("agy-auto", &agy_hosted_default.key, || {
            // Loaded ACP worker with empty `options` (no `"mode"` option): `acp::auto_allows`
            // receives `None` and asks, so moving FROM it to bypass `b` escalates and moving INTO
            // it from asking `a` is Safe.
            assert_eq!(
                escalates_permissions(&cfg, &agy_board, &empty_archived, &agy_hosted_default.key, &b.key),
                Escalation::Escalates,
                "loaded hosted Antigravity with missing ACP mode option asks"
            );
            assert_eq!(
                escalates_permissions(&cfg, &agy_board, &empty_archived, &a.key, &agy_hosted_default.key),
                Escalation::Safe,
                "loaded hosted Antigravity with missing ACP mode option asks instead of auto-allowing"
            );
            true
        });
        // Finding 13 (PR #507): Unloaded hosted session restored from `Remembered` (`loaded: false`,
        // `options: []`) with `toolPermission: "always-proceed"` MUST stay `Unknown` as a
        // destination until its worker resumes and reports its actual mode!
        crate::acp::with_unloaded_hosted_for_test("agy-auto", &agy_hosted_missing_opt.key, || {
            assert_eq!(
                escalates_permissions(&cfg, &agy_board, &empty_archived, &a.key, &agy_hosted_missing_opt.key),
                Escalation::Unknown,
                "unloaded remembered Antigravity session with always-proceed must NOT classify as Safe before load"
            );
        });
        // Finding 14 (PR #512): Unloaded hosted Antigravity session whose account settings have
        // `default_mode_skips == Some(false)` AND confirmed `Asks` mode MUST classify as `Safe`
        // (not defer as `Unknown`!).
        std::fs::write(agy_cli.join("settings.json"), r#"{"toolPermission":"request-review"}"#).unwrap();
        crate::acp::with_unloaded_hosted_for_test("agy-auto", &agy_hosted_missing_opt.key, || {
            assert_eq!(
                escalates_permissions(&cfg, &agy_board, &empty_archived, &a.key, &agy_hosted_missing_opt.key),
                Escalation::Safe,
                "unloaded Antigravity session with affirmative default_mode_skips=false and Asks mode must classify Safe"
            );
        });
        let _ = std::fs::remove_dir_all(&agy_dir);

        // Departure `from_skips` override (Finding 3): even if source `b` now skips permissions on
        // the live board after a round trip, `from_skips_override = Some(false)` keeps `b -> c`
        // classified as `Escalates` instead of falsely declaring it `Safe`!
        assert_eq!(
            escalates_permissions_with_source(&cfg, &board, &empty_archived, &b.key, Some(false), &c.key),
            Escalation::Escalates,
            "departure from_skips=false must prevent returned bypass source from clearing earlier hop"
        );

        // Missing destination on a non-bypass account (e.g. `move_to_folder` to another worktree
        // whose local settings aren't known yet) -> Unknown (never prematurely records Safe!).
        assert_eq!(escalates_permissions(&cfg, &board, &empty_archived, &a.key, "claude:safe:other-worktree"), Escalation::Unknown);

        // Custom ACP `ModeKind::Other` and unconfirmed predicted switches (`expected: true`) must
        // NEVER be treated as affirmative `Safe` (or as confirmed bypass on the source).
        let custom_other = Session {
            hosted: true,
            mode: Some(SessionMode { kind: ModeKind::Other, label: "Custom".into(), detail: String::new(), id: "custom".into(), expected: false }),
            ..Session::new(Harness::Claude, "custom-acp", "other-1")
        };
        let expected_asks = Session {
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Ask".into(), detail: String::new(), id: "default".into(), expected: true }),
            ..Session::new(Harness::Claude, "safe", "exp-asks")
        };
        let expected_skips_src = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: true }),
            ..Session::new(Harness::Claude, "safe", "exp-skips-src")
        };
        cfg.accounts.push(crate::config::AccountCfg { name: "custom-acp".into(), harness: "claude".into(), home: "/tmp/no-home-custom".into(), command: None, start: None, acp: Some("/usr/local/bin/custom-acp".into()), monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None });
        let custom_board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), b.clone(), custom_other.clone(), expected_asks.clone(), expected_skips_src.clone()])],
            ..Board::default()
        };
        assert_eq!(escalates_permissions(&cfg, &custom_board, &empty_archived, &a.key, &custom_other.key), Escalation::Escalates, "custom ACP launcher with ModeKind::Other must escalate");
        assert_eq!(escalates_permissions(&cfg, &custom_board, &empty_archived, &a.key, &expected_asks.key), Escalation::Unknown, "unconfirmed predicted mode switch on destination must stay Unknown");
        assert_eq!(escalates_permissions(&cfg, &custom_board, &empty_archived, &expected_skips_src.key, &b.key), Escalation::Escalates, "unconfirmed predicted bypass on source must not make move to bypass Safe");

        // Archived bypass source omitted from live board moving to bypass destination -> Safe (never falsely Escalates!).
        let board_without_b = Board { lanes: vec![crate::fixtures::lane("/r", vec![c.clone()])], ..Board::default() };
        let archived_with_b = crate::archived::ArchivedIndex::from_board(&Board {
            lanes: vec![crate::fixtures::lane("/r", vec![Session { archived: true, ..b.clone() }])],
            ..Board::default()
        });
        assert_eq!(escalates_permissions(&cfg, &board_without_b, &archived_with_b, &b.key, &c.key), Escalation::Safe);

        // Codex effective permissions (Finding 2 & Finding 10):
        // 1. Codex Plan mode over `danger-full-access` rollout -> Escalates (NOT Safe!).
        // 2. Codex `workspace-write` + `never` ("Never ask", displayed as `ModeKind::Other`) -> Safe (NOT Unknown!).
        // 3. Unpublished Codex destination with account-level `sandbox_mode = "danger-full-access"`
        //    in config.toml (overridable by destination worktree) -> Unknown (NOT Escalates!).
        let dir = crate::store::test_dir("handover-codex-perms");
        let codex_home = dir.join("codex-home");
        let sessions_dir = codex_home.join("sessions/2026/12/04");
        std::fs::create_dir_all(&sessions_dir).unwrap();
        std::fs::write(codex_home.join("config.toml"), "sandbox_mode = \"danger-full-access\"\n").unwrap();
        let plan_full_id = "019a0000-0000-7000-8000-000000000001";
        let ws_never_id = "019a0000-0000-7000-8000-000000000002";
        std::fs::write(
            sessions_dir.join(format!("rollout-2026-12-04T00-00-00-{plan_full_id}.jsonl")),
            "{\"type\":\"turn_context\",\"payload\":{\"collaboration_mode\":{\"mode\":\"plan\"},\"sandbox_policy\":{\"type\":\"danger-full-access\"},\"approval_policy\":\"never\"}}\n",
        )
        .unwrap();
        std::fs::write(
            sessions_dir.join(format!("rollout-2026-12-04T00-00-00-{ws_never_id}.jsonl")),
            "{\"type\":\"turn_context\",\"payload\":{\"sandbox_policy\":{\"type\":\"workspace-write\"},\"approval_policy\":\"never\"}}\n",
        )
        .unwrap();
        cfg.accounts.push(crate::config::AccountCfg {
            name: "cx".into(),
            harness: "codex".into(),
            home: codex_home.to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        let cx_plan_full = Session {
            mode: Some(SessionMode { kind: ModeKind::Plan, label: "Plan".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Codex, "cx", plan_full_id)
        };
        let cx_ws_never = Session {
            mode: Some(SessionMode { kind: ModeKind::Other, label: "Never ask".into(), detail: String::new(), id: String::new(), expected: false }),
            ..Session::new(Harness::Codex, "cx", ws_never_id)
        };
        // Finding 5 (PR #504): Stale board mode `ModeKind::Edits` (`workspace-write`) with a newer
        // custom-profile rollout record MUST classify as `Unknown` (NOT fall back to stale `Safe`)!
        let custom_id = "019a0000-0000-7000-8000-000000000003";
        std::fs::write(
            sessions_dir.join(format!("rollout-2026-12-04T00-00-00-{custom_id}.jsonl")),
            "{\"type\":\"turn_context\",\"payload\":{\"sandbox_policy\":{\"type\":\"workspace-write\"},\"approval_policy\":\"on-request\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"thread_settings_applied\",\"thread_settings\":{\"active_permission_profile\":{\"id\":\"corp-custom\"},\"approval_policy\":\"never\"}}}\n",
        )
        .unwrap();
        let cx_stale_edits = Session {
            mode: Some(SessionMode { kind: ModeKind::Edits, label: "Workspace write".into(), detail: String::new(), id: "workspace-write".into(), expected: false }),
            ..Session::new(Harness::Codex, "cx", custom_id)
        };
        let cx_board = Board {
            lanes: vec![crate::fixtures::lane("/r", vec![a.clone(), cx_plan_full.clone(), cx_ws_never.clone(), cx_stale_edits.clone()])],
            ..Board::default()
        };
        assert_eq!(escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, &cx_plan_full.key), Escalation::Escalates, "Codex Plan over danger-full-access must escalate");
        assert_eq!(escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, &cx_ws_never.key), Escalation::Safe, "Codex workspace-write + never must classify Safe");
        assert_eq!(
            escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, &cx_stale_edits.key),
            Escalation::Unknown,
            "authoritative custom-profile rollout must NOT fall back to stale workspace-write board mode"
        );
        assert_eq!(
            escalates_permissions(&cfg, &cx_board, &empty_archived, &a.key, "codex:cx:unpublished-worktree"),
            Escalation::Unknown,
            "unpublished Codex copy with account config.toml default (overridable by worktree) must stay Unknown"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bot boundary grants transfer only across launcher-confirmed handovers (`known == true`),
    /// never across time/repo-inferred moves (`known == false`), which could otherwise expose an
    /// unrelated boundary session started nearby.
    #[test]
    fn bot_grant_transfer_requires_confirmed_known_handover() {
        let mut store = crate::origins::Store::default();
        let entry = |from: &str, known: bool| crate::origins::Entry {
            from: from.into(),
            how: OriginHow::Fork,
            at: 100,
            helper: false,
            report: false,
            known,
        };
        const SRC: &str = "claude:work:src";
        const OTHER: &str = "claude:work:other";
        const CONFIRMED: &str = "codex:work:confirmed";
        const GUESSED: &str = "codex:work:guessed";
        const HOP2_OK: &str = "claude:work:hop2-ok";
        const HOP2_AFTER_GUESS: &str = "claude:work:hop2-after-guess";
        store.sessions.insert(CONFIRMED.into(), entry(SRC, true));
        store.sessions.insert(GUESSED.into(), entry(SRC, false));
        store.sessions.insert(HOP2_OK.into(), entry(CONFIRMED, true));
        store.sessions.insert(HOP2_AFTER_GUESS.into(), entry(GUESSED, true));

        assert!(confirmed_grant_transfer(&store, SRC, CONFIRMED, CONFIRMED), "direct confirmed copy transfers");
        assert!(!confirmed_grant_transfer(&store, OTHER, CONFIRMED, CONFIRMED), "mismatched source fails closed");
        assert!(!confirmed_grant_transfer(&store, SRC, GUESSED, GUESSED), "inferred move must stay protected");
        assert!(confirmed_grant_transfer(&store, SRC, CONFIRMED, HOP2_OK), "multi-hop confirmed chain transfers");
        assert!(!confirmed_grant_transfer(&store, SRC, GUESSED, HOP2_AFTER_GUESS), "any inferred hop blocks transfer");
        assert!(!confirmed_grant_transfer(&store, SRC, "claude:work:unknown", "claude:work:unknown"), "missing origin entry fails closed");
    }
}
