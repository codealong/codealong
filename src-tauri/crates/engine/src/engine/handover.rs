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
    let adapter = harness::adapter(s.harness);
    if let Some(acct) = cfg.accounts.iter().find(|a| a.name == s.account) {
        adapter.effective_skips_permissions(&harness::Ctx { account: acct }, s)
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
    escalates_permissions_detailed(cfg, board, archived, from, source, copy).0
}

/// Like `escalates_permissions_checked`, also reporting which endpoint supplied the evidence for a
/// `Safe` verdict (`SafeBasis::Source` vs `SafeBasis::Destination`) so lock-checked persistence
/// can accept destination-proven safety (`!to_revisited`) even when `from` was revisited.
pub(crate) fn escalates_permissions_detailed(
    cfg: &Config,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    from: &str,
    source: SourceBypass,
    copy: &str,
) -> (Escalation, Option<crate::origins::SafeBasis>) {
    let from_skips = match source {
        SourceBypass::Known(v) => Some(v),
        SourceBypass::LookupBoard => source_effective_skips(cfg, board, archived, from),
        SourceBypass::RevisitUnknown => None,
    };
    if from_skips == Some(true) {
        return (Escalation::Safe, Some(crate::origins::SafeBasis::Source));
    }

    let copy_session = board.session(copy).or_else(|| archived.get(copy));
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

/// Retry backoff between handover recovery attempts when an ownership store write fails.
const HANDOVER_RETRY_BACKOFF: Duration = Duration::from_secs(5);

/// Tracks per-leg retry backoff, in-flight native archive workers (so one `Transferring` leg never
/// spawns duplicate archive workers across consecutive publishes), superseded archive legs (whose
/// source was explicitly unarchived before completion), and recovery unarchive retries.
#[derive(Default)]
pub(super) struct HandoverTracker {
    retry_after: HashMap<u64, Instant>,
    archiving: HashSet<u64>,
    unarchiving: HashSet<String>,
    unarchive_retry_after: HashMap<String, Instant>,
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
        self.archiving.remove(&leg_id);
    }

    pub(super) fn record_outcome(&mut self, leg_id: u64, completed: bool, now: Instant) {
        if completed {
            self.note_completed(leg_id);
        } else {
            self.note_pending(leg_id, now);
        }
    }

    /// Marks `leg_id` as having an active native-archive worker or synchronous archive call;
    /// returns `false` if one is already in flight so neither publishes nor `Handle::hand_over`
    /// ever spawn duplicate archive calls for the same durable leg.
    pub(super) fn try_start_archive(&mut self, leg_id: u64) -> bool {
        leg_id != 0 && self.archiving.insert(leg_id)
    }

    /// Releases an archive claim for `leg_id`: on persisted success, clears backoff so completion
    /// runs immediately; on archive or persistence failure, sets `HANDOVER_RETRY_BACKOFF` so a
    /// persistent error never hot-loops across consecutive publishes.
    pub(super) fn finish_archive(&mut self, leg_id: u64, persisted_ok: bool, now: Instant) {
        self.archiving.remove(&leg_id);
        if persisted_ok {
            self.retry_after.remove(&leg_id);
        } else if leg_id != 0 {
            self.retry_after.insert(leg_id, now + HANDOVER_RETRY_BACKOFF);
        }
    }

    pub(super) fn clear_retry(&mut self, leg_id: u64) {
        self.retry_after.remove(&leg_id);
    }

    pub(super) fn try_start_unarchive(&mut self, key: &str, now: Instant) -> bool {
        if self.unarchiving.contains(key) {
            return false;
        }
        if self.unarchive_retry_after.get(key).is_some_and(|&at| now < at) {
            return false;
        }
        self.unarchiving.insert(key.to_string())
    }

    pub(super) fn finish_unarchive(&mut self, key: &str, confirmed: bool, now: Instant) {
        self.unarchiving.remove(key);
        if confirmed {
            self.unarchive_retry_after.remove(key);
        } else {
            self.unarchive_retry_after.insert(key.to_string(), now + HANDOVER_RETRY_BACKOFF);
        }
    }
}

/// Reply to `Msg::BeginHandOver` telling synchronous `Handle::hand_over_leg` whether it owns
/// running native archiving for persisted durable `leg_id` at `epoch`, or whether the handover is
/// already done (or owned by another worker).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandOverStart {
    /// Caller owns running `archive_leg_serialized` for `(leg_id, from, epoch)` and must send
    /// `Msg::FinishHandoverArchive` before releasing the per-key lock.
    Archive { leg_id: u64, from: String, epoch: u64 },
    /// Everything runnable now has completed and published at timestamp `i64`.
    Done(i64),
}

/// Result of one serialized native-harness archive operation for a handover leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveOpResult {
    /// Native harness settled the archive (`ArchivedInHarness` or `OnlyHere`).
    Settled(crate::origins::ArchiveState),
    /// Superseded by an explicit unarchive or `B -> A` reactivation (and any mid-flight native
    /// archive was confirmed unarchived): mark the old leg archived without touching `SeenState`.
    Superseded,
    /// Compensating unarchive after mid-flight reactivation failed or was declined by the harness
    /// (`Ok(Some(reason))`): persist `from` in `SeenState::pending_unarchive` for recovery retry.
    NeedsUnarchive,
    /// Transient harness error or unreadable `origins.json`: retain backoff and retry later
    /// without mutating harness state or claiming completion.
    Defer,
}

/// Single per-session-key serializer and monotonic epoch tracker for native harness archive and
/// unarchive operations, reclaiming unused lock entries as soon as no caller holds or waits on
/// them (matching `send::at_the_box`).
#[derive(Default)]
pub(super) struct ArchiveKeyCoordinator {
    locks: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    epochs: Mutex<HashMap<String, u64>>,
}

pub(super) static ARCHIVE_COORDINATOR: std::sync::LazyLock<ArchiveKeyCoordinator> =
    std::sync::LazyLock::new(ArchiveKeyCoordinator::default);

impl ArchiveKeyCoordinator {
    pub(super) fn current_epoch(&self, key: &str) -> u64 {
        self.epochs.lock().unwrap_or_else(|e| e.into_inner()).get(key).copied().unwrap_or(0)
    }

    pub(super) fn bump_epoch(&self, key: &str) -> u64 {
        let mut epochs = self.epochs.lock().unwrap_or_else(|e| e.into_inner());
        let entry = epochs.entry(key.to_string()).or_insert(0);
        *entry = entry.wrapping_add(1);
        *entry
    }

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

    /// Runs native-harness archiving for `(leg_id, from, claimed_epoch)` AND invokes `commit`
    /// while holding `with_key_lock(from)` so native state and `SeenState` stay strictly ordered
    /// against concurrent explicit archive/unarchive and `B -> A` reactivations. Uses checked
    /// `origins` reads (`Result<bool>`) so unreadable JSON always defers instead of falsely
    /// treating a retired source as revisited.
    pub(super) fn archive_leg_serialized(
        &self,
        leg_id: u64,
        from: &str,
        claimed_epoch: u64,
        check_retire: &dyn Fn(u64) -> Result<bool>,
        run_archive: &dyn Fn(&str, bool) -> Result<Option<String>>,
        commit: impl FnOnce(ArchiveOpResult),
    ) -> ArchiveOpResult {
        self.with_key_lock(from, || {
            let res = self.run_leg_archive_locked(leg_id, from, claimed_epoch, check_retire, run_archive);
            commit(res);
            res
        })
    }

    fn run_leg_archive_locked(
        &self,
        leg_id: u64,
        from: &str,
        claimed_epoch: u64,
        check_retire: &dyn Fn(u64) -> Result<bool>,
        run_archive: &dyn Fn(&str, bool) -> Result<Option<String>>,
    ) -> ArchiveOpResult {
        if self.current_epoch(from) != claimed_epoch {
            return ArchiveOpResult::Superseded;
        }
        match check_retire(leg_id) {
            Err(_) => return ArchiveOpResult::Defer,
            Ok(false) => return ArchiveOpResult::Superseded,
            Ok(true) => {}
        }
        match run_archive(from, true) {
            Ok(None) => self.verify_post_archive_locked(leg_id, from, claimed_epoch, check_retire, run_archive),
            Ok(Some(_)) => ArchiveOpResult::Settled(crate::origins::ArchiveState::OnlyHere),
            Err(e) => {
                eprintln!("Moved {from}, but couldn't archive it in its harness: {e:#}");
                ArchiveOpResult::Defer
            }
        }
    }

    fn verify_post_archive_locked(
        &self,
        leg_id: u64,
        from: &str,
        claimed_epoch: u64,
        check_retire: &dyn Fn(u64) -> Result<bool>,
        run_archive: &dyn Fn(&str, bool) -> Result<Option<String>>,
    ) -> ArchiveOpResult {
        let superseded = if self.current_epoch(from) != claimed_epoch {
            true
        } else {
            match check_retire(leg_id) {
                Err(_) => return ArchiveOpResult::Defer,
                Ok(true) => false,
                Ok(false) => true,
            }
        };
        if !superseded {
            return ArchiveOpResult::Settled(crate::origins::ArchiveState::ArchivedInHarness);
        }
        match run_archive(from, false) {
            Ok(None) => ArchiveOpResult::Superseded,
            Ok(Some(why)) => {
                eprintln!("Reactivated {from} during handover archive, and its harness kept it archived ({why}); will retry unarchive.");
                ArchiveOpResult::NeedsUnarchive
            }
            Err(e) => {
                eprintln!("Reactivated {from} during handover archive, but couldn't unarchive it in its harness: {e:#}");
                ArchiveOpResult::NeedsUnarchive
            }
        }
    }
}

/// Side-effect boundary for handover execution so the real production `on_begin_hand_over_with`,
/// `on_finish_handover_archive_with`, `drain_pending_handovers_with`, and
/// `drain_pending_unarchives_with` state machine can be exercised end-to-end against temporary
/// disk stores and injectable archivers in unit tests.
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
    fn complete_handover(&mut self, leg_id: u64) -> bool;
    fn hand_over_todos(&mut self, engine: &mut Engine, lanes: &todos::LaneIndex, from: &str, target: &str, now: i64) -> bool;
    fn save_state(&mut self, engine: &mut Engine) -> bool;
    fn close_acp_when_idle(&mut self, from: &str);
    fn follow_terminals(&mut self, from: &str, target: &str);
    fn follow_side(&mut self, from: &str, target: &str) -> bool;
    fn follow_boards(&mut self, from: &str, target: &str) -> bool;
    fn reconcile_outbox(&mut self);
    fn follow_schedules(&mut self, board: &Board, from: &str, target: &str) -> bool;
    fn refresh_archive_caches(&mut self, engine: &mut Engine, from: &str);
    fn current_key_epoch(&self, key: &str) -> u64;
    fn bump_key_epoch(&mut self, key: &str) -> u64;
    fn can_spawn_archive(&self) -> bool;
    fn spawn_archive_worker(&mut self, tx: Sender<Msg>, leg_id: u64, from: String, epoch: u64);
    fn spawn_unarchive_worker(&mut self, tx: Sender<Msg>, key: String, epoch: u64);
}

struct LiveHandoverIo;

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
        let look = Engine::look(&engine.seen, &engine.processes);
        if let Some(h) = from.split(':').next().and_then(harness::named).map(|a| a.harness()) {
            for r in engine.readers.iter_mut().filter(|r| r.harness() == h) {
                r.archives_changed(&harness::accounts_of(&engine.cfg, r.harness()), &look);
            }
        }
    }

    fn current_key_epoch(&self, key: &str) -> u64 {
        ARCHIVE_COORDINATOR.current_epoch(key)
    }

    fn bump_key_epoch(&mut self, key: &str) -> u64 {
        ARCHIVE_COORDINATOR.bump_epoch(key)
    }

    fn can_spawn_archive(&self) -> bool {
        !crate::os::in_tests()
    }

    fn spawn_archive_worker(&mut self, tx: Sender<Msg>, leg_id: u64, from: String, epoch: u64) {
        std::thread::spawn(move || {
            ARCHIVE_COORDINATOR.archive_leg_serialized(
                leg_id,
                &from,
                epoch,
                &|id| crate::origins::current_checked().map(|s| s.leg_retires_source(id)),
                &handle::archive_in_harness,
                |result| {
                    let (rtx, rrx) = channel();
                    if tx.send(Msg::FinishHandoverArchive { leg_id, from: from.clone(), epoch, result, publish_now: false, reply: Some(rtx) }).is_ok() {
                        let _ = rrx.recv_timeout(Duration::from_secs(5));
                    }
                },
            );
        });
    }

    fn spawn_unarchive_worker(&mut self, tx: Sender<Msg>, key: String, epoch: u64) {
        std::thread::spawn(move || {
            let confirmed = ARCHIVE_COORDINATOR.with_key_lock(&key, || {
                if ARCHIVE_COORDINATOR.current_epoch(&key) != epoch {
                    return true;
                }
                matches!(handle::archive_in_harness(&key, false), Ok(None))
            });
            let _ = tx.send(Msg::FinishPendingUnarchive { key, epoch, confirmed });
        });
    }
}

impl Engine {
    /// Handles `Msg::BeginHandOver`: looks up exact durable `leg_id` when carried from launch
    /// (treating already-committed/pruned legs as finished so delayed delivery after `A -> B -> A`
    /// never creates a phantom move), persists or updates the leg FIRST, drains the chain in
    /// order, publishes, and replies with `HandOverStart::Archive { leg_id, from, epoch }` or
    /// `Done(at)`. If the caller timed out and dropped `reply`, releases the archive claim.
    pub(super) fn on_begin_hand_over(&mut self, from: &str, copy: &str, leg_id: Option<u64>, was_pinned: bool, reply: Sender<HandOverStart>) {
        let now_inst = Instant::now();
        let (start, should_publish) = self.on_begin_hand_over_with(&mut LiveHandoverIo, from, copy, leg_id, was_pinned, now_inst);
        if should_publish {
            self.publish_for("handover");
        }
        let msg = match start {
            HandOverStart::Archive { leg_id, from, epoch } => HandOverStart::Archive { leg_id, from, epoch },
            HandOverStart::Done(_) => HandOverStart::Done(self.published_at()),
        };
        let claimed_leg = match &msg {
            HandOverStart::Archive { leg_id, .. } => Some(*leg_id),
            HandOverStart::Done(_) => None,
        };
        if reply.send(msg).is_err() {
            if let Some(leg_id) = claimed_leg {
                self.handovers.finish_archive(leg_id, false, now_inst);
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
        let existing_leg_id = if let Some(id) = requested_leg_id {
            match io.origins_current().leg_lookup_by_id(id) {
                crate::origins::LegLookup::Finished => {
                    return (HandOverStart::Done(self.published_at()), false);
                }
                crate::origins::LegLookup::Active { leg_id, .. } => Some(leg_id),
            }
        } else {
            None
        };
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
            // `origins.json` write failed: keep the transfer pending (queued in `UNPERSISTED_MOVES`)
            // until its exact leg, active chain head, and retirement decision can be persisted
            // cleanly — never blindly target `copy` or retire a potentially revisited `from`.
            if let Some(id) = existing_leg_id {
                self.handovers.note_pending(id, now_inst);
            }
            return (HandOverStart::Done(self.published_at()), false);
        };
        // Reactivating `copy` supersedes any in-flight native archive targeting `copy` from an
        // earlier move (`A -> B` followed by `B -> A`).
        io.bump_key_epoch(copy);
        let store = io.origins_current();
        let pending = store.pending_handovers();
        let Some(entry) = pending.iter().find(|h| h.leg_id == leg_id).cloned() else {
            return (HandOverStart::Done(0), true);
        };
        // Claim synchronous native-archive ownership at `epoch` BEFORE draining so
        // `drain_pending_handovers_with` won't spawn a competing background worker for this leg.
        let epoch = io.current_key_epoch(from);
        let claimed = entry.needs_archive() && self.handovers.try_start_archive(leg_id);
        self.handovers.clear_retry(leg_id);
        let chain_legs: Vec<crate::origins::ResolvedHandover> = pending.into_iter().filter(|h| h.chain_idx == entry.chain_idx).collect();
        self.drain_pending_handovers_with(io, &board, &lanes, &chain_legs, now_inst);
        if claimed {
            (HandOverStart::Archive { leg_id, from: from.to_string(), epoch }, true)
        } else {
            (HandOverStart::Done(0), true)
        }
    }

    /// Handles `Msg::FinishHandoverArchive` from BOTH synchronous `Handle::hand_over_leg` and
    /// background recovery workers under one owner while the caller still holds `with_key_lock`.
    pub(super) fn on_finish_handover_archive(
        &mut self,
        leg_id: u64,
        from: &str,
        epoch: u64,
        result: ArchiveOpResult,
        publish_now: bool,
        reply: Option<Sender<i64>>,
    ) {
        let persisted = self.on_finish_handover_archive_with(&mut LiveHandoverIo, leg_id, from, epoch, result, Instant::now());
        if publish_now {
            self.publish_for("handover");
        } else if persisted {
            self.mark_dirty("handover archived");
        }
        if let Some(tx) = reply {
            let _ = tx.send(self.published_at());
        }
    }

    pub(super) fn on_finish_handover_archive_with(
        &mut self,
        io: &mut dyn HandoverIo,
        leg_id: u64,
        from: &str,
        epoch: u64,
        result: ArchiveOpResult,
        now_inst: Instant,
    ) -> bool {
        let effective = match result {
            ArchiveOpResult::Settled(crate::origins::ArchiveState::ArchivedInHarness) if io.current_key_epoch(from) != epoch => {
                ArchiveOpResult::NeedsUnarchive
            }
            ArchiveOpResult::Settled(crate::origins::ArchiveState::OnlyHere) if io.current_key_epoch(from) != epoch => {
                ArchiveOpResult::Superseded
            }
            other => other,
        };
        let (persisted, superseded) = match effective {
            ArchiveOpResult::Defer => (false, false),
            ArchiveOpResult::Settled(state) => (io.mark_archived(leg_id, state), false),
            ArchiveOpResult::Superseded => (io.mark_archived(leg_id, crate::origins::ArchiveState::Superseded), true),
            ArchiveOpResult::NeedsUnarchive => {
                self.seen.pending_unarchive.insert(from.to_string());
                let state_ok = io.save_state(self);
                let arch_ok = state_ok && io.mark_archived(leg_id, crate::origins::ArchiveState::Superseded);
                (arch_ok, true)
            }
        };
        self.handovers.finish_archive(leg_id, persisted, now_inst);
        if persisted {
            let store = io.origins_current();
            let pending = store.pending_handovers();
            if let Some(ci) = pending.iter().find(|h| h.leg_id == leg_id).map(|h| h.chain_idx) {
                let board = self.published.read().map(|p| Arc::clone(&p.board)).unwrap_or_default();
                let lanes = todos::LaneIndex::of(&board.lanes);
                let chain_legs: Vec<crate::origins::ResolvedHandover> = pending.into_iter().filter(|h| h.chain_idx == ci).collect();
                self.drain_pending_handovers_with(io, &board, &lanes, &chain_legs, now_inst);
            } else if !superseded && store.leg_retires_source(leg_id) {
                if let ArchiveOpResult::Settled(state) = effective {
                    self.seen.set_archived(from, true, now_ms(), state == crate::origins::ArchiveState::OnlyHere);
                    let _ = io.save_state(self);
                    io.refresh_archive_caches(self, from);
                }
            }
        }
        persisted
    }

    /// Retries any durable `SeenState::pending_unarchive` entries (from a failed or harness-declined
    /// compensating unarchive) until the harness confirms `Ok(None)`.
    pub(super) fn drain_pending_unarchives(&mut self, now_inst: Instant) {
        self.drain_pending_unarchives_with(&mut LiveHandoverIo, now_inst);
    }

    pub(super) fn drain_pending_unarchives_with(&mut self, io: &mut dyn HandoverIo, now_inst: Instant) {
        if !io.can_spawn_archive() || self.seen.pending_unarchive.is_empty() {
            return;
        }
        let keys: Vec<String> = self.seen.pending_unarchive.iter().cloned().collect();
        for key in keys {
            if self.handovers.try_start_unarchive(&key, now_inst) {
                let epoch = io.current_key_epoch(&key);
                io.spawn_unarchive_worker(self.tx.clone(), key, epoch);
            }
        }
    }

    pub(super) fn on_finish_pending_unarchive(&mut self, key: &str, epoch: u64, confirmed: bool) {
        if self.on_finish_pending_unarchive_with(&mut LiveHandoverIo, key, epoch, confirmed, Instant::now()) {
            self.mark_dirty("pending unarchive finished");
        }
    }

    pub(super) fn on_finish_pending_unarchive_with(
        &mut self,
        io: &mut dyn HandoverIo,
        key: &str,
        epoch: u64,
        confirmed: bool,
        now_inst: Instant,
    ) -> bool {
        let done = confirmed || io.current_key_epoch(key) != epoch;
        self.handovers.finish_unarchive(key, done, now_inst);
        if done && self.seen.pending_unarchive.remove(key) {
            let state_ok = io.save_state(self);
            if !state_ok {
                self.seen.pending_unarchive.insert(key.to_string());
                self.handovers.finish_unarchive(key, false, now_inst);
                return false;
            }
            io.refresh_archive_caches(self, key);
            return true;
        }
        false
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
            let (leg_id, completed) = self.hand_over_leg_with(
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
            );
            let track_id = leg_id.unwrap_or(h.leg_id);
            self.handovers.record_outcome(track_id, completed, now_inst);
            if io.can_spawn_archive() && h.retire_source && h.needs_archive() && self.handovers.try_start_archive(track_id) {
                let epoch = io.current_key_epoch(&h.from);
                io.spawn_archive_worker(self.tx.clone(), track_id, h.from.clone(), epoch);
            }
            if !completed {
                blocked_chains.insert(h.chain_idx);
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
            if let Some((recorded_from_skips, from_revisited, to_revisited)) = store.leg_escalation_context(id) {
                let source = match (recorded_from_skips, from_revisited) {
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
                } else if to_revisited {
                    (Escalation::Unknown, None)
                } else {
                    escalates_permissions_detailed(&self.cfg, board, archived, from, source, copy)
                };
                return (from_skips, escalation, basis == Some(crate::origins::SafeBasis::Destination));
            }
        }
        let from_skips = source_effective_skips(&self.cfg, board, archived, from);
        let source = from_skips.map_or(SourceBypass::LookupBoard, SourceBypass::Known);
        let (escalation, basis) = escalates_permissions_detailed(&self.cfg, board, archived, from, source, copy);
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
    ) -> (Option<u64>, bool) {
        if from.is_empty() || copy.is_empty() || from == copy {
            return (existing_leg_id, true);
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
        // Stop BEFORE any ownership writes, archiving, or ACP close if the exact leg could not be
        // confirmed/persisted on `origins.json`, so retry reloads fresh head and retirement state.
        if !commit_ok {
            return (leg_id, false);
        }
        let (todos_ok, side_ok, boards_ok, schedules_ok) = if from != target {
            let todos_ok = io.hand_over_todos(self, lanes, from, target, now);
            let _ = self.seen.hand_over(from, target, was_pinned, now);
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
        (leg_id, completed)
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

        // Finding 4 (PR #507) & Finding 13 (PR #512): `HandoverTracker` enforces one-shot archive
        // worker spawning and retains backoff when an archive or persistence attempt fails.
        let mut tracker = HandoverTracker::default();
        let t0 = Instant::now();
        assert!(tracker.try_start_archive(42));
        assert!(!tracker.try_start_archive(42), "second publish must not start a second archive worker");
        tracker.note_pending(42, t0);
        assert!(!tracker.should_retry(42, t0 + Duration::from_secs(1)), "must back off before HANDOVER_RETRY_BACKOFF");
        assert!(tracker.should_retry(42, t0 + HANDOVER_RETRY_BACKOFF));
        tracker.finish_archive(42, false, t0);
        assert!(!tracker.should_retry(42, t0 + Duration::from_millis(10)), "failed archive or persistence must retain backoff");
        assert!(tracker.should_retry(42, t0 + HANDOVER_RETRY_BACKOFF));
        assert!(tracker.try_start_archive(42));
        tracker.finish_archive(42, true, t0);
        assert!(tracker.should_retry(42, t0 + Duration::from_millis(10)), "persisted archive permits immediate completion pass");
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
        let (rec_from_skips, from_revisited, to_revisited) = revisit_store.leg_escalation_context(rev_ab_id).unwrap();
        assert_eq!(rec_from_skips, Some(false));
        assert!(from_revisited && !to_revisited);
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
            escalates_permissions_with_source(&Config::default(), &revisit_board, &crate::archived::ArchivedIndex::default(), a, rec_from_skips, b),
            Escalation::Escalates,
            "replaying exact leg A -> B must use recorded from_skips=false even after A revisited with bypass"
        );

        // 3. Finding 9 (PR #512): Single archive claim prevents `Handle::hand_over` from running a
        // duplicate archive call when a publish recovery worker already owns `leg_id`.
        assert!(engine.handovers.try_start_archive(ab_id));
        assert!(!engine.handovers.try_start_archive(ab_id), "concurrent sync hand_over must see leg already owned");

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
        // `on_finish_handover_archive_with`, and `drain_pending_handovers_with` against temporary
        // disk stores (`origins.json`, `boards.json`, `todos.json`) and an injectable archiver!
        struct TestHandoverIo {
            origins_path: PathBuf,
            boards_path: PathBuf,
            todos_path: PathBuf,
            fail_begin_commit: bool,
            fail_complete: bool,
            epochs: HashMap<String, u64>,
            spawned_archives: Vec<(u64, String, u64)>,
            spawned_unarchives: Vec<(String, u64)>,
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
            fn save_state(&mut self, _engine: &mut Engine) -> bool {
                true
            }
            fn close_acp_when_idle(&mut self, from: &str) {
                self.closed_acp.push(from.to_string());
            }
            fn follow_terminals(&mut self, _from: &str, _target: &str) {}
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
            fn current_key_epoch(&self, key: &str) -> u64 {
                self.epochs.get(key).copied().unwrap_or(0)
            }
            fn bump_key_epoch(&mut self, key: &str) -> u64 {
                let e = self.epochs.entry(key.to_string()).or_insert(0);
                *e = e.wrapping_add(1);
                *e
            }
            fn can_spawn_archive(&self) -> bool {
                true
            }
            fn spawn_archive_worker(&mut self, _tx: Sender<Msg>, leg_id: u64, from: String, epoch: u64) {
                self.spawned_archives.push((leg_id, from, epoch));
            }
            fn spawn_unarchive_worker(&mut self, _tx: Sender<Msg>, key: String, epoch: u64) {
                self.spawned_unarchives.push((key, epoch));
            }
        }

        let dir = crate::store::test_dir("prod-handover-owner");
        let origins_path = dir.join("origins.json");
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
            boards_path: boards_path.clone(),
            todos_path: todos_path.clone(),
            fail_begin_commit: false,
            fail_complete: false,
            epochs: HashMap::new(),
            spawned_archives: Vec::new(),
            spawned_unarchives: Vec::new(),
            closed_acp: Vec::new(),
        };
        let t0 = Instant::now();

        // 1. Finding 6 (PR #513): Synchronous `on_begin_hand_over_with(A, B, None)` with NO prior
        //    `write_handoff` persists durable `ab_leg` FIRST and claims archiving so a concurrent
        //    publish cannot spawn a competing background archive worker!
        let (start_ab, should_pub) = engine.on_begin_hand_over_with(&mut io, a, b, None, false, t0);
        assert!(should_pub);
        let (ab_leg, ab_epoch) = match start_ab {
            HandOverStart::Archive { leg_id, from, epoch } => {
                assert_eq!(from, a);
                assert!(leg_id > 0);
                (leg_id, epoch)
            }
            other => panic!("expected Archive claim for persisted leg, got {other:?}"),
        };
        assert!(io.spawned_archives.is_empty(), "drain inside BeginHandOver must NOT spawn a competing archive worker");
        // Concurrent publish recovery while sync archive runs must NOT spawn a second worker!
        let board = Board::default();
        let lanes = todos::LaneIndex::of(&[]);
        let pending = io.load_origins().pending_handovers();
        engine.drain_pending_handovers_with(&mut io, &board, &lanes, &pending, t0 + HANDOVER_RETRY_BACKOFF);
        assert!(io.spawned_archives.is_empty(), "concurrent publish must respect sync archive claim");

        // 2. Finding 4: While `A -> B` is still archiving (`boards.json` still corrupt!), `B -> C`
        //    begins on the same chain (`head = C`), gets its own `bc_leg`, and is blocked behind
        //    failed `A -> B` in chain order!
        let (start_bc, _) = engine.on_begin_hand_over_with(&mut io, b, c, None, false, t0 + Duration::from_millis(50));
        let (bc_leg, bc_epoch) = match start_bc {
            HandOverStart::Archive { leg_id, from, epoch } => {
                assert_eq!(from, b);
                assert_ne!(leg_id, ab_leg);
                (leg_id, epoch)
            }
            other => panic!("expected Archive claim for B -> C, got {other:?}"),
        };
        // Delayed sync archive finishes for `A -> B` AFTER `B -> C` already landed!
        // Must update exact `ab_leg` (NEVER regress head from `C` to `B` or create a 2nd chain!),
        // and leave `ab_leg` incomplete because `boards.json` is still corrupt.
        assert!(engine.on_finish_handover_archive_with(&mut io, ab_leg, a, ab_epoch, ArchiveOpResult::Settled(crate::origins::ArchiveState::ArchivedInHarness), t0 + Duration::from_millis(60)));
        assert!(engine.on_finish_handover_archive_with(&mut io, bc_leg, b, bc_epoch, ArchiveOpResult::Settled(crate::origins::ArchiveState::OnlyHere), t0 + Duration::from_millis(70)));
        assert_eq!(io.load_origins().chains.len(), 1, "delayed A -> B archive reply must NOT create duplicate chain");
        assert_eq!(io.load_origins().chains[0].legs.last().unwrap().key, c, "C must remain chain head");
        assert_eq!(io.load_origins().pending_handovers().len(), 2, "corrupt boards.json keeps both legs pending in order");

        // 3. Finding 8: Repair `boards.json` (with `A`'s card), but inject `complete_handover`
        //    failure -> leg 1 stays `Transferring` with backoff and blocks leg 2 until it succeeds!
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

        // Allow `complete_handover` and advance clock past backoff -> BOTH legs commit in order!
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

        // 4. Finding 7 (PR #513): A late synchronous `on_begin_hand_over_with(B, C, Some(bc_leg))`
        //    after `B -> C` already committed with `OnlyHere` returns `HandOverStart::Done`
        //    without re-archiving or rewriting `only_here`!
        let (late_bc, pub_late) = engine.on_begin_hand_over_with(&mut io, b, c, Some(bc_leg), false, t2 + Duration::from_secs(1));
        assert!(matches!(late_bc, HandOverStart::Done(_)));
        assert!(!pub_late);
        assert_eq!(engine.seen.archived.iter().find(|x| x.key == b).map(|x| x.only_here), Some(true), "AlreadyCommitted must preserve only_here");

        // 5. Finding 5 (PR #513): Dropping the reply receiver releases any claimed archive immediately.
        let (drop_tx, drop_rx) = channel::<HandOverStart>();
        drop(drop_rx);
        assert!(engine.handovers.try_start_archive(999));
        if drop_tx.send(HandOverStart::Archive { leg_id: 999, from: a.into(), epoch: 0 }).is_err() {
            engine.handovers.finish_archive(999, false, t2);
        }
        assert!(engine.handovers.try_start_archive(999), "abandoned reply must release archive claim");
        engine.handovers.note_completed(999);

        // 6. Findings 1, 2, 3, 4, 6 (PR #516): Round-trip & exact-leg guarantees!
        // 6a. Finding 1 (PR #516): Delayed `BeginHandOver(A, B, Some(orig_ab))` arriving AFTER
        //     BOTH legs of `A -> B -> A` committed MUST leave the chain and active `A` intact
        //     (NEVER appending a phantom `A -> B` or retiring active `A`!).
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
        assert_eq!(
            after_delayed.chains[0].legs.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(),
            vec![a, b, a],
            "delayed BeginHandOver(A, B, Some(orig_ab)) must NOT append a phantom A -> B leg"
        );
        assert!(engine.seen.archived_at(a).is_none(), "active A must stay unarchived");
        assert_eq!(engine.seen.pinned, vec![a], "active A must stay pinned");

        // 6b. Finding 2 (PR #516) & Findings 2, 3, 4, 10 (PR #520): Serialized coordinator
        //     (`ArchiveKeyCoordinator`):
        //     - Mid-flight `B -> A` reactivation runs compensating unarchive and returns `Superseded`.
        //     - Failed or harness-declined (`Ok(Some(reason))`) compensating unarchive returns
        //       `NeedsUnarchive`, persists `SeenState::pending_unarchive` even after `A -> B`
        //       commits, and recovers on retry once the harness confirms `Ok(None)`.
        //     - Explicit unarchive finishing before a paused handover worker acquires the key lock
        //       bumps the key epoch so the delayed worker returns `Superseded` without calling the
        //       harness or re-archiving `SeenState`.
        //     - Unreadable `origins.json` (`check_retire` returning `Err`) defers both BEFORE and
        //       AFTER `run_archive` without falsely reporting settled or unarchiving a retired source.
        //     - Unused per-key locks are reclaimed immediately (`active_lock_count() == 0`).
        let coord = Arc::new(ArchiveKeyCoordinator::default());
        let paused_dir = crate::store::test_dir("prod-handover-paused-archiver");
        let paused_origins = paused_dir.join("origins.json");
        let mut p_store = crate::origins::Store::default();
        let (_, paused_ab) = p_store.record_move_phase(a, b, now, None, crate::origins::MovePhase::transferring(false, false, crate::origins::ArchiveState::Pending, false));
        let paused_ab = paused_ab.unwrap();
        crate::store::save(&paused_origins, &p_store).unwrap();
        let harness_archived = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (entered_tx, entered_rx) = channel();
        let (resume_tx, resume_rx) = channel();
        let po_worker = paused_origins.clone();
        let ha_worker = Arc::clone(&harness_archived);
        let coord_worker = Arc::clone(&coord);
        let a_owned = a.to_string();
        let worker_epoch = coord.current_epoch(a);
        let worker = std::thread::spawn(move || {
            coord_worker.archive_leg_serialized(
                paused_ab,
                &a_owned,
                worker_epoch,
                &|id| {
                    crate::store::read::<crate::origins::Store>(&po_worker, "origins")
                        .map(|opt| opt.is_some_and(|s| s.leg_retires_source(id)))
                },
                &|_key, archived| {
                    ha_worker.store(archived, std::sync::atomic::Ordering::SeqCst);
                    if archived {
                        entered_tx.send(()).unwrap();
                        resume_rx.recv().unwrap();
                    }
                    Ok(None)
                },
                |_| {},
            )
        });
        entered_rx.recv().unwrap();
        assert!(harness_archived.load(std::sync::atomic::Ordering::SeqCst), "archiver entered harness with archived=true");
        // While archiver is paused, `B -> A` commits in `origins.json` and reactivates `A`!
        let mut p_store_after = crate::store::read::<crate::origins::Store>(&paused_origins, "origins").unwrap().unwrap();
        p_store_after.record_move_with(b, a, now + 50, None, Some(false));
        crate::store::save(&paused_origins, &p_store_after).unwrap();
        resume_tx.send(()).unwrap();
        let arch_result = worker.join().unwrap();
        assert_eq!(arch_result, ArchiveOpResult::Superseded);
        assert!(!harness_archived.load(std::sync::atomic::Ordering::SeqCst), "compensating unarchive must restore A unarchived in its harness");
        assert!(engine.seen.archived_at(a).is_none(), "SeenState must also keep reactivated A unarchived");
        assert_eq!(coord.active_lock_count(), 0, "unused archive key locks must be reclaimed (Finding 10)");

        // Finding 2 (PR #520): Pause a claimed handover worker BEFORE acquiring the key lock,
        // complete an explicit unarchive (`bump_epoch` + `with_key_lock` + `SeenState::set_archived(false)`),
        // then release the handover worker -> must return `Superseded` without calling the harness
        // or re-archiving `SeenState`!
        let mut exp_store = crate::origins::Store::default();
        let (_, exp_ab) = exp_store.record_move_phase(a, b, now, None, crate::origins::MovePhase::transferring(false, false, crate::origins::ArchiveState::Pending, false));
        let exp_ab = exp_ab.unwrap();
        io.save_origins(&exp_store);
        let claimed_epoch = coord.current_epoch(a);
        let harness_exp = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let harness_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (go_tx, go_rx) = channel();
        let coord_exp = Arc::clone(&coord);
        let ha_exp = Arc::clone(&harness_exp);
        let hc_exp = Arc::clone(&harness_calls);
        let a_exp = a.to_string();
        let delayed_worker = std::thread::spawn(move || {
            go_rx.recv().unwrap();
            coord_exp.archive_leg_serialized(
                exp_ab,
                &a_exp,
                claimed_epoch,
                &|_| Ok(true),
                &|_key, archived| {
                    hc_exp.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    ha_exp.store(archived, std::sync::atomic::Ordering::SeqCst);
                    Ok(None)
                },
                |_| {},
            )
        });
        // Explicit unarchive runs to completion first (mirroring `Handle::archive(a, false)`):
        coord.bump_epoch(a);
        coord.with_key_lock(a, || {
            harness_exp.store(false, std::sync::atomic::Ordering::SeqCst);
            engine.seen.set_archived(a, false, now + 60, false);
        });
        go_tx.send(()).unwrap();
        let delayed_res = delayed_worker.join().unwrap();
        assert_eq!(delayed_res, ArchiveOpResult::Superseded, "explicit unarchive must supersede delayed handover worker");
        assert_eq!(harness_calls.load(std::sync::atomic::Ordering::SeqCst), 0, "superseded handover worker must never touch harness");
        assert!(!harness_exp.load(std::sync::atomic::Ordering::SeqCst), "harness must remain unarchived");
        assert!(engine.on_finish_handover_archive_with(&mut io, exp_ab, a, claimed_epoch, delayed_res, t2 + Duration::from_secs(1)));
        assert!(engine.seen.archived_at(a).is_none(), "SeenState must remain unarchived after superseded handover completes");
        assert!(io.load_origins().pending_handovers().is_empty(), "superseded handover leg still finishes cleanly");
        assert_eq!(coord.active_lock_count(), 0);

        // Finding 3 (PR #520): Failed compensating unarchive (`Err`) AND harness-declined
        // compensating unarchive (`Ok(Some("busy"))`) both return `NeedsUnarchive`, persist
        // `SeenState::pending_unarchive` even after `A -> B` commits, retry with backoff, and
        // clear once the harness confirms `Ok(None)`!
        for declined in [false, true] {
            let check_calls = std::sync::atomic::AtomicUsize::new(0);
            let res = coord.archive_leg_serialized(
                exp_ab,
                a,
                coord.current_epoch(a),
                &|_| Ok(check_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0),
                &|_key, archived| {
                    if archived {
                        Ok(None)
                    } else if declined {
                        Ok(Some("busy".into()))
                    } else {
                        Err(anyhow::anyhow!("codex app-server down"))
                    }
                },
                |_| {},
            );
            assert_eq!(res, ArchiveOpResult::NeedsUnarchive, "failed/declined compensating unarchive must return NeedsUnarchive (declined={declined})");
        }
        let mut unarch_store = crate::origins::Store::default();
        let (_, unarch_ab) = unarch_store.record_move_phase(a, b, now, None, crate::origins::MovePhase::transferring(false, false, crate::origins::ArchiveState::Pending, false));
        let unarch_ab = unarch_ab.unwrap();
        unarch_store.record_move_with(b, a, now + 50, None, Some(false));
        io.save_origins(&unarch_store);
        let ep_unarch = io.current_key_epoch(a);
        assert!(engine.on_finish_handover_archive_with(&mut io, unarch_ab, a, ep_unarch, ArchiveOpResult::NeedsUnarchive, t2 + Duration::from_secs(2)));
        assert!(io.load_origins().pending_handovers().is_empty(), "A -> B commits without dropping pending unarchive");
        assert!(engine.seen.pending_unarchive.contains(a), "pending_unarchive must remain durably queued after leg commits");
        io.spawned_unarchives.clear();
        let tu0 = t2 + Duration::from_secs(3);
        engine.drain_pending_unarchives_with(&mut io, tu0);
        assert_eq!(io.spawned_unarchives.len(), 1);
        let (u_key, u_epoch) = io.spawned_unarchives.pop().unwrap();
        assert_eq!(u_key, a);
        // First recovery attempt fails -> keeps `pending_unarchive` and backs off.
        assert!(!engine.on_finish_pending_unarchive_with(&mut io, &u_key, u_epoch, false, tu0 + Duration::from_millis(10)));
        assert!(engine.seen.pending_unarchive.contains(a));
        engine.drain_pending_unarchives_with(&mut io, tu0 + Duration::from_secs(1));
        assert!(io.spawned_unarchives.is_empty(), "failed recovery unarchive must respect backoff");
        // After backoff elapses, second recovery attempt succeeds -> clears `pending_unarchive`!
        let tu1 = tu0 + HANDOVER_RETRY_BACKOFF + Duration::from_secs(1);
        engine.drain_pending_unarchives_with(&mut io, tu1);
        assert_eq!(io.spawned_unarchives.len(), 1);
        let (u_key2, u_epoch2) = io.spawned_unarchives.pop().unwrap();
        assert!(engine.on_finish_pending_unarchive_with(&mut io, &u_key2, u_epoch2, true, tu1 + Duration::from_millis(10)));
        assert!(!engine.seen.pending_unarchive.contains(a), "confirmed recovery unarchive must clear pending_unarchive");

        // Finding 4 (PR #520): Unreadable `origins.json` (`check_retire` returning `Err`) defers
        // BEFORE native archive (never touches harness) AND AFTER native archive (never runs
        // compensating unarchive on a still-retired source)!
        let called_before_err = std::sync::atomic::AtomicBool::new(false);
        let pre_err = coord.archive_leg_serialized(
            exp_ab,
            a,
            coord.current_epoch(a),
            &|_| Err(anyhow::anyhow!("corrupt origins.json")),
            &|_, _| {
                called_before_err.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(None)
            },
            |_| {},
        );
        assert_eq!(pre_err, ArchiveOpResult::Defer);
        assert!(!called_before_err.load(std::sync::atomic::Ordering::SeqCst), "unreadable origins.json before archive must defer without calling harness");
        let post_calls = std::sync::atomic::AtomicUsize::new(0);
        let unarchived_on_post_err = std::sync::atomic::AtomicBool::new(false);
        let post_err = coord.archive_leg_serialized(
            exp_ab,
            a,
            coord.current_epoch(a),
            &|_| {
                if post_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    Ok(true)
                } else {
                    Err(anyhow::anyhow!("origins.json unreadable between checks"))
                }
            },
            &|_, archived| {
                if !archived {
                    unarchived_on_post_err.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                Ok(None)
            },
            |_| {},
        );
        assert_eq!(post_err, ArchiveOpResult::Defer);
        assert!(!unarchived_on_post_err.load(std::sync::atomic::Ordering::SeqCst), "read failure between checks must defer without unarchiving a still-retired source");
        coord.with_keys_locked(&[a.to_string(), b.to_string()], || {});
        assert_eq!(coord.active_lock_count(), 0, "with_keys_locked must also reclaim unused locks");
        let _ = std::fs::remove_dir_all(&paused_dir);

        // 6c. Finding 3 (PR #516): `origins.json` write failure (`fail_begin_commit = true`) on
        //     revisited-source `A -> B` after `B -> A` MUST keep the transfer pending WITHOUT
        //     moving `A`'s pin/cards to `B`, archiving `A`, or closing `A`'s ACP worker!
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
        rt_store.record_move_with(b, a, now + 100, None, Some(false));
        io.save_origins(&rt_store);
        engine.seen.set_archived(a, false, now + 200, false);
        engine.seen.set_pinned(vec![a.into()]);
        io.closed_acp.clear();
        io.fail_begin_commit = true;
        let (fail_res, fail_pub) = engine.on_begin_hand_over_with(&mut io, a, b, Some(rt_ab), false, t2 + Duration::from_secs(2));
        assert!(matches!(fail_res, HandOverStart::Done(_)));
        assert!(!fail_pub);
        assert_eq!(engine.seen.pinned, vec![a], "failed begin_commit must NOT move A's pin to B");
        assert!(engine.seen.archived_at(a).is_none(), "failed begin_commit must NOT archive revisited A");
        assert!(!io.closed_acp.iter().any(|k| k == a), "failed begin_commit must NOT close ACP on revisited A");
        io.fail_begin_commit = false;

        // 6d. Finding 4 (PR #516) & Finding 5 (PR #520): On `A -> B (leg_1, archived) -> A -> B (leg_2, pending archive)`,
        //     a transient `begin_commit` failure while replaying `leg_1` MUST NOT drop `leg_1`,
        //     commit `leg_2` by endpoints, OR apply ANY ownership/archive/ACP side effects (pins,
        //     todos, boards, `archived_at`, or `closed_acp`)!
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
        io.fail_begin_commit = true;
        let abab_pending = io.load_origins().pending_handovers();
        assert_eq!(abab_pending.len(), 2);
        engine.drain_pending_handovers_with(&mut io, &board, &lanes, &abab_pending, t2 + Duration::from_secs(20));
        io.fail_begin_commit = false;
        let abab_after = io.load_origins().pending_handovers();
        assert_eq!(abab_after.len(), 2, "failed begin_commit on leg 1 must NEVER commit leg 2 by endpoints");
        assert_eq!(abab_after[0].leg_id, ab1);
        assert_eq!(abab_after[1].leg_id, ab2);
        assert_eq!(engine.seen.pinned, vec![a], "failed begin_commit must NOT move pin");
        assert!(engine.seen.archived_at(a).is_none(), "failed begin_commit must NOT archive from");
        assert!(io.closed_acp.is_empty(), "failed begin_commit must NOT close ACP");
        let boards_untouched: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&boards_path).unwrap()).unwrap();
        assert_eq!(boards_untouched["boards"][0]["added"], serde_json::json!([format!("session:{a}")]), "failed begin_commit must NOT move board cards");
        let todos_untouched: TodoStore = crate::store::read(&todos_path, "todos").unwrap().unwrap();
        assert_eq!(todos_untouched.todos[0].primary.as_ref().map(|p| p.session.as_str()), Some(a), "failed begin_commit must NOT move todos");

        // 6e. Finding 1 (PR #513) & Finding 6 (PR #516): Round trip `A -> B (from_skips = None) -> A`
        //     with revisited `A` now `ModeKind::Skips`:
        //     - With bypass `B` (`ModeKind::Skips`): `Escalates` (`safe_by_destination = false`)
        //     - With non-bypass `B` (`ModeKind::Asks`): `Safe` (`safe_by_destination = true`) AND
        //       accepted under the `origins` write lock (while source-based `Safe` is still rejected)!
        io.save_origins(&rt_store);
        let a_bypass = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: false }),
            ..Session::new(Harness::Claude, "one", "prod-a")
        };
        let b_asks = Session {
            mode: Some(SessionMode { kind: ModeKind::Asks, label: "Asks".into(), detail: String::new(), id: "asks".into(), expected: false }),
            ..Session::new(Harness::Codex, "two", "prod-b")
        };
        let rt_asks_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![a_bypass.clone(), b_asks.clone()])], ..Board::default() };
        let (asks_from_skips, asks_esc, asks_by_dst) = engine.leg_permission_verdict(&io, &rt_asks_board, &crate::archived::ArchivedIndex::default(), Some(rt_ab), a, b);
        assert_eq!(asks_from_skips, None);
        assert_eq!(asks_esc, Escalation::Safe, "unchanged non-bypass B makes A -> B Safe regardless of A's unknown old mode");
        assert!(asks_by_dst, "Safe verdict must record destination provenance");
        // Finding 8 (PR #520): On `A -> B -> A` recovery, B is ordinarily in `ArchivedIndex`
        // (outside `board.lanes`): consulting `archived` still yields `Safe` with destination provenance!
        let rt_board_only_a = Board { lanes: vec![crate::fixtures::lane("/r", vec![a_bypass.clone()])], ..Board::default() };
        let archived_with_b_asks = crate::archived::ArchivedIndex::from_board(&Board {
            lanes: vec![crate::fixtures::lane("/r", vec![Session { archived: true, ..b_asks }])],
            ..Board::default()
        });
        let (arch_from_skips, arch_esc, arch_by_dst) = engine.leg_permission_verdict(&io, &rt_board_only_a, &archived_with_b_asks, Some(rt_ab), a, b);
        assert_eq!(arch_from_skips, None);
        assert_eq!(arch_esc, Escalation::Safe, "archived non-bypass B in ArchivedIndex must still resolve A -> B Safe");
        assert!(arch_by_dst, "archived non-bypass B must record destination provenance");
        let mut dst_safe_store = rt_store.clone();
        dst_safe_store.record_move_with_source_phase(Some(rt_ab), a, b, now + 150, None, Some(false), None, true, crate::origins::MovePhase::transferring(true, true, crate::origins::ArchiveState::Pending, false));
        assert_eq!(dst_safe_store.chains[0].legs.iter().find(|l| l.id == rt_ab).unwrap().escalates, Some(false), "write lock must accept destination-proven Safe on unchanged B");
        let mut src_safe_store = rt_store.clone();
        src_safe_store.record_move_with_source_phase(Some(rt_ab), a, b, now + 150, None, Some(false), None, false, crate::origins::MovePhase::transferring(true, true, crate::origins::ArchiveState::Pending, false));
        assert_eq!(src_safe_store.chains[0].legs.iter().find(|l| l.id == rt_ab).unwrap().escalates, None, "write lock must still reject source-based Safe on revisited A");

        let b_bypass = Session {
            mode: Some(SessionMode { kind: ModeKind::Skips, label: "Bypass".into(), detail: String::new(), id: "bypass".into(), expected: false }),
            ..Session::new(Harness::Codex, "two", "prod-b")
        };
        let rt_board = Board { lanes: vec![crate::fixtures::lane("/r", vec![a_bypass, b_bypass])], ..Board::default() };
        engine.published.write().unwrap().board = Arc::new(rt_board.clone());
        let (rt_from_skips, rt_esc, rt_by_dst) = engine.leg_permission_verdict(&io, &rt_board, &crate::archived::ArchivedIndex::default(), Some(rt_ab), a, b);
        assert_eq!(rt_from_skips, None, "revisited A with absent departure from_skips must NOT read today's bypass mode");
        assert_eq!(rt_esc, Escalation::Escalates, "A (unknown departure) -> B (bypass) must escalate even though revisited A skips today");
        assert!(!rt_by_dst);

        engine.seen.set_archived(a, false, now + 200, false);
        engine.seen.set_pinned(vec![a.into()]);
        io.closed_acp.clear();
        io.spawned_archives.clear();
        let rt_pending = io.load_origins().pending_handovers();
        assert_eq!(rt_pending.len(), 1);
        assert!(!rt_pending[0].retire_source, "A returned as active head so A -> B must NOT retire A");
        assert!(!rt_pending[0].needs_archive(), "revisited A must NOT spawn native archive");
        // Delayed archive reply arriving after `B -> A` must NOT archive active `A`!
        let ep_rt = io.current_key_epoch(a);
        assert!(engine.on_finish_handover_archive_with(&mut io, rt_ab, a, ep_rt, ArchiveOpResult::Settled(crate::origins::ArchiveState::ArchivedInHarness), t2 + Duration::from_secs(25)));
        assert!(engine.seen.archived_at(a).is_none(), "delayed archive reply for A -> B must NOT archive currently active A");
        // Draining `A -> B` completes cleanly without archiving or closing active `A`!
        let rt_pending_after = io.load_origins().pending_handovers();
        engine.drain_pending_handovers_with(&mut io, &rt_board, &lanes, &rt_pending_after, t2 + Duration::from_secs(35));
        assert!(io.load_origins().pending_handovers().is_empty());
        assert!(engine.seen.archived_at(a).is_none(), "replaying A -> B after B -> A must NOT archive active A");
        assert_eq!(engine.seen.pinned, vec![a], "active A stays pinned");
        assert!(!io.closed_acp.iter().any(|k| k == a), "must NOT close ACP on currently active A");
        assert!(io.spawned_archives.is_empty(), "must NOT spawn native archive for active A");
        // And `origins.json` recorded `escalates = Some(true)` (never `Safe`) and `from_skips = None`!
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
        cfg.accounts.push(crate::config::AccountCfg { name: "safe".into(), harness: "claude".into(), home: "/tmp/no-home-safe".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None });
        cfg.accounts.push(crate::config::AccountCfg { name: "bypass".into(), harness: "claude".into(), home: "/tmp/no-home-bypass".into(), command: Some("claude --dangerously-skip-permissions".into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None });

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
        cfg.accounts.push(crate::config::AccountCfg { name: "custom-acp".into(), harness: "claude".into(), home: "/tmp/no-home-custom".into(), command: None, start: None, acp: Some("/usr/local/bin/custom-acp".into()), monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None });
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
}
