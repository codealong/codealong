//! Telling a session to carry on once what stopped its turn is over: a lost connection, unless
//! config.toml turns it off (`[sessions] continue_after_network_error`), its account's usage
//! limit, once the limit lifts (`[limits] continue_when_lifted`), its account's sign-in turned
//! down, once the account reads signed in again (`[sessions] continue_after_sign_in`), or
//! Codealong quitting, for a session Codealong runs itself (`[sessions] continue_after_restart`). A harness retries a request
//! that can't connect for only a few minutes of the Mac being awake, and with the lid closed the
//! Mac wakes for a few seconds every minute or two without DNS: the retries run out there, and the
//! session waits for a prompt when the lid opens (claude/transcript.rs `connection_lost_at`). A
//! usage limit stops a session until it lifts, hours or days away, by when one Codealong runs
//! itself has often lost its agent's process to a relaunch (`open_where_it_stopped`). A session
//! Codealong runs is its adapter's, a child of the app (acp.rs), so every relaunch cuts off the
//! turns it was taking: other sessions relaunch the app many times a day as they land their work.
//!
//! A sign-in is most often turned down because the harness's renewal of it failed, and another
//! process renews it moments later; else it waits on you to sign in (claude/transcript.rs
//! `signed_out_of`). Either way a running agent takes up the new one by itself, and only needs
//! telling to go on. That the account is signed in again is read from its usage, which is read
//! every couple of minutes with the account's sign-in: a read since the turn ended that wasn't
//! turned away for want of one says so.
//!
//! Every board the engine publishes is looked at for sessions here with such a turn
//! (`Session::connection_lost`, `Session::limit` and `Session::signed_out`, which the engine
//! marks `continues`, and `cut_off_here`). Once their API can be reached from here (the harness's
//! `api_address`, connected to for a moment), a few minutes after their limit lifted, once their
//! account reads signed in after the turn ended, or at once after a cut, each
//! is sent a message saying to carry on, as a message of yours from a window is (actions.rs
//! `session-send`), on a thread of its own, since connecting and sending take a moment. A cut-off
//! session isn't running, and the message picks it up again in a new process of its adapter. One
//! its harness's background service retired for sitting idle where it stopped is resumed with it,
//! out of sight (`tell`).
//!
//! A command or agents its turn left running don't put that off: the session counts as working
//! while it waits on them, but its turn is over, and nothing else goes on. One of them ending
//! begins its next turn at any moment, so what's about to be told is looked at once more
//! (`stands`).
//!
//! Each stop is answered once. A session stopped again straight after it was answered is answered
//! again, a few times in a row at most; then it's left for you, and a notice says so. A stop long
//! ago is left as it is, and so is a session waiting on you to answer a prompt (what's typed would
//! answer it). While the API can't be reached it's tried again every half minute; a send that
//! fails is tried again a little later, a few times.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use crate::automate::RetryBackoff;
use crate::engine::{Handle, Trouble};
use crate::model::{Board, Session, Usage};

/// A connection lost, or a limit lifted, longer ago than this is left as it is: you've seen it,
/// or it ended a turn that no longer matters. A night with the lid closed is well inside it.
pub(crate) const MAX_AGE_MS: i64 = 24 * 60 * 60_000;

/// How long after a limit lifts a session still stopped there is told to carry on. Claude Code
/// carries on by itself 30 to 90 seconds after (2.1.300's `autoContinueAtUsageLimit`, on by
/// default where Anthropic turns it on for the account; nothing in the transcript says whether
/// it will), and then has a turn under way and no limit, so it isn't told twice.
pub(crate) const LIFTED_GRACE_MS: i64 = 3 * 60_000;

/// A cut whose session last did something longer ago than this is left as it is: Codealong was
/// gone for a while (the Mac off overnight) and what it was doing may no longer matter, or the cut
/// came before Codealong told cuts to carry on (a helper whose session went on without it). A
/// relaunch is seconds.
const CUT_MAX_AGE_MS: i64 = 60 * 60_000;

/// A session stopped again within this long of being answered was stopped straight after.
const AGAIN_MS: i64 = 10 * 60_000;

/// How many answers in a row may each be stopped again straight after before it's left for you.
const AGAIN_MAX: u32 = 3;

/// How long after finding the API can't be reached it's tried again.
const OFFLINE_RETRY_MS: i64 = 30_000;

/// How many times a send is tried before it's given up on, and how long after a failed one it's
/// tried again: the first wait, doubled each time.
const TRIES: u32 = 4;
const RETRY_MS: i64 = 30_000;

/// How long a connection to the API is given to open.
const REACH_TIMEOUT: Duration = Duration::from_secs(5);

/// What stopped a session's turn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Why {
    /// A lost connection (`Session::connection_lost`).
    Connection,
    /// Its account's usage limit (`Session::limit`).
    Limit,
    /// Its account's sign-in turned down (`Session::signed_out`).
    SignIn,
    /// Codealong quitting, or its agent's process ending (`cut_off_here`).
    CutOff,
}

impl Why {
    /// What Codealong says to a session it tells to carry on.
    pub fn message(self) -> &'static str {
        match self {
            Why::Connection => "Your last turn ended when the API couldn't be reached (the machine slept or lost its connection); it can be again. Carry on where you left off.",
            Why::Limit => "Your last turn stopped at your account's usage limit, which has lifted. Carry on where you left off.",
            Why::SignIn => "Your last turn ended when your account's sign-in was turned down; it's signed in again. Carry on where you left off.",
            Why::CutOff => crate::start::CARRY_ON,
        }
    }

    /// How its message was worded before 2026-12-05, which conversations keep (`glance`).
    fn before(self) -> &'static str {
        match self {
            Why::Connection => "Your last turn ended because the API couldn't be reached (the machine slept or lost its connection). It can be reached again, so carry on where you left off.",
            Why::Limit => "Your last turn stopped at your account's usage limit, which has lifted now, so carry on where you left off.",
            Why::SignIn => "Your last turn ended because your account's sign-in was turned down. It's signed in again now, so carry on where you left off.",
            Why::CutOff => crate::start::CARRY_ON_BEFORE,
        }
    }

    /// What its message comes to on its card in the conversation (glance.rs).
    fn glance(self) -> &'static str {
        match self {
            Why::Connection => "Carry on · reconnected",
            Why::Limit => "Carry on · limit lifted",
            Why::SignIn => "Carry on · signed in",
            Why::CutOff => "Carry on · cut off",
        }
    }

    /// What stopped it, after its title.
    fn stopped(self) -> &'static str {
        match self {
            Why::Connection => "lost its connection",
            Why::Limit => "stopped at its usage limit",
            Why::SignIn => "was signed out",
            Why::CutOff => "was cut off partway",
        }
    }
}

/// Telling one session to carry on from what stopped it at `at`.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub session: String,
    pub at: i64,
    /// Interrupted hosted turn identity (`acp::cut_off_turn`) when `why == Why::CutOff`, so two
    /// distinct cuts sharing the same displayed `s.cut_off` (`s.last_activity`) don't deduplicate.
    pub cut_turn: Option<i64>,
    pub why: Why,
    /// Where its API is (`Adapter::api_address`), tried first after a lost connection.
    pub address: Option<&'static str>,
}

/// What's due on a board: sessions to tell, and the titles of those left for you just now, with
/// what stopped them.
#[derive(Debug, Default, PartialEq)]
pub struct Due {
    pub jobs: Vec<Job>,
    pub left: Vec<(String, Why)>,
}

impl Due {
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty() && self.left.is_empty()
    }
}

/// How a job went.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Went {
    Sent,
    /// Another caller (e.g. manual reply or Carry on) already claimed this cut: nothing sent.
    AlreadyGoing,
    /// It no longer stood where it stopped as it came to be told (`stands`), its next turn begun
    /// say: nothing sent.
    MovedOn,
    /// The API couldn't be reached: nothing was sent.
    Offline,
    Failed,
}

/// Where one session stands.
#[derive(Debug, Default)]
struct Run {
    /// The stop last seen (its displayed time).
    at: i64,
    /// The interrupted hosted turn's start timestamp (`acp::cut_off_turn`) when known.
    cut_turn: Option<i64>,
    /// It's been answered, or left for you.
    done: bool,
    /// A job for it is under way.
    sending: bool,
    /// Consecutive send failures and next retry time (ms).
    retry: RetryBackoff,
    /// When it was last answered.
    sent_at: Option<i64>,
    /// Answers in a row each lost again straight after.
    again: u32,
    /// Whether this stop was already counted as an immediate repeat in `again`, so an obsolete
    /// `Went::Sent` arriving after a newer stop was observed neither skips nor double-counts it.
    counted_again: bool,
}

/// What a message telling a session to carry on comes to on its card in the conversation
/// (glance.rs): what stopped it, in a few words. A conversation moved to another account with room
/// (start.rs `GO_ON`, bots/switch.rs `GO_ON_SIGNED_OUT`) carries on too.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    let line = [Why::Connection, Why::Limit, Why::SignIn, Why::CutOff].into_iter().find(|w| text == w.message() || text == w.before()).map(Why::glance).or_else(|| [crate::start::GO_ON, crate::bots::switch::GO_ON_SIGNED_OUT].contains(&text).then_some("Carry on · moved account"))?;
    Some(crate::glance::line(crate::glance::About::CarryOn, line))
}

/// A session Codealong runs itself whose turn was cut off partway by Codealong quitting or its
/// agent's process ending (acp.rs `overlay`), which Codealong tells to carry on while `[sessions]
/// continue_after_restart` is on: an automatic review by its round (autoreview.rs `Job::CarryOn`),
/// any other here (`owed`). One cut off in a terminal or another app is left for you: closing its
/// terminal may have been you.
pub fn cut_off_here(s: &Session) -> bool {
    s.moved_to.is_none() && s.hosted && !s.live && s.cut_off.is_some()
}

/// Whether a session a usage limit stopped is still open where it stopped, so that Codealong tells
/// it to carry on once the limit lifts (`[limits] continue_when_lifted`, which the engine marks on
/// its limit as `continues`): it runs, or Codealong runs it itself, or its harness's background
/// service does and retired it for sitting idle there, and you haven't archived it.
/// One Codealong runs stays open in Codealong when Codealong's server quits (another session's
/// relaunch, an update): its agent's process, a child of the server, ends with it, between turns
/// as well as in one, and a message picks it up again in a new one (acp.rs `send`). A limit lasts
/// hours, so without this one was hardly ever still running when its limit lifted (2026-11-14:
/// stopped at 4:24 PM, the server relaunched at 5:34, the limit lifted at 10, and nothing told
/// it). A Claude Code background job's process ends by itself too, an hour or eight after its
/// last turn (`Session::retired`; 2026-12-30: two stopped on a sign-in that ran out overnight, and
/// an hour later the notice no longer said they'd be carried on). One that stopped in a terminal
/// or another app and isn't running, or a job you stopped, is left for you: closing it may have
/// been you.
pub fn open_where_it_stopped(s: &Session) -> bool {
    s.moved_to.is_none() && (s.live || ((s.hosted || s.retired) && !s.archived))
}

/// What `s` is owed at `now` (ms), when anything: what stopped it and when, and where its API is
/// to try first. A cut, while `cut_offs` (`[sessions] continue_after_restart`) is on, is owed an
/// answer at once, in the hour after (`CUT_MAX_AGE_MS`); a lost connection at once, in the day
/// after; a sign-in once `usage` says its account is signed in again (`signed_in_since`), in the
/// day after; a limit once it's lifted and Claude Code's own carrying on has had time to show
/// (`LIFTED_GRACE_MS`), in the day after that. Only a cut, or a lost connection, a limit or a
/// sign-in of a session still open where it stopped (`open_where_it_stopped`), is owed to a session
/// that isn't running, which the answer picks up again. One Codealong runs stops running when its
/// adapter retires idle, which a turn ended by a lost connection lets it do (2026-12-08: two
/// sessions lost theirs overnight, the adapter retired as their turns ended, and nothing told
/// them to go on).
fn owed(s: &Session, usage: &[Usage], now: i64, cut_offs: bool, ended_with_server: Option<i64>) -> Option<(Why, i64, Option<&'static str>)> {
    let ours = cut_off_here(s) || (!s.live && s.cut_off.zip(ended_with_server).is_some_and(|(cut, ended)| cut <= ended));
    if cut_offs && ours && s.helper.as_ref().is_none_or(|h| h.pr.is_none()) {
        let at = s.cut_off?;
        return (now - at <= CUT_MAX_AGE_MS).then_some((Why::CutOff, at, None));
    }
    if !open_where_it_stopped(s) {
        return None;
    }
    if let Some(lost) = s.connection_lost.as_ref().filter(|l| l.continues && now - l.at <= MAX_AGE_MS) {
        let address = crate::harness::adapter(s.harness).api_address()?;
        return Some((Why::Connection, lost.at, Some(address)));
    }
    if let Some(out) = s.signed_out.as_ref().filter(|o| o.continues && now - o.at <= MAX_AGE_MS) {
        return signed_in_since(usage, &s.account, out.at).then_some((Why::SignIn, out.at, None));
    }
    let limit = s.limit.as_ref().filter(|l| l.continues)?;
    let lifted = limit.resets_at? + LIFTED_GRACE_MS;
    (now >= lifted && now - lifted <= MAX_AGE_MS).then_some((Why::Limit, limit.at, None))
}

/// Whether `usage` says `account` is signed in since `at` (ms): its usage was read after then with
/// the account's sign-in, and wasn't turned away for want of one. A read that failed for another
/// reason keeps the time of the last good one (engine/polls.rs `keep_last_good`), so it says nothing.
pub(crate) fn signed_in_since(usage: &[Usage], account: &str, at: i64) -> bool {
    usage.iter().any(|u| u.account == account && !u.needs_sign_in && u.as_of.is_some_and(|t| t > at))
}

/// The sessions on `board` whose limit has lifted long enough at `now` to be carried on
/// (`owed`). Nothing the windows get says so, and it comes with time alone, so the board's hash
/// takes it in (engine/publish.rs `board_hash`): the board that's composed then goes out, and `due` runs
/// on it.
pub fn lifted(board: &Board, now: i64) -> Vec<String> {
    board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| matches!(owed(s, &board.usage, now, false, None), Some((Why::Limit, ..)))).map(|s| s.key.clone()).collect()
}

/// Hosted cut-off sessions on `board` paired with their interrupted turn identity, whether a
/// pre-dispatch recovery just aborted, and whether account cleanup is currently blocking recovery,
/// hashed into `engine/publish.rs::board_hash` so a second cut, aborted recovery, or cleanup
/// settlement on an otherwise unchanged board still publishes a new board and wakes `Continuer`
/// and `autoreview::Reviewer`.
pub fn cut_turns(board: &Board) -> Vec<(String, Option<i64>, bool, bool)> {
    board
        .lanes
        .iter()
        .filter(|l| l.device.is_none())
        .flat_map(|l| &l.sessions)
        .filter(|s| s.hosted && s.cut_off.is_some())
        .map(|s| (s.key.clone(), crate::acp::cut_off_turn(&s.key), crate::acp::has_carry_on_aborted(&s.key), !s.account.is_empty() && crate::procs::is_cleanup_blocked(&s.account)))
        .collect()
}

/// Where each session that stopped stands, so each stop is answered once.
pub struct Continuer {
    runs: HashMap<String, Run>,
    /// One DNS check per API while a local session waits for it. The notice is shared.
    dns: BTreeMap<&'static str, Lookup>,
    shown: Option<&'static str>,
    /// Sessions that ended with the last server's terminals, and when this server took over from it
    /// (`ended_with_server`).
    ended: HashMap<String, i64>,
    /// Whether a session Codealong runs is still in a turn its adapter hasn't settled
    /// (`acp::taking_turn`), whatever the board says.
    in_turn: fn(&Session) -> bool,
    /// Whether an acknowledged hosted `carry_on` aborted before dispatching `session/prompt`
    /// (`acp::take_carry_on_aborted`), so `Continuer` re-schedules a retry instead of staying done.
    carry_on_aborted: fn(&str) -> bool,
    /// Exact interrupted turn identity for a hosted cut-off (`acp::cut_off_turn`), so two distinct
    /// cuts sharing the same displayed `s.last_activity` are each dispatched once.
    cut_turn: fn(&str) -> Option<i64>,
    /// Whether automatic cut-off continuation for `account` is gated by a pending adapter cleanup
    /// (`procs::is_cleanup_blocked`).
    cleanup_blocked: fn(&str) -> bool,
    /// Whether a session's bot is moving it off its signed-out account now (`agentmove::leaving`).
    leaving: fn(&str) -> bool,
    /// Follow-up wake timer so retry deadlines fire even when no new board is published.
    wake: crate::automate::WakeTimer,
}

impl Default for Continuer {
    fn default() -> Self {
        Continuer {
            runs: HashMap::new(),
            dns: BTreeMap::new(),
            shown: None,
            ended: HashMap::new(),
            in_turn: crate::acp::taking_turn,
            carry_on_aborted: crate::acp::take_carry_on_aborted,
            cut_turn: crate::acp::cut_off_turn,
            cleanup_blocked: crate::procs::is_cleanup_blocked,
            leaving: crate::agentmove::leaving,
            wake: crate::automate::WakeTimer::default(),
        }
    }
}

impl Continuer {
    /// What's due at `now` (ms): each session here whose last turn a lost connection, a limit that
    /// has lifted, a sign-in its account has again or a cut (with `cut_offs` on) stopped (`owed`) and that Codealong is to carry on,
    /// unless it's been answered, waits on you, is in a turn Codealong's adapter hasn't settled
    /// (`in_turn`), has a job under way or a wait that isn't over, or is being moved off its signed-out account by its bot (`leaving`). A
    /// session the board no longer lists is forgotten; one that stopped running and came back
    /// keeps its answers, so no stop is answered twice. They're kept only while the app runs, so
    /// a cut by each relaunch is answered afresh.
    /// Sessions that lived in a terminal of Codealong's and ended with the last server, which this
    /// one took over from at `at` (terminals.rs `ended_with_server`): Codealong cut them off, not
    /// you, so one cut off partway then is owed an answer as one it runs itself is. A cut after
    /// `at` (its terminal closed later) is yours again.
    pub fn ended_with_server(&mut self, keys: Vec<String>, at: i64) {
        self.ended.extend(keys.into_iter().map(|k| (k, at)));
    }

    pub fn due(&mut self, board: &Board, now: i64, cut_offs: bool) -> Due {
        self.wake.observe(board.rev);
        let here: Vec<&Session> = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none()).collect();
        let listed: HashSet<&str> = here.iter().map(|s| s.key.as_str()).collect();
        self.runs.retain(|k, r| r.sending || listed.contains(k.as_str()));
        let mut due = Due::default();
        let mut waiting = BTreeMap::new();
        let mut next_wake: Option<i64> = None;
        let in_turn = self.in_turn;
        let carry_on_aborted = self.carry_on_aborted;
        let cut_turn_of = self.cut_turn;
        let cleanup_blocked = self.cleanup_blocked;
        let leaving = self.leaving;
        for s in here {
            if s.archived || s.moved_to.is_some() || board.automation_blocked(&s.key) {
                continue;
            }
            let Some((why, at, address)) = owed(s, &board.usage, now, cut_offs, self.ended.get(&s.key).copied()) else { continue };
            if why == Why::CutOff && s.hosted && !s.account.is_empty() && cleanup_blocked(&s.account) {
                continue;
            }
            let cut_turn = (why == Why::CutOff).then(|| cut_turn_of(&s.key)).flatten();
            let run = self.runs.entry(s.key.clone()).or_default();
            let new_cut_turn = cut_turn.is_some() && run.cut_turn != cut_turn;
            if run.at != at || new_cut_turn {
                // A stop not seen before: stopped again straight after the last answer, or afresh.
                // Use the later of displayed activity `at` and known turn start `cut_turn` as the
                // interruption lower bound so neither a long productive turn nor stale transcript
                // activity after a later turn start falsely counts as an immediate repeat.
                let interrupted_at = cut_turn.map_or(at, |ct| at.max(ct));
                let (again, counted_again) = if run.sending {
                    // Previous job is still in flight; defer repeat accounting until `told_at`
                    // reports whether that attempt actually sent and when it started.
                    (run.again, false)
                } else if run.sent_at.take().is_some_and(|t| (0..=AGAIN_MS).contains(&(interrupted_at - t))) {
                    (run.again + 1, true)
                } else {
                    (0, false)
                };
                *run = Run {
                    at,
                    cut_turn,
                    sending: run.sending,
                    sent_at: None,
                    again,
                    counted_again,
                    ..Run::default()
                };
                if run.again >= AGAIN_MAX {
                    run.done = true;
                    due.left.push((s.title.clone(), why));
                }
            } else if why == Why::CutOff && run.done && carry_on_aborted(&s.key) {
                // The worker aborted pre-dispatch (e.g. `commit_turn_start` failed or adapter
                // exited in `ready_model`) after `carry_on` already returned `Sent`: reopen with
                // bounded retry backoff instead of leaving this cut permanently marked done.
                run.done = !run.retry.fail(now, RETRY_MS, None, TRIES);
            }
            if !run.done && run.again >= AGAIN_MAX {
                run.done = true;
                due.left.push((s.title.clone(), why));
            }
            if run.done || crate::send::waits_on_you(s) {
                continue;
            }
            if let Some(a) = address {
                waiting.entry(a).or_insert_with(|| self.dns.remove(a).unwrap_or_default());
            }
            if !run.sending && run.retry.is_waiting(now) {
                next_wake = Some(next_wake.map_or(run.retry.next_at, |w| w.min(run.retry.next_at)));
            }
            if run.sending || run.retry.is_waiting(now) {
                continue;
            }
            // One whose turn its adapter hasn't settled takes a message only once that turn is over
            // (acp.rs `send` queues it), and each server it outlives would queue one more: on
            // 2026-12-02 a turn left open by a lost connection overnight took 17 in a row as it
            // closed. It's told once its turn is over, if it still stands where it stopped.
            if in_turn(s) {
                continue;
            }
            // Its bot is moving it to another account: told here too, it would go on in both. It's
            // looked at again shortly, for a move that didn't go.
            if why == Why::SignIn && leaving(&s.key) {
                next_wake = Some(next_wake.map_or(now + OFFLINE_RETRY_MS, |w| w.min(now + OFFLINE_RETRY_MS)));
                continue;
            }
            run.sending = true;
            due.jobs.push(Job { session: s.key.clone(), at, cut_turn, why, address });
        }
        self.dns = waiting;
        self.wake.schedule(next_wake);
        due.jobs.sort_by(|a, b| a.session.cmp(&b.session));
        due
    }

    /// Earliest timestamp (ms) when a waiting retry needs another look even if no board changes.
    pub fn wake(&mut self) -> Option<i64> {
        self.wake.take_wake()
    }

    /// Runs `due` when the wake timer scheduled for `at` fires on `board` at `now` (unless a newer
    /// board already superseded it), returning the due work and the next wake timestamp.
    pub fn woke(&mut self, at: i64, board: &Board, now: i64, cut_offs: bool) -> (Due, Option<i64>) {
        let due = if self.wake.on_woke(at, board.rev) { self.due(board, now, cut_offs) } else { Due::default() };
        (due, self.wake())
    }

    /// How a job went, at `now` (ms): sent, it's answered; the API out of reach, it's tried
    /// again shortly; a send that failed, later, unless it's failed too often. Whether it will be.
    #[cfg(test)]
    pub fn told(&mut self, job: &Job, went: Went, now: i64) -> bool {
        self.told_at(job, went, now, now)
    }

    /// As `told`, using `started_at` (when the worker began this session's send attempt) for
    /// `AGAIN_MS` repeat accounting in both matching and obsolete completion paths and `now` (when
    /// the attempt finished) for retry scheduling.
    pub fn told_at(&mut self, job: &Job, went: Went, started_at: i64, now: i64) -> bool {
        let Some(run) = self.runs.get_mut(&job.session) else { return false };
        run.sending = false;
        if run.at != job.at || run.cut_turn != job.cut_turn {
            if !run.counted_again {
                let interrupted_at = run.cut_turn.map_or(run.at, |ct| run.at.max(ct));
                if went == Went::Sent && (0..=AGAIN_MS).contains(&(interrupted_at - started_at)) {
                    run.again += 1;
                    run.counted_again = true;
                } else {
                    run.again = 0;
                }
            }
            if !run.done {
                self.wake.schedule_at(run.retry.next_at.max(now));
            }
            return false;
        }
        match went {
            Went::Sent => {
                if job.why == Why::CutOff && (self.carry_on_aborted)(&job.session) {
                    if !run.retry.fail(now, RETRY_MS, None, TRIES) {
                        run.done = true;
                        return false;
                    }
                    let next_at = run.retry.next_at;
                    self.wake.schedule_at(next_at);
                    return true;
                }
                run.sent_at = Some(started_at);
                run.done = true;
                false
            }
            Went::AlreadyGoing => {
                if job.why == Why::CutOff && (self.carry_on_aborted)(&job.session) {
                    if !run.retry.fail(now, RETRY_MS, None, TRIES) {
                        run.done = true;
                        return false;
                    }
                    let next_at = run.retry.next_at;
                    self.wake.schedule_at(next_at);
                    return true;
                }
                run.done = true;
                false
            }
            // Looked at again shortly, for a turn that began and went without a word: one that said
            // something leaves this stop behind it, and nothing is owed then.
            Went::Offline | Went::MovedOn => {
                run.retry.delay(now, OFFLINE_RETRY_MS);
                let next_at = run.retry.next_at;
                self.wake.schedule_at(next_at);
                true
            }
            Went::Failed => {
                if !run.retry.fail(now, RETRY_MS, None, TRIES) {
                    run.done = true;
                    return false;
                }
                let next_at = run.retry.next_at;
                self.wake.schedule_at(next_at);
                true
            }
        }
    }
}

/// A short loss of DNS on wake needs no intervention. Only compare after a second failure
/// at least one reconnect interval later, however many sessions tried at the same time.
#[derive(Clone, Copy, Default)]
struct Lookup {
    missing_since: Option<i64>,
    mismatch: bool,
}

impl Lookup {
    fn checked(self, now: i64, resolved: bool, direct: impl FnOnce() -> bool) -> Self {
        if resolved {
            return Self::default();
        }
        let since = self.missing_since.unwrap_or(now);
        Self { missing_since: Some(since), mismatch: now - since >= OFFLINE_RETRY_MS && direct() }
    }
}

impl Continuer {
    /// Also called on board changes so archiving the last waiting session clears the notice
    /// even when there are no more jobs. The channel send never waits on the engine.
    pub(crate) fn report_dns(&mut self, engine: &Handle) {
        let address = self.dns.iter().find_map(|(&a, lookup)| lookup.mismatch.then_some(a));
        if address == self.shown {
            return;
        }
        self.shown = address;
        let result = match address {
            Some(a) => {
                let host = a.split(':').next().unwrap_or(a);
                Err(format!("This Mac can’t find {host}, but a direct DNS lookup can. Flushing the cache for all apps may help. macOS may ask for an administrator password. Codealong keeps retrying."))
            }
            None => Ok(()),
        };
        engine.went(Trouble::Dns, result);
    }
}

/// None when the system lookup failed. A TCP timeout or refusal isn't a DNS problem.
fn reachable(address: &str) -> Option<bool> {
    use std::net::ToSocketAddrs;
    let mut found = address.to_socket_addrs().ok()?.peekable();
    found.peek()?;
    Some(found.any(|a| std::net::TcpStream::connect_timeout(&a, REACH_TIMEOUT).is_ok()))
}

fn probe(engine: &Handle, continuer: &Mutex<Continuer>, address: &str) -> bool {
    let result = reachable(address);
    if crate::os::is_macos() {
        let previous = continuer.lock().unwrap_or_else(|e| e.into_inner()).dns.get(address).copied();
        if let Some(previous) = previous {
            // Neither the system lookup nor dig may hold up the next board.
            let checked = previous.checked(crate::util::now_ms(), result.is_some(), || crate::os::dns::answers(address));
            let mut c = continuer.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(current) = c.dns.get_mut(address) {
                *current = checked;
                c.report_dns(engine);
            }
        }
    }
    result == Some(true)
}

/// Whether the session `job` is for still stands where it stopped, on the latest `board`. Since it
/// came due the API was tried, which can take seconds, and the jobs before it were sent: in that
/// time a command its turn left running may have ended and begun its next turn, or you may have
/// sent it something, or its bot begun to move it off its signed-out account. A cut is claimed as
/// it's told instead (`send::tell_cut_off`).
fn stands(board: &Board, job: &Job, now: i64) -> bool {
    job.why == Why::CutOff
        || !(job.why == Why::SignIn && crate::agentmove::leaving(&job.session))
            && board.session(&job.session).is_some_and(|(_, s)| {
            !s.archived && !crate::send::waits_on_you(s) && !crate::acp::begun_a_turn(s) && matches!(owed(s, &board.usage, now, false, None), Some((why, at, _)) if (why, at) == (job.why, job.at))
        })
}

/// Tells the session `key` to carry on after `why`, as `send::tell` tells any session. One its
/// harness's background service retired where it stopped (`Session::retired`) is resumed with the
/// message out of sight, as a PR's news resumes one (`send::tell_waking`), and where it goes on as
/// a copy, that takes its place.
fn tell(engine: &Handle, key: &str, why: Why) -> anyhow::Result<()> {
    if !engine.read(|b| b.session(key).is_some_and(|(_, s)| s.retired)) {
        return crate::send::tell(engine, key, why.message()).map(|_| ());
    }
    let resumed = crate::send::tell_waking(engine, key, why.message())?.ok_or_else(|| anyhow::anyhow!("it can't be resumed in the background"))?;
    if let Some(copy) = resumed.key.filter(|k| k != key) {
        crate::actions::hand_over(engine, key, &copy);
    }
    Ok(())
}

/// Says who was left for you, then does each job: tries the API's address after a lost
/// connection (once for the jobs that share it), and sends the session the message as a window's
/// send does; tells `continuer` how each went, and the engine, which says so in a notice when
/// something didn't go.
pub fn send_now(engine: &Handle, continuer: &Mutex<Continuer>, due: Due) {
    let mut said: Vec<String> = due.left.iter().map(|(t, why)| format!("“{t}” {} again each time it was told to carry on, so it's left for you.", why.stopped())).collect();
    let mut reached: HashMap<&str, bool> = HashMap::new();
    for job in due.jobs {
        let started_at = crate::util::now_ms();
        let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if job.address.is_some_and(|a| !*reached.entry(a).or_insert_with(|| probe(engine, continuer, a))) {
                return Ok(Went::Offline);
            }
            if !engine.read(|b| stands(b, &job, crate::util::now_ms())) {
                return Ok(Went::MovedOn);
            }
            match job.why {
                Why::CutOff => crate::send::tell_cut_off(engine, &job.session, job.at)
                    .map(|sent| if sent { Went::Sent } else { Went::AlreadyGoing })
                    .map_err(|e| format!("{e:#}")),
                why => tell(engine, &job.session, why).map(|_| Went::Sent).map_err(|e| format!("{e:#}")),
            }
        }))
        .unwrap_or_else(|_| Err("telling it stopped partway".to_string()));
        let finished_at = crate::util::now_ms();
        let again = continuer.lock().unwrap_or_else(|e| e.into_inner()).told_at(&job, *went.as_ref().unwrap_or(&Went::Failed), started_at, finished_at);
        if let Err(e) = went {
            let title = engine.read(|b| b.session(&job.session).map(|(_, s)| s.title.clone())).unwrap_or_else(|| job.session.clone());
            let then = if again { " Codealong tries again in a minute or two." } else { "" };
            said.push(format!("“{title}” {}, and telling it to carry on didn't work: {e}.{then}", job.why.stopped()));
        }
    }
    engine.went(Trouble::Reconnect, if said.is_empty() { Ok(()) } else { Err(said.join(" ")) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ConnectionLost, Harness, SessionLimit, SignedOut, Status};

    #[test]
    fn a_carry_on_reads_back_as_what_stopped_it() {
        let line = |text: &str| glance(text).map(|g| (g.about, g.words()));
        assert_eq!(line(Why::Limit.message()), Some((crate::glance::About::CarryOn, "Carry on · limit lifted".into())));
        assert_eq!(line(Why::Connection.message()), Some((crate::glance::About::CarryOn, "Carry on · reconnected".into())));
        assert_eq!(line(Why::SignIn.message()), Some((crate::glance::About::CarryOn, "Carry on · signed in".into())));
        assert_eq!(line(Why::CutOff.message()), Some((crate::glance::About::CarryOn, "Carry on · cut off".into())));
        assert_eq!(line(crate::start::GO_ON).unwrap().1, "Carry on · moved account");
        assert_eq!(line(crate::bots::switch::GO_ON_SIGNED_OUT).unwrap().1, "Carry on · moved account");
        assert_eq!(line("Something else."), None);
    }

    const NOW: i64 = 1_800_000_000_000;
    const A: &str = "claude:claude:a";
    const B: &str = "claude:claude:b";

    fn lost(key: &str, at: i64) -> Session {
        Session { live: true, status: Status::Unread, title: key.rsplit(':').next().unwrap().into(), connection_lost: Some(ConnectionLost { at, continues: true }), ..crate::fixtures::session(key) }
    }

    /// A session stopped at its limit at `at`, which lifts at `lifts`.
    fn limited(key: &str, at: i64, lifts: i64) -> Session {
        let limit = SessionLimit { at, resets_at: Some(lifts), continues: true, ..SessionLimit::default() };
        Session { live: true, status: Status::Error, title: key.rsplit(':').next().unwrap().into(), limit: Some(limit), ..crate::fixtures::session(key) }
    }

    /// A session Codealong runs whose turn was cut off, its last doing at `at`.
    fn cut(key: &str, at: i64) -> Session {
        Session { hosted: true, live: false, status: Status::Error, title: key.rsplit(':').next().unwrap().into(), cut_off: Some(at), ..crate::fixtures::session(key) }
    }

    /// A session whose account's sign-in was turned down at `at`.
    fn signed_out(key: &str, at: i64) -> Session {
        let out = SignedOut { at, said: "OAuth token revoked · Please run /login".into(), continues: true, ..Default::default() };
        Session { live: true, status: Status::Unread, title: key.rsplit(':').next().unwrap().into(), signed_out: Some(out), ..crate::fixtures::session(key) }
    }

    /// The account `claude`'s usage, read at `as_of`, signed in or not.
    fn read(as_of: i64, signed_in: bool) -> Usage {
        Usage { account: "claude".into(), harness: Harness::Claude, plan: None, meters: Vec::new(), as_of: Some(as_of), error: None, needs_sign_in: !signed_in, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }
    }

    fn board(sessions: Vec<Session>) -> Board {
        Board { lanes: vec![crate::fixtures::lane("/work", sessions)], ..Board::default() }
    }

    fn keys(due: &Due) -> Vec<&str> {
        due.jobs.iter().map(|j| j.session.as_str()).collect()
    }

    #[test]
    fn provider_flags_block_every_kind_of_automatic_recovery() {
        let mut sessions = vec![lost(A, NOW - 1_000), limited(B, NOW - 600_000, NOW - 300_000), cut("claude:claude:cut", NOW - 1_000)];
        for s in &mut sessions { s.flagged = true; }
        let mut b = board(sessions);
        assert!(Continuer::default().due(&b, NOW, true).jobs.is_empty());
        b.sessions.block_flagged_sessions = false;
        assert_eq!(Continuer::default().due(&b, NOW, true).jobs.len(), 3);
    }

    /// A session cut off in a terminal is left for you, who may have closed it, unless it lived in a
    /// terminal of Codealong's that ended with the last server: then Codealong cut it off, and
    /// carries it on as one it runs itself, while `continue_after_restart` is on.
    #[test]
    fn a_session_cut_off_with_codealongs_terminals_is_carried_on() {
        let in_terminal = |key: &str| Session { hosted: false, ..cut(key, NOW - 1_000) };
        let b = board(vec![in_terminal(A), in_terminal(B)]);
        assert!(Continuer::default().due(&b, NOW, true).jobs.is_empty(), "closing a terminal may have been you");
        let mut c = Continuer::default();
        c.ended_with_server(vec![A.into()], NOW - 500);
        let due = c.due(&b, NOW, true);
        assert_eq!(due.jobs, vec![Job { session: A.into(), at: NOW - 1_000, cut_turn: None, why: Why::CutOff, address: None }]);
        let mut off = Continuer::default();
        off.ended_with_server(vec![A.into()], NOW - 500);
        assert!(off.due(&b, NOW, false).jobs.is_empty(), "not with continue_after_restart off");
        let idle = Session { cut_off: None, ..in_terminal(A) };
        let mut quiet = Continuer::default();
        quiet.ended_with_server(vec![A.into()], NOW - 500);
        assert!(quiet.due(&board(vec![idle]), NOW, true).jobs.is_empty(), "one that wasn't partway through a turn is left as it is");
        // Carried on, then its terminal closed partway through a later turn: that was you.
        let mut later = Continuer::default();
        later.ended_with_server(vec![A.into()], NOW - 5_000);
        assert!(later.due(&b, NOW, true).jobs.is_empty(), "a cut after this server took over isn't Codealong's");
    }

    #[test]
    fn a_lost_connection_is_answered_once_it_can_be_reached() {
        let mut c = Continuer::default();
        let b = board(vec![lost(A, NOW - 60_000), Session { live: true, ..crate::fixtures::session(B) }]);
        let due = c.due(&b, NOW, true);
        assert_eq!(due.jobs, vec![Job { session: A.into(), at: NOW - 60_000, cut_turn: None, why: Why::Connection, address: Some("api.anthropic.com:443") }]);
        assert!(c.due(&b, NOW, true).is_empty(), "under way");
        // Out of reach: nothing sent, tried again in half a minute.
        assert!(c.told(&due.jobs[0], Went::Offline, NOW));
        assert!(c.due(&b, NOW + 1_000, true).is_empty());
        let again = c.due(&b, NOW + OFFLINE_RETRY_MS, true);
        assert_eq!(keys(&again), [A]);
        assert!(!c.told(&again.jobs[0], Went::Sent, NOW + OFFLINE_RETRY_MS));
        assert!(c.due(&b, NOW + 10 * OFFLINE_RETRY_MS, true).is_empty(), "answered once");
    }

    /// A session Codealong runs whose turn its adapter hasn't settled (one a lost connection left
    /// open overnight) would only queue the message behind that turn, one more from each server
    /// it outlived, all of them coming as the turn closed: it's told once the turn is over.
    #[test]
    fn a_session_still_in_its_adapters_turn_is_told_once_the_turn_is_over() {
        let b = board(vec![Session { hosted: true, ..lost(A, NOW - 60_000) }, lost(B, NOW - 60_000)]);
        let mut c = Continuer { in_turn: |s| s.key == A, ..Continuer::default() };
        assert_eq!(keys(&c.due(&b, NOW, true)), [B], "A's turn is still open");
        assert!(c.due(&b, NOW + 10 * OFFLINE_RETRY_MS, true).jobs.is_empty(), "nor later while it stays open");
        c.in_turn = |_| false;
        let due = c.due(&b, NOW + 11 * OFFLINE_RETRY_MS, true);
        assert_eq!(keys(&due), [A]);
        assert!(!c.told(&due.jobs[0], Went::Sent, NOW + 11 * OFFLINE_RETRY_MS));
        assert!(c.due(&b, NOW + 12 * OFFLINE_RETRY_MS, true).jobs.is_empty(), "answered once");
    }

    /// Its command ended as the API was tried, and began its next turn: told then too, it would hear
    /// of the same stop twice, the second time in the middle of a turn.
    #[test]
    fn a_session_whose_next_turn_began_as_the_api_was_tried_isnt_told() {
        let waits = |s: Session| Session { status: Status::Working, background: Some("npm run build".into()), ..s };
        let mut c = Continuer::default();
        let due = c.due(&board(vec![waits(lost(A, NOW - 60_000))]), NOW, true);
        assert_eq!(keys(&due), [A], "waiting on a command isn't a turn");
        let job = &due.jobs[0];
        assert!(stands(&board(vec![waits(lost(A, NOW - 60_000))]), job, NOW));
        let begun = board(vec![Session { status: Status::Working, connection_lost: None, ..lost(A, NOW - 60_000) }]);
        assert!(!stands(&begun, job, NOW));
        assert!(!stands(&board(vec![waits(lost(A, NOW - 1_000))]), job, NOW), "stopped again since, which is a stop of its own");
        assert!(!stands(&board(vec![Session { archived: true, ..waits(lost(A, NOW - 60_000)) }]), job, NOW));
        assert!(!stands(&board(vec![]), job, NOW));
        // Nothing went. The turn it took says the stop is behind it; one that said nothing leaves
        // it owed, and it's told then, once.
        assert!(c.told(job, Went::MovedOn, NOW));
        assert_eq!(c.wake(), Some(NOW + OFFLINE_RETRY_MS));
        assert!(c.due(&begun, NOW + OFFLINE_RETRY_MS, true).is_empty());
        let still = board(vec![waits(lost(A, NOW - 60_000))]);
        let again = c.due(&still, NOW + 2 * OFFLINE_RETRY_MS, true);
        assert_eq!(keys(&again), [A]);
        c.told(&again.jobs[0], Went::Sent, NOW + 2 * OFFLINE_RETRY_MS);
        // The command ending later, its turn or none, finds the stop answered.
        assert!(c.due(&still, NOW + 3 * OFFLINE_RETRY_MS, true).is_empty());
        assert!(c.due(&board(vec![lost(A, NOW - 60_000)]), NOW + 4 * OFFLINE_RETRY_MS, true).is_empty());
    }

    #[test]
    fn only_what_codealong_is_to_carry_on_and_runs_here_now() {
        use crate::model::DeviceTag;
        let mut c = Continuer::default();
        let off = Session { connection_lost: Some(ConnectionLost { at: NOW, continues: false }), ..lost(A, NOW) };
        let stopped = Session { live: false, ..lost(A, NOW) };
        let archived = Session { archived: true, ..lost(A, NOW) };
        let old = lost(A, NOW - MAX_AGE_MS - 1);
        let waits = Session { status: Status::Needs, ..lost(A, NOW) };
        for s in [off, stopped, archived, old, waits] {
            assert!(c.due(&board(vec![s.clone()]), NOW, true).is_empty(), "{s:?}");
        }
        let mut elsewhere = board(vec![lost(A, NOW)]);
        elsewhere.lanes[0].device = Some(DeviceTag { name: "Studio".into(), short: "st".into(), color: "blue".into(), online: true, last_seen: None });
        assert!(c.due(&elsewhere, NOW, true).is_empty());
        assert!(c.dns.is_empty(), "no DNS checks for a different device");
        // A harness that doesn't say where its API is isn't carried on.
        let cursor = Session { harness: crate::model::Harness::Cursor, ..lost("cursor:cursor:c", NOW) };
        assert!(c.due(&board(vec![cursor]), NOW, true).is_empty());
        // One Codealong runs on Codex is, though nothing of its own runs between turns.
        let codex = Session { harness: crate::model::Harness::Codex, hosted: true, live: false, ..lost("codex:codex:c", NOW) };
        let due = c.due(&board(vec![codex]), NOW, true);
        assert_eq!(due.jobs.iter().map(|j| (j.session.as_str(), j.address)).collect::<Vec<_>>(), [("codex:codex:c", Some("chatgpt.com:443"))]);
        // Answered once it's done waiting on you.
        assert_eq!(keys(&c.due(&board(vec![lost(A, NOW)]), NOW, true)), [A]);
    }

    #[test]
    fn a_limit_is_answered_once_it_has_lifted_and_its_agent_hasnt_gone_on_by_itself() {
        let mut c = Continuer::default();
        let lifts = NOW + 3 * 3_600_000;
        let b = board(vec![limited(A, NOW - 60_000, lifts)]);
        assert!(c.due(&b, NOW, true).is_empty(), "still stopped");
        // Lifted, but Claude Code may carry on by itself first.
        assert!(c.due(&b, lifts + 60_000, true).is_empty());
        assert!(lifted(&b, lifts + 60_000).is_empty());
        assert_eq!(lifted(&b, lifts + LIFTED_GRACE_MS), [A]);
        let due = c.due(&b, lifts + LIFTED_GRACE_MS, true);
        assert_eq!(due.jobs, vec![Job { session: A.into(), at: NOW - 60_000, cut_turn: None, why: Why::Limit, address: None }]);
        assert!(!c.told(&due.jobs[0], Went::Sent, lifts + LIFTED_GRACE_MS));
        assert!(c.due(&b, lifts + 2 * LIFTED_GRACE_MS, true).is_empty(), "answered once");
        // One that went on by itself works, and its limit is behind it.
        let mut c = Continuer::default();
        let went_on = Session { status: Status::Working, limit: None, ..limited(A, NOW - 60_000, lifts) };
        assert!(c.due(&board(vec![went_on]), lifts + LIFTED_GRACE_MS, true).is_empty());
        // Stopped at its limit again straight after a few answers, it's left for you.
        let mut at = lifts;
        for _ in 0..AGAIN_MAX {
            let due = c.due(&board(vec![limited(A, at, at - LIFTED_GRACE_MS)]), at, true);
            assert_eq!(keys(&due), [A]);
            c.told(&due.jobs[0], Went::Sent, at);
            at += 60_000;
        }
        let due = c.due(&board(vec![limited(A, at, at - LIFTED_GRACE_MS)]), at, true);
        assert_eq!((due.jobs.len(), due.left), (0, vec![("a".to_string(), Why::Limit)]));
    }

    /// Signing in just as its bot moves a session off the account leaves one session, not two: it
    /// isn't told to carry on where it is meanwhile, nor once the move has archived it. A move that
    /// doesn't go has it told after all, though nothing else on the board changes.
    #[test]
    fn a_session_its_bot_is_moving_off_its_account_isnt_told_as_the_account_signs_in() {
        let mut b = board(vec![signed_out(A, NOW - 600_000)]);
        b.usage = vec![read(NOW - 1_000, true)];
        let mut c = Continuer { leaving: |key| key == A, ..Continuer::default() };
        assert!(c.due(&b, NOW, true).is_empty());
        assert_eq!(c.wake(), Some(NOW + OFFLINE_RETRY_MS));
        let mut moved = b.clone();
        moved.lanes[0].sessions[0].archived = true;
        c.leaving = |_| false;
        assert!(c.due(&moved, NOW + 1_000, true).is_empty(), "it goes on where it was moved");
        let (due, _) = c.woke(NOW + OFFLINE_RETRY_MS, &b, NOW + OFFLINE_RETRY_MS, true);
        assert_eq!(keys(&due), [A], "the move didn't go");
        // Another stop of its isn't the move's business.
        let mut c = Continuer { leaving: |_| true, ..Continuer::default() };
        assert_eq!(keys(&c.due(&board(vec![lost(A, NOW - 1_000)]), NOW, true)), [A]);
    }

    /// As it was found: a background job's turn was refused 8 seconds after another process had
    /// renewed the account's sign-in, and it waited on you for the next 18 minutes.
    #[test]
    fn a_sign_in_turned_down_is_answered_once_its_account_reads_signed_in_after_it() {
        let mut c = Continuer::default();
        let mut b = board(vec![signed_out(A, NOW - 60_000)]);
        b.usage = vec![read(NOW - 90_000, true)];
        assert!(c.due(&b, NOW, true).is_empty(), "read before it was turned down");
        b.usage = vec![read(NOW - 30_000, false)];
        assert!(c.due(&b, NOW, true).is_empty(), "still signed out");
        b.usage = vec![Usage { account: "claude2".into(), ..read(NOW - 30_000, true) }];
        assert!(c.due(&b, NOW, true).is_empty(), "another account's sign-in is no use to it");
        b.usage = vec![read(NOW - 30_000, true)];
        let due = c.due(&b, NOW, true);
        assert_eq!(due.jobs, vec![Job { session: A.into(), at: NOW - 60_000, cut_turn: None, why: Why::SignIn, address: None }]);
        assert!(!c.told(&due.jobs[0], Went::Sent, NOW));
        assert!(c.due(&b, NOW + 60_000, true).is_empty(), "answered once");
        // Not with the setting off, nor one archived, one turned down long ago, or one that
        // stopped in a terminal that's closed; one Codealong runs is picked up again.
        let off = Session { signed_out: Some(SignedOut { continues: false, ..signed_out(A, NOW - 60_000).signed_out.unwrap() }), ..signed_out(A, NOW - 60_000) };
        let archived = Session { archived: true, ..signed_out(A, NOW - 60_000) };
        let old = signed_out(A, NOW - MAX_AGE_MS - 1);
        let closed = Session { live: false, ..signed_out(A, NOW - 60_000) };
        for s in [off, archived, old, closed] {
            let mut b = board(vec![s.clone()]);
            b.usage = vec![read(NOW - 1_000, true)];
            assert!(Continuer::default().due(&b, NOW, true).is_empty(), "{s:?}");
        }
        let hosted = Session { hosted: true, live: false, ..signed_out(B, NOW - 60_000) };
        let mut b = board(vec![hosted]);
        b.usage = vec![read(NOW - 1_000, true)];
        assert_eq!(keys(&Continuer::default().due(&b, NOW, true)), [B]);
        // Turned down again straight after a few times, it's left for you.
        let mut c = Continuer::default();
        let mut at = NOW;
        for _ in 0..AGAIN_MAX {
            let mut b = board(vec![signed_out(A, at)]);
            b.usage = vec![read(at + 1_000, true)];
            let due = c.due(&b, at + 1_000, true);
            assert_eq!(keys(&due), [A]);
            c.told(&due.jobs[0], Went::Sent, at + 1_000);
            at += 60_000;
        }
        let mut b = board(vec![signed_out(A, at)]);
        b.usage = vec![read(at + 1_000, true)];
        let due = c.due(&b, at + 1_000, true);
        assert_eq!((due.jobs.len(), due.left), (0, vec![("a".to_string(), Why::SignIn)]));
    }

    #[test]
    fn a_session_codealong_runs_is_told_to_carry_on_at_once_after_a_cut() {
        use crate::model::Helper;
        let mut c = Continuer::default();
        // It isn't running: the message picks it up again.
        let b = board(vec![cut(A, NOW - 5_000)]);
        let due = c.due(&b, NOW, true);
        assert_eq!(due.jobs, vec![Job { session: A.into(), at: NOW - 5_000, cut_turn: None, why: Why::CutOff, address: None }]);
        assert_eq!(due.jobs[0].why.message(), crate::start::CARRY_ON);
        assert!(!c.told(&due.jobs[0], Went::Sent, NOW));
        assert!(c.due(&b, NOW + 60_000, true).is_empty(), "answered once");
        // A helper of another session's is told as any other.
        let mut c = Continuer::default();
        let helper = Session { helper: Some(Helper { parent: Some(B.into()), ..Helper::default() }), ..cut(A, NOW) };
        assert_eq!(keys(&c.due(&board(vec![helper]), NOW, true)), [A]);
        // Not with the setting off, nor one cut off in a terminal, an automatic review (its round
        // tells it), one archived or one cut off long ago.
        let mut c = Continuer::default();
        assert!(c.due(&b, NOW, false).is_empty(), "turned off");
        let terminal = Session { hosted: false, ..cut(A, NOW) };
        let review = Session { helper: Some(Helper { pr: Some("o/r#7".into()), ..Helper::default() }), ..cut(A, NOW) };
        let archived = Session { archived: true, ..cut(A, NOW) };
        let old = cut(A, NOW - CUT_MAX_AGE_MS - 1);
        for s in [terminal, review, archived, old] {
            assert!(c.due(&board(vec![s.clone()]), NOW, true).is_empty(), "{s:?}");
        }
        // Cut off again straight after a few times (its agent dies as it's picked up), it's left
        // for you.
        let mut at = NOW;
        for _ in 0..AGAIN_MAX {
            let due = c.due(&board(vec![cut(A, at)]), at, true);
            assert_eq!(keys(&due), [A]);
            c.told(&due.jobs[0], Went::Sent, at);
            at += 30_000;
        }
        let due = c.due(&board(vec![cut(A, at)]), at, true);
        assert_eq!((due.jobs.len(), due.left), (0, vec![("a".to_string(), Why::CutOff)]));
    }

    #[test]
    fn only_a_limit_codealong_is_to_carry_on_that_said_when_it_lifts() {
        let mut c = Continuer::default();
        let lifted = NOW - LIFTED_GRACE_MS;
        let off = Session { limit: Some(SessionLimit { continues: false, ..limited(A, NOW - 3_600_000, lifted).limit.unwrap() }), ..limited(A, NOW - 3_600_000, lifted) };
        let unsaid = Session { limit: Some(SessionLimit { resets_at: None, ..limited(A, NOW - 3_600_000, lifted).limit.unwrap() }), ..limited(A, NOW - 3_600_000, lifted) };
        let long_ago = limited(A, NOW - 3 * MAX_AGE_MS, NOW - 2 * MAX_AGE_MS);
        let stopped = Session { live: false, ..limited(A, NOW - 3_600_000, lifted) };
        let archived = Session { archived: true, ..limited(A, NOW - 3_600_000, lifted) };
        for s in [off, unsaid, long_ago, stopped, archived] {
            assert!(c.due(&board(vec![s.clone()]), NOW, true).is_empty(), "{s:?}");
        }
        // Any harness: it needs no address.
        let agy = Session { harness: crate::model::Harness::Antigravity, ..limited("antigravity:antigravity:g", NOW - 3_600_000, lifted) };
        assert_eq!(keys(&c.due(&board(vec![agy]), NOW, true)), ["antigravity:antigravity:g"]);
    }

    /// As it was found: Codealong ran it, it stopped at its weekly limit, Codealong's server was
    /// relaunched an hour later, its agent's process ending with it, and the limit lifted hours
    /// after that.
    #[test]
    fn a_session_codealong_runs_is_carried_on_from_its_limit_though_its_process_ended() {
        let mut c = Continuer::default();
        let (lifts, at) = (NOW - LIFTED_GRACE_MS, NOW - 6 * 3_600_000);
        let hosted = Session { hosted: true, live: false, ..limited(A, at, lifts) };
        assert!(open_where_it_stopped(&hosted));
        assert_eq!(lifted(&board(vec![hosted.clone()]), NOW), [A]);
        let due = c.due(&board(vec![hosted.clone()]), NOW, true);
        assert_eq!(due.jobs, vec![Job { session: A.into(), at, cut_turn: None, why: Why::Limit, address: None }]);
        // Not one that stopped in a terminal and isn't running, nor one you archived, nor one that moved.
        let closed = Session { hosted: false, ..hosted.clone() };
        let archived = Session { archived: true, ..hosted.clone() };
        let moved = Session { live: true, moved_to: Some("claude:claude2:copy".into()), ..hosted.clone() };
        for s in [closed, archived, moved] {
            assert!(!open_where_it_stopped(&s), "{s:?}");
            assert!(Continuer::default().due(&board(vec![s.clone()]), NOW, true).is_empty(), "{s:?}");
        }
        // A moved session cut off partway or with a lost connection is never auto-continued either.
        let moved_cut = Session { moved_to: Some("claude:claude2:copy".into()), ..cut(B, NOW - 1_000) };
        assert!(!cut_off_here(&moved_cut));
        assert!(Continuer::default().due(&board(vec![moved_cut]), NOW, true).is_empty());
        let moved_lost = Session { moved_to: Some("claude:claude2:copy".into()), ..lost(B, NOW - 1_000) };
        assert!(Continuer::default().due(&board(vec![moved_lost]), NOW, true).is_empty());
        // So is a lost connection, its adapter retired idle as the turn ended; not one in a
        // terminal that isn't running.
        let dropped = Session { hosted: true, live: false, ..lost(B, NOW - 1_000) };
        assert_eq!(keys(&Continuer::default().due(&board(vec![dropped.clone()]), NOW, true)), [B]);
        let closed = Session { hosted: false, ..dropped };
        assert!(Continuer::default().due(&board(vec![closed]), NOW, true).is_empty());
    }

    /// As it was found: two background jobs stopped on their account's sign-in overnight, their
    /// service retired each an hour later for sitting idle, and signing in told neither to go on.
    /// A limit lasts longer still, and a lost connection stops them the same way.
    #[test]
    fn a_job_its_service_retired_is_carried_on_from_what_stopped_it() {
        let at = NOW - 6 * 3_600_000;
        let retired = |s: Session| Session { live: false, retired: true, ..s };
        let stopped = [(signed_out(A, at), Why::SignIn), (limited(A, at, NOW - LIFTED_GRACE_MS), Why::Limit), (lost(A, at), Why::Connection)];
        for (s, why) in stopped {
            let on = |s: Session| Board { usage: vec![read(NOW, true)], ..board(vec![s]) };
            let mut c = Continuer::default();
            let b = on(retired(s.clone()));
            let due = c.due(&b, NOW, true);
            assert_eq!(due.jobs.iter().map(|j| (j.session.as_str(), j.at, j.why)).collect::<Vec<_>>(), [(A, at, why)]);
            assert!(stands(&b, &due.jobs[0], NOW), "{why:?}");
            c.told(&due.jobs[0], Went::Sent, NOW);
            assert!(c.due(&b, NOW + AGAIN_MS, true).is_empty(), "answered once: {why:?}");
            // One you ended, archived or moved is left as it is.
            let ended = Session { live: false, ..s.clone() };
            let archived = Session { archived: true, ..retired(s.clone()) };
            let moved = Session { moved_to: Some("claude:claude2:copy".into()), ..retired(s) };
            for s in [ended, archived, moved] {
                assert!(!open_where_it_stopped(&s), "{s:?}");
                assert!(Continuer::default().due(&on(s.clone()), NOW, true).is_empty(), "{s:?}");
            }
        }
        // Cut off partway, it's still left for you: nothing retires a job in the middle of a turn.
        let cut = Session { hosted: false, retired: true, ..cut(A, NOW - 1_000) };
        assert!(Continuer::default().due(&board(vec![cut]), NOW, true).is_empty());
    }

    #[test]
    fn lost_again_straight_after_a_few_times_is_left_for_you() {
        let mut c = Continuer::default();
        let mut at = NOW;
        for i in 0..AGAIN_MAX {
            let due = c.due(&board(vec![lost(A, at)]), at, true);
            assert_eq!((keys(&due), due.left.len()), (vec![A], 0), "answer {i}");
            assert!(!c.told(&due.jobs[0], Went::Sent, at));
            at += 2 * 60_000;
        }
        let due = c.due(&board(vec![lost(A, at)]), at, true);
        assert_eq!((due.jobs.len(), due.left), (0, vec![("a".to_string(), Why::Connection)]));
        assert!(c.due(&board(vec![lost(A, at)]), at + 60_000, true).is_empty(), "said once");
        // Lost long after an answer, it's answered afresh.
        let mut c = Continuer::default();
        let due = c.due(&board(vec![lost(A, NOW)]), NOW, true);
        c.told(&due.jobs[0], Went::Sent, NOW);
        let later = NOW + AGAIN_MS + 1;
        for i in 0..AGAIN_MAX + 1 {
            let at = later + i as i64 * 3 * AGAIN_MS;
            let due = c.due(&board(vec![lost(A, at)]), at, true);
            assert_eq!(keys(&due), [A], "loss {i}");
            c.told(&due.jobs[0], Went::Sent, at);
        }
    }

    #[test]
    fn a_failed_send_is_tried_again_later_a_few_times() {
        let mut c = Continuer::default();
        let b = board(vec![lost(A, NOW)]);
        let mut at = NOW;
        let mut waits = Vec::new();
        let mut job = c.due(&b, at, true).jobs.remove(0);
        for _ in 1..TRIES {
            assert!(c.told(&job, Went::Failed, at));
            let (next, again) = (at..).step_by(1000).find_map(|t| c.due(&b, t, true).jobs.pop().map(|j| (t, j))).unwrap();
            waits.push((next - at) / 1000);
            (at, job) = (next, again);
        }
        assert_eq!(waits, [30, 60, 120]);
        assert!(!c.told(&job, Went::Failed, at), "given up");
        assert!(c.due(&b, at + 60 * 60_000, true).is_empty());
        // A loss after that is answered.
        assert_eq!(keys(&c.due(&board(vec![lost(A, at + 1)]), at + 2, true)), [A]);
    }

    #[test]
    fn a_repeated_system_failure_needs_a_direct_answer_to_suggest_a_flush() {
        let first = Lookup::default().checked(NOW, false, || panic!("first failure"));
        let again = NOW + OFFLINE_RETRY_MS;
        assert!(!first.checked(again - 1, false, || panic!("another session")).mismatch);
        assert!(!first.checked(again, false, || false).mismatch, "both failed");
        let stuck = first.checked(again, false, || true);
        assert!(stuck.mismatch);
        assert!(!stuck.checked(again + 1, false, || false).mismatch, "now offline");
        let found = stuck.checked(again + 1, true, || panic!("TCP failure or success"));
        assert!(!found.mismatch);
        assert!(!found.checked(again + 2, false, || panic!("new outage")).mismatch);
    }

    #[test]
    fn lookups_last_only_while_a_local_session_waits_for_that_api() {
        let mut c = Continuer::default();
        let mut b = board(vec![lost(A, NOW), lost(B, NOW)]);
        let due = c.due(&b, NOW, true);
        assert_eq!(c.dns.len(), 1);
        let address = due.jobs[0].address.unwrap();
        let (engine, mut next) = Handle::for_tests_engine();
        c.dns.get_mut(address).unwrap().mismatch = true;
        c.report_dns(&engine);
        let notices: Vec<_> = next().notices.into_iter().filter(|n| n.key == "dns").collect();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, "DNS lookups disagree");
        assert!(notices[0].text.contains(address.split(':').next().unwrap()));
        for job in &due.jobs {
            assert!(c.told(job, Went::Offline, NOW));
        }
        b.lanes[0].sessions[0].archived = true;
        assert!(c.due(&b, NOW + 1, true).is_empty());
        assert!(c.dns[address].mismatch, "still waiting on the other session");
        b.lanes[0].sessions[1].connection_lost = None;
        assert!(c.due(&b, NOW + 2, true).is_empty());
        assert!(c.dns.is_empty());
        c.report_dns(&engine);
        assert!(next().notices.iter().all(|n| n.key != "dns"));
    }

    /// Needs the internet: `cargo test reaches_the_api -- --ignored`.
    #[test]
    #[ignore]
    fn reaches_the_api() {
        assert_eq!(reachable("api.anthropic.com:443"), Some(true));
        assert_eq!(reachable("chatgpt.com:443"), Some(true));
        assert_eq!(reachable("no-such-host.invalid:443"), None);
    }

    #[test]
    fn no_loss_is_answered_twice_and_a_session_gone_from_the_board_is_forgotten() {
        let mut c = Continuer::default();
        let due = c.due(&board(vec![lost(A, NOW)]), NOW, true);
        c.told(&due.jobs[0], Went::Sent, NOW);
        // Stopped and running again, with the same loss: answered already.
        assert!(c.due(&board(vec![Session { live: false, ..lost(A, NOW) }]), NOW + 1, true).is_empty());
        assert!(c.due(&board(vec![lost(A, NOW)]), NOW + 2, true).is_empty());
        assert!(c.due(&board(vec![]), NOW + 3, true).is_empty());
        assert!(c.runs.is_empty());
        // A job under way is kept until it's told how it went.
        let due = c.due(&board(vec![lost(B, NOW)]), NOW + 4, true);
        c.due(&board(vec![]), NOW + 5, true);
        assert!(!c.told(&due.jobs[0], Went::Sent, NOW + 6));
        assert!(c.runs.contains_key(B));
    }

    #[test]
    fn offline_retry_arms_wake_without_board_change_including_after_timer_attempt() {
        let mut c = Continuer::default();
        let mut b = board(vec![lost(A, NOW)]);
        b.rev = 1;

        // First attempt marks the run sending, so `due` has nothing waiting to schedule a wake for yet.
        let d1 = c.due(&b, NOW, true);
        assert_eq!(keys(&d1), [A]);
        assert_eq!(c.wake(), None);

        // Worker records `Went::Offline` with no intervening board publication: wake must be armed.
        assert!(c.told(&d1.jobs[0], Went::Offline, NOW + 100));
        let w1 = c.wake().expect("offline result must arm wake timer");
        assert_eq!(w1, NOW + 100 + OFFLINE_RETRY_MS);
        assert_eq!(c.wake(), None, "duplicate take_wake must be suppressed");

        // Timer fires on the same unchanged board (`rev = 1`): emits retry job and clears `next`
        // while the job is sending.
        let (d2, next1) = c.woke(w1, &b, w1, true);
        assert_eq!(keys(&d2), [A]);
        assert_eq!(next1, None);

        // Timer-triggered attempt also gets `Went::Offline` with no board change: wake arms again.
        assert!(c.told(&d2.jobs[0], Went::Offline, w1 + 50));
        let w2 = c.wake().expect("offline result after timer attempt must re-arm wake timer");
        assert_eq!(w2, w1 + 50 + OFFLINE_RETRY_MS);

        // Second timer fires on the same unchanged board and dispatches again.
        let (d3, _) = c.woke(w2, &b, w2, true);
        assert_eq!(keys(&d3), [A]);
    }

    #[test]
    fn obsolete_completion_arms_immediate_wake_for_pending_newer_stop() {
        let mut c = Continuer::default();
        let mut rev = 1;
        let mut at = NOW - 5_000;
        let mut now = NOW;
        let mut b = board(vec![cut(A, at)]);
        b.rev = rev;
        let mut job = c.due(&b, now, true).jobs.remove(0);
        let mut started_at = now;
        assert_eq!(c.wake(), None);

        // Repeat `due(Cut_i)`, `due(Cut_{i+1})`, `told_at(Cut_i, Sent, started_at, now)` through
        // `AGAIN_MAX`: obsolete completions must arm an immediate wake for each pending newer cut
        // AND still account for each successful send so recovery stops once `AGAIN_MAX` is reached.
        for i in 1..AGAIN_MAX {
            at = started_at + 1_000;
            now = at + 100;
            rev += 1;
            let mut next_b = board(vec![cut(A, at)]);
            next_b.rev = rev;
            assert!(c.due(&next_b, now, true).is_empty(), "cut {i} waits while previous is sending");
            assert_eq!(c.wake(), None);
            now += 500;
            assert!(!c.told_at(&job, Went::Sent, started_at, now));
            let w = c.wake().expect("obsolete completion must arm immediate wake for pending newer cut");
            assert_eq!(w, now);
            let (d, _) = c.woke(w, &next_b, w, true);
            assert_eq!(d.jobs.len(), 1, "cut {i} must dispatch on wake");
            assert_eq!(d.jobs[0].at, at);
            job = d.jobs[0].clone();
            started_at = w;
        }

        // One more immediate cut while the AGAIN_MAX-th answer is still sending waits until that
        // in-flight attempt actually reports `Sent` (not `AlreadyGoing`), then exhausts `AGAIN_MAX`
        // and leaves it for the user on wake without dispatching another job.
        at = started_at + 1_000;
        now = at + 100;
        rev += 1;
        let mut final_b = board(vec![cut(A, at)]);
        final_b.rev = rev;
        assert!(c.due(&final_b, now, true).is_empty(), "waits for in-flight AGAIN_MAX-th attempt to report");
        now += 500;
        assert!(!c.told_at(&job, Went::Sent, started_at, now));
        let w = c.wake().expect("obsolete completion exhausting AGAIN_MAX wakes to emit left notice");
        let (final_due, next_w) = c.woke(w, &final_b, w, true);
        assert!(final_due.jobs.is_empty());
        assert_eq!(final_due.left, vec![("a".to_string(), Why::CutOff)]);
        assert_eq!(next_w, None, "exhausted run must not arm another wake");
    }

    #[test]
    fn interruption_predating_attempt_start_does_not_count_as_repeat() {
        // Both matching and obsolete accounting paths must require `0 <= interrupted_at - started_at <= AGAIN_MS`
        // so an interruption already observed BEFORE a delayed job's send attempt started does not
        // consume `AGAIN_MAX` via a negative elapsed time.
        for board_before_told in [false, true] {
            let mut c = Continuer::default();
            let mut rev = 1;
            let mut now = NOW;
            let mut at = NOW - 5_000;
            for i in 0..AGAIN_MAX + 2 {
                let mut b = board(vec![cut(A, at)]);
                b.rev = rev;
                let d = c.due(&b, now, true);
                assert_eq!((keys(&d), d.left.len()), (vec![A], 0), "predating interruption {i} (board_before_told={board_before_told}) must not exhaust AGAIN_MAX");
                let job = d.jobs[0].clone();
                // Next interruption occurred at `at + 1_000`, BEFORE this job's send attempt started
                // behind slow earlier jobs at `started_at = next_at + 5_000`.
                let next_at = at + 1_000;
                let started_at = next_at + 5_000;
                let finished_at = started_at + 200;
                rev += 1;
                let mut next_b = board(vec![cut(A, next_at)]);
                next_b.rev = rev;
                if board_before_told {
                    assert!(c.due(&next_b, next_at + 100, true).is_empty());
                    assert!(!c.told_at(&job, Went::Sent, started_at, finished_at));
                    let w = c.wake().expect("predating obsolete Sent must wake pending cut");
                    let (dw, _) = c.woke(w, &next_b, w, true);
                    assert_eq!((keys(&dw), dw.left.len()), (vec![A], 0), "obsolete predating cut {i} must not exhaust AGAIN_MAX");
                    assert!(!c.told_at(&dw.jobs[0], Went::AlreadyGoing, w, w + 10));
                    at = next_at + 1_000;
                    now = finished_at + 1_000;
                } else {
                    assert!(!c.told_at(&job, Went::Sent, started_at, finished_at));
                    at = next_at;
                    now = finished_at + 500;
                }
            }
        }
    }

    #[test]
    fn abort_board_processed_before_told_sent_still_schedules_retry_wake() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static ABORTED: AtomicBool = AtomicBool::new(false);
        ABORTED.store(false, Ordering::SeqCst);
        let mut c = Continuer { carry_on_aborted: |_| ABORTED.swap(false, Ordering::SeqCst), ..Continuer::default() };
        let mut b = board(vec![cut(A, NOW - 2_000)]);
        b.rev = 1;

        let d1 = c.due(&b, NOW, true);
        assert_eq!(d1.jobs.len(), 1);
        assert_eq!(c.wake(), None);

        // Pre-dispatch abort publishes a board BEFORE the worker calls `told(Sent)`:
        // `due` sees `sending == true` and leaves `ABORTED` unconsumed.
        ABORTED.store(true, Ordering::SeqCst);
        b.rev = 2;
        assert!(c.due(&b, NOW + 50, true).is_empty());
        assert!(ABORTED.load(Ordering::SeqCst), "due while sending must not drop abort flag");
        assert_eq!(c.wake(), None);

        // Worker reports `Went::Sent`: must consume the abort flag and arm retry wake with no
        // further board publication.
        assert!(c.told(&d1.jobs[0], Went::Sent, NOW + 100));
        let w = c.wake().expect("told(Sent) must arm retry wake when abort arrived while sending");
        assert_eq!(w, NOW + 100 + RETRY_MS);
        let (d2, _) = c.woke(w, &b, w, true);
        assert_eq!(keys(&d2), [A]);
    }

    #[test]
    fn hosted_cuts_with_activity_past_again_window_do_not_exhaust_again_max() {
        use std::sync::atomic::{AtomicI64, Ordering};
        static CUR_TURN: AtomicI64 = AtomicI64::new(0);
        let mut c = Continuer { cut_turn: |_| Some(CUR_TURN.load(Ordering::SeqCst)), ..Continuer::default() };
        let mut t = NOW;
        for i in 0..AGAIN_MAX + 2 {
            // Case 1: Each resumed turn begins right after `sent_at` (`cut_turn = t + 10`), then
            // works productively past `AGAIN_MS` before crashing (`at = t + AGAIN_MS + 60_000`).
            let turn_began = t + 10;
            let interrupted_at = t + AGAIN_MS + 60_000;
            CUR_TURN.store(turn_began, Ordering::SeqCst);
            let due = c.due(&board(vec![cut(A, interrupted_at)]), interrupted_at + 1_000, true);
            assert_eq!((keys(&due), due.left.len()), (vec![A], 0), "long productive turn {i} must not exhaust AGAIN_MAX");
            c.told(&due.jobs[0], Went::Sent, interrupted_at + 1_000);
            t = interrupted_at + 1_000;
        }

        // Case 2: Stale transcript activity `at` predates `sent_at`, while each new turn begins
        // more than `AGAIN_MS` after the previous `sent_at` (e.g. session was idle before a new
        // turn started and crashed before updating the transcript).
        let mut c2 = Continuer { cut_turn: |_| Some(CUR_TURN.load(Ordering::SeqCst)), ..Continuer::default() };
        let stale_at = NOW - 5_000;
        let mut t2 = NOW;
        for i in 0..AGAIN_MAX + 2 {
            let turn_began = t2 + AGAIN_MS + 60_000;
            CUR_TURN.store(turn_began, Ordering::SeqCst);
            // Keep `now - stale_at <= CUT_MAX_AGE_MS` by resetting stale_at to just before `t2` on first iteration
            // and using a recent stale_at that still predates `t2`.
            let shown = (t2 - 5_000).max(stale_at);
            let due = c2.due(&board(vec![cut(A, shown)]), turn_began + 1_000, true);
            assert_eq!((keys(&due), due.left.len()), (vec![A], 0), "stale activity with later turn start {i} must not exhaust AGAIN_MAX");
            c2.told(&due.jobs[0], Went::Sent, turn_began + 1_000);
            t2 = turn_began + 1_000;
        }
    }

    #[test]
    fn obsolete_already_going_wakes_pending_cut_without_incrementing_again() {
        let mut c = Continuer::default();
        let mut rev = 1;
        let mut at = NOW - 5_000;
        let mut now = NOW;
        let mut b = board(vec![cut(A, at)]);
        b.rev = rev;
        let mut job = c.due(&b, now, true).jobs.remove(0);

        for i in 0..AGAIN_MAX + 2 {
            at += 1_000;
            now += 1_000;
            rev += 1;
            let mut next_b = board(vec![cut(A, at)]);
            next_b.rev = rev;
            assert!(c.due(&next_b, now, true).is_empty());
            now += 500;
            assert!(!c.told(&job, Went::AlreadyGoing, now));
            let w = c.wake().expect("obsolete AlreadyGoing must still wake pending newer cut");
            assert_eq!(w, now);
            let (d, _) = c.woke(w, &next_b, w, true);
            assert_eq!((d.jobs.len(), d.left.len()), (1, 0), "AlreadyGoing must not consume AGAIN_MAX on iteration {i}");
            job = d.jobs[0].clone();
        }
    }

    #[test]
    fn delayed_obsolete_completion_measures_again_from_dispatch_time() {
        let mut c = Continuer::default();
        let mut rev = 1;
        let mut dispatch_at = NOW;
        let mut b = board(vec![cut(A, dispatch_at - 1_000)]);
        b.rev = rev;
        let mut job = c.due(&b, dispatch_at, true).jobs.remove(0);

        // On every cycle, the session works productively past `AGAIN_MS` after `dispatch_at`
        // before crashing, and the previous worker's `told(Sent)` callback arrives even later
        // (after the new cut was already observed). Measuring from `dispatch_at` must NOT treat
        // these long productive turns as immediate repeats.
        for i in 0..AGAIN_MAX + 2 {
            let next_cut_at = dispatch_at + AGAIN_MS + 60_000;
            let observed_at = next_cut_at + 1_000;
            let callback_at = observed_at + 5_000;
            rev += 1;
            let mut next_b = board(vec![cut(A, next_cut_at)]);
            next_b.rev = rev;
            assert!(c.due(&next_b, observed_at, true).is_empty(), "previous job still sending");
            assert!(!c.told_at(&job, Went::Sent, dispatch_at, callback_at));
            let w = c.wake().expect("delayed obsolete Sent must wake pending cut");
            assert_eq!(w, callback_at);
            let (d, _) = c.woke(w, &next_b, w, true);
            assert_eq!((d.jobs.len(), d.left.len()), (1, 0), "productive turn {i} with delayed callback must not exhaust AGAIN_MAX");
            job = d.jobs[0].clone();
            dispatch_at = w;
        }
    }

    #[test]
    fn told_already_going_after_manual_abort_schedules_bounded_retry() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static ABORTED: AtomicBool = AtomicBool::new(false);
        fn take_aborted(_: &str) -> bool {
            ABORTED.swap(false, Ordering::SeqCst)
        }
        ABORTED.store(false, Ordering::SeqCst);
        let mut c = Continuer { carry_on_aborted: take_aborted, ..Continuer::default() };
        let mut b = board(vec![cut(A, NOW - 1_000)]);
        b.rev = 1;
        let d1 = c.due(&b, NOW, true);
        assert_eq!(keys(&d1), vec![A]);

        // Manual Carry on won the claim and then aborted pre-dispatch; its abort board arrived
        // while this automatic job was still `sending` (`due` leaves the flag pending).
        ABORTED.store(true, Ordering::SeqCst);
        b.rev = 2;
        assert!(c.due(&b, NOW + 50, true).is_empty());
        assert!(ABORTED.load(Ordering::SeqCst));

        assert!(c.told(&d1.jobs[0], Went::AlreadyGoing, NOW + 100), "AlreadyGoing must consume pending abort and schedule retry");
        assert!(!ABORTED.load(Ordering::SeqCst));
        let wake = c.wake().expect("AlreadyGoing with pending abort must schedule wake");
        assert_eq!(wake, NOW + 100 + RETRY_MS);
        let (d2, _) = c.woke(wake, &b, wake, true);
        assert_eq!(keys(&d2), vec![A], "retry must run on wake without another board");
    }

    #[test]
    fn one_sent_followed_by_multiple_already_going_does_not_exhaust_again_max() {
        let mut c = Continuer::default();
        let mut at = NOW - 5_000;
        let mut now = NOW;
        let d0 = c.due(&board(vec![cut(A, at)]), now, true);
        assert_eq!(keys(&d0), vec![A]);
        assert!(!c.told(&d0.jobs[0], Went::Sent, now));

        // One successful automatic `Sent` may count at most once; subsequent manually claimed cuts
        // (`AlreadyGoing`) within `AGAIN_MS` must not reuse that same `sent_at` to exhaust `AGAIN_MAX`.
        for i in 0..AGAIN_MAX + 2 {
            at += 5_000;
            now += 5_000;
            let d = c.due(&board(vec![cut(A, at)]), now, true);
            assert_eq!((keys(&d), d.left.len()), (vec![A], 0), "AlreadyGoing cycle {i} must not exhaust AGAIN_MAX");
            assert!(!c.told(&d.jobs[0], Went::AlreadyGoing, now + 100));
        }
    }

    #[test]
    fn attempt_start_time_counts_repeats_consistently_across_queue_wait_and_board_order() {
        // 1. A job queued behind slow earlier loads waits > AGAIN_MS before its own send attempt
        // starts, then crashes right after `started_at`: measuring from `started_at` (not batch
        // queue time) must still count immediate repeats and hit AGAIN_MAX.
        let mut c = Continuer::default();
        let mut now = NOW;
        let mut at = NOW - 1_000;
        for _ in 0..AGAIN_MAX {
            let d = c.due(&board(vec![cut(A, at)]), now, true);
            assert_eq!(keys(&d), vec![A]);
            let started_at = now + AGAIN_MS + 60_000;
            let finished_at = started_at + 1_000;
            assert!(!c.told_at(&d.jobs[0], Went::Sent, started_at, finished_at));
            at = started_at + 5_000;
            now = at + 1_000;
        }
        let exhausted = c.due(&board(vec![cut(A, at)]), now, true);
        assert!(exhausted.jobs.is_empty() && exhausted.left.len() == 1, "queue wait must not defeat AGAIN_MAX");

        // 2. Identical `(started_at, finished_at, next_cut_at)` must yield the same repeat decision
        // whether `next_cut_at`'s board arrives just before `told_at` (obsolete path) or just after
        // `told_at` (matching path), even when `finished_at` is delayed past `AGAIN_MS`.
        let run_case = |board_before_told: bool| -> usize {
            let mut c = Continuer::default();
            let mut rev = 1;
            let mut now = NOW;
            let mut at = NOW - 1_000;
            for _ in 0..AGAIN_MAX + 1 {
                let mut b = board(vec![cut(A, at)]);
                b.rev = rev;
                let d = c.due(&b, now, true);
                if !d.left.is_empty() {
                    return d.left.len();
                }
                let job = d.jobs[0].clone();
                let started_at = now + 500;
                // Productive turn exceeds `AGAIN_MS` past `started_at`, while `finished_at` arrives
                // even later (so `next_cut_at - finished_at < AGAIN_MS` would falsely count if callback
                // time were used!).
                let next_cut_at = started_at + AGAIN_MS + 30_000;
                let finished_at = next_cut_at + 2_000;
                rev += 1;
                let mut next_b = board(vec![cut(A, next_cut_at)]);
                next_b.rev = rev;
                if board_before_told {
                    assert!(c.due(&next_b, next_cut_at + 500, true).is_empty());
                    assert!(!c.told_at(&job, Went::Sent, started_at, finished_at));
                    let w = c.wake().unwrap();
                    let (dw, _) = c.woke(w, &next_b, w, true);
                    if !dw.left.is_empty() {
                        return dw.left.len();
                    }
                    // Complete the woken job normally on the next loop by resetting to a fresh cut.
                    assert!(!c.told_at(&dw.jobs[0], Went::AlreadyGoing, w, w + 10));
                    at = w + 1_000;
                    now = w + 2_000;
                } else {
                    assert!(!c.told_at(&job, Went::Sent, started_at, finished_at));
                    at = next_cut_at;
                    now = finished_at + 500;
                }
            }
            0
        };
        assert_eq!(run_case(true), 0, "productive turn with delayed callback must not exhaust AGAIN_MAX (board before told)");
        assert_eq!(run_case(false), 0, "productive turn with delayed callback must not exhaust AGAIN_MAX (board after told)");
    }
}
