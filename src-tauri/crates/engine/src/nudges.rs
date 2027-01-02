//! Telling a PR's own session what happens on it, for the PRs it's turned on for: by you, from
//! the PR's card or menu, or by an agent with `codealong pr nudge` (both write pr-links.json,
//! prlinks.rs), or for every PR of yours by `[pull_requests] nudge_by_default`, unless turned off
//! for that one; a PR says so while it's open (`PrItem::nudge`). Every board the engine publishes
//! is looked at for such PRs with something new on GitHub: approved, changes asked for, reviewed
//! or commented on by someone else (read from the PR's detail once its `updatedAt` moves), merged
//! or closed, with checks that just failed, or with a branch that just came to conflict with its
//! base (someone merged into the base what it conflicts with). The PR's primary session (`PrItem::primary`: the
//! one picked, else the one that pushed to it most), when it runs here, is sent one message saying
//! what happened, as Codealong's own (send.rs `tell`: its harness's way in for other sessions'
//! messages, else typed into its terminal), on a thread of its own, since reading GitHub and a
//! send take a moment. One here that isn't running is resumed out of sight with it
//! (`send::tell_waking`) by `[sessions] resume_for_pr_news`, and told then only what asks for work,
//! or everything where the PR is watched (`for_stopped`), unless another of the PR's sessions runs
//! or it's Archived (`stopped_primaries`). One that's Done (board/done.rs `is_done`) stays
//! an open PR's primary while none of its sessions is listed (board/prs.rs `done_primaries`): off
//! the board, it's found in the archive (`Nudger::due_with`), and taken out of it before it's
//! resumed (`bring_back`). The PR's other
//! sessions (helpers, reviewers, ones that came to its branch) are
//! told nothing. What you did to the PR yourself, which is what its agent did through `gh` too, is
//! never told back. `[pull_requests] nudge_about` can keep it to what asks for work (`keep`):
//! comments and reviews that ask for changes or say something, and failing checks and conflicts or
//! a merge if it says so, never an approval or a close, unless the PR is watched (`codealong pr
//! watch`, its card), which has its nudge tell of everything (`about_of`); where it isn't, each
//! message says what's left out and how to hear of it (`left_out`). An agent's review that Codealong posted from someone's
//! account (autoreview.rs `signed`), as a comment or submitted as their review, is told as their
//! agent's, never as their own word (`agent_wrote`): the session would otherwise take it for
//! that person's say.
//!
//! What's seen on the board and what's been told are kept apart: an update is owed to each
//! session from the board it shows on until a send to that session goes through. A session
//! waiting on you to answer a prompt isn't sent anything (what's typed would answer it), and is
//! told once it isn't; a send that fails, or a PR whose news can't be read from GitHub, is tried
//! again a little later, each time later than the last, a few times before it's given up on.
//!
//! A session Codealong runs holds what's sent while its turn runs until the turn ends
//! (`send::waits_for_its_turn`), so each update sent to it then waited in its queue, saying where
//! the PR stood when it was written: five about one PR piled up behind one long turn in half an
//! hour, two of them saying checks failed that had passed on a rerun by the time they could be
//! read (2026-12-15). Its news stays owed instead, and goes once the turn ends, as one message
//! written then from the PR as it stands; if the turn is still running once the news has been
//! owed `acp::LONG_WAIT_MS`, it goes into the turn as Send now puts a message (`Job::now`,
//! `send::tell_now`), where its agent takes that and no model or effort you picked for after the
//! turn goes first, and is queued as before where it doesn't. Owed, it shows as no queued message.
//! Where such a session's turn was stopped or ended on an error (`Session::ended_short`), a
//! message would start a turn nobody asked for, so its news waits for a later turn to end. A
//! session that takes a message at its next step (a terminal's) is told as it was. What's told is
//! the PR as it stands when it's told (`Owed::still_news`): a failed check that passed, or runs
//! again, by then is no news, nor a conflict resolved or an approval taken back; a check that took
//! a failed one's place is.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

pub mod filter;
mod merged;
pub mod triage;

use crate::archived::ArchivedIndex;
use crate::automate::{CopyTracker, RetryBackoff, WakeTimer};
use crate::config::NudgeAbout;
use crate::engine::{Handle, Trouble};
use crate::github::PrDetail;
use crate::model::{Board, Lane, Merge, PrItem, PrState, Session};
pub use codealong_model::nudges::Stopped;

/// What a PR on the board stood at when last seen, for telling only what's new.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    on: bool,
    updated_at: i64,
    state: PrState,
    failed: bool,
    /// GitHub last said its branch conflicts with its base (`Merge::Conflicts`).
    conflicts: bool,
    watched: bool,
}

/// What's new on a PR since the last board, or since a session was last told, to tell it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Why {
    /// Its `updatedAt` moved: read what others did on it since this time (ms) from its detail.
    pub since: Option<i64>,
    /// It's approved now and wasn't told so: it became approved, or the nudge was turned on for
    /// a PR approved already.
    pub approved: bool,
    /// Changes were asked for, by its review decision.
    pub changes: bool,
    /// It was merged or closed.
    pub ended: Option<PrState>,
    /// Checks that just failed, by name.
    pub failed: Vec<String>,
    /// Its branch came to conflict with its base.
    pub conflicts: bool,
}

impl Why {
    /// Adds what's new since to what's still to tell: news from the earliest time, and every
    /// change of state.
    fn add(&mut self, more: Why) {
        self.since = match (self.since, more.since) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.approved |= more.approved;
        self.changes |= more.changes;
        self.ended = more.ended.or(self.ended);
        self.conflicts |= more.conflicts;
        for check in more.failed {
            if !self.failed.contains(&check) {
                self.failed.push(check);
            }
        }
    }
}

/// What to tell one session about one PR.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub pr: PrItem,
    pub why: Why,
    pub session: String,
    /// The last try: when the PR's news can't be read from GitHub, what the board knows is told
    /// rather than nothing.
    pub last: bool,
    /// What it's told of (`[pull_requests] nudge_about`), as the board said when it was due, and
    /// where it isn't running, only what it's resumed for (`for_stopped`).
    pub about: NudgeAbout,
    /// What it's told of while it runs (`about_of`): `about` before `for_stopped`, for what its
    /// message says is left out (`left_out`).
    pub runs_about: NudgeAbout,
    /// Its session isn't running, so it's resumed to be told (`Board::pr_stopped`,
    /// `send::tell_waking`).
    pub stopped: bool,
    /// You merged this PR through Codealong's own merge box (`Board::merged_here`), so the
    /// self-merge check doesn't suppress its merge notice.
    pub user_merged: bool,
    /// When its session was last told the PR was approved, while that approval stands
    /// (`Nudger::approvals`): told again, it would start a turn that only says it knew.
    pub approval_told: Option<i64>,
    /// Its session holds what's sent till its turn ends, and the news has waited
    /// `acp::LONG_WAIT_MS` for that turn: it goes into the turn, as Send now puts a message
    /// (`send::tell_now`).
    pub now: bool,
}

/// What a nudge tells a session that isn't running, which it's resumed for: what asks for work,
/// as `feedback-and-checks` has it, or less where `about` says less. An approval, a merge or a
/// close is no reason to start a session that stopped, unless it's watching the PR: it asked to
/// hear of them, and may well have stopped while it waited.
fn for_stopped(pr: &PrItem, about: NudgeAbout) -> NudgeAbout {
    match about {
        _ if pr.watched => about,
        NudgeAbout::Everything | NudgeAbout::FeedbackChecksAndMerges => NudgeAbout::FeedbackAndChecks,
        NudgeAbout::FeedbackAndMerges => NudgeAbout::Feedback,
        about => about,
    }
}

/// What becomes of each nudged PR's news while its primary session, on this Mac, isn't running,
/// by the PR's key (`Board::pr_stopped`). It's resumed for it (`[sessions] resume_for_pr_news`,
/// `on`), or reached where its harness takes a message while it doesn't run (`reaches`, send.rs
/// `reaches_stopped`); but not while another of the PR's sessions runs here, or a session runs on
/// its branch on another device of yours that's connected (`elsewhere`, `running_elsewhere`),
/// unless that one is a helper or a review (`Session::helper`), since the PR's work may have gone
/// on there and two agents on one branch get in each other's way; and never with the setting off,
/// for one that's Archived (one still Done at `now` comes back whole: board/done.rs `is_done`,
/// board/prs.rs `done_primaries`), or one that goes on only with someone at this Mac (a Claude app
/// session). `reaches` is asked only where nothing else rules it out, of the session as it will be
/// when it's resumed: a Done one out of the archive (`bring_back`),
/// where send.rs `waking` reaches none. The board is the one composed, with its archived sessions
/// still in it (engine/publish.rs).
pub fn stopped_primaries(board: &Board, elsewhere: &BTreeSet<String>, on: bool, now: i64, reaches: impl Fn(&Session) -> bool) -> BTreeMap<String, Stopped> {
    let runs = |k: &str| board.session(k).is_some_and(|(_, s)| s.live && !s.archived && s.helper.is_none());
    let stopped = |pr: &PrItem| {
        let key = pr.primary.as_deref()?;
        let (_, s) = board.session(key).filter(|(lane, s)| lane.device.is_none() && !s.live)?;
        let retired_bot = s.bot.as_ref().is_some_and(|b| s.archived || !b.current);
        Some(if !on || retired_bot || (s.archived && !crate::board::is_done(s, now)) {
            Stopped::Never
        } else if elsewhere.contains(&crate::prlinks::pr_key(&pr.key)) || pr.sessions.iter().any(|o| !o.via_helper && o.key != key && runs(&o.key)) {
            Stopped::Beside
        } else if reaches(&Session { archived: false, ..s.clone() }) {
            Stopped::Resumes
        } else {
            Stopped::Never
        })
    };
    // A watched PR's ending wakes it too, though the board says the nudge only while a PR is open.
    board.prs.iter().filter(|pr| pr.nudge || pr.watched).filter_map(|pr| Some((pr.key.clone(), stopped(pr)?))).collect()
}

/// The PRs another of your devices runs a session on, by `prlinks::pr_key`: a worktree there on
/// the PR's branch (its lane's PR) with a session running that isn't a helper or a review, while
/// that device is connected. This Mac's board doesn't list another device's sessions (the windows
/// get them as peers.rs `DevicesView::lanes`), so the engine is handed these (`stopped_primaries`).
pub fn running_elsewhere(lanes: &[Lane]) -> BTreeSet<String> {
    let runs = |l: &&Lane| l.device.as_ref().is_some_and(|d| d.online) && l.sessions.iter().any(|s| s.live && !s.archived && s.helper.is_none());
    lanes
        .iter()
        .filter(runs)
        .filter_map(|l| Some((l, l.pr.as_ref()?.number)))
        .flat_map(|(l, number)| [&l.repo_slug, &l.repo_slug_now].into_iter().flatten().map(move |slug| crate::prlinks::pr_key(&format!("{slug}#{number}"))))
        .collect()
}

/// Whether a job for a session that wasn't running still goes, by the board as it is now: what
/// `due` found may have changed while GitHub was read and earlier jobs went (another of the PR's
/// sessions started, `resume_for_pr_news` went off). One that runs again is told as any is.
fn still_due(board: &Board, job: &Job) -> bool {
    let runs = board.session(&job.session).is_some_and(|(lane, s)| lane.device.is_none() && s.live);
    runs || board.prs.iter().any(|p| p.key == job.pr.key && p.primary.as_deref() == Some(job.session.as_str()) && board.pr_stopped.get(&p.key) == Some(&Stopped::Resumes))
}

/// Whether the session `key` runs on this Mac, which you haven't archived.
fn runs_here(board: &Board, key: &str) -> bool {
    board.session(key).is_some_and(|(lane, s)| lane.device.is_none() && s.live && !s.archived)
}

/// What a nudge on `pr` tells of: everything where it's watched (`PrItem::watched`), else what
/// `[pull_requests] nudge_about` says for its repo.
pub fn about_of(board: &Board, pr: &PrItem) -> NudgeAbout {
    if pr.watched {
        NudgeAbout::Everything
    } else {
        board.repo_settings.nudge_about(board.nudge_about, pr)
    }
}

/// What of `why` a nudge tells of, as `[pull_requests] nudge_about` says: everything; or only
/// what asks for work, the reviews and comments its detail has (`since`, which `words` sorts) and
/// changes asked for, with failing checks and conflicts where it says `checks`. Never then an
/// approval or a close, nor anything else about a PR that's no longer `open` than its merge, where
/// it says `merges`.
fn keep(about: NudgeAbout, open: bool, why: Why) -> Why {
    let checks = about.checks();
    match about {
        NudgeAbout::Everything => why,
        _ if !open => Why { ended: why.ended.filter(|s| about.merges() && *s == PrState::Merged), ..Why::default() },
        _ => Why { approved: false, ended: None, failed: if checks { why.failed } else { Vec::new() }, conflicts: checks && why.conflicts, ..why },
    }
}

/// Whether `pr`'s nudge tells its primary session of `why` (an approval, changes asked for,
/// failing checks), as `Nudger::due` goes by: while it runs on this Mac, what `[pull_requests]
/// nudge_about` keeps; while it doesn't, only what it's resumed for. What it's told of is that
/// session's to see to, and not an orchestrator's (schedules/orchestrate.rs `found`).
pub fn tells(board: &Board, pr: &PrItem, why: &Why) -> bool {
    let Some(primary) = pr.primary.as_deref().filter(|_| pr.nudge) else { return false };
    if board.automation_blocked(primary) {
        return false;
    }
    let about = about_of(board, pr);
    let about = if runs_here(board, primary) {
        about
    } else if board.pr_stopped.get(&pr.key) == Some(&Stopped::Resumes) {
        for_stopped(pr, about)
    } else {
        return false;
    };
    keep(about, pr.state.is_open(), why.clone()) != Why::default()
}

/// How many times a send is tried before it's given up on.
const TRIES: u32 = 6;

/// How long after a failed send it's tried again: the first wait, doubled each time, up to the
/// longest. Six tries span about a quarter of an hour.
const RETRY_MS: i64 = 30_000;
const RETRY_MAX_MS: i64 = 10 * 60_000;

/// What a session is still to be told about a PR.
#[derive(Debug)]
struct Owed {
    /// The PR as the board last listed it.
    pr: PrItem,
    /// What hasn't gone to a send yet.
    why: Why,
    /// What's gone to a send that hasn't said how it went.
    sending: Option<Why>,
    /// Consecutive send failures and next retry time (ms).
    retry: RetryBackoff,
    /// You merged this PR through Codealong's own merge box (`Board::merged_here`).
    user_merged: bool,
    /// A merge nudge waited while the session was in a turn, so it settles briefly once that
    /// turn ends before checking whether the session already knows it merged.
    merge_waited: bool,
    /// When the session first left its turn after `merge_waited`, for `merged::MERGE_SETTLE_MS`.
    merge_settled_at: Option<i64>,
    /// When the current unsent batch of updates began (ms), for `filter::COALESCE_MAX_MS`.
    first_owed_at: i64,
    /// When the latest update was added to the current batch (ms), for `Nudger::coalesce_ms`.
    last_owed_at: i64,
}

impl Owed {
    /// Brings what's owed to what the PR, as the board lists it now (`pr`), says: a conflict
    /// resolved before it could be told (its session waited on you or on its turn, a send failed)
    /// is no news, though GitHub may not know again by the time it could be; the checks owed as
    /// failing are the ones that fail now (`Checks::failing`), none once they've passed or run
    /// again, and the one failing now where it took another's place with nothing green between;
    /// and an approval is no news once the PR isn't approved. With nothing left, the next update
    /// starts a batch of its own.
    fn still_news(&mut self, conflicts: bool) {
        self.why.conflicts &= conflicts;
        if !self.why.failed.is_empty() {
            self.why.failed = self.pr.checks.failing.clone();
        }
        self.why.approved &= self.pr.state == PrState::Approved;
        if self.why == Why::default() {
            (self.first_owed_at, self.last_owed_at) = (0, 0);
        }
    }

    /// Whether what's owed to `session` waits for a turn of its: where its last turn here was
    /// stopped or ended on an error (`Session::ended_short`), until a later turn ends as it should,
    /// since a message now would start a turn nobody asked for (Err(None): the board says when);
    /// where what's sent would only wait in its queue till its turn ends
    /// (`send::waits_for_its_turn`), until it has been owed `acp::LONG_WAIT_MS` (Err(Some)), and
    /// from then on into the turn (Ok(true)). Ok(false) where it goes as any send does. The five
    /// minutes of news held over a stop count from the turn after it.
    fn for_its_turn(&mut self, session: &Session, now: i64) -> Result<bool, Option<i64>> {
        if session.ended_short {
            self.first_owed_at = now;
            return Err(None);
        }
        if !crate::send::waits_for_its_turn(session) {
            return Ok(false);
        }
        let at = self.first_owed_at + crate::acp::LONG_WAIT_MS;
        if now < at { Err(Some(at)) } else { Ok(true) }
    }
}

/// What each PR on the board stood at when last seen, so each update is noticed once, as it
/// happens, and what each session is still to be told.
#[derive(Default)]
pub struct Nudger {
    seen: HashMap<String, Seen>,
    /// By PR (`prlinks::pr_key`) and session.
    owed: HashMap<(String, String), Owed>,
    /// Sessions resumed as a copy, each with its copy and when (`went_on_as`).
    copies: CopyTracker,
    /// When each session was told each PR was approved (`told_approval`), by PR and session. GitHub
    /// says a PR is approved and lists the review that approved it a board or two apart, either
    /// first, and each was told as news: a session was told the same approval twice a minute
    /// apart (2026-11-23). Kept while the PR is approved, or nothing has happened on it since.
    approvals: HashMap<(String, String), i64>,
    /// How far each session has read the reviews and comments on each PR (`read_through`), by PR
    /// and session: a job reads from no earlier. The board's `updatedAt` lags what a job reads
    /// from GitHub, so a comment that came while a job for an earlier update waited its quiet
    /// window was told by that job, then again by the job for the update it made itself: a session
    /// was told the same comment twice a minute apart (2026-11-30). Kept while the PR is listed.
    read: HashMap<(String, String), i64>,
    /// Follow-up wake timer for merge-settle, coalescing quiet windows and news held for a
    /// session's turn (`wake`/`woke`).
    wake: WakeTimer,
    /// Quiet window (ms) to coalesce rapid PR updates before sending (`filter::COALESCE_MS` in
    /// `new()`, 0 in `default()`).
    coalesce_ms: i64,
}

impl Nudger {
    /// A nudger with the standard coalescing window (`filter::COALESCE_MS`), for the server.
    pub fn new() -> Nudger {
        Nudger { coalesce_ms: filter::COALESCE_MS, ..Nudger::default() }
    }
    /// The jobs due now, at `now` (ms). For each PR with its nudge on that the last board showed
    /// otherwise, what's new is owed to its primary session when that runs on this Mac, and what
    /// asks for work when it's to be resumed for it (`Board::pr_stopped`), or to the copy it went
    /// on as (`went_on_as`); then each session owed something is sent it, one job each, unless it
    /// waits on you, a send to it is under way, the board doesn't have it yet, or a
    /// failed one's wait isn't over. A PR first seen is only noted, so turning the nudge on tells
    /// of what happens from then on (and of an approval it has already, when turned on for that
    /// PR: turning `nudge_by_default` on doesn't tell every approved PR of yours to merge); a PR
    /// the board no longer lists is forgotten, though what's owed for it is still told.
    #[cfg(test)]
    pub fn due(&mut self, board: &Board, now: i64) -> Vec<Job> {
        self.due_with(board, &ArchivedIndex::default(), now)
    }

    /// `due`, with the archived sessions the board was published with (`Handle::snapshot`): a
    /// PR's primary session that's Done (board/prs.rs `done_primaries`) is told
    /// from there, as it isn't on the board.
    pub fn due_with(&mut self, board: &Board, archived: &ArchivedIndex, now: i64) -> Vec<Job> {
        self.wake.observe(board.rev);
        let resumes = |pr: &PrItem| board.pr_stopped.get(&pr.key) == Some(&Stopped::Resumes);
        self.copies.prune(now);
        let mut seen_now = HashMap::with_capacity(board.prs.len());
        for pr in &board.prs {
            let key = crate::prlinks::pr_key(&pr.key);
            let was = self.seen.get(&key).copied();
            // GitHub says it doesn't know while it works mergeability out again, after the base
            // moved: a conflict it found stands until it says otherwise, so one conflict is told
            // once, however often the base moves under it.
            let conflicts = match pr.merge {
                Merge::Conflicts => true,
                Merge::Unknown => was.is_some_and(|w| w.conflicts),
                _ => false,
            };
            let seen = Seen { on: pr.nudge, updated_at: pr.updated_at, state: pr.state, failed: pr.checks.failed > 0, conflicts, watched: pr.watched };
            seen_now.insert(key.clone(), seen);
            for (_, owed) in self.owed.iter_mut().filter(|((pr_key, _), _)| *pr_key == key) {
                owed.pr = pr.clone();
                owed.still_news(conflicts);
            }
            let Some(was) = was else { continue };
            // The board says the nudge only while a PR is open: one that just ended is still
            // told of that.
            let ended = was.on && was.state.is_open() && !pr.state.is_open();
            if !(pr.nudge || ended) {
                continue;
            }
            // A watch begun on a PR approved already says so at once, as a nudge turned on for one
            // does, whatever its nudge tells of: that may not have reached the session, if it was
            // approved while the session had stopped or before the PR was first seen.
            let watch_begun = pr.watched && !was.watched;
            let why = Why {
                since: (was.on && pr.updated_at > was.updated_at).then_some(was.updated_at),
                approved: pr.state == PrState::Approved && (was.state != PrState::Approved || (!was.on && !pr.nudge_by_default) || watch_begun),
                changes: was.on && pr.state == PrState::Changes && was.state != PrState::Changes,
                ended: ended.then_some(pr.state),
                failed: if was.on && seen.failed && !was.failed { pr.checks.failing.clone() } else { Vec::new() },
                conflicts: was.on && conflicts && !was.conflicts,
            };
            let about = about_of(board, pr);
            let why = keep(about, pr.state.is_open(), why);
            if why == Why::default() {
                continue;
            }
            let Some(primary) = pr.primary.as_deref() else { continue };
            let s = self.copies.follow(primary).to_string();
            if board.automation_blocked(&s) { continue; }
            // One that isn't running is resumed only for what it's resumed for; the copy one went on
            // as is told as it runs, once the board has it.
            let why = if runs_here(board, &s) || s != primary {
                why
            } else if resumes(pr) {
                keep(for_stopped(pr, about), pr.state.is_open(), why)
            } else {
                continue;
            };
            if why != Why::default() {
                let user_merged = why.ended == Some(PrState::Merged) && board.merged_here.contains(&key);
                let owed = self.owed.entry((key.clone(), s)).or_insert_with(|| Owed {
                    pr: pr.clone(),
                    why: Why::default(),
                    sending: None,
                    retry: RetryBackoff::default(),
                    user_merged: false,
                    merge_waited: false,
                    merge_settled_at: None,
                    first_owed_at: 0,
                    last_owed_at: 0,
                });
                owed.user_merged |= user_merged;
                if owed.first_owed_at == 0 {
                    owed.first_owed_at = now;
                }
                owed.last_owed_at = now;
                owed.why.add(why);
            }
        }
        self.seen = seen_now;
        // An approval told stops standing once something happens on its PR while it isn't
        // approved: changes asked for, or commits that took it back. One that GitHub's decision
        // hasn't caught up with yet still stands.
        let listed: HashMap<String, &PrItem> = board.prs.iter().map(|p| (crate::prlinks::pr_key(&p.key), p)).collect();
        self.approvals.retain(|(pr, _), at| listed.get(pr).is_some_and(|p| p.state == PrState::Approved || p.updated_at <= *at));
        self.read.retain(|(pr, _), _| listed.contains_key(pr));
        self.more_with(board, archived, now)
    }

    /// The jobs due now of what's owed (`due`), by `board`, without looking for what's new on it:
    /// what one job at a time held back, which the thread that sent the last ones asks for as it
    /// ends (`send_now`) rather than waiting for a board that changed.
    #[cfg(test)]
    pub fn more(&mut self, board: &Board, now: i64) -> Vec<Job> {
        self.more_with(board, &ArchivedIndex::default(), now)
    }

    /// `more`, with the archived sessions the board was published with, as `due_with`.
    pub fn more_with(&mut self, board: &Board, archived: &ArchivedIndex, now: i64) -> Vec<Job> {
        let resumes = |pr: &PrItem| board.pr_stopped.get(&pr.key) == Some(&Stopped::Resumes);
        self.copies.prune(now);
        let copies = &self.copies;
        let runs_here = |k: &str| runs_here(board, k);
        // A session that stopped is told nothing more unless it's resumed for it, nor one whose PR
        // had its nudge turned off, nor one that's no longer its PR's primary. A copy a primary
        // went on as is waited for while the board doesn't have it.
        let off: HashSet<String> = board.prs.iter().filter(|p| p.state.is_open() && !p.nudge).map(|p| crate::prlinks::pr_key(&p.key)).collect();
        let listed: HashMap<String, &PrItem> = board.prs.iter().map(|p| (crate::prlinks::pr_key(&p.key), p)).collect();
        let waited_for = |s: &str| copies.has_copy(s) && board.session(s).is_none();
        let reached = |p: Option<&&PrItem>, s: &str| runs_here(s) || waited_for(s) || p.is_some_and(|p| p.primary.as_deref() == Some(s) && resumes(p));
        let primary = |p: &PrItem, s: &str| p.primary.as_deref().map(|k| copies.follow(k)) == Some(s);
        self.owed.retain(|(pr, s), o| {
            let p = listed.get(pr);
            if board.automation_blocked(s) { return o.sending.is_some(); }
            o.sending.is_some() || (reached(p, s) && !off.contains(pr) && p.is_none_or(|p| primary(p, s)))
        });
        // A send already under way to a session is let finish first: two typing into one terminal
        // at once would interleave, and one that isn't running would be resumed twice.
        let mut busy: HashSet<String> = self.owed.iter().filter(|(_, o)| o.sending.is_some()).map(|((_, s), _)| s.clone()).collect();
        // On the board, or Done and archived (`due_with`).
        let session_of = |k: &str| board.session(k).or_else(|| archived.get(k));
        let waits = |k: &str| session_of(k).is_some_and(|(_, s)| crate::send::waits_on_you(s));
        let mut settle_wake: Option<i64> = None;
        let mut out = Vec::new();
        for ((pr_key, s), o) in self.owed.iter_mut() {
            if o.sending.is_some() || o.why == Why::default() || o.retry.is_waiting(now) || busy.contains(s) || waits(s) {
                continue;
            }
            let Some((_, session)) = session_of(s) else { continue };
            o.user_merged |= o.why.ended == Some(PrState::Merged) && board.merged_here.contains(pr_key);
            // Hold a merge nudge while the session is in a turn, and let it settle briefly after
            // recent activity or a turn ending, so an agent that just merged the PR finishes its
            // step and writes its output/reply before we check whether it already knows.
            if o.why.ended == Some(PrState::Merged) && !o.user_merged {
                if merged::in_turn(session) {
                    o.merge_waited = true;
                    o.merge_settled_at = None;
                    continue;
                }
                let settle_at = if o.merge_waited {
                    *o.merge_settled_at.get_or_insert(now) + merged::MERGE_SETTLE_MS
                } else {
                    let activity = session.turn_ended.unwrap_or(session.last_activity);
                    if activity > 0 && now - activity < merged::MERGE_SETTLE_MS {
                        activity + merged::MERGE_SETTLE_MS
                    } else {
                        0
                    }
                };
                if now < settle_at {
                    settle_wake = Some(settle_wake.map_or(settle_at, |w| w.min(settle_at)));
                    continue;
                }
            }
            // A session that holds what's sent till its turn ends is told once it ends, from the
            // PR as it stands then, or into the turn once the news has waited long enough; one
            // whose turn was stopped, once a later turn ends.
            let into_turn = match o.for_its_turn(session, now) {
                Ok(into_turn) => into_turn,
                Err(at) => {
                    settle_wake = at.map_or(settle_wake, |at| Some(settle_wake.map_or(at, |w| w.min(at))));
                    continue;
                }
            };
            // Coalesce bursts of non-urgent PR updates (comments, check failures, conflicts) over
            // a short quiet window so rapid events reach the session as one message.
            if self.coalesce_ms > 0 && o.retry.failures == 0 && filter::needs_coalesce(&o.why, o.pr.watched) {
                let until = filter::coalesce_until(o.first_owed_at, o.last_owed_at, self.coalesce_ms);
                if now < until {
                    settle_wake = Some(settle_wake.map_or(until, |w| w.min(until)));
                    continue;
                }
            }
            busy.insert(s.clone());
            let mut why = std::mem::take(&mut o.why);
            if let (Some(since), Some(read)) = (why.since, self.read.get(&(pr_key.clone(), s.clone()))) {
                why.since = Some(since.max(*read));
            }
            o.first_owed_at = 0;
            o.last_owed_at = 0;
            o.sending = Some(why.clone());
            let (about, stopped) = (about_of(board, &o.pr), !runs_here(s));
            out.push(Job {
                pr: o.pr.clone(),
                why,
                session: s.clone(),
                last: o.retry.is_last(TRIES),
                about: if stopped { for_stopped(&o.pr, about) } else { about },
                runs_about: about,
                stopped,
                user_merged: o.user_merged,
                approval_told: self.approvals.get(&(pr_key.clone(), s.clone())).copied(),
                now: into_turn,
            });
        }
        self.wake.schedule(settle_wake);
        out.sort_by(|a, b| (&a.pr.key, &a.session).cmp(&(&b.pr.key, &b.session)));
        out
    }

    /// When to look again for a merge nudge settling after a turn, a burst's quiet window ending, or
    /// news held for a session's turn reaching `acp::LONG_WAIT_MS`, though no board comes by then.
    /// Once for each time: none while one asked for comes no later.
    pub fn wake(&mut self) -> Option<i64> {
        self.wake.take_wake()
    }

    /// The wake asked for at `at` came, with the board as it is then: what's due on it, unless a
    /// later board was looked at meanwhile, and when to wake next.
    #[cfg(test)]
    pub fn woke(&mut self, at: i64, board: &Board, now: i64) -> (Vec<Job>, Option<i64>) {
        self.woke_with(at, board, &ArchivedIndex::default(), now)
    }

    /// `woke`, with the archived sessions the board was published with, as `due_with`.
    pub fn woke_with(&mut self, at: i64, board: &Board, archived: &ArchivedIndex, now: i64) -> (Vec<Job>, Option<i64>) {
        let due = if self.wake.on_woke(at, board.rev) { self.due_with(board, archived, now) } else { Vec::new() };
        (due, self.wake())
    }

    /// How a job went, at `now` (ms). What was told is owed no longer; what wasn't is owed again,
    /// with what's come in since, and tried again later. Whether it will be.
    pub fn told(&mut self, job: &Job, ok: bool, now: i64) -> bool {
        let mut key = (crate::prlinks::pr_key(&job.pr.key), job.session.clone());
        // Its session went on as a copy meanwhile, and what it was owed with it (`went_on_as`).
        if let Some(copy) = self.copies.get(&job.session).filter(|_| !self.owed.contains_key(&key)) {
            key.1 = copy.to_string();
        }
        let Some(o) = self.owed.get_mut(&key) else { return false };
        let sent = o.sending.take().unwrap_or_default();
        let again = !ok && o.retry.fail(now, RETRY_MS, Some(RETRY_MAX_MS), TRIES);
        if again {
            let mut why = sent;
            why.add(std::mem::take(&mut o.why));
            o.why = why;
        } else {
            // Told, or given up on: what's come in since starts afresh.
            o.retry.reset();
            if o.why == Why::default() {
                self.owed.remove(&key);
            }
        }
        again
    }

    /// The session `from` went on as `copy` as it was resumed (Claude Code copies a session a
    /// background job had into a new job), which `follow` makes the primary of its PRs in its
    /// place: what it's owed, and what comes for those PRs a while from now, is the copy's, which
    /// is waited for while the board doesn't have it.
    pub fn went_on_as(&mut self, from: &str, copy: &str, now: i64) {
        self.copies.record(from, copy, now);
        let owed: Vec<(String, String)> = self.owed.keys().filter(|(_, s)| s == from).cloned().collect();
        for (pr, s) in owed {
            let Some(o) = self.owed.remove(&(pr.clone(), s)) else { continue };
            let to = self.owed.entry((pr, copy.to_string())).or_insert_with(|| Owed {
                pr: o.pr.clone(),
                why: Why::default(),
                sending: None,
                retry: RetryBackoff::default(),
                user_merged: false,
                merge_waited: false,
                merge_settled_at: None,
                first_owed_at: 0,
                last_owed_at: 0,
            });
            to.why.add(o.why);
            if o.first_owed_at > 0 {
                to.first_owed_at = if to.first_owed_at == 0 { o.first_owed_at } else { to.first_owed_at.min(o.first_owed_at) };
                to.last_owed_at = to.last_owed_at.max(o.last_owed_at);
            }
            to.sending = to.sending.take().or(o.sending);
            to.user_merged |= o.user_merged;
            to.merge_waited |= o.merge_waited;
            to.merge_settled_at = to.merge_settled_at.or(o.merge_settled_at);
        }
        // The copy has the conversation it was told an approval, and what it read, in.
        for map in [&mut self.approvals, &mut self.read] {
            let told: Vec<(String, i64)> = map.iter().filter(|((_, s), _)| s == from).map(|((pr, _), at)| (pr.clone(), *at)).collect();
            for (pr, at) in told {
                map.remove(&(pr.clone(), from.to_string()));
                map.insert((pr, copy.to_string()), at);
            }
        }
    }

    /// `job`'s message told its session the PR was approved, at `now` (ms).
    pub fn told_approval(&mut self, job: &Job, now: i64) {
        self.approvals.insert((crate::prlinks::pr_key(&job.pr.key), job.session.clone()), now);
    }

    /// `job` went, having read its PR's reviews and comments up to `at` (ms, the newest of them):
    /// what it told, and what it left out, isn't news to its session again (`read`).
    pub fn read_through(&mut self, job: &Job, at: i64) {
        let read = self.read.entry((crate::prlinks::pr_key(&job.pr.key), job.session.clone())).or_default();
        *read = (*read).max(at);
    }
}

/// An approval the board saw without its review among what's new (one given before the nudge or
/// the watch began, or the PR's `updatedAt` not moved yet): who approved it, as the detail's
/// standing reviews say, whoever signs in to `gh` among them, since an approval is news whoever
/// gave it; in the board's words where the detail wasn't read or lists none yet. An approval with
/// an agent's review in it says so, as a new one does (`told`), since a merge may wait on a
/// person's approval; what the review said isn't told again.
fn approved_line(detail: Option<&PrDetail>) -> String {
    let Some(d) = detail else { return "It was approved.".into() };
    let by: Vec<(&str, Vec<String>)> = d
        .reviews
        .iter()
        .filter(|r| r.state == "APPROVED")
        .map(|r| {
            let body = d.comments.iter().find(|c| c.author == r.author && c.at == r.at && c.path.is_none());
            (r.author.as_str(), body.map(|c| agents_in(&c.body).0).unwrap_or_default())
        })
        .collect();
    let names: Vec<&str> = by.iter().map(|(who, _)| *who).collect();
    let mut line = match names.as_slice() {
        [] => return "It was approved.".into(),
        [one] => format!("{one} approved it"),
        [rest @ .., last] => format!("{} and {last} approved it", rest.join(", ")),
    };
    for (who, agents) in by.iter().filter(|(_, agents)| !agents.is_empty()) {
        let whose = if names.len() == 1 { "their".to_string() } else { format!("{who}'s") };
        line.push_str(&format!(", with {whose} agent's review ({}) in it", agents.join(" and ")));
    }
    line.push('.');
    line
}

/// How much of what someone wrote goes in.
const BODY_CHARS: usize = 600;

/// The agent named by the line autoreview.rs `signed` ends a review with: `<sub>Reviewed 3af044a
/// with Codex · posted via Codealong</sub>`, or the line as it was written before 2026-10-26,
/// `<sub>An agent's review (Codex) of 3af044a, posted by Codealong.</sub>`, which the reviews
/// already on GitHub keep.
fn signed_by(line: &str) -> Option<&str> {
    let now = line.strip_prefix("<sub>Reviewed ").and_then(|r| r.strip_suffix(" via Codealong</sub>")).and_then(|r| r.split_once(" with ")).and_then(|(_, r)| r.rsplit_once(" · "));
    let before = line.strip_prefix("<sub>An agent's review (").filter(|_| line.ends_with("by Codealong.</sub>")).and_then(|r| r.split_once(") of "));
    now.or(before).map(|(agent, _)| agent.trim()).filter(|a| !a.is_empty())
}

/// The agents whose reviews Codealong posted in `body` from its author's account (autoreview.rs
/// `signed`), each named once by the line it signed with, and `body` without those lines and the
/// unseen marks; no agents and `body` itself when it holds none. A review needs a mark as well as
/// the line naming its agent, each at the very start of a line, as Codealong writes them, so
/// nothing in a review's text can hide them: the mistake this leaves is the safer one, telling as
/// an agent's the words of someone who pasted the whole footer at the start of its lines (in a
/// code block, say), never an agent's review as someone's word. A footer quoted within a line or
/// indented isn't one. Where in `body` each review starts isn't told (its text can hold rules of
/// its own, and an edit in Codealong moves the marks to the end), so a body isn't split into
/// whose words are whose.
fn agents_in(body: &str) -> (Vec<String>, String) {
    let (mut marked, mut names, mut kept): (bool, Vec<String>, Vec<&str>) = (false, Vec::new(), Vec::new());
    for line in body.lines() {
        let t = line.trim_end();
        if t.starts_with(crate::github::REVIEW_MARK) && t.ends_with("-->") {
            marked = true;
            continue;
        }
        if let Some(name) = signed_by(t) {
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
            continue;
        }
        // A line taken out leaves one blank line where there were two.
        if !(t.is_empty() && kept.last().is_some_and(|l: &&str| l.trim().is_empty())) {
            kept.push(line);
        }
    }
    if !marked || names.is_empty() {
        return (Vec::new(), body.to_string());
    }
    (names, kept.join("\n").trim().to_string())
}

/// The line a message tells of something `author` did (`done`) with `body`. A comment Codealong
/// posted for an agent's review (`whole`: autoreview.rs `comment_body`, nothing of theirs in it)
/// is told as their agent's; a review's text with an agent's review in it may hold words of
/// theirs too (a draft's, or what they wrote as they submitted it), so it's told as theirs with
/// the agent's in it. That an agent's review isn't its person's word is said once, in the skill's
/// *Messages from Codealong*: "ana's agent (Codex) commented" says whose it is.
fn told(author: &str, done: &str, body: &str, whole: bool) -> String {
    let (agents, text) = agents_in(body);
    let names = agents.join(" and ");
    match (agents.is_empty(), whole) {
        (true, _) => format!("{author} {done}: “{}”", excerpt(&text)),
        (false, true) => format!("{author}'s agent ({names}) {done}: “{}”", excerpt(&text)),
        (false, false) => format!("{author} {done}, with their agent's review ({names}) in it: “{}”", excerpt(&text)),
    }
}

fn excerpt(body: &str) -> String {
    let body = body.trim();
    if body.chars().count() <= BODY_CHARS {
        return body.to_string();
    }
    let cut: String = body.chars().take(BODY_CHARS).collect();
    format!("{}…", cut.trim_end())
}

/// What an open PR's message ends with, as a review handed back does: codealong-core's news.rs.
pub use codealong_core::news::NOT_A_MERGE;

/// What a merged or closed PR's news ends with: what someone wrote on it once it ended (alone,
/// where the session knew of the merge) isn't work to take on, though the skill says a PR's news
/// is the session's to take on (review of #599).
pub const ENDED: &str = "Nothing more is wanted on it, unless you were told otherwise.";

/// What a nudge that tells of `about` leaves out that a session may be waiting on: an approval,
/// with every setting but `everything`, and a merge where it doesn't tell of one. None where it
/// tells of both, as a watched PR's does (`about_of`). A session told what happened on its PR
/// took it that it would hear of the approval it waited on too, and sat all night after it came
/// (2026-11-16), so its messages say so (`message`), as `pr nudge` and `pr show` do.
pub fn left_out(about: NudgeAbout) -> Option<&'static str> {
    match about {
        NudgeAbout::Everything => None,
        a if a.merges() => Some("approvals"),
        _ => Some("approvals and merges"),
    }
}

/// The line an open PR's news ends with where its nudge leaves something out (`left_out`), and
/// how to hear of it; empty where it leaves nothing out or the PR has ended. A line of its own,
/// after a newline, so the news's list stays a list.
pub fn left_out_line(pr: &PrItem, about: NudgeAbout) -> String {
    match left_out(about).filter(|_| pr.state.is_open()) {
        Some(what) => format!("\nIts {what} aren't passed on to you: `codealong pr watch {}` if you wait on one.", pr.key),
        None => String::new(),
    }
}

/// What the session is told: the PR, each new thing on it, where it stands, and, while it's open,
/// that it's no go-ahead to merge (`NOT_A_MERGE`): a message that came by itself must never read
/// as your go-ahead to merge (asked 2026-10-09). None when nothing new was by someone else (the PR's own agent pushed, say). `detail` is the PR as GitHub has it now, read when `why.since` says to; `login` is who
/// `gh` is signed in as, whose reviews aren't news. Only what `about` tells of is said (`keep`):
/// with feedback only, an approval or a dismissal among the reviews isn't either.
#[cfg(test)]
pub fn words(pr: &PrItem, why: &Why, detail: Option<&PrDetail>, login: Option<&str>, about: NudgeAbout) -> Option<String> {
    news(pr, why, detail, login, about, None).map(|(text, _)| text)
}

/// `words`, and whether they tell of an approval (`Nudger::told_approval`). An approval without
/// words of its own isn't news on a PR that has ended, whose merge or close is, nor once
/// `approval_told` says the session was told of it (`Job::approval_told`).
#[cfg(test)]
fn news(pr: &PrItem, why: &Why, detail: Option<&PrDetail>, login: Option<&str>, about: NudgeAbout, approval_told: Option<i64>) -> Option<(String, bool)> {
    news_filtered(pr, why, detail, login, about, approval_told, &[], &HashSet::new())
}

/// `news`, skipping bot reviews/comments not allowlisted in `allowed_bots` (`filter::author_allowed`)
/// and comments classified as non-actionable (`ignored_comments`, from `prasks.rs`).
#[allow(clippy::too_many_arguments)]
fn news_filtered(pr: &PrItem, why: &Why, detail: Option<&PrDetail>, login: Option<&str>, about: NudgeAbout, approval_told: Option<i64>, allowed_bots: &[String], ignored_comments: &HashSet<String>) -> Option<(String, bool)> {
    let why = &keep(about, pr.state.is_open(), why.clone());
    let mut items: Vec<String> = Vec::new();
    let (mut approved_said, mut changes_said, mut approval) = (false, false, false);
    if let (Some(since), Some(d)) = (why.since, detail) {
        let fresh = |at: Option<i64>| at.is_some_and(|t| t > since);
        // A review's own words come as a comment at the same time by the same author.
        let mut said: Vec<&str> = Vec::new();
        // With feedback only, an approval or a dismissal isn't told, nor its words: the latest
        // review's, nor an earlier one's (`PrComment::review`), which the detail keeps as a comment.
        let not_feedback = |state: &str| about != NudgeAbout::Everything && matches!(state, "APPROVED" | "DISMISSED");
        for r in d.reviews.iter().filter(|r| fresh(r.at) && Some(r.author.as_str()) != login && filter::author_allowed(&r.author, r.bot, allowed_bots)) {
            let body = d.comments.iter().find(|c| c.author == r.author && c.at == r.at && c.path.is_none()).map(|c| c.id.as_str());
            said.extend(body);
            let words = match r.state.as_str() {
                "APPROVED" => {
                    approved_said = true;
                    "approved it"
                }
                "CHANGES_REQUESTED" => {
                    changes_said = true;
                    "asked for changes"
                }
                "DISMISSED" => "had a review dismissed",
                _ => "reviewed it",
            };
            let told_before = r.at.zip(approval_told).is_some_and(|(at, told)| at <= told);
            if not_feedback(&r.state) || (r.state == "APPROVED" && body.is_none() && (!pr.state.is_open() || told_before)) {
                continue;
            }
            if r.state == "COMMENTED" && body.is_some_and(|id| ignored_comments.contains(id)) {
                continue;
            }
            approval |= r.state == "APPROVED";
            match body.and_then(|id| d.comments.iter().find(|c| c.id == id)) {
                Some(c) => items.push(told(&r.author, words, &c.body, false)),
                None => items.push(format!("{} {words}.", r.author)),
            }
        }
        let mut comments: Vec<_> = d
            .comments
            .iter()
            .filter(|c| fresh(c.at) && !c.mine && !said.contains(&c.id.as_str()) && !c.review.as_deref().is_some_and(not_feedback) && filter::author_allowed(&c.author, c.bot, allowed_bots) && !ignored_comments.contains(&c.id))
            .collect();
        comments.sort_by_key(|c| c.at);
        // A line comment has no mark of its own: one that went in with a review that has an
        // agent's review in it (`draft_plan` puts its comments on their lines) may be the agent's.
        let agent_reviews: HashMap<&str, String> = d.comments.iter().filter(|c| c.review.is_some()).filter_map(|c| Some((c.id.as_str(), Some(agents_in(&c.body).0.join(" and ")).filter(|n| !n.is_empty())?))).collect();
        for c in comments {
            let done = c.path.as_ref().map_or_else(|| "commented".to_string(), |path| format!("commented on {path}"));
            match c.in_review.as_deref().and_then(|r| agent_reviews.get(r)).filter(|_| c.path.is_some() && agents_in(&c.body).0.is_empty()) {
                Some(names) => items.push(format!("{} {done}, in a review with their agent's review ({names}) in it: “{}”", c.author, excerpt(&c.body))),
                // A review's own text is told with its review; any other comment with an agent's
                // review in it is one Codealong posted whole.
                None => items.push(told(&c.author, &done, &c.body, c.review.is_none() && c.path.is_none())),
            }
        }
    }
    if why.approved && !approved_said && approval_told.is_none() && pr.state.is_open() {
        items.push(approved_line(detail));
        approval = true;
    }
    if why.changes && !changes_said {
        items.push("Changes were asked for.".into());
    }
    if !why.failed.is_empty() {
        items.push(format!("Its checks failed: {}.", why.failed.join(", ")));
    }
    // A conflict on a PR that ended is no news.
    let conflicts = why.conflicts && why.ended.is_none();
    if conflicts {
        items.push(match pr.base.as_deref() {
            Some(base) => format!("Its branch now conflicts with {base}, its base."),
            None => "Its branch now conflicts with its base.".into(),
        });
    }
    match why.ended {
        Some(PrState::Merged) => items.push("It was merged.".into()),
        Some(_) => items.push("It was closed without being merged.".into()),
        None => {}
    }
    if items.is_empty() {
        return None;
    }
    let whose = if pr.mine { "your PR" } else { "PR" };
    // Where it stands would say the conflict again.
    let standing = if pr.state.is_open() && !conflicts { standing(pr) } else { "" };
    let next = if why.ended.is_some() || !pr.state.is_open() { ENDED } else { NOT_A_MERGE };
    // A comment's further lines go under its happening, so a list in a comment doesn't read as
    // more happenings (`glance`).
    let list: Vec<String> = items.iter().map(|i| crate::glance::item(i)).collect();
    // The PR's primary did none of its work (board.rs `pr_item`): a helper it started made it,
    // say. It may not know the PR by its number.
    let came = if pr.taken_over {
        format!("Another session did its work (a helper of yours, say); `codealong pr show {}` names it. ", pr.key)
    } else {
        String::new()
    };
    let last = format!("{came}{standing}{next}");
    Some((format!("On {whose} #{} “{}” ({}):\n{}\n{}", pr.number, pr.title.trim(), pr.url, list.join("\n"), last.trim_end()).trim_end().to_string(), approval))
}

/// What a PR's news (`words`) comes to on its card in the conversation (glance.rs): the PR, and
/// each thing that happened in a few words, without what was said, whose agent's review it was,
/// or what the session is to do about it, which the whole message has.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    let rest = text.strip_prefix("On your PR #").or_else(|| text.strip_prefix("On PR #"))?;
    let (head, body) = rest.split_once(":\n")?;
    let (number, named) = head.split_once(' ')?;
    // The title is quoted, the address in parentheses after it, and a title can hold either.
    let at = named.rfind("” (")?;
    let title = named[..at].strip_prefix('“')?;
    let url = named[at + "” (".len()..].strip_suffix(')')?;
    // What follows a happening's first words: its words, an agent's part in it, what's to do.
    // Boilerplate subjects ("Its branch now …", "It was …") are trimmed so the card stays brief.
    let short = |item: &str| -> String {
        let cut = [": “", ", with their agent's review", ", from ", ", in a review", "; "].iter().filter_map(|m| item.find(m)).min().unwrap_or(item.len());
        let s = item[..cut].trim().trim_end_matches('.');
        if let Some(base) = s.strip_prefix("Its branch now conflicts with ").and_then(|r| r.strip_suffix(", its base")) {
            format!("conflicts with {base}")
        } else if s == "Its branch now conflicts with its base" {
            "conflicts".to_string()
        } else if let Some(rest) = s.strip_prefix("Its branch now ") {
            rest.to_string()
        } else if let Some(rest) = s.strip_prefix("Its ") {
            rest.to_string()
        } else if s == "It was closed without being merged" {
            "closed".to_string()
        } else if let Some(rest) = s.strip_prefix("It was ") {
            rest.to_string()
        } else if s == "Changes were asked for" {
            "changes requested".to_string()
        } else if let Some(who) = s.strip_suffix(" asked for changes") {
            format!("{who} requested changes")
        } else if let Some(who) = s.strip_suffix(" had a review dismissed") {
            format!("{who}'s review dismissed")
        } else {
            s.to_string()
        }
    };
    // A happening starts its line with "- ", a comment's further lines indented under it
    // (`glance::item`). Before they were, a comment's lines started where a happening's do: a
    // line inside a happening's quote is the comment's, so a list in one isn't taken for
    // happenings. Its quote ends on the line that ends with its closing quote, which `words` puts
    // after the comment however `excerpt` cut it and whatever quotes the comment has.
    let quoting = |l: &str| l.contains('“') && !l.trim_end().ends_with('”');
    let mut open = false;
    let mut parts = Vec::new();
    for l in body.lines() {
        match l.strip_prefix("- ").filter(|_| !open) {
            Some(item) => {
                parts.push(short(item));
                open = quoting(l);
            }
            None if open => open = !l.trim_end().ends_with('”'),
            None => {}
        }
    }
    let parts = parts.into_iter().filter(|s| !s.is_empty());
    Some(crate::glance::Glance {
        about: crate::glance::About::Pr,
        pr: Some(crate::glance::Pr { number: number.parse().ok()?, title: title.trim().to_string(), url: Some(url.to_string()) }),
        parts: parts.map(|line| crate::glance::Part { line: crate::glance::cut(&line), ..crate::glance::Part::default() }).collect(),
        ..crate::glance::Glance::default()
    })
}

/// Where an open PR stands, for the message's last line; empty when there's nothing to say.
fn standing(pr: &PrItem) -> &'static str {
    match (pr.merge, &pr.checks) {
        (Merge::Clean, _) => "Ready to merge. ",
        (Merge::Conflicts, _) => "Its branch conflicts with its base. ",
        (Merge::Behind, _) => "Its branch is behind its base, which the repo wants brought up to date first. ",
        (_, c) if c.failed > 0 => "Some of its checks failed. ",
        (_, c) if c.pending > 0 => "Its checks are still running. ",
        _ => "",
    }
}

/// The message for a job, given how reading the PR's detail went (None when it wasn't read):
/// None when there's nothing to say, and an error when the detail couldn't be read and this
/// isn't the last try, to try again rather than leave out what others wrote. An open PR's ends
/// with what its nudge leaves out while the session runs (`left_out`), and how to hear of it.
#[cfg(test)]
fn message(job: &Job, detail: Option<Result<&PrDetail, &str>>, login: Option<&str>) -> Result<Option<String>, String> {
    message_news(job, detail, login).map(|news| news.map(|(text, _)| text))
}

/// `message`, and whether it tells of an approval (`news`).
#[cfg(test)]
fn message_news(job: &Job, detail: Option<Result<&PrDetail, &str>>, login: Option<&str>) -> Result<Option<(String, bool)>, String> {
    message_news_filtered(job, detail, login, &[], &HashSet::new())
}

/// `message_news`, with bot allowlisting and `prasks.rs` non-actionable comment filtering.
fn message_news_filtered(job: &Job, detail: Option<Result<&PrDetail, &str>>, login: Option<&str>, allowed_bots: &[String], ignored_comments: &HashSet<String>) -> Result<Option<(String, bool)>, String> {
    let detail = match detail {
        // Read only for who approved it, it isn't waited for: the approval goes without their names.
        Some(Err(e)) if !job.last && job.why.since.is_some() => return Err(format!("What's new on {} couldn't be read: {e}", job.pr.key)),
        Some(Ok(d)) => Some(d),
        _ => None,
    };
    let said = news_filtered(&job.pr, &job.why, detail, login, job.about, job.approval_told, allowed_bots, ignored_comments);
    Ok(said.map(|(text, approval)| (format!("{text}{}", left_out_line(&job.pr, job.runs_about)), approval)))
}

/// Does each job in turn: reads the PR's detail from GitHub where its `updatedAt` moved (once
/// for the jobs that share it), filters bot and non-actionable comments, works out the message,
/// and sends it to the session as a window's send does; tells `nudger` how each went, then does
/// what it's owed besides (`Nudger::more`) until nothing is; and tells the engine, which says so
/// in a notice when something didn't go.
pub fn send_now(engine: &Handle, nudger: &Mutex<Nudger>, jobs: Vec<Job>) {
    let read = |pr: &PrItem| crate::github::detail(&pr.repo_slug, pr.number).map_err(|e| e.to_string());
    let knows = |job: &Job| merged::session_knows(engine, &job.pr, &job.session);
    let filter_for = |job: &Job, detail: Option<&PrDetail>| -> (Vec<String>, HashSet<String>) {
        let Ok(cfg) = crate::config::current() else { return (Vec::new(), HashSet::new()) };
        let allowed = engine.read(|b| b.repo_settings.pull_requests(&cfg.pull_requests, &job.pr).nudge_bots.clone());
        let ignored = match (job.why.since, detail) {
            (Some(since), Some(d)) if !job.pr.watched => {
                let fresh: Vec<&crate::github::PrComment> = d
                    .comments
                    .iter()
                    .filter(|c| c.at.is_some_and(|t| t > since) && !c.mine && filter::author_allowed(&c.author, c.bot, &allowed))
                    .collect();
                let project = (!job.pr.project.is_empty()).then_some(job.pr.project.as_str());
                filter::ask_non_actionable(&cfg, project, &job.pr.title, &fresh)
            }
            _ => HashSet::new(),
        };
        (allowed, ignored)
    };
    let went = send_all_with(engine, nudger, jobs, read, knows, filter_for, |job, text| triage::triage_nudge(engine, job, text), |job, text| deliver(engine, job, text), follow, crate::util::now_ms);
    engine.went(Trouble::Nudges, went);
}

/// How delivering a job's message went, where nothing failed.
#[derive(Debug, PartialEq)]
enum Delivered {
    /// Told its session, with the copy it went on as where it was resumed as one.
    Sent(Option<String>),
    /// Nothing was sent: since the job was made, its session stopped, was blocked or archived, or
    /// is no longer resumed for the PR's news. What the job read is still news to it (`read`).
    Skipped,
}

/// Where `deliver` sends a PR nudge given the current board and archive: to the session directly,
/// waking a stopped primary, to its bot (when the bot has rotated past or outgrown `job.session`,
/// or is paused, when it waits there), or nowhere.
#[derive(Debug, PartialEq, Eq)]
enum DeliverTo {
    Send,
    Wake,
    Bot { id: String, name: String },
    Skip,
}

fn deliver_target(board: &Board, archived: &ArchivedIndex, job: &Job) -> DeliverTo {
    if board.automation_blocked(&job.session) {
        return DeliverTo::Skip;
    }
    if crate::bots::had_in(board, archived, &job.session).is_some_and(|b| b.bot.archived_at.is_some()) {
        return DeliverTo::Skip;
    }
    if let Some(bot) = crate::bots::gone_on_from_in(board, archived, &job.session).or_else(|| crate::bots::outgrown(board, &job.session)).or_else(|| crate::bots::had_in(board, archived, &job.session).filter(|b| b.bot.paused)) {
        if bot.session.as_deref().is_some_and(|cur| board.automation_blocked(cur)) {
            return DeliverTo::Skip;
        }
        if job.stopped && bot.session.as_deref() == Some(job.session.as_str()) && !still_due(board, job) {
            return DeliverTo::Skip;
        }
        let pr_now = board.prs.iter().find(|p| p.key == job.pr.key);
        if pr_now.is_some_and(|p| (p.state.is_open() && !p.nudge) || p.primary.as_deref().is_some_and(|k| k != job.session && bot.session.as_deref() != Some(k))) {
            return DeliverTo::Skip;
        }
        if job.stopped && bot.session.is_none() && board.pr_stopped.get(&job.pr.key) == Some(&Stopped::Beside) {
            return DeliverTo::Skip;
        }
        return DeliverTo::Bot { id: bot.bot.id.clone(), name: bot.bot.name.clone() };
    }
    if !job.stopped {
        if runs_here(board, &job.session) { DeliverTo::Send } else { DeliverTo::Skip }
    } else if still_due(board, job) {
        DeliverTo::Wake
    } else {
        DeliverTo::Skip
    }
}

/// Sends a job's message as a window's send does, by `send::tell` (`tell_now`, into the turn,
/// for news that waited long for it: `Job::now`), or `send::tell_waking` for a session that isn't
/// running, if that still goes (`still_due`). A nudge aimed at a bot's retired or outgrown session
/// goes to the bot (`bots::post`) instead of resurrecting or overflowing the old session.
fn deliver(engine: &Handle, job: &Job, text: &str) -> Result<Delivered, String> {
    let (board, archived) = engine.snapshot();
    let target = deliver_target(&board, &archived, job);
    let tell = if job.now { crate::send::tell_now } else { crate::send::tell };
    let told = match target {
        DeliverTo::Skip => return Ok(Delivered::Skipped),
        DeliverTo::Bot { id, name } => {
            let asked = crate::schedules::Fired {
                id: crate::schedules::fired_id(),
                schedule: id,
                at: crate::util::now_ms(),
                title: format!("PR {}", job.pr.key),
                text: text.to_string(),
                by_hand: true,
                codealong: true,
                ..Default::default()
            };
            return crate::bots::post(asked)
                .map(|_| Delivered::Sent(None))
                .map_err(|e| format!("“{name}” wasn't told what's new on {}: {}", job.pr.key, crate::util::words(e)));
        }
        DeliverTo::Send => tell(engine, &job.session, text).map(|_| Delivered::Sent(None)),
        DeliverTo::Wake => bring_back(engine, &job.session).and_then(|_| crate::send::tell_waking(engine, &job.session, text)).map(|resumed| match resumed {
            Some(r) => Delivered::Sent(r.key.filter(|k| *k != job.session)),
            None => Delivered::Skipped,
        }),
    };
    told.map_err(|e| {
        let title = engine.read(|b| b.session(&job.session).map(|(_, s)| s.title.clone())).unwrap_or_else(|| job.session.clone());
        format!("“{title}” wasn't told what's new on {}: {e}", job.pr.key)
    })
}

/// Takes a PR's primary session that's Done (board/prs.rs `done_primaries`) out of the archive
/// before it's resumed for the PR's news, as a message of yours would
/// (actions/prompts.rs `unarchive_to_send`): it's back in your list, Done no longer,
/// and a harness may not go on with one it archived (Codex resumes no archived thread).
fn bring_back(engine: &Handle, key: &str) -> anyhow::Result<()> {
    if !engine.find_session(key).is_some_and(|(_, s)| s.archived) {
        return Ok(());
    }
    engine.archive(key, false).map_err(|e| anyhow::anyhow!("it couldn't be taken out of the archive to be told: {e:#}"))?;
    crate::dismissed::undone(key);
    Ok(())
}

/// `send_now`, reading a PR's detail with `read`, checking whether the session already merged the
/// PR with `knows_merged`, sending with `tell`, moving PR primary links with `follow_pr`, and
/// telling the time with `now`, in rounds: the jobs it was handed, then what `Nudger::more` hands
/// out after each round. What the jobs came to, for the notice it leaves (`Outcomes`).
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn send_all(
    engine: &Handle,
    nudger: &Mutex<Nudger>,
    jobs: Vec<Job>,
    read: impl FnMut(&PrItem) -> Result<PrDetail, String>,
    knows_merged: impl FnMut(&Job) -> bool,
    mut tell: impl FnMut(&Job, &str) -> Result<Option<String>, String>,
    follow_pr: impl FnMut(&Handle, &str, &str) -> Result<(), String>,
    now: impl Fn() -> i64,
) -> Result<(), String> {
    send_all_with(engine, nudger, jobs, read, knows_merged, |_, _| (Vec::new(), HashSet::new()), |_, text| Some(text), |job, text| tell(job, text).map(Delivered::Sent), follow_pr, now)
}

#[allow(clippy::too_many_arguments)]
fn send_all_with(
    engine: &Handle,
    nudger: &Mutex<Nudger>,
    jobs: Vec<Job>,
    mut read: impl FnMut(&PrItem) -> Result<PrDetail, String>,
    mut knows_merged: impl FnMut(&Job) -> bool,
    mut filter_for: impl FnMut(&Job, Option<&PrDetail>) -> (Vec<String>, HashSet<String>),
    mut triage: impl FnMut(&Job, String) -> Option<String>,
    mut tell: impl FnMut(&Job, &str) -> Result<Delivered, String>,
    mut follow_pr: impl FnMut(&Handle, &str, &str) -> Result<(), String>,
    now: impl Fn() -> i64,
) -> Result<(), String> {
    let login = engine.read(|b| b.github_login.clone());
    let mut outcomes = Outcomes::default();
    let mut jobs = jobs;
    while !jobs.is_empty() {
        // Read afresh each round: a retry has news its first try didn't, or GitHub answers now.
        let mut details: HashMap<(String, i64), Result<PrDetail, String>> = HashMap::new();
        for mut job in jobs {
            // One that falls over is told as failed, so its session isn't left waiting on a send
            // that never says how it went.
            let mut told_approval = false;
            let mut read_to = None;
            let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if job.why.ended == Some(PrState::Merged) && !job.user_merged && knows_merged(&job) {
                    job.why.ended = None;
                }
                if job.why == Why::default() {
                    return Ok(None);
                }
                // Read for what's new since, or only for who approved it (`approved_line`), where an
                // approval is all there is to tell: then nothing in it is told but their names.
                let detail = job.why.since.or(job.why.approved.then_some(job.pr.updated_at)).map(|since| details.entry((job.pr.key.clone(), since)).or_insert_with(|| read(&job.pr)).as_ref().map_err(String::as_str));
                read_to = detail.filter(|_| job.why.since.is_some()).and_then(|r| r.ok()).and_then(|d| d.reviews.iter().filter_map(|r| r.at).chain(d.comments.iter().filter_map(|c| c.at)).max());
                let (allowed_bots, ignored_comments) = filter_for(&job, detail.and_then(|r| r.ok()));
                message_news_filtered(&job, detail, login.as_deref(), &allowed_bots, &ignored_comments).and_then(|news| match news {
                    Some((text, approval)) => match triage(&job, text) {
                        Some(text) => {
                            told_approval = approval;
                            tell(&job, &text).map(|delivered| match delivered {
                                Delivered::Sent(copy) => copy,
                                // Nothing was told, so what it read is still news.
                                Delivered::Skipped => {
                                    read_to = None;
                                    None
                                }
                            })
                        }
                        None => Ok(None),
                    },
                    None => Ok(None),
                })
            }))
            .unwrap_or_else(|_| Err(format!("Telling a session what's new on {} stopped partway.", job.pr.key)));
            let copy = went.as_ref().ok().cloned().flatten().filter(|k| k != &job.session);
            let again = {
                let mut nudger = nudger.lock().unwrap_or_else(|e| e.into_inner());
                let at = now();
                let again = nudger.told(&job, went.is_ok(), at);
                if told_approval && went.is_ok() {
                    nudger.told_approval(&job, at);
                }
                if let Some(read_to) = read_to.filter(|_| went.is_ok()) {
                    nudger.read_through(&job, read_to);
                }
                if let Some(copy) = &copy {
                    nudger.went_on_as(&job.session, copy, at);
                }
                again
            };
            if let Some(copy) = copy {
                outcomes.followed(follow_pr(engine, &job.session, &copy));
                // After `follow_pr`: `board/prs.rs` `pr_primary` drops archived sessions from
                // `primary`, so `follow` has to read `p.primary == Some(from)` before `hand_over`
                // archives `from`.
                crate::actions::hand_over(engine, &job.session, &copy);
            }
            outcomes.went(&job, went.err().map(|e| if again { format!("{e} Codealong tries again in a few minutes.") } else { e }));
        }
        // What a session was owed besides, which one job at a time held back, goes now rather than
        // with the next board that changed.
        let (board, archived) = engine.snapshot();
        jobs = nudger.lock().unwrap_or_else(|e| e.into_inner()).more_with(&board, &archived, now());
    }
    outcomes.notice()
}

/// What a worker's jobs came to, for the notice it leaves (`Handle::nudged`): each PR's last send,
/// so a retry that went takes back the failure before it, whichever session it went to (a copy
/// the PR's primary went on as meanwhile, `Nudger::went_on_as`), and each copy that couldn't be
/// made its PRs' primary (`follow`).
#[derive(Default)]
struct Outcomes {
    sends: BTreeMap<String, String>,
    follows: Vec<String>,
}

impl Outcomes {
    fn went(&mut self, job: &Job, failed: Option<String>) {
        let key = crate::prlinks::pr_key(&job.pr.key);
        match failed {
            Some(e) => self.sends.insert(key, e),
            None => self.sends.remove(&key),
        };
    }

    fn followed(&mut self, went: Result<(), String>) {
        self.follows.extend(went.err());
    }

    fn notice(self) -> Result<(), String> {
        let all: Vec<String> = self.sends.into_values().chain(self.follows).collect();
        if all.is_empty() { Ok(()) } else { Err(all.join(" ")) }
    }
}

/// Makes the copy a session was resumed as (Claude Code copies a session a background job had
/// into a new job) the primary of the PRs it was primary of, in its place, as Primary session in a
/// PR's menu does: the copy carries their work on, and the session it copied, which no longer
/// runs, would otherwise go on being told, and be resumed again beside it.
fn follow(engine: &Handle, from: &str, copy: &str) -> Result<(), String> {
    let (title, prs) = engine.read(|b| (b.session(from).map(|(_, s)| s.title.clone()), b.prs.iter().filter(|p| p.primary.as_deref() == Some(from)).map(|p| p.key.clone()).collect::<Vec<_>>()));
    let now = crate::util::now_ms();
    crate::prlinks::change(|links| prs.iter().fold(false, |changed, pr| links.set_primary(pr, copy, now) || changed))
        .map_err(|e| format!("“{}” went on as {copy}, which couldn't be made the primary session of {} in its place: {e:#}", title.as_deref().unwrap_or(from), prs.join(", ")))?;
    engine.pr_links_changed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automate::COPY_MS;
    use crate::github::{PrComment, PrReview};
    use crate::model::{Checks, PrSession, Session};

    /// An open PR of yours with its nudge on, last updated at `UPDATED`, whose primary session is
    /// the first of `sessions`.
    fn pr(key: &str, state: PrState, sessions: &[&str]) -> PrItem {
        PrItem {
            key: key.into(),
            repo_slug: key.split('#').next().unwrap().into(),
            repo: "spark".into(),
            project: "Spruce".into(),
            number: key.rsplit('#').next().unwrap().parse().unwrap(),
            title: "Let the agent add photos".into(),
            url: format!("https://github.com/{}/pull/{}", key.split('#').next().unwrap(), key.rsplit('#').next().unwrap()),
            state,
            author: Some("me".into()),
            mine: true,
            review_requested: false,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None, snoozed_wake: None,
            nudge: state.is_open(),
            nudge_by_default: false,
            watched: false,
            review_first: false,
            waits_to_merge: false,
            taken_over: false,
            primary: sessions.first().map(|k| k.to_string()),
            primary_by: None,
            head: "photos".into(),
            base: Some("main".into()),
            checks: Checks::default(),
            merge: Merge::Unknown,
            additions: 1,
            deletions: 0,
            changed_files: 1,
            created_at: 0,
            updated_at: UPDATED,
            merged_at: None,
            closed_at: None,
            lanes: vec!["/work".into()],
            sessions: sessions.iter().map(|k| PrSession { key: (*k).into(), lane: "/work".into(), pushes: 0, primary: None, via_helper: false }).collect(),
            head_oid: None,
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            deploy: None,
            shared_review: Default::default(),
        }
    }

    const UPDATED: i64 = 1_000_000;

    fn off(p: PrItem) -> PrItem {
        PrItem { nudge: false, ..p }
    }

    fn live(key: &str) -> Session {
        Session { live: true, ..crate::fixtures::session(key) }
    }

    fn board(prs: Vec<PrItem>, sessions: Vec<Session>) -> Board {
        Board { prs, lanes: vec![crate::fixtures::lane("/work", sessions)], ..Board::default() }
    }

    const A: &str = "claude:claude:a";
    const B: &str = "claude:claude:b";

    fn comment(id: &str, author: &str, body: &str, at: i64, path: Option<&str>, mine: bool) -> PrComment {
        PrComment { id: id.into(), author: author.into(), bot: false, body: body.into(), at: Some(at), url: None, path: path.map(String::from), line: None, before: false, outdated: false, replies: 0, resolved: false, mine, review: None, in_review: None }
    }

    fn detail(reviews: Vec<PrReview>, comments: Vec<PrComment>) -> PrDetail {
        PrDetail { body: String::new(), body_html: String::new(), mergeable: None, commits: 1, reviews, requested: vec![], comments, files: vec![], more_files: false }
    }

    /// The jobs due on `b` at `NOW`, each told as sent.
    fn sent(nudger: &mut Nudger, b: &Board) -> Vec<Job> {
        let jobs = nudger.due(b, NOW);
        for job in &jobs {
            assert!(!nudger.told(job, true, NOW));
        }
        jobs
    }

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn provider_flags_drop_pr_news_including_news_queued_before_the_flag() {
        let initial = board(vec![pr("o/r#1", PrState::Open, &[A])], vec![live(A)]);
        let mut nudger = Nudger::default();
        assert!(nudger.due(&initial, NOW).is_empty());
        let mut changed = initial.clone();
        changed.prs[0].updated_at += 1;
        changed.lanes[0].sessions[0].status = crate::model::Status::Needs;
        assert!(nudger.due(&changed, NOW + 1).is_empty());
        changed.lanes[0].sessions[0].status = crate::model::Status::Idle;
        changed.lanes[0].sessions[0].flagged = true;
        assert!(nudger.more(&changed, NOW + 2).is_empty());
        changed.prs[0].updated_at += 1;
        assert!(nudger.due(&changed, NOW + 3).is_empty());
        changed.sessions.block_flagged_sessions = false;
        changed.prs[0].updated_at += 1;
        assert_eq!(nudger.due(&changed, NOW + 4).len(), 1);
    }

    #[test]
    fn an_update_on_a_pr_its_on_for_is_a_job_for_the_sessions_that_run_here_once() {
        let mut nudger = Nudger::default();
        let sessions = vec![live(A), Session { live: false, ..crate::fixtures::session(B) }];
        // First seen: noted. Then updated on GitHub: a job to read what's new since, for the
        // session that runs.
        assert!(sent(&mut nudger, &board(vec![pr("o/r#1", PrState::Open, &[A, B])], sessions.clone())).is_empty());
        let moved = PrItem { updated_at: UPDATED + 5, ..pr("o/r#1", PrState::Open, &[A, B]) };
        let jobs = sent(&mut nudger, &board(vec![moved.clone()], sessions.clone()));
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].session.as_str(), jobs[0].why.clone()), (A, Why { since: Some(UPDATED), ..Why::default() }));
        assert!(sent(&mut nudger, &board(vec![moved.clone()], sessions.clone())).is_empty(), "told once");
        // Approved, with the update that brought it; then changes asked for; then merged.
        let approved = PrItem { state: PrState::Approved, updated_at: UPDATED + 9, ..moved.clone() };
        assert_eq!(sent(&mut nudger, &board(vec![approved.clone()], sessions.clone()))[0].why, Why { since: Some(UPDATED + 5), approved: true, ..Why::default() });
        let changes = PrItem { state: PrState::Changes, ..approved.clone() };
        assert_eq!(sent(&mut nudger, &board(vec![changes], sessions.clone()))[0].why, Why { changes: true, ..Why::default() });
        let merged = off(PrItem { state: PrState::Merged, ..approved });
        assert_eq!(sent(&mut nudger, &board(vec![merged.clone()], sessions.clone()))[0].why, Why { ended: Some(PrState::Merged), ..Why::default() });
        assert!(sent(&mut nudger, &board(vec![merged], sessions)).is_empty(), "and nothing after");
    }

    #[test]
    fn checks_failing_is_told_once_and_the_approval_it_had_when_turned_on() {
        let mut nudger = Nudger::default();
        let failing = |n: u32| PrItem { checks: Checks { failed: n, failing: vec!["lint".into()], ..Checks::default() }, ..pr("o/r#1", PrState::Open, &[A]) };
        sent(&mut nudger, &board(vec![failing(0)], vec![live(A)]));
        assert_eq!(sent(&mut nudger, &board(vec![failing(1)], vec![live(A)]))[0].why, Why { failed: vec!["lint".into()], ..Why::default() });
        assert!(sent(&mut nudger, &board(vec![failing(2)], vec![live(A)])).is_empty(), "still failing is no news");
        // Off for a PR that's approved; turned on: told of the approval it has, and not of what
        // happened while it was off.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &board(vec![off(pr("o/r#2", PrState::Open, &[A]))], vec![live(A)]));
        assert!(sent(&mut nudger, &board(vec![off(PrItem { updated_at: UPDATED + 1, ..pr("o/r#2", PrState::Approved, &[A]) })], vec![live(A)])).is_empty());
        let on = PrItem { updated_at: UPDATED + 2, ..pr("o/r#2", PrState::Approved, &[A]) };
        assert_eq!(sent(&mut nudger, &board(vec![on], vec![live(A)]))[0].why, Why { approved: true, ..Why::default() });
    }

    #[test]
    fn only_the_prs_primary_session_is_told_and_only_while_it_runs() {
        let mut nudger = Nudger::default();
        let both = vec![live(A), live(B)];
        let at = |updated: i64, primary: Option<&str>| PrItem { updated_at: updated, primary: primary.map(String::from), ..pr("o/r#1", PrState::Open, &[A, B]) };
        sent(&mut nudger, &board(vec![at(UPDATED, Some(A))], both.clone()));
        let jobs = sent(&mut nudger, &board(vec![at(UPDATED + 1, Some(A))], both.clone()));
        assert_eq!(jobs.iter().map(|j| j.session.as_str()).collect::<Vec<_>>(), [A]);
        // Another picked: it's told from then on.
        let jobs = sent(&mut nudger, &board(vec![at(UPDATED + 2, Some(B))], both.clone()));
        assert_eq!(jobs.iter().map(|j| j.session.as_str()).collect::<Vec<_>>(), [B]);
        // The primary stopped: nobody, though another of its sessions runs.
        assert!(sent(&mut nudger, &board(vec![at(UPDATED + 3, Some(B))], vec![live(A), Session { live: false, ..crate::fixtures::session(B) }])).is_empty());
        assert!(sent(&mut nudger, &board(vec![at(UPDATED + 4, None)], both)).is_empty());
    }

    /// A session on this Mac that isn't running.
    fn stopped(key: &str) -> Session {
        Session { live: false, ..crate::fixtures::session(key) }
    }

    /// `board` as the engine makes it with `[sessions] resume_for_pr_news` on, every session that
    /// isn't running one Codealong can reach once it's out of the archive.
    fn resuming(prs: Vec<PrItem>, sessions: Vec<Session>) -> Board {
        let mut b = board(prs, sessions);
        b.pr_stopped = stopped_primaries(&b, &BTreeSet::new(), true, NOW, |s| !s.archived);
        b
    }

    #[test]
    fn a_primary_that_stopped_is_resumed_for_what_asks_for_work() {
        let mut nudger = Nudger::default();
        let gone = stopped(A);
        let at = |updated: i64, state| PrItem { updated_at: updated, ..pr("o/r#1", state, &[A]) };
        sent(&mut nudger, &resuming(vec![at(UPDATED, PrState::Open)], vec![gone.clone()]));
        // Commented on: it's resumed to be told, of what asks for work only.
        let jobs = sent(&mut nudger, &resuming(vec![at(UPDATED + 1, PrState::Open)], vec![gone.clone()]));
        assert_eq!(jobs.iter().map(|j| (j.session.as_str(), j.stopped, j.about, j.runs_about)).collect::<Vec<_>>(), [(A, true, NudgeAbout::FeedbackAndChecks, NudgeAbout::Everything)]);
        // An approval, a merge or a close is no reason to start it, nor what the board knows of
        // them when GitHub can't be read.
        assert!(sent(&mut nudger, &resuming(vec![at(UPDATED + 1, PrState::Approved)], vec![gone.clone()])).is_empty());
        assert!(sent(&mut nudger, &resuming(vec![off(at(UPDATED + 1, PrState::Merged))], vec![gone.clone()])).is_empty());
        let approved = Job { last: true, ..jobs[0].clone() };
        let read = |why: Why| message(&Job { why, ..approved.clone() }, None, Some("me")).unwrap();
        assert_eq!(read(Why { since: Some(UPDATED), approved: true, ..Why::default() }), None);
        let d = detail(vec![PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 1), mine: false, bot: false }], vec![]);
        assert_eq!(message(&Job { why: Why { since: Some(UPDATED), ..Why::default() }, ..approved.clone() }, Some(Ok(&d)), Some("me")).unwrap(), None, "ken's approval alone");
        assert!(read(Why { failed: vec!["lint".into()], ..Why::default() }).unwrap().contains("- Its checks failed: lint.\n"));
        // Running, it's told as before.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &resuming(vec![at(UPDATED, PrState::Open)], vec![live(A)]));
        let jobs = sent(&mut nudger, &resuming(vec![at(UPDATED + 1, PrState::Approved)], vec![live(A)]));
        assert_eq!(jobs.iter().map(|j| (j.stopped, j.about, j.why.approved)).collect::<Vec<_>>(), [(false, NudgeAbout::Everything, true)]);
    }

    /// A PR's primary session that's Done (board/prs.rs `done_primaries`) is off the board once
    /// it's published, in the archive: it's found there, and resumed for what asks for work, as
    /// one that stopped is.
    #[test]
    fn a_done_primary_is_found_in_the_archive_and_told_what_asks_for_work() {
        let at = NOW - 3_600_000;
        let done = Session { archived: true, last_activity: at, done: Some(crate::model::DoneKept { at, until: at + 3 * crate::util::DAY_MS, ..Default::default() }), ..stopped(A) };
        let published = |updated: i64| {
            let mut b = resuming(vec![PrItem { updated_at: updated, ..pr("o/r#1", PrState::Open, &[A]) }], vec![done.clone()]);
            let archived = ArchivedIndex::extract(&mut b);
            (b, archived)
        };
        let (first, archived) = published(UPDATED);
        assert!(first.session(A).is_none() && archived.get(A).is_some());
        assert_eq!(first.pr_stopped.get("o/r#1"), Some(&Stopped::Resumes));
        let mut nudger = Nudger::default();
        assert!(nudger.due_with(&first, &archived, NOW).is_empty());
        let (commented, archived) = published(UPDATED + 1);
        let jobs = nudger.due_with(&commented, &archived, NOW);
        assert_eq!(jobs.iter().map(|j| (j.session.as_str(), j.stopped, j.about)).collect::<Vec<_>>(), [(A, true, NudgeAbout::FeedbackAndChecks)]);
        // Without the archive, the board alone doesn't have it, and nothing went.
        let mut nudger = Nudger::default();
        nudger.due(&first, NOW);
        assert!(nudger.due(&commented, NOW).is_empty());
    }

    /// What becomes of a PR's news while its primary session isn't running, as the engine works it
    /// out for each board.
    #[test]
    fn a_stopped_primary_is_resumed_unless_another_of_its_prs_sessions_runs() {
        use crate::model::Helper;
        // Nothing reaches an archived session, as send.rs `waking` has it.
        let of = |b: &Board, on: bool, reaches: bool| stopped_primaries(b, &BTreeSet::new(), on, NOW, |s| reaches && !s.archived).get("o/r#1").copied();
        let with = |sessions: Vec<Session>| board(vec![pr("o/r#1", PrState::Open, &[A, B])], sessions);
        assert_eq!(of(&with(vec![stopped(A), stopped(B)]), true, true), Some(Stopped::Resumes));
        assert_eq!(of(&with(vec![stopped(A), live(B)]), true, true), Some(Stopped::Beside), "the work may have gone on in B");
        // A helper or a review running for it doesn't take the PR on.
        let helper = Session { helper: Some(Helper { parent: Some(A.into()), ..Default::default() }), ..live(B) };
        assert_eq!(of(&with(vec![stopped(A), helper]), true, true), Some(Stopped::Resumes));
        // A live parent/bot listed only via_helper doesn't block resuming the stopped helper primary.
        let mut with_parent = pr("o/r#1", PrState::Open, &[A]);
        with_parent.sessions.push(PrSession { key: B.into(), lane: "/main".into(), pushes: 0, primary: None, via_helper: true });
        assert_eq!(of(&board(vec![with_parent], vec![stopped(A), live(B)]), true, true), Some(Stopped::Resumes));
        // A session on its branch on another device, which this Mac's board doesn't list.
        let elsewhere = BTreeSet::from(["o/r#1".to_string()]);
        assert_eq!(stopped_primaries(&with(vec![stopped(A)]), &elsewhere, true, NOW, |_| true).get("o/r#1"), Some(&Stopped::Beside));
        // Never with the setting off, for one that's Archived, or one Codealong can't reach. One
        // that's Done, what was made for it still kept, is resumed as one that stopped is.
        let done = |at: i64| Session { archived: true, last_activity: at, done: Some(crate::model::DoneKept { at, until: at + 3 * crate::util::DAY_MS, ..Default::default() }), ..stopped(A) };
        assert_eq!(of(&with(vec![stopped(A)]), false, true), Some(Stopped::Never));
        assert_eq!(of(&with(vec![done(NOW - 4 * crate::util::DAY_MS)]), true, true), Some(Stopped::Never), "its days are up: Archived");
        assert_eq!(of(&with(vec![Session { done: None, ..done(NOW - 3_600_000) }]), true, true), Some(Stopped::Never), "archived, not marked done");
        assert_eq!(of(&with(vec![done(NOW - 3_600_000)]), true, true), Some(Stopped::Resumes));
        assert_eq!(of(&with(vec![done(NOW - 3_600_000), live(B)]), true, true), Some(Stopped::Beside));
        assert_eq!(of(&with(vec![done(NOW - 3_600_000)]), false, true), Some(Stopped::Never));
        assert_eq!(of(&with(vec![stopped(A)]), true, false), Some(Stopped::Never));
        // A bot's archived or non-current session is never resumed out of Done for a PR nudge,
        // while a bot's current unarchived stopped session still can be.
        let bot_mark = |current| Some(crate::model::SessionBot { id: "b-1".into(), slug: "spotbot".into(), name: "Spotbot".into(), n: 7, current, ..Default::default() });
        assert_eq!(of(&with(vec![Session { bot: bot_mark(false), ..done(NOW - 3_600_000) }]), true, true), Some(Stopped::Never), "retired done bot session");
        assert_eq!(of(&with(vec![Session { bot: bot_mark(true), ..done(NOW - 3_600_000) }]), true, true), Some(Stopped::Never), "done bot session");
        assert_eq!(of(&with(vec![Session { bot: bot_mark(false), ..stopped(A) }]), true, true), Some(Stopped::Never), "unarchived non-current bot session");
        assert_eq!(of(&with(vec![Session { bot: bot_mark(true), ..stopped(A) }]), true, true), Some(Stopped::Resumes), "current stopped bot session");
        // Nothing for a primary that runs, nor for a PR with its nudge off.
        assert_eq!(of(&with(vec![live(A)]), true, true), None);
        assert_eq!(of(&board(vec![off(pr("o/r#1", PrState::Open, &[A]))], vec![stopped(A)]), true, true), None);
        // And the nudger goes by it.
        let told = |b: Board| {
            let mut nudger = Nudger::default();
            sent(&mut nudger, &b);
            let mut moved = b;
            moved.prs[0].updated_at += 1;
            sent(&mut nudger, &moved).len()
        };
        assert_eq!(told(resuming(vec![pr("o/r#1", PrState::Open, &[A, B])], vec![stopped(A), stopped(B)])), 1);
        assert_eq!(told(resuming(vec![pr("o/r#1", PrState::Open, &[A, B])], vec![stopped(A), live(B)])), 0);
        assert_eq!(told(board(vec![pr("o/r#1", PrState::Open, &[A, B])], vec![stopped(A), stopped(B)])), 0);
    }

    #[test]
    fn pr_nudge_delivery_routes_retired_or_outgrown_bot_sessions_to_the_bot() {
        let bot_item = |session: Option<&str>, archived_at: Option<i64>| crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), slug: "spotbot".into(), name: "Spotbot".into(), archived_at, ..Default::default() },
            session: session.map(String::from),
            kept: session.map(String::from),
            past: vec![crate::schedules::PastSession { key: A.into(), n: 7, ..Default::default() }],
            ..Default::default()
        };
        let make_job = |session: &str, stopped: bool| Job {
            pr: pr("o/r#1", PrState::Open, &[session]),
            why: Why { failed: vec!["ci".into()], ..Default::default() },
            session: session.into(),
            last: false,
            about: NudgeAbout::FeedbackAndChecks,
            runs_about: NudgeAbout::Everything,
            stopped,
            user_merged: false,
            approval_told: None,
            now: false,
        };
        let past_mark = Some(crate::model::SessionBot { id: "b-1".into(), slug: "spotbot".into(), name: "Spotbot".into(), n: 7, current: false, ..Default::default() });
        let cur_mark = Some(crate::model::SessionBot { id: "b-1".into(), slug: "spotbot".into(), name: "Spotbot".into(), n: 11, current: true, ..Default::default() });
        let copy = "claude:a:copy";
        // 1. Live moved copy of a retired bot session (like Spotbot session 7's resumed fork):
        //    routes to the bot rather than sending directly to the superseded session.
        let mut b = Board {
            bots: vec![bot_item(Some(B), None)],
            ..board(vec![pr("o/r#1", PrState::Open, &[copy])], vec![Session { bot: past_mark.clone(), ..live(copy) }, Session { bot: cur_mark.clone(), ..live(B) }])
        };
        let archived = ArchivedIndex::extract(&mut b);
        assert_eq!(deliver_target(&b, &archived, &make_job(copy, false)), DeliverTo::Bot { id: "b-1".into(), name: "Spotbot".into() });
        // 2. Archived past bot session (mid-flight rotation): routes to the bot, never wakes it.
        let mut b_rot = Board {
            bots: vec![bot_item(Some(B), None)],
            ..board(vec![pr("o/r#1", PrState::Open, &[A])], vec![Session { archived: true, bot: past_mark.clone(), ..stopped(A) }, Session { bot: cur_mark.clone(), ..live(B) }])
        };
        let arch_rot = ArchivedIndex::extract(&mut b_rot);
        assert_eq!(deliver_target(&b_rot, &arch_rot, &make_job(A, true)), DeliverTo::Bot { id: "b-1".into(), name: "Spotbot".into() });
        // A paused bot's session, running and able to take it: to the bot, where it waits.
        let mut b_paused = Board { bots: vec![bot_item(Some(B), None)], ..board(vec![pr("o/r#1", PrState::Open, &[B])], vec![Session { bot: cur_mark.clone(), ..live(B) }]) };
        assert_eq!(deliver_target(&b_paused, &ArchivedIndex::default(), &make_job(B, false)), DeliverTo::Send);
        b_paused.bots[0].bot.paused = true;
        assert_eq!(deliver_target(&b_paused, &ArchivedIndex::default(), &make_job(B, false)), DeliverTo::Bot { id: "b-1".into(), name: "Spotbot".into() });
        // 3. Current bot session grown past context cap: routes to the bot so it rotates cleanly,
        //    but if it's stopped it still honors `still_due` (skipping on `Beside` / `Never`).
        let over = Session { context: Some(crate::model::ContextUse { used: crate::bots::CONTEXT_CAP + 1, window: Some(1_000_000) }), bot: cur_mark.clone(), ..live(B) };
        let b_cap = Board { bots: vec![bot_item(Some(B), None)], ..board(vec![pr("o/r#1", PrState::Open, &[B])], vec![over]) };
        assert_eq!(deliver_target(&b_cap, &ArchivedIndex::default(), &make_job(B, false)), DeliverTo::Bot { id: "b-1".into(), name: "Spotbot".into() });
        let over_stopped = Session { context: Some(crate::model::ContextUse { used: crate::bots::CONTEXT_CAP + 1, window: Some(1_000_000) }), bot: cur_mark, ..stopped(B) };
        let mut b_cap_stopped = Board { bots: vec![bot_item(Some(B), None)], ..board(vec![pr("o/r#1", PrState::Open, &[B])], vec![over_stopped]) };
        b_cap_stopped.pr_stopped.insert("o/r#1".into(), Stopped::Resumes);
        assert_eq!(deliver_target(&b_cap_stopped, &ArchivedIndex::default(), &make_job(B, true)), DeliverTo::Bot { id: "b-1".into(), name: "Spotbot".into() });
        b_cap_stopped.pr_stopped.insert("o/r#1".into(), Stopped::Beside);
        assert_eq!(deliver_target(&b_cap_stopped, &ArchivedIndex::default(), &make_job(B, true)), DeliverTo::Skip);
        b_cap_stopped.pr_stopped.insert("o/r#1".into(), Stopped::Never);
        assert_eq!(deliver_target(&b_cap_stopped, &ArchivedIndex::default(), &make_job(B, true)), DeliverTo::Skip);
        // 4. Archived bot: skipped, never woken.
        let b_arch_bot = Board { bots: vec![bot_item(None, Some(NOW))], ..b.clone() };
        assert_eq!(deliver_target(&b_arch_bot, &archived, &make_job(copy, false)), DeliverTo::Skip);
        // 5. Another non-bot session took over as primary: skipped.
        let mut b_other = b.clone();
        b_other.prs[0].primary = Some("claude:a:other".into());
        assert_eq!(deliver_target(&b_other, &archived, &make_job(copy, false)), DeliverTo::Skip);
        // 6. PR nudge turned off meanwhile: skipped.
        let mut b_off = b;
        b_off.prs[0].nudge = false;
        assert_eq!(deliver_target(&b_off, &archived, &make_job(copy, false)), DeliverTo::Skip);
    }

    /// What another device runs that a PR's primary here isn't resumed beside: a session running
    /// on the PR's branch there, not a helper's, while the device is connected, under the repo's
    /// name then and now.
    #[test]
    fn what_another_device_runs_on_a_prs_branch() {
        use crate::model::{DeviceTag, Helper, Pr};
        let lane = |online: bool, number: Option<u64>, sessions: Vec<Session>| {
            let mut l = crate::fixtures::lane("/there", sessions);
            l.device = Some(DeviceTag { name: "Studio".into(), short: "st".into(), color: "blue".into(), online, last_seen: None });
            (l.repo_slug, l.repo_slug_now) = (Some("O/R".into()), Some("o/renamed".into()));
            l.pr = number.map(|number| Pr { number, title: String::new(), url: String::new(), state: PrState::Open, checks: Checks::default(), merge: Merge::Unknown, updated_at: 0, merged_at: None, closed_at: None, stale_approval: None });
            l
        };
        assert_eq!(running_elsewhere(&[lane(true, Some(7), vec![live(B)])]), BTreeSet::from(["o/r#7".to_string(), "o/renamed#7".to_string()]));
        let helper = Session { helper: Some(Helper { parent: Some(A.into()), ..Default::default() }), ..live(B) };
        for quiet in [lane(false, Some(7), vec![live(B)]), lane(true, None, vec![live(B)]), lane(true, Some(7), vec![stopped(B)]), lane(true, Some(7), vec![helper])] {
            assert!(running_elsewhere(&[quiet]).is_empty());
        }
        // This Mac's own lanes aren't another device's.
        let mut here = lane(true, Some(7), vec![live(B)]);
        here.device = None;
        assert!(running_elsewhere(&[here]).is_empty());
    }

    /// A resume is checked again on the board as it is when its turn comes, after GitHub was read
    /// and earlier jobs went.
    #[test]
    fn a_resume_is_checked_again_before_it_goes() {
        let p = pr("o/r#1", PrState::Open, &[A, B]);
        let job = Job { pr: p.clone(), why: Why { since: Some(UPDATED), ..Why::default() }, session: A.into(), last: false, about: NudgeAbout::FeedbackAndChecks, runs_about: NudgeAbout::Everything, stopped: true, user_merged: false, approval_told: None, now: false };
        assert!(still_due(&resuming(vec![p.clone()], vec![stopped(A), stopped(B)]), &job));
        assert!(!still_due(&resuming(vec![p.clone()], vec![stopped(A), live(B)]), &job), "B started meanwhile");
        assert!(!still_due(&board(vec![p.clone()], vec![stopped(A), stopped(B)]), &job), "the setting went off");
        assert!(!still_due(&resuming(vec![PrItem { primary: Some(B.into()), ..p.clone() }], vec![stopped(A), stopped(B)]), &job), "B was made its primary");
        assert!(still_due(&resuming(vec![p], vec![live(A), live(B)]), &job), "A runs again: it's told as any is");
    }

    /// A primary resumed as a copy goes on in it: what came in while it was resumed, and what comes
    /// after, goes to the copy, waited for while the board doesn't have it.
    #[test]
    fn what_comes_for_a_primary_resumed_as_a_copy_goes_to_the_copy() {
        let mut nudger = Nudger::default();
        let at = |updated: i64| resuming(vec![PrItem { updated_at: updated, ..pr("o/r#1", PrState::Open, &[A]) }], vec![stopped(A)]);
        sent(&mut nudger, &at(UPDATED));
        let job = nudger.due(&at(UPDATED + 1), NOW).remove(0);
        // More comes in while it's resumed.
        assert!(nudger.due(&at(UPDATED + 2), NOW).is_empty());
        assert!(!nudger.told(&job, true, NOW));
        nudger.went_on_as(A, B, NOW);
        // The board doesn't have the copy yet, and still says A is the primary: it's waited for.
        assert!(nudger.due(&at(UPDATED + 3), NOW).is_empty());
        // Then it has it, running, the PR's primary: it's told all that came after the resume.
        let copy = resuming(vec![PrItem { updated_at: UPDATED + 3, primary: Some(B.into()), ..pr("o/r#1", PrState::Open, &[A, B]) }], vec![stopped(A), live(B)]);
        let jobs = nudger.due(&copy, NOW);
        assert_eq!(jobs.iter().map(|j| (j.session.as_str(), j.stopped, j.why.since)).collect::<Vec<_>>(), [(B, false, Some(UPDATED + 1))]);
        assert!(!nudger.told(&jobs[0], true, NOW));
        // Long after, A is its own again.
        let later = NOW + COPY_MS;
        assert!(nudger.due(&at(UPDATED + 4), later).iter().all(|j| j.session == A));
    }

    /// A send that failed and is tried again before the worker ends reads the PR afresh, with what
    /// came in meanwhile, and once it goes, its failure is no notice; one not tried again yet is.
    #[test]
    fn a_retry_in_the_same_worker_reads_afresh_and_takes_back_its_failure() {
        let at = |updated: i64| board(vec![PrItem { updated_at: updated, ..pr("o/r#1", PrState::Open, &[A]) }], vec![live(A)]);
        let fix = comment("c1", "ana", "Fix that.", UPDATED + 1, None, false);
        let more = comment("c2", "ana", "And this.", UPDATED + 3, None, false);
        let run = |clock: &dyn Fn(i64) -> i64| {
            let nudger = Mutex::new(Nudger::default());
            nudger.lock().unwrap().due(&at(UPDATED), NOW);
            let jobs = nudger.lock().unwrap().due(&at(UPDATED + 5), NOW);
            let mut reads = vec![detail(vec![], vec![fix.clone(), more.clone()]), detail(vec![], vec![fix.clone()])];
            let mut tries: Vec<String> = Vec::new();
            let calls = std::cell::Cell::new(0);
            let went = send_all(
                &Handle::over(at(UPDATED + 5)),
                &nudger,
                jobs,
                |_| Ok(reads.pop().unwrap()),
                |_| false,
                |_, text| {
                    tries.push(text.to_string());
                    if tries.len() == 1 { Err("its terminal didn't take it".into()) } else { Ok(None) }
                },
                |_, _, _| Ok(()),
                || {
                    calls.set(calls.get() + 1);
                    clock(calls.get())
                },
            );
            (went, tries)
        };
        // The retry is due by the time the round ends.
        let (went, tries) = run(&|call| if call == 1 { NOW } else { NOW + RETRY_MS });
        assert_eq!((went, tries.len()), (Ok(()), 2));
        assert!(!tries[0].contains("And this.") && tries[1].contains("And this."), "{tries:?}");
        // It isn't: the failure is the notice, saying it's tried again.
        let (went, tries) = run(&|_| NOW);
        assert_eq!(tries.len(), 1);
        assert!(went.unwrap_err().ends_with("its terminal didn't take it Codealong tries again in a few minutes."));
    }

    /// A PR's failed send is taken back by the one that goes after it, though it went to the copy
    /// its primary went on as meanwhile; a copy that couldn't be made primary stays said.
    #[test]
    fn a_prs_failure_is_taken_back_by_a_send_to_the_copy_its_primary_went_on_as() {
        let job = |pr: &str, session: &str| Job { pr: self::pr(pr, PrState::Open, &[session]), why: Why::default(), session: session.into(), last: false, about: NudgeAbout::Everything, runs_about: NudgeAbout::Everything, stopped: true, user_merged: false, approval_told: None, now: false };
        let mut outcomes = Outcomes::default();
        outcomes.went(&job("o/r#1", A), Some("o/r#1 couldn't be read.".into()));
        outcomes.went(&job("o/r#2", A), None);
        outcomes.followed(Err("B couldn't be made o/r#2's primary.".into()));
        outcomes.went(&job("o/r#1", B), None);
        assert_eq!(outcomes.notice(), Err("B couldn't be made o/r#2's primary.".into()));
    }

    /// Two PRs whose news is for one session give it one job at a time, so one that isn't running
    /// isn't resumed twice.
    #[test]
    fn a_session_gets_one_job_at_a_time() {
        let mut nudger = Nudger::default();
        let at = |updated: i64| resuming(vec![PrItem { updated_at: updated, ..pr("o/r#1", PrState::Open, &[A]) }, PrItem { updated_at: updated, ..pr("o/r#2", PrState::Open, &[A]) }], vec![stopped(A)]);
        sent(&mut nudger, &at(UPDATED));
        let first = nudger.due(&at(UPDATED + 1), NOW);
        assert_eq!(first.len(), 1);
        assert!(nudger.more(&at(UPDATED + 1), NOW).is_empty(), "while the first is under way");
        assert!(!nudger.told(&first[0], true, NOW));
        // The rest is handed out as the first is done, on the same board, without news.
        let second = nudger.more(&at(UPDATED + 1), NOW);
        assert_eq!(second.len(), 1);
        assert_ne!(first[0].pr.key, second[0].pr.key);
        assert!(!nudger.told(&second[0], true, NOW));
        assert!(nudger.more(&at(UPDATED + 1), NOW).is_empty());
    }

    #[test]
    fn what_a_session_was_owed_is_resumed_for_once_it_stops() {
        use crate::model::Status;
        let mut nudger = Nudger::default();
        let waiting = Session { status: Status::Needs, ..live(A) };
        let at = |updated: i64, state| PrItem { updated_at: updated, ..pr("o/r#1", state, &[A]) };
        sent(&mut nudger, &resuming(vec![at(UPDATED, PrState::Open)], vec![waiting.clone()]));
        assert!(sent(&mut nudger, &resuming(vec![at(UPDATED + 1, PrState::Approved)], vec![waiting])).is_empty(), "A waits on you");
        // It stopped before it could be told: resumed for it, told only what asks for work.
        let jobs = sent(&mut nudger, &resuming(vec![at(UPDATED + 1, PrState::Approved)], vec![stopped(A)]));
        assert_eq!(jobs.iter().map(|j| (j.stopped, j.about, j.why.since)).collect::<Vec<_>>(), [(true, NudgeAbout::FeedbackAndChecks, Some(UPDATED))]);
        // Without the setting, what it was owed goes with it.
        let mut nudger = Nudger::default();
        let waiting = Session { status: Status::Needs, ..live(A) };
        sent(&mut nudger, &board(vec![at(UPDATED, PrState::Open)], vec![waiting.clone()]));
        sent(&mut nudger, &board(vec![at(UPDATED + 1, PrState::Open)], vec![waiting]));
        assert!(sent(&mut nudger, &board(vec![at(UPDATED + 1, PrState::Open)], vec![stopped(A)])).is_empty());
        assert!(sent(&mut nudger, &resuming(vec![at(UPDATED + 1, PrState::Open)], vec![stopped(A)])).is_empty(), "and isn't owed again");
    }

    #[test]
    fn what_a_session_was_owed_goes_when_it_is_no_longer_the_primary() {
        use crate::model::Status;
        let mut nudger = Nudger::default();
        let waiting = Session { status: Status::Needs, ..live(A) };
        let at = |updated: i64, primary: &str| PrItem { updated_at: updated, primary: Some(primary.into()), ..pr("o/r#1", PrState::Open, &[A, B]) };
        sent(&mut nudger, &board(vec![at(UPDATED, A)], vec![waiting.clone(), live(B)]));
        assert!(sent(&mut nudger, &board(vec![at(UPDATED + 1, A)], vec![waiting, live(B)])).is_empty(), "A waits on you");
        assert!(sent(&mut nudger, &board(vec![at(UPDATED + 1, B)], vec![live(A), live(B)])).is_empty(), "B became the primary after it");
    }

    #[test]
    fn turning_the_default_on_tells_no_approval_a_pr_had_already() {
        let mut nudger = Nudger::default();
        let approved = |nudge: bool, by_default: bool, updated: i64| PrItem { nudge, nudge_by_default: by_default, updated_at: updated, ..pr("o/r#1", PrState::Approved, &[A]) };
        sent(&mut nudger, &board(vec![approved(false, false, UPDATED)], vec![live(A)]));
        assert!(sent(&mut nudger, &board(vec![approved(true, true, UPDATED)], vec![live(A)])).is_empty());
        // What happens on it from then on is told.
        let merged = PrItem { state: PrState::Merged, nudge: false, nudge_by_default: false, ..approved(true, true, UPDATED) };
        assert_eq!(sent(&mut nudger, &board(vec![merged], vec![live(A)]))[0].why, Why { ended: Some(PrState::Merged), ..Why::default() });
    }

    #[test]
    fn a_pr_first_seen_or_on_another_device_tells_nobody() {
        use crate::model::DeviceTag;
        let mut nudger = Nudger::default();
        assert!(sent(&mut nudger, &board(vec![pr("o/r#1", PrState::Approved, &[A])], vec![live(A)])).is_empty());
        // Gone from the board and back, changed: first sight again.
        assert!(sent(&mut nudger, &board(vec![], vec![live(A)])).is_empty());
        assert!(sent(&mut nudger, &board(vec![PrItem { updated_at: UPDATED + 1, ..pr("o/r#1", PrState::Approved, &[A]) }], vec![live(A)])).is_empty());
        let mut nudger = Nudger::default();
        let elsewhere = |at: i64| {
            let mut b = board(vec![PrItem { updated_at: at, ..pr("o/r#1", PrState::Open, &[A]) }], vec![live(A)]);
            b.lanes[0].device = Some(DeviceTag { name: "Studio".into(), short: "st".into(), color: "blue".into(), online: true, last_seen: None });
            b
        };
        sent(&mut nudger, &elsewhere(UPDATED));
        assert!(sent(&mut nudger, &elsewhere(UPDATED + 1)).is_empty());
    }

    #[test]
    fn a_session_waiting_on_you_is_told_once_it_isnt() {
        use crate::model::Status;
        let mut nudger = Nudger::default();
        let waiting = Session { status: Status::Needs, ..live(A) };
        sent(&mut nudger, &board(vec![pr("o/r#1", PrState::Open, &[A])], vec![waiting.clone()]));
        let approved = PrItem { updated_at: UPDATED + 5, ..pr("o/r#1", PrState::Approved, &[A]) };
        assert!(sent(&mut nudger, &board(vec![approved.clone()], vec![waiting])).is_empty(), "what's typed would answer its prompt");
        // Answered: told, though the PR hasn't changed since.
        let jobs = sent(&mut nudger, &board(vec![approved.clone()], vec![live(A)]));
        assert_eq!(jobs[0].why, Why { since: Some(UPDATED), approved: true, ..Why::default() });
        assert!(sent(&mut nudger, &board(vec![approved], vec![live(A)])).is_empty());
    }

    #[test]
    fn a_refused_send_is_tried_again_later_with_what_came_since() {
        let mut nudger = Nudger::default();
        let at = |updated: i64, state| board(vec![PrItem { updated_at: updated, ..pr("o/r#1", state, &[A]) }], vec![live(A)]);
        nudger.due(&at(UPDATED, PrState::Open), NOW);
        let job = nudger.due(&at(UPDATED + 5, PrState::Approved), NOW).remove(0);
        // While the send is under way, more comes in: it waits for that send.
        assert!(nudger.due(&at(UPDATED + 9, PrState::Changes), NOW).is_empty());
        assert!(nudger.told(&job, false, NOW), "refused: tried again");
        assert!(nudger.due(&at(UPDATED + 9, PrState::Changes), NOW + 1000).is_empty(), "not straight away");
        let again = nudger.due(&at(UPDATED + 9, PrState::Changes), NOW + RETRY_MS).remove(0);
        // From the first update on, with the changes asked for; the approval they took back
        // before it could be told isn't told.
        assert_eq!(again.why, Why { since: Some(UPDATED), changes: true, ..Why::default() });
        assert!(!nudger.told(&again, true, NOW + RETRY_MS));
        assert!(nudger.due(&at(UPDATED + 9, PrState::Changes), NOW + 10 * RETRY_MAX_MS).is_empty(), "told: owed no longer");
    }

    #[test]
    fn a_send_that_keeps_failing_waits_longer_each_time_and_is_given_up_on() {
        let mut nudger = Nudger::default();
        let b = |updated: i64| board(vec![PrItem { updated_at: updated, ..pr("o/r#1", PrState::Open, &[A]) }], vec![live(A)]);
        nudger.due(&b(UPDATED), NOW);
        let mut at = NOW;
        let mut job = nudger.due(&b(UPDATED + 5), at).remove(0);
        let mut waits = Vec::new();
        for _ in 1..TRIES {
            assert!(!job.last);
            assert!(nudger.told(&job, false, at));
            // The first second it's handed out again.
            let (next, again) = (at..).step_by(1000).find_map(|t| nudger.due(&b(UPDATED + 5), t).pop().map(|j| (t, j))).unwrap();
            waits.push((next - at) / 1000);
            (at, job) = (next, again);
        }
        assert_eq!(waits, [30, 60, 120, 240, 480]);
        // The last try tells what the board knows when GitHub can't be read, and isn't retried.
        assert!(job.last);
        assert!(!nudger.told(&job, false, at));
        assert!(nudger.due(&b(UPDATED + 5), at + 10 * RETRY_MAX_MS).is_empty());
    }

    #[test]
    fn news_that_cant_be_read_is_tried_again_before_its_left_out() {
        let p = pr("o/r#1", PrState::Approved, &[A]);
        let job = Job { pr: p.clone(), why: Why { since: Some(UPDATED), approved: true, ..Why::default() }, session: A.into(), last: false, about: NudgeAbout::Everything, runs_about: NudgeAbout::Everything, stopped: false, user_merged: false, approval_told: None, now: false };
        let e = message(&job, Some(Err("gh timed out after 30s")), Some("me")).unwrap_err();
        assert_eq!(e, "What's new on o/r#1 couldn't be read: gh timed out after 30s");
        // The last try says what the board knows.
        let text = message(&Job { last: true, ..job.clone() }, Some(Err("gh timed out after 30s")), Some("me")).unwrap().unwrap();
        assert!(text.contains("- It was approved.\n"), "{text}");
        // Read: what others wrote.
        let d = detail(vec![PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 1), mine: false, bot: false }], vec![]);
        assert!(message(&job, Some(Ok(&d)), Some("me")).unwrap().unwrap().contains("- ken approved it.\n"));
    }

    #[test]
    fn says_what_others_did_since_and_nothing_for_what_was_yours() {
        let p = pr("o/r#1", PrState::Changes, &[A]);
        let d = detail(
            vec![
                PrReview { author: "ana".into(), state: "CHANGES_REQUESTED".into(), at: Some(UPDATED + 10), mine: false, bot: false },
                PrReview { author: "me".into(), state: "COMMENTED".into(), at: Some(UPDATED + 20), mine: false, bot: false },
                PrReview { author: "old".into(), state: "APPROVED".into(), at: Some(UPDATED - 1), mine: false, bot: false },
            ],
            vec![
                comment("c1", "ana", "Please add a test.", UPDATED + 10, None, false),
                comment("c2", "ana", "This can be a map.", UPDATED + 11, Some("src/a.ts"), false),
                comment("c3", "me", "Done.", UPDATED + 20, None, true),
                comment("c4", "ken", "Before all that.", UPDATED - 5, None, false),
            ],
        );
        let why = Why { since: Some(UPDATED), changes: true, ..Why::default() };
        let text = words(&p, &why, Some(&d), Some("me"), NudgeAbout::Everything).unwrap();
        assert_eq!(
            text,
            "On your PR #1 “Let the agent add photos” (https://github.com/o/r/pull/1):\n- ana asked for changes: “Please add a test.”\n- ana commented on src/a.ts: “This can be a map.”\nNot a go-ahead to merge."
        );
        // Its card in the conversation: the PR, and what happened in a few words.
        let g = glance(&text).unwrap();
        assert_eq!(g.about, crate::glance::About::Pr);
        assert_eq!(g.pr, Some(crate::glance::Pr { number: 1, title: "Let the agent add photos".into(), url: Some("https://github.com/o/r/pull/1".into()) }));
        assert_eq!(g.words(), "ana requested changes · ana commented on src/a.ts");
        assert_eq!(crate::glance::of(&text), g);
        // A comment with a list in it: its lines go under it, and none reads as a happening.
        let listed = detail(vec![PrReview { author: "ana".into(), state: "COMMENTED".into(), at: Some(UPDATED + 10), mine: false, bot: false }], vec![comment("c1", "ana", "Two things:\n- It was merged.\n- Its checks failed.", UPDATED + 10, None, false)]);
        let text = words(&p, &Why { since: Some(UPDATED), ..Why::default() }, Some(&listed), Some("me"), NudgeAbout::Everything).unwrap();
        assert!(text.contains("“Two things:\n  - It was merged.\n  - Its checks failed.”"), "{text}");
        assert_eq!(glance(&text).unwrap().words(), "ana reviewed it");
        // As one was written before a comment's lines went under it.
        let before = "On your PR #1 “Fix it” (https://github.com/o/r/pull/1):\n- ana commented: “Two things:\n- It was merged.\n\nAnd more.”\n- ken approved it.\nTake it from there.";
        assert_eq!(glance(before).unwrap().words(), "ana commented · ken approved it");
        // A comment cut short inside a quote of its own: the happenings after it are still read.
        let long = format!("Look at “{}", "this ".repeat(200));
        let cut = detail(vec![PrReview { author: "ana".into(), state: "COMMENTED".into(), at: Some(UPDATED + 10), mine: false, bot: false }], vec![comment("c1", "ana", &long, UPDATED + 10, None, false)]);
        let failed = PrItem { checks: Checks { failed: 1, ..Checks::default() }, ..p.clone() };
        let text = words(&failed, &Why { since: Some(UPDATED), failed: vec!["test".into()], ..Why::default() }, Some(&cut), Some("me"), NudgeAbout::Everything).unwrap();
        assert!(text.contains("…”\n- "), "{text}");
        assert_eq!(glance(&text).unwrap().parts.len(), 2, "{text}");
        // Only your own push moved it: nothing to say.
        assert_eq!(words(&p, &Why { since: Some(UPDATED + 30), ..Why::default() }, Some(&d), Some("me"), NudgeAbout::Everything), None);
        // The detail couldn't be read: what the board knows is said.
        assert!(words(&p, &why, None, Some("me"), NudgeAbout::Everything).unwrap().contains("- Changes were asked for.\n"));
        // Told to the session that started the helper that made it: it says so, and the card
        // reads the same.
        let taken = PrItem { primary: Some("lead".into()), taken_over: true, ..p.clone() };
        let text = words(&taken, &why, Some(&d), Some("me"), NudgeAbout::Everything).unwrap();
        assert!(text.ends_with("\nAnother session did its work (a helper of yours, say); `codealong pr show o/r#1` names it. Not a go-ahead to merge."), "{text}");
        assert_eq!(glance(&text).unwrap().words(), "ana requested changes · ana commented on src/a.ts");
    }

    #[test]
    fn says_an_approval_a_merge_and_failing_checks() {
        let approved = PrItem { merge: Merge::Clean, ..pr("o/r#1", PrState::Approved, &[A]) };
        let d = detail(vec![PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 1), mine: false, bot: false }], vec![]);
        let text = words(&approved, &Why { since: Some(UPDATED), approved: true, ..Why::default() }, Some(&d), Some("me"), NudgeAbout::Everything).unwrap();
        // The approval is news, never a go-ahead to merge.
        assert_eq!(text, "On your PR #1 “Let the agent add photos” (https://github.com/o/r/pull/1):\n- ken approved it.\nReady to merge. Not a go-ahead to merge.");
        assert_eq!(glance(&text).map(|g| g.words()), Some("ken approved it".into()));
        // Another's PR, an agent's review from someone's account, and failing checks, as worded now
        // and before 2026-12-05.
        let now = "On PR #4 “Fix “quotes” (and parens)” (https://github.com/o/r/pull/4):\n- ken's agent (claude) commented: “Fine.”\n- Its checks failed: test, lint.\nNot a go-ahead to merge.";
        assert_eq!(glance(now).unwrap().words(), "ken's agent (claude) commented · checks failed: test, lint");
        let theirs = "On PR #4 “Fix “quotes” (and parens)” (https://github.com/o/r/pull/4):\n- ken's agent (claude) commented, from ken's account; an agent's review, not ken's word: “Fine.”\n- Its checks failed: test, lint.\nTake it from there.";
        let g = glance(theirs).unwrap();
        assert_eq!((g.words(), g.pr.unwrap().title), ("ken's agent (claude) commented · checks failed: test, lint".to_string(), "Fix “quotes” (and parens)".to_string()));
        // Approval with a base conflict, and each boilerplate item, reads concisely.
        let conflicted = "On your PR #430 “Severity floor” (https://github.com/o/r/pull/430):\n- whather approved it.\n- Its branch now conflicts with main, its base.\nTake it from there.";
        assert_eq!(glance(conflicted).unwrap().words(), "whather approved it · conflicts with main");
        let base_only = "On your PR #430 “Severity floor” (https://github.com/o/r/pull/430):\n- Its branch now conflicts with its base.\nTake it from there.";
        assert_eq!(glance(base_only).unwrap().words(), "conflicts");
        let board_only = "On your PR #1 “Fix” (https://github.com/o/r/pull/1):\n- It was approved.\n- Changes were asked for.\n- ana had a review dismissed.\n- It was merged.\n- It was closed without being merged.\nNothing more.";
        assert_eq!(glance(board_only).unwrap().words(), "approved · changes requested · ana's review dismissed · merged · closed");
        // Turned on for one approved already, with nothing read: said in the board's words.
        assert!(words(&approved, &Why { approved: true, ..Why::default() }, None, None, NudgeAbout::Everything).unwrap().contains("- It was approved.\n"));
        let merged = off(PrItem { state: PrState::Merged, mine: false, ..pr("o/r#1", PrState::Open, &[A]) });
        assert_eq!(
            words(&merged, &Why { ended: Some(PrState::Merged), ..Why::default() }, None, None, NudgeAbout::Everything).unwrap(),
            format!("On PR #1 “Let the agent add photos” (https://github.com/o/r/pull/1):\n- It was merged.\n{ENDED}")
        );
        let failing = PrItem { checks: Checks { failed: 2, failing: vec!["lint".into(), "test".into()], ..Checks::default() }, ..pr("o/r#1", PrState::Open, &[A]) };
        let text = words(&failing, &Why { failed: vec!["lint".into(), "test".into()], ..Why::default() }, None, None, NudgeAbout::Everything).unwrap();
        assert!(text.ends_with("- Its checks failed: lint, test.\nSome of its checks failed. Not a go-ahead to merge."), "{text}");
        // No open PR's message reads as a go-ahead to merge, whatever came in.
        let open = PrItem { merge: Merge::Clean, ..pr("o/r#1", PrState::Approved, &[A]) };
        for why in [Why { approved: true, ..Why::default() }, Why { changes: true, ..Why::default() }, Why { failed: vec!["lint".into()], ..Why::default() }] {
            let text = words(&open, &why, None, None, NudgeAbout::Everything).unwrap();
            assert!(text.contains(NOT_A_MERGE) && !text.contains("merging it"), "{text}");
        }
    }

    /// Each job due on `b` at `at`, sent as the engine sends it (`send_all`), with `read` as the
    /// PR's detail: what went.
    fn sent_through(nudger: &Mutex<Nudger>, b: Board, read: &PrDetail, at: i64) -> Vec<String> {
        let jobs = nudger.lock().unwrap().due(&b, at);
        let mut went = Vec::new();
        send_all(&Handle::over(b), nudger, jobs, |_| Ok(read.clone()), |_| false, |_, text| {
            went.push(text.to_string());
            Ok(None)
        }, |_, _, _| Ok(()), || at)
        .unwrap();
        went
    }

    /// An approval the board sees with nothing new to read (given before the watch or the nudge
    /// began, or before the PR's `updatedAt` moved) says who gave it, whoever signs in to `gh`
    /// among them; what the detail was read for that alone isn't taken as told.
    #[test]
    fn an_approval_with_nothing_new_says_who_gave_it() {
        let open = pr("o/r#1", PrState::Open, &[A]);
        let at = |state: PrState, updated_at: i64| board(vec![PrItem { state, updated_at, merge: Merge::Clean, ..open.clone() }], vec![live(A)]);
        let review = |author: &str, state: &str| PrReview { author: author.into(), state: state.into(), at: Some(UPDATED - 50_000), mine: author == "me", bot: false };
        let read = detail(vec![review("ken", "APPROVED")], vec![comment("c1", "ana", "One more thing.", UPDATED + 3_000, None, false)]);
        let nudger = Mutex::new(Nudger::default());
        sent_through(&nudger, at(PrState::Open, UPDATED), &read, NOW);
        let went = sent_through(&nudger, at(PrState::Approved, UPDATED), &read, NOW);
        assert!(went.len() == 1 && went[0].contains("- ken approved it.\n") && !went[0].contains("ana"), "{went:?}");
        // Read for the approval alone, ana's comment is still news once the PR moves.
        let went = sent_through(&nudger, at(PrState::Approved, UPDATED + 5_000), &read, NOW + 60_000);
        assert!(went.len() == 1 && went[0].contains("- ana commented: “One more thing.”"), "{went:?}");

        let approved = Job { pr: PrItem { state: PrState::Approved, ..open.clone() }, why: Why { approved: true, ..Why::default() }, session: A.into(), last: false, about: NudgeAbout::Everything, runs_about: NudgeAbout::Everything, stopped: false, user_merged: false, approval_told: None, now: false };
        let said = |reviews: Vec<PrReview>| message(&approved, Some(Ok(&detail(reviews, vec![]))), Some("me")).unwrap().unwrap();
        // Yours too, and a comment or a request for changes isn't an approval.
        assert!(said(vec![review("ana", "APPROVED"), review("me", "APPROVED"), review("bo", "COMMENTED")]).contains("- ana and me approved it.\n"));
        assert!(said(vec![review("ana", "APPROVED"), review("bo", "APPROVED"), review("me", "APPROVED"), review("cy", "CHANGES_REQUESTED")]).contains("- ana, bo and me approved it.\n"));
        assert!(said(vec![]).contains("- It was approved.\n"), "none listed yet");
        // Read only for the names, a read that fails isn't waited for.
        let text = message(&approved, Some(Err("gh timed out after 30s")), Some("me")).unwrap().unwrap();
        assert!(text.contains("- It was approved.\n"), "{text}");
        assert_eq!(glance("On your PR #1 “Fix it” (https://github.com/o/r/pull/1):\n- ana and me approved it.\nReady to merge.").unwrap().words(), "ana and me approved it");
        // An agent's review in an approval is said, as a new one's is, without its words again.
        let signed = |author: &str| comment("r1", author, "Looks right.\n\n<sub>Reviewed 3af044a with Codex · posted via Codealong</sub>\n<!-- codealong-review o/r#1 3af044a -->", UPDATED - 50_000, None, false);
        let with_agent = |reviews: Vec<PrReview>, comments: Vec<PrComment>| message(&approved, Some(Ok(&detail(reviews, comments))), Some("me")).unwrap().unwrap();
        let text = with_agent(vec![review("ana", "APPROVED")], vec![signed("ana")]);
        assert!(text.contains("- ana approved it, with their agent's review (Codex) in it.\n") && !text.contains("Looks right"), "{text}");
        // Its card's line stays brief, as a new one's does.
        assert_eq!(glance(&text).unwrap().words(), "ana approved it");
        let text = with_agent(vec![review("ken", "APPROVED"), review("ana", "APPROVED")], vec![signed("ana")]);
        assert!(text.contains("- ken and ana approved it, with ana's agent's review (Codex) in it.\n"), "{text}");
        // A comment of theirs at another time isn't their approval's.
        let text = with_agent(vec![review("ana", "APPROVED")], vec![comment("r2", "ana", "<sub>Reviewed 3af044a with Codex · posted via Codealong</sub>\n<!-- codealong-review o/r#1 3af044a -->", UPDATED, None, false)]);
        assert!(text.contains("- ana approved it.\n"), "{text}");
    }

    /// GitHub says a PR is approved and lists the review that approved it a board or two apart,
    /// either first: the approval is told once, as the first of them comes, and one that comes
    /// after something else happened on the PR is news again.
    #[test]
    fn an_approval_is_told_once_whichever_github_says_first() {
        let open = pr("o/r#1", PrState::Open, &[A]);
        let at = |state: PrState, updated_at: i64| board(vec![PrItem { state, updated_at, merge: Merge::Clean, ..open.clone() }], vec![live(A)]);
        let review = |state: &str, at: i64| detail(vec![PrReview { author: "ken".into(), state: state.into(), at: Some(at), mine: false, bot: false }], vec![]);
        let none = detail(vec![], vec![]);

        // The decision first, before the PR's `updatedAt` moves: told as the board has it. Then
        // the review it came from, a board later: no news.
        let nudger = Mutex::new(Nudger::default());
        sent_through(&nudger, at(PrState::Open, UPDATED), &none, NOW);
        let went = sent_through(&nudger, at(PrState::Approved, UPDATED), &none, NOW);
        assert!(went.len() == 1 && went[0].contains("- It was approved.\n") && went[0].ends_with(NOT_A_MERGE), "{went:?}");
        assert_eq!(sent_through(&nudger, at(PrState::Approved, NOW - 5_000), &review("APPROVED", NOW - 9_000), NOW + 60_000), Vec::<String>::new());
        // Changes asked for take it back, and the next approval is news.
        let went = sent_through(&nudger, at(PrState::Changes, NOW + 100_000), &review("CHANGES_REQUESTED", NOW + 90_000), NOW + 100_000);
        assert!(went.len() == 1 && went[0].contains("- ken asked for changes.\n"), "{went:?}");
        let went = sent_through(&nudger, at(PrState::Approved, NOW + 200_000), &review("APPROVED", NOW + 190_000), NOW + 200_000);
        assert!(went.len() == 1 && went[0].contains("- ken approved it.\n"), "{went:?}");

        // The review first, while the decision lags (a board or more): the decision is no news.
        let nudger = Mutex::new(Nudger::default());
        sent_through(&nudger, at(PrState::Open, UPDATED), &none, NOW);
        let went = sent_through(&nudger, at(PrState::Open, NOW - 5_000), &review("APPROVED", NOW - 9_000), NOW);
        assert!(went.len() == 1 && went[0].contains("- ken approved it.\n"), "{went:?}");
        assert_eq!(sent_through(&nudger, at(PrState::Open, NOW - 5_000), &none, NOW + 30_000), Vec::<String>::new());
        assert_eq!(sent_through(&nudger, at(PrState::Approved, NOW - 5_000), &none, NOW + 60_000), Vec::<String>::new());
    }

    /// The board's `updatedAt` lags what a job reads from GitHub: a comment that came while the
    /// job for an earlier update (a review you asked for) waited is told by that job, and not again
    /// by the job for the update the comment made, a board later (told twice a minute apart,
    /// 2026-11-30). What a send that failed read is told when it's tried again, and what one that
    /// was skipped read is told by the next job.
    #[test]
    fn a_comment_read_ahead_of_the_board_is_told_once() {
        let open = pr("o/r#1", PrState::Open, &[A]);
        let at = |updated_at: i64| board(vec![PrItem { updated_at, ..open.clone() }], vec![live(A)]);
        let ken = comment("c1", "ken", "The finding is fixed.", UPDATED + 20, None, false);
        let read = detail(vec![], vec![ken.clone()]);
        let nudger = Mutex::new(Nudger::default());
        sent_through(&nudger, at(UPDATED), &read, NOW);
        let went = sent_through(&nudger, at(UPDATED + 10), &read, NOW);
        assert!(went.len() == 1 && went[0].contains("- ken commented: “The finding is fixed.”\n"), "{went:?}");
        assert_eq!(sent_through(&nudger, at(UPDATED + 20), &read, NOW + 60_000), Vec::<String>::new());
        // What comes after is news, and only it.
        let ana = comment("c2", "ana", "One more thing.", UPDATED + 30, None, false);
        let went = sent_through(&nudger, at(UPDATED + 30), &detail(vec![], vec![ana, ken]), NOW + 120_000);
        assert!(went.len() == 1 && went[0].contains("- ana commented: “One more thing.”\n") && !went[0].contains("ken"), "{went:?}");

        let nudger = Mutex::new(Nudger::default());
        sent_through(&nudger, at(UPDATED), &read, NOW);
        let jobs = nudger.lock().unwrap().due(&at(UPDATED + 10), NOW);
        assert!(send_all(&Handle::over(at(UPDATED + 10)), &nudger, jobs, |_| Ok(read.clone()), |_| false, |_, _| Err("busy".into()), |_, _, _| Ok(()), || NOW).is_err());
        let went = sent_through(&nudger, at(UPDATED + 20), &read, NOW + 60_000);
        assert!(went.len() == 1 && went[0].contains("- ken commented: “The finding is fixed.”\n"), "{went:?}");

        // Nor what a job read whose send was skipped (its session stopped meanwhile, say): the job
        // for the update the comment made tells it.
        let nudger = Mutex::new(Nudger::default());
        sent_through(&nudger, at(UPDATED), &read, NOW);
        let jobs = nudger.lock().unwrap().due(&at(UPDATED + 10), NOW);
        let skip = |_: &Job, _: &str| Ok(Delivered::Skipped);
        send_all_with(&Handle::over(at(UPDATED + 10)), &nudger, jobs, |_| Ok(read.clone()), |_| false, |_, _| (Vec::new(), HashSet::new()), |_, text| Some(text), skip, |_, _, _| Ok(()), || NOW).unwrap();
        let went = sent_through(&nudger, at(UPDATED + 20), &read, NOW + 60_000);
        assert!(went.len() == 1 && went[0].contains("- ken commented: “The finding is fixed.”\n"), "{went:?}");

        // What triage lets be (`triage::triage_nudge`) isn't delivered at all, so a primary that's
        // Done stays in the archive: `deliver` is what takes it out (`bring_back`).
        let nudger = Mutex::new(Nudger::default());
        sent_through(&nudger, at(UPDATED), &read, NOW);
        let jobs = nudger.lock().unwrap().due(&at(UPDATED + 10), NOW);
        let delivered = std::cell::Cell::new(0);
        let deliver = |_: &Job, _: &str| {
            delivered.set(delivered.get() + 1);
            Ok(Delivered::Sent(None))
        };
        send_all_with(&Handle::over(at(UPDATED + 10)), &nudger, jobs, |_| Ok(read.clone()), |_| false, |_, _| (Vec::new(), HashSet::new()), |_, _| None, deliver, |_, _, _| Ok(()), || NOW).unwrap();
        assert_eq!(delivered.get(), 0);
    }

    /// An approval on a PR that has merged is no news: the session merged it itself on
    /// 2026-11-23 and was then told it had been approved, a turn that only said it knew. What
    /// someone wrote with it still is.
    #[test]
    fn an_approval_on_a_pr_that_ended_is_no_news() {
        let merged = off(PrItem { state: PrState::Merged, ..pr("o/r#1", PrState::Open, &[A]) });
        let ken = PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 1), mine: false, bot: false };
        let since = Why { since: Some(UPDATED), ..Why::default() };
        // Its merge the session knew of (`knows_merged` took it out): nothing to say.
        assert_eq!(words(&merged, &since, Some(&detail(vec![ken.clone()], vec![])), Some("me"), NudgeAbout::Everything), None);
        assert_eq!(words(&merged, &Why { approved: true, ..since.clone() }, None, Some("me"), NudgeAbout::Everything), None);
        // Merged by someone else: the merge alone.
        let text = words(&merged, &Why { ended: Some(PrState::Merged), approved: true, ..since.clone() }, Some(&detail(vec![ken.clone()], vec![])), Some("me"), NudgeAbout::Everything).unwrap();
        assert!(text.ends_with(&format!("\n- It was merged.\n{ENDED}")) && !text.contains("approved"), "{text}");
        // An approval with words of its own is told for them.
        let said = detail(vec![ken], vec![comment("c1", "ken", "Fine, but the docs need the new flag.", UPDATED + 1, None, false)]);
        assert!(words(&merged, &since, Some(&said), Some("me"), NudgeAbout::Everything).unwrap().ends_with(&format!("\n- ken approved it: “Fine, but the docs need the new flag.”\n{ENDED}")));
    }

    /// What a nudge tells about goes as the PR's repo says: its team's file, then your table for
    /// the repo, over `[pull_requests] nudge_about`.
    #[test]
    fn what_a_nudge_tells_about_goes_as_its_repo_says() {
        let open = pr("o/r#1", PrState::Open, &[A]);
        let approved = PrItem { state: PrState::Approved, ..open.clone() };
        let in_repo = |prs: Vec<PrItem>, mine: Option<NudgeAbout>| {
            let mut b = board(prs, vec![live(A)]);
            b.repo_settings.team.insert(("o/r".into(), "main".into()), crate::teamfile::TeamCfg { nudge_about: Some(NudgeAbout::Feedback), ..Default::default() });
            if let Some(about) = mine {
                let table = crate::config::RepoCfg { pull_requests: crate::config::PullRequestsPatch { nudge_about: Some(about), ..Default::default() }, ..Default::default() };
                b.repo_settings.mine.insert(crate::config::repo_key("o/r"), table);
            }
            b
        };
        let mut nudger = Nudger::default();
        sent(&mut nudger, &in_repo(vec![open.clone()], None));
        assert!(sent(&mut nudger, &in_repo(vec![approved.clone()], None)).is_empty(), "the team keeps it to feedback");
        let mut nudger = Nudger::default();
        sent(&mut nudger, &in_repo(vec![open], Some(NudgeAbout::Everything)));
        let jobs = sent(&mut nudger, &in_repo(vec![approved], Some(NudgeAbout::Everything)));
        assert_eq!((jobs[0].why.approved, jobs[0].about), (true, NudgeAbout::Everything), "yours for the repo goes over the team's");
    }

    /// A watched PR's nudge tells of everything, whatever the setting or its repo's team keep nudges
    /// to, and a watch begun on one approved already says so at once, once.
    #[test]
    fn a_watched_pr_tells_of_everything_whatever_nudges_are_kept_to() {
        let narrow = |prs: Vec<PrItem>, sessions: Vec<Session>| {
            let mut b = Board { nudge_about: NudgeAbout::FeedbackAndChecks, ..resuming(prs, sessions) };
            b.repo_settings.team.insert(("o/r".into(), "main".into()), crate::teamfile::TeamCfg { nudge_about: Some(NudgeAbout::Feedback), ..Default::default() });
            b
        };
        let open = pr("o/r#1", PrState::Open, &[A]);
        let approved = PrItem { state: PrState::Approved, updated_at: UPDATED + 1, ..open.clone() };
        let ken = detail(vec![PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 1), mine: false, bot: false }], vec![]);

        // Not watched: the approval comes up, and there's nothing to say of it.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &narrow(vec![open.clone()], vec![live(A)]));
        let jobs = sent(&mut nudger, &narrow(vec![approved.clone()], vec![live(A)]));
        assert_eq!(message(&jobs[0], Some(Ok(&ken)), Some("me")).unwrap(), None);

        // Watched: told who approved it, then that it was merged.
        let mut nudger = Nudger::default();
        let watched = |p: &PrItem| PrItem { watched: true, ..p.clone() };
        sent(&mut nudger, &narrow(vec![watched(&open)], vec![live(A)]));
        let jobs = sent(&mut nudger, &narrow(vec![watched(&approved)], vec![live(A)]));
        assert_eq!((jobs[0].why.approved, jobs[0].about), (true, NudgeAbout::Everything));
        assert!(message(&jobs[0], Some(Ok(&ken)), Some("me")).unwrap().unwrap().contains("- ken approved it.\n"));
        let merged = off(PrItem { state: PrState::Merged, ..watched(&approved) });
        let jobs = sent(&mut nudger, &narrow(vec![merged], vec![live(A)]));
        assert_eq!((jobs[0].why.ended, jobs[0].about), (Some(PrState::Merged), NudgeAbout::Everything));
        assert!(message(&jobs[0], None, Some("me")).unwrap().unwrap().ends_with(&format!("- It was merged.\n{ENDED}")));

        // Begun on a PR approved already: told at once, once, and not what came before.
        let mut nudger = Nudger::default();
        let before = PrItem { state: PrState::Approved, ..open.clone() };
        sent(&mut nudger, &narrow(vec![before.clone()], vec![live(A)]));
        let jobs = sent(&mut nudger, &narrow(vec![watched(&before)], vec![live(A)]));
        assert_eq!(jobs[0].why, Why { approved: true, ..Why::default() });
        assert!(sent(&mut nudger, &narrow(vec![watched(&before)], vec![live(A)])).is_empty());
        // Nudges telling of everything may not have told it, approved before the PR was first seen.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &board(vec![before.clone()], vec![live(A)]));
        assert_eq!(sent(&mut nudger, &board(vec![watched(&before)], vec![live(A)]))[0].why, Why { approved: true, ..Why::default() });

        // A session that stopped is resumed for all of it: who approved it, then its merge.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &narrow(vec![watched(&open)], vec![stopped(A)]));
        let jobs = sent(&mut nudger, &narrow(vec![watched(&approved)], vec![stopped(A)]));
        assert_eq!((jobs[0].stopped, jobs[0].about, jobs[0].why.approved), (true, NudgeAbout::Everything, true));
        assert!(message(&jobs[0], Some(Ok(&ken)), Some("me")).unwrap().unwrap().contains("- ken approved it.\n"));
        let merged = off(PrItem { state: PrState::Merged, ..watched(&approved) });
        let jobs = sent(&mut nudger, &narrow(vec![merged.clone()], vec![stopped(A)]));
        assert_eq!((jobs[0].stopped, jobs[0].about, jobs[0].why.ended), (true, NudgeAbout::Everything, Some(PrState::Merged)));
        // And told at once of a watch begun on one approved already.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &narrow(vec![before.clone()], vec![stopped(A)]));
        let jobs = sent(&mut nudger, &narrow(vec![watched(&before)], vec![stopped(A)]));
        assert_eq!((jobs[0].stopped, jobs[0].why.clone()), (true, Why { approved: true, ..Why::default() }));

        // Not one you archived, of an approval or an ending.
        let archived = Session { archived: true, ..stopped(A) };
        let mut nudger = Nudger::default();
        sent(&mut nudger, &narrow(vec![watched(&open)], vec![archived.clone()]));
        assert!(sent(&mut nudger, &narrow(vec![watched(&approved)], vec![archived.clone()])).is_empty());
        assert!(sent(&mut nudger, &narrow(vec![merged.clone()], vec![archived])).is_empty());
        // Nor beside another of its sessions that runs, nor with resuming turned off.
        let both = |p: &PrItem| PrItem { sessions: pr("o/r#1", PrState::Open, &[A, B]).sessions, ..watched(p) };
        let mut nudger = Nudger::default();
        sent(&mut nudger, &narrow(vec![both(&open)], vec![stopped(A), live(B)]));
        assert!(sent(&mut nudger, &narrow(vec![both(&approved)], vec![stopped(A), live(B)])).is_empty());
        let mut nudger = Nudger::default();
        sent(&mut nudger, &board(vec![watched(&open)], vec![stopped(A)]));
        assert!(sent(&mut nudger, &board(vec![watched(&approved)], vec![stopped(A)])).is_empty());
    }

    /// A message on a PR whose nudge leaves out approvals says so last, with how to hear of them
    /// (`left_out`): merges too where it leaves them out; nothing where it tells of everything, as
    /// a watched PR's does, nor once the PR has ended.
    #[test]
    fn a_message_says_what_its_nudge_leaves_out() {
        let narrow = |prs: Vec<PrItem>| Board { nudge_about: NudgeAbout::FeedbackAndChecks, ..board(prs, vec![live(A)]) };
        let open = pr("o/r#1", PrState::Open, &[A]);
        let failing = PrItem { checks: Checks { failed: 1, failing: vec!["lint".into()], ..Default::default() }, ..open.clone() };
        let told = |watched: bool| {
            let mut nudger = Nudger::default();
            sent(&mut nudger, &narrow(vec![PrItem { watched, ..open.clone() }]));
            let jobs = sent(&mut nudger, &narrow(vec![PrItem { watched, ..failing.clone() }]));
            message(&jobs[0], None, Some("me")).unwrap().unwrap()
        };
        let text = told(false);
        assert!(text.ends_with(&format!("{NOT_A_MERGE}\nIts approvals and merges aren't passed on to you: `codealong pr watch o/r#1` if you wait on one.")), "{text}");
        assert!(told(true).ends_with(NOT_A_MERGE));

        let job = |pr: &PrItem, why: Why, about: NudgeAbout| Job { pr: pr.clone(), why, session: A.into(), last: true, about, runs_about: about, stopped: false, user_merged: false, approval_told: None, now: false };
        let read = |job: Job| message(&job, None, Some("me")).unwrap().unwrap();
        let failed = Why { failed: vec!["lint".into()], ..Why::default() };
        assert!(read(job(&failing, failed.clone(), NudgeAbout::FeedbackChecksAndMerges)).ends_with("\nIts approvals aren't passed on to you: `codealong pr watch o/r#1` if you wait on one."));
        assert!(read(job(&failing, failed.clone(), NudgeAbout::Everything)).ends_with(NOT_A_MERGE));
        // Resumed to be told only what asks for work, it's told of everything once it runs.
        assert!(read(Job { about: NudgeAbout::FeedbackAndChecks, stopped: true, ..job(&failing, failed, NudgeAbout::Everything) }).ends_with(NOT_A_MERGE));
        let merged = PrItem { state: PrState::Merged, ..open };
        assert!(read(job(&merged, Why { ended: Some(PrState::Merged), ..Why::default() }, NudgeAbout::FeedbackAndMerges)).ends_with(&format!("- It was merged.\n{ENDED}")));
    }

    /// An agent's review Codealong posted from someone's account is told as their agent's when
    /// it's a comment of its own, and as theirs with their agent's review in it when it's a
    /// review's text, which may hold words of theirs; a line comment in such a review may be the
    /// agent's. Every agent is named, and rules, moved marks and code examples in it don't hide
    /// it. A mark quoted within a line, or a footer indented, leaves someone's words their own;
    /// one pasted whole at the start of its lines is taken for an agent's, the safer mistake.
    #[test]
    fn an_agents_review_from_someones_account_is_told_as_their_agents() {
        let open = pr("o/r#1", PrState::Open, &[A]);
        let sub = |agent: &str, how: &str| format!("<sub>Reviewed 3af044a with {agent} · {how} via Codealong</sub>");
        let mark = "<!-- codealong-review o/r#1 3af044adb7a528d4b352bfcc26e4122ef59af1aa -->";
        let claude = "Claude Code, claude-opus-5-5";
        let review = |id: &str, author: &str, body: &str, at: i64, state: &str| PrComment { review: Some(state.into()), ..comment(id, author, body, at, None, false) };
        let line = |id: &str, author: &str, body: &str, at: i64, in_review: &str| PrComment { in_review: Some(in_review.into()), ..comment(id, author, body, at, Some("main.tf"), false) };
        let d = detail(
            vec![PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 3), mine: false, bot: false }, PrReview { author: "ana".into(), state: "CHANGES_REQUESTED".into(), at: Some(UPDATED + 4), mine: false, bot: false }],
            vec![
                comment("c1", "wes", &format!("Fix the race.\n\n---\n\nAdd a test.\n\n{}\n{mark}", sub(claude, "posted")), UPDATED + 1, None, false),
                comment("c2", "wes", "Agreed, go ahead. Keep `<!-- codealong-review o/r#1 abc -->` in the fixture.", UPDATED + 2, None, false),
                comment("c3", "bo", &format!("The footer looks like this:\n```\n{}\n{mark}\n```", sub(claude, "posted")), UPDATED + 2, None, false),
                review("R1", "ken", &format!("Fine.\n\n{}\n{mark}", sub(claude, "submitted")), UPDATED + 3, "APPROVED"),
                line("T1", "ken", "Pin this version.", UPDATED + 3, "R1"),
                // Two rounds by two agents, after words of ana's, edited in Codealong: the marks
                // moved to the end.
                review("R2", "ana", &format!("Please rename it.\n\n---\n\nThe lock is held too long.\n\n{}\n\n---\n\nStill held.\n\n{}\n{mark}\n{mark} <!-- round 2 -->", sub(claude, "drafted"), sub("Codex, gpt-6-astra", "drafted")), UPDATED + 4, "CHANGES_REQUESTED"),
                line("T2", "ana", "Rename this.", UPDATED + 4, "R2"),
                line("T3", "bo", "Mine alone.", UPDATED + 5, "R9"),
                // An agent's code example with another fence's character in it, before its footer.
                comment("c4", "lu", &format!("Use this:\n```text\n~~~\n```\n\n{}\n{mark}", sub(claude, "posted")), UPDATED + 6, None, false),
                // Someone's four-backtick example holding a three-backtick one with the footer.
                comment("c5", "bo", &format!("````md\n```\n{}\n{mark}\n```\n````", sub(claude, "posted")), UPDATED + 7, None, false),
                // And the footer as an indented code block.
                comment("c6", "bo", &format!("Indented:\n\n    {}\n    {mark}", sub(claude, "posted")), UPDATED + 8, None, false),
                // An agent's review with a fence in a list, backticks in an HTML block, and a fence
                // with a no-break space after it, before its footer: none of it hides the footer.
                comment("c7", "lu", &format!("- ~~~text\n  x\n  ~~~\n\n<pre>\n```\n</pre>\n\n```\u{a0}\n\n{}\n{mark}", sub(claude, "posted")), UPDATED + 9, None, false),
                // One posted before 2026-10-26, with the line as it was written then.
                comment("c8", "lu", &format!("Old one.\n\n<sub>An agent's review (Codex) of 3af044a, posted by Codealong.</sub>\n{mark}"), UPDATED + 10, None, false),
            ],
        );
        let text = words(&open, &Why { since: Some(UPDATED), ..Why::default() }, Some(&d), Some("me"), NudgeAbout::Everything).unwrap();
        for said in [
            format!("- wes's agent ({claude}) commented: “Fix the race.\n\n  ---\n\n  Add a test.”\n"),
            "- wes commented: “Agreed, go ahead. Keep `<!-- codealong-review o/r#1 abc -->` in the fixture.”\n".to_string(),
            // Pasted whole at the start of its lines, a footer is taken for one, code block or
            // not: the safer mistake.
            format!("- bo's agent ({claude}) commented: “The footer looks like this:\n  ```\n  ```”\n"),
            format!("- ken approved it, with their agent's review ({claude}) in it: “Fine.”\n"),
            format!("- ken commented on main.tf, in a review with their agent's review ({claude}) in it: “Pin this version.”\n"),
            format!("- ana asked for changes, with their agent's review ({claude} and Codex, gpt-6-astra) in it: “Please rename it.\n\n  ---\n\n  The lock is held too long.\n\n  ---\n\n  Still held.”\n"),
            format!("- ana commented on main.tf, in a review with their agent's review ({claude} and Codex, gpt-6-astra) in it: “Rename this.”\n"),
            "- bo commented on main.tf: “Mine alone.”".to_string(),
            format!("- lu's agent ({claude}) commented: “Use this:\n  ```text\n  ~~~\n  ```”\n"),
            format!("- bo's agent ({claude}) commented: “````md\n  ```\n  ```\n  ````”\n"),
            format!("- bo commented: “Indented:\n\n      {}\n      {mark}”", sub(claude, "posted")),
            format!("- lu's agent ({claude}) commented: “- ~~~text"),
            "- lu's agent (Codex) commented: “Old one.”".to_string(),
        ] {
            assert!(text.contains(&said), "{said}\nin\n{text}");
        }
        // What a session does with an agent's review is the skill's to say, not each message's.
        assert!(text.ends_with(NOT_A_MERGE), "{text}");
    }

    #[test]
    fn with_merges_too_it_tells_of_a_merge_and_nothing_else_once_its_pr_ended() {
        let with = |prs: Vec<PrItem>, sessions: Vec<Session>, about: NudgeAbout| Board { nudge_about: about, ..resuming(prs, sessions) };
        let open = pr("o/r#1", PrState::Open, &[A]);
        // Merged, with a comment that came in with it: only the merge is told, and the message
        // says nothing is wanted on it.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &with(vec![open.clone()], vec![live(A)], NudgeAbout::FeedbackAndMerges));
        let merged = off(PrItem { state: PrState::Merged, updated_at: UPDATED + 9, ..open.clone() });
        let jobs = sent(&mut nudger, &with(vec![merged.clone()], vec![live(A)], NudgeAbout::FeedbackAndMerges));
        assert_eq!(jobs.iter().map(|j| (j.why.clone(), j.about)).collect::<Vec<_>>(), [(Why { ended: Some(PrState::Merged), ..Why::default() }, NudgeAbout::FeedbackAndMerges)]);
        assert_eq!(
            words(&merged, &Why { since: Some(UPDATED), ended: Some(PrState::Merged), ..Why::default() }, None, None, NudgeAbout::FeedbackChecksAndMerges).unwrap(),
            format!("On your PR #1 “Let the agent add photos” (https://github.com/o/r/pull/1):\n- It was merged.\n{ENDED}")
        );
        // Still never an approval or a close; checks only where it says so.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &with(vec![open.clone()], vec![live(A)], NudgeAbout::FeedbackAndMerges));
        let approved = PrItem { state: PrState::Approved, ..open.clone() };
        assert!(sent(&mut nudger, &with(vec![approved.clone()], vec![live(A)], NudgeAbout::FeedbackAndMerges)).is_empty());
        let failing = PrItem { checks: Checks { failed: 1, failing: vec!["lint".into()], ..Checks::default() }, ..approved.clone() };
        assert!(sent(&mut nudger, &with(vec![failing.clone()], vec![live(A)], NudgeAbout::FeedbackAndMerges)).is_empty());
        let closed = off(PrItem { state: PrState::Closed, ..failing.clone() });
        assert!(sent(&mut nudger, &with(vec![closed], vec![live(A)], NudgeAbout::FeedbackAndMerges)).is_empty(), "a close isn't a merge");
        let mut nudger = Nudger::default();
        sent(&mut nudger, &with(vec![approved], vec![live(A)], NudgeAbout::FeedbackChecksAndMerges));
        assert_eq!(sent(&mut nudger, &with(vec![failing], vec![live(A)], NudgeAbout::FeedbackChecksAndMerges))[0].why, Why { failed: vec!["lint".into()], ..Why::default() });
        // A merge is no reason to resume a session that stopped.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &with(vec![open], vec![stopped(A)], NudgeAbout::FeedbackChecksAndMerges));
        assert!(sent(&mut nudger, &with(vec![merged], vec![stopped(A)], NudgeAbout::FeedbackChecksAndMerges)).is_empty());
        assert_eq!(for_stopped(&pr("o/r#1", PrState::Open, &[A]), NudgeAbout::FeedbackAndMerges), NudgeAbout::Feedback);
    }

    #[test]
    fn with_feedback_only_it_tells_of_comments_and_changes_asked_for_never_an_approval_or_a_merge() {
        let mut nudger = Nudger::default();
        let feedback = |prs: Vec<PrItem>, about: NudgeAbout| Board { nudge_about: about, ..board(prs, vec![live(A)]) };
        let open = pr("o/r#1", PrState::Open, &[A]);
        sent(&mut nudger, &feedback(vec![open.clone()], NudgeAbout::Feedback));
        // Approved, merged, or checks failing: nothing, unless checks are asked for too.
        let approved = PrItem { state: PrState::Approved, ..open.clone() };
        assert!(sent(&mut nudger, &feedback(vec![approved.clone()], NudgeAbout::Feedback)).is_empty());
        let failing = PrItem { checks: Checks { failed: 1, failing: vec!["lint".into()], ..Checks::default() }, ..approved.clone() };
        assert!(sent(&mut nudger, &feedback(vec![failing.clone()], NudgeAbout::Feedback)).is_empty());
        let passing = PrItem { checks: Checks::default(), ..failing.clone() };
        sent(&mut nudger, &feedback(vec![passing], NudgeAbout::FeedbackAndChecks));
        let jobs = sent(&mut nudger, &feedback(vec![failing.clone()], NudgeAbout::FeedbackAndChecks));
        assert_eq!((jobs[0].why.clone(), jobs[0].about), (Why { failed: vec!["lint".into()], ..Why::default() }, NudgeAbout::FeedbackAndChecks));
        // Changes asked for are told, and so is what moved the PR, for its comments.
        let changes = PrItem { state: PrState::Changes, updated_at: UPDATED + 5, ..failing.clone() };
        assert_eq!(sent(&mut nudger, &feedback(vec![changes.clone()], NudgeAbout::Feedback))[0].why, Why { since: Some(UPDATED), changes: true, ..Why::default() });
        let merged = off(PrItem { state: PrState::Merged, updated_at: UPDATED + 9, ..changes });
        assert!(sent(&mut nudger, &feedback(vec![merged.clone()], NudgeAbout::Feedback)).is_empty(), "a merge isn't feedback");
        // Its words: an approval and a dismissal are left out, their text with them; the rest is
        // said.
        let d = detail(
            vec![
                PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 1), mine: false, bot: false },
                PrReview { author: "ana".into(), state: "CHANGES_REQUESTED".into(), at: Some(UPDATED + 2), mine: false, bot: false },
                PrReview { author: "bo".into(), state: "DISMISSED".into(), at: Some(UPDATED + 3), mine: false, bot: false },
            ],
            vec![comment("c1", "ken", "Looks good.", UPDATED + 1, None, false), comment("c2", "ken", "Nit: a map.", UPDATED + 1, Some("src/a.ts"), false), comment("c3", "ana", "Add a test.", UPDATED + 2, None, false)],
        );
        let why = Why { since: Some(UPDATED), approved: true, ..Why::default() };
        let text = words(&approved, &why, Some(&d), Some("me"), NudgeAbout::Feedback).unwrap();
        assert_eq!(
            text,
            "On your PR #1 “Let the agent add photos” (https://github.com/o/r/pull/1):\n- ana asked for changes: “Add a test.”\n- ken commented on src/a.ts: “Nit: a map.”\nNot a go-ahead to merge."
        );
        assert!(words(&approved, &why, Some(&d), Some("me"), NudgeAbout::Everything).unwrap().contains("- ken approved it: “Looks good.”\n"));
        // Only an approval: nothing to say. Nor anything about a PR that ended.
        let only = detail(vec![PrReview { author: "ken".into(), state: "APPROVED".into(), at: Some(UPDATED + 1), mine: false, bot: false }], vec![]);
        assert_eq!(words(&approved, &why, Some(&only), Some("me"), NudgeAbout::Feedback), None);
        assert_eq!(words(&merged, &Why { since: Some(UPDATED), ended: Some(PrState::Merged), ..Why::default() }, Some(&d), Some("me"), NudgeAbout::FeedbackAndChecks), None);
        // Two approvals by one reviewer since: the detail keeps the latest as the review, and the
        // earlier one's words aren't told as a comment either.
        let graph = r#"{"data":{"viewer":{"login":"me"},"repository":{"pullRequest":{"bodyHTML":"","mergeable":null,"commits":{"totalCount":1},
          "reviews":{"nodes":[
            {"id":"R1","author":{"login":"ken"},"state":"APPROVED","submittedAt":"2026-09-23T10:00:00Z","body":"Looks good.","url":"u1"},
            {"id":"R2","author":{"login":"ken"},"state":"APPROVED","submittedAt":"2026-09-23T11:00:00Z","body":"Still good.","url":"u2"}]},
          "reviewRequests":{"nodes":[]},"comments":{"nodes":[]},"reviewThreads":{"nodes":[]}}}}}"#;
        let twice = crate::github::parse_detail(graph, "[]").unwrap();
        let since = Why { since: Some(0), ..Why::default() };
        assert_eq!(words(&approved, &since, Some(&twice), Some("me"), NudgeAbout::Feedback), None);
        assert!(words(&approved, &since, Some(&twice), Some("me"), NudgeAbout::Everything).unwrap().contains("- ken approved it: “Still good.”\n"));
    }

    /// A branch that comes to conflict with its base is told once: GitHub's not knowing while it
    /// works it out again, after the base moved, is no news either way, and only a conflict that
    /// comes back after it went is told again.
    #[test]
    fn a_branch_that_comes_to_conflict_is_told_once() {
        let mut nudger = Nudger::default();
        let at = |merge: Merge| board(vec![PrItem { merge, ..pr("o/r#1", PrState::Open, &[A]) }], vec![live(A)]);
        sent(&mut nudger, &at(Merge::Clean));
        assert_eq!(sent(&mut nudger, &at(Merge::Conflicts))[0].why, Why { conflicts: true, ..Why::default() });
        for merge in [Merge::Unknown, Merge::Conflicts, Merge::Unknown, Merge::Conflicts] {
            assert!(sent(&mut nudger, &at(merge)).is_empty(), "still conflicting after {merge:?}");
        }
        assert!(sent(&mut nudger, &at(Merge::Blocked)).is_empty(), "resolved");
        assert!(sent(&mut nudger, &at(Merge::Unknown)).is_empty());
        assert_eq!(sent(&mut nudger, &at(Merge::Conflicts))[0].why, Why { conflicts: true, ..Why::default() }, "and back");
        // Conflicting when first seen, or when its nudge is turned on: as failing checks, only
        // what comes after is news.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &at(Merge::Conflicts));
        assert!(sent(&mut nudger, &at(Merge::Unknown)).is_empty());
        assert!(sent(&mut nudger, &at(Merge::Conflicts)).is_empty());
        let mut nudger = Nudger::default();
        let turned = |nudge: bool, merge: Merge| board(vec![PrItem { nudge, merge, ..pr("o/r#1", PrState::Open, &[A]) }], vec![live(A)]);
        sent(&mut nudger, &turned(false, Merge::Clean));
        assert!(sent(&mut nudger, &turned(false, Merge::Conflicts)).is_empty());
        assert!(sent(&mut nudger, &turned(true, Merge::Conflicts)).is_empty());
        // Conflicts go with failing checks: not with feedback alone.
        for (about, told) in [(NudgeAbout::Everything, true), (NudgeAbout::FeedbackAndChecks, true), (NudgeAbout::Feedback, false)] {
            let mut nudger = Nudger::default();
            let with = |merge: Merge| Board { nudge_about: about, ..at(merge) };
            sent(&mut nudger, &with(Merge::Clean));
            assert_eq!(!sent(&mut nudger, &with(Merge::Conflicts)).is_empty(), told, "{about:?}");
        }
    }

    #[test]
    fn says_a_branch_now_conflicts_with_its_base() {
        let why = Why { conflicts: true, ..Why::default() };
        // Approved, with a conflict: there's work to do, and still no go-ahead to merge.
        let approved = PrItem { merge: Merge::Conflicts, ..pr("o/r#1", PrState::Approved, &[A]) };
        assert_eq!(
            words(&approved, &why, None, None, NudgeAbout::FeedbackAndChecks).unwrap(),
            "On your PR #1 “Let the agent add photos” (https://github.com/o/r/pull/1):\n- Its branch now conflicts with main, its base.\nNot a go-ahead to merge."
        );
        // Told with other news, where it stands doesn't say it again.
        let failing = PrItem { checks: Checks { failed: 1, failing: vec!["lint".into()], ..Checks::default() }, base: None, ..approved.clone() };
        let text = words(&failing, &Why { failed: vec!["lint".into()], ..why.clone() }, None, None, NudgeAbout::Everything).unwrap();
        assert!(text.contains("- Its checks failed: lint.\n- Its branch now conflicts with its base.\nNot a go-ahead to merge."), "{text}");
        // The PR closed before it was told: no news.
        let closed = PrItem { state: PrState::Closed, merge: Merge::Unknown, ..approved };
        assert!(!words(&closed, &Why { ended: Some(PrState::Closed), ..why }, None, None, NudgeAbout::Everything).unwrap().contains("conflicts"));
    }

    /// A conflict owed to a session that waits on you, or whose send failed, goes once a board
    /// shows it resolved, though GitHub doesn't know again by the time it could be told; one never
    /// resolved is told then.
    #[test]
    fn a_conflict_resolved_before_it_could_be_told_is_not() {
        use crate::model::Status;
        let waiting = Session { status: Status::Needs, ..live(A) };
        let at = |merge: Merge, s: &Session| board(vec![PrItem { merge, ..pr("o/r#1", PrState::Open, &[A]) }], vec![s.clone()]);
        let mut nudger = Nudger::default();
        sent(&mut nudger, &at(Merge::Clean, &waiting));
        assert!(sent(&mut nudger, &at(Merge::Conflicts, &waiting)).is_empty());
        assert!(sent(&mut nudger, &at(Merge::Clean, &waiting)).is_empty());
        assert!(sent(&mut nudger, &at(Merge::Unknown, &live(A))).is_empty(), "resolved while it waited");
        let mut nudger = Nudger::default();
        sent(&mut nudger, &at(Merge::Clean, &waiting));
        sent(&mut nudger, &at(Merge::Conflicts, &waiting));
        assert_eq!(sent(&mut nudger, &at(Merge::Unknown, &live(A)))[0].why, Why { conflicts: true, ..Why::default() }, "never resolved");
        // A failed send isn't tried again once it's resolved.
        let mut nudger = Nudger::default();
        nudger.due(&at(Merge::Clean, &live(A)), NOW);
        let job = nudger.due(&at(Merge::Conflicts, &live(A)), NOW).remove(0);
        nudger.due(&at(Merge::Clean, &live(A)), NOW);
        assert!(nudger.told(&job, false, NOW));
        assert!(nudger.due(&at(Merge::Unknown, &live(A)), NOW + RETRY_MAX_MS).is_empty());
    }

    #[test]
    fn says_where_the_pr_stands() {
        let at = |merge, failed, pending| standing(&PrItem { merge, checks: Checks { failed, pending, ..Checks::default() }, ..pr("o/r#1", PrState::Approved, &[]) });
        assert_eq!(at(Merge::Clean, 0, 0), "Ready to merge. ");
        assert_eq!(at(Merge::Conflicts, 0, 2), "Its branch conflicts with its base. ");
        assert_eq!(at(Merge::Blocked, 1, 2), "Some of its checks failed. ");
        assert_eq!(at(Merge::Unknown, 0, 2), "Its checks are still running. ");
        assert_eq!(at(Merge::Unknown, 0, 0), "");
    }

    /// A merge nudge waits while the session is in a turn, then settles briefly via `wake`/`woke`
    /// once the turn ends (re-holding if the session starts working again); a merge you clicked in
    /// Codealong's own merge box (`Board::merged_here`) goes immediately without holding.
    #[test]
    fn a_merge_nudge_waits_for_an_active_turn_and_settles_unless_merged_in_codealong() {
        use crate::model::Status;
        let open = pr("o/r#1", PrState::Open, &[A]);
        let merged = off(PrItem { state: PrState::Merged, updated_at: UPDATED + 5, merged_at: Some(NOW), ..open.clone() });
        let working = Session { status: Status::Working, last_activity: NOW, ..live(A) };
        let ended = |at: i64| Session { status: Status::Unread, last_activity: at, turn_ended: Some(at), ..live(A) };

        let mut nudger = Nudger::default();
        assert!(nudger.due(&board(vec![open.clone()], vec![working.clone()]), NOW).is_empty());
        // PR merges while A is mid-turn: held, no wake yet since we wait for the turn to end.
        assert!(nudger.due(&board(vec![merged.clone()], vec![working.clone()]), NOW + 1_000).is_empty());
        assert_eq!(nudger.wake(), None);
        // Turn ends: settles for MERGE_SETTLE_MS and schedules a wake.
        let b_ended = board(vec![merged.clone()], vec![ended(NOW + 5_000)]);
        assert!(nudger.due(&b_ended, NOW + 5_000).is_empty());
        let wake_at = nudger.wake().expect("should schedule settle wake");
        assert_eq!(wake_at, NOW + 5_000 + merged::MERGE_SETTLE_MS);
        assert_eq!(nudger.wake(), None, "once for the same time");
        // A starts working again before settle expires: held again and wake sees nothing due.
        let b_again = board(vec![merged.clone()], vec![working.clone()]);
        assert!(nudger.due(&b_again, NOW + 8_000).is_empty());
        assert!(nudger.woke(wake_at, &b_again, wake_at).0.is_empty());
        // Turn ends again: new settle window, then released on wake.
        let t2 = wake_at + 2_000;
        let b_done = board(vec![merged.clone()], vec![ended(t2)]);
        assert!(nudger.due(&b_done, t2).is_empty());
        let wake2 = nudger.wake().expect("new settle wake");
        assert_eq!(wake2, t2 + merged::MERGE_SETTLE_MS);
        let (jobs, next) = nudger.woke(wake2, &b_done, wake2);
        assert_eq!((jobs.len(), next), (1, None));
        assert_eq!((jobs[0].why.ended, jobs[0].user_merged), (Some(PrState::Merged), false));

        // Merged by you in Codealong's merge box: goes immediately with user_merged = true.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &board(vec![open], vec![working.clone()]));
        let mut b_user = board(vec![merged], vec![working]);
        b_user.merged_here.insert("o/r#1".into());
        let jobs = nudger.due(&b_user, NOW + 1_000);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].why.ended, jobs[0].user_merged), (Some(PrState::Merged), true));
    }

    /// `send_all` drops "It was merged." when the session already merged/knows it (skipping the
    /// GitHub detail fetch when nothing else is owed), still delivers a reviewer's comment that
    /// came in with the merge without asking not to merge, and never suppresses a merge done
    /// through Codealong's own merge box.
    #[test]
    fn self_merge_is_suppressed_while_reviewer_comments_and_user_merges_still_go() {
        let open = pr("o/r#1", PrState::Open, &[A]);
        let merged = off(PrItem { state: PrState::Merged, updated_at: UPDATED + 5, merged_at: Some(NOW), ..open.clone() });

        // FeedbackAndMerges: merge-only job suppressed → neither GitHub detail nor tell is called.
        let nudger = Mutex::new(Nudger::default());
        let b_open = Board { nudge_about: NudgeAbout::FeedbackAndMerges, ..board(vec![open.clone()], vec![live(A)]) };
        let b_merged = Board { nudge_about: NudgeAbout::FeedbackAndMerges, ..board(vec![merged.clone()], vec![live(A)]) };
        nudger.lock().unwrap().due(&b_open, NOW);
        let jobs = nudger.lock().unwrap().due(&b_merged, NOW);
        let (mut reads, mut sent_msgs) = (0usize, Vec::new());
        let went = send_all(
            &Handle::over(b_merged),
            &nudger,
            jobs,
            |_| {
                reads += 1;
                Ok(detail(vec![], vec![]))
            },
            |_| true,
            |_, text| {
                sent_msgs.push(text.to_string());
                Ok(None)
            },
            |_, _, _| Ok(()),
            || NOW,
        );
        assert_eq!((went, reads, sent_msgs.len()), (Ok(()), 0, 0));

        // Everything: self-merge suppressed, but a teammate's comment that came in with the merge
        // still goes through (and ends as an ended PR, not NOT_A_MERGE).
        let nudger = Mutex::new(Nudger::default());
        let b_open = board(vec![open.clone()], vec![live(A)]);
        let b_merged = board(vec![merged.clone()], vec![live(A)]);
        nudger.lock().unwrap().due(&b_open, NOW);
        let jobs = nudger.lock().unwrap().due(&b_merged, NOW);
        let note = comment("c1", "ana", "Thanks for shipping this!", UPDATED + 4, None, false);
        let mut sent_msgs = Vec::new();
        let went = send_all(
            &Handle::over(b_merged),
            &nudger,
            jobs,
            |_| Ok(detail(vec![], vec![note.clone()])),
            |_| true,
            |_, text| {
                sent_msgs.push(text.to_string());
                Ok(None)
            },
            |_, _, _| Ok(()),
            || NOW,
        );
        assert_eq!((went, sent_msgs.len()), (Ok(()), 1));
        assert!(sent_msgs[0].contains("ana commented: “Thanks for shipping this!”"), "{}", sent_msgs[0]);
        assert!(!sent_msgs[0].contains("It was merged."), "{}", sent_msgs[0]);
        // Told alone, it still says the PR asks nothing more (review of #599).
        assert!(sent_msgs[0].ends_with(&format!("“Thanks for shipping this!”\n{ENDED}")), "{}", sent_msgs[0]);

        // Merged by user in Codealong: never suppressed even if knows_merged would say true.
        let nudger = Mutex::new(Nudger::default());
        nudger.lock().unwrap().due(&b_open, NOW);
        let mut b_user = board(vec![merged], vec![live(A)]);
        b_user.merged_here.insert("o/r#1".into());
        let jobs = nudger.lock().unwrap().due(&b_user, NOW);
        let mut sent_msgs = Vec::new();
        let went = send_all(
            &Handle::over(b_user),
            &nudger,
            jobs,
            |_| Ok(detail(vec![], vec![])),
            |_| true,
            |_, text| {
                sent_msgs.push(text.to_string());
                Ok(None)
            },
            |_, _, _| Ok(()),
            || NOW,
        );
        assert_eq!((went, sent_msgs.len()), (Ok(()), 1));
        assert!(sent_msgs[0].contains("- It was merged."), "{}", sent_msgs[0]);
    }

    /// Resuming a stopped primary session as a copy moves its PR primary link first (`follow`) and
    /// then archives the old session (`actions::hand_over`), so the old session doesn't stay in
    /// Your turn beside its copy. A resume that isn't a copy (`copy == key`, or `None`) archives
    /// nothing.
    #[test]
    fn resuming_a_stopped_primary_as_a_copy_follows_pr_links_then_archives_the_old_session() {
        const OLD: &str = "claude:northwind:atlas-old";
        const COPY: &str = "claude:northwind:atlas-copy";
        let open = pr("northwind/atlas#7", PrState::Open, &[OLD]);
        let changes = PrItem { state: PrState::Changes, updated_at: UPDATED + 5, ..open.clone() };
        let b_open = resuming(vec![open], vec![stopped(OLD)]);
        let b_changes = resuming(vec![changes], vec![stopped(OLD)]);

        // Returned a copy key: follow sees OLD still unarchived and still the PR's primary, then
        // hand_over archives OLD.
        let nudger = Mutex::new(Nudger::default());
        nudger.lock().unwrap().due(&b_open, NOW);
        let jobs = nudger.lock().unwrap().due(&b_changes, NOW);
        let (engine, archived) = Handle::for_tests_archiving(b_changes.clone());
        let mut followed = Vec::new();
        let went = send_all(
            &engine,
            &nudger,
            jobs,
            |_| Ok(detail(vec![], vec![])),
            |_| false,
            |_, _| Ok(Some(COPY.into())),
            |eng, from, copy| {
                assert!(archived.lock().unwrap().is_empty(), "hand_over archived before follow ran");
                let (still_unarchived, still_primary) = eng.read(|b| {
                    (
                        b.session(from).is_some_and(|(_, s)| !s.archived),
                        b.prs.iter().any(|p| p.key == "northwind/atlas#7" && p.primary.as_deref() == Some(from)),
                    )
                });
                assert!(still_unarchived && still_primary, "follow must read primary before hand_over archives {from}");
                followed.push((from.to_string(), copy.to_string()));
                Ok(())
            },
            || NOW,
        );
        assert_eq!(went, Ok(()));
        assert_eq!(followed, vec![(OLD.to_string(), COPY.to_string())]);
        assert_eq!(*archived.lock().unwrap(), vec![(OLD.to_string(), true)]);
        assert!(engine.read(|b| b.session(OLD).is_some_and(|(_, s)| s.archived)));

        // Not a copy (same key, or None): neither follow nor archive runs.
        for returned in [Some(OLD.to_string()), None] {
            let nudger = Mutex::new(Nudger::default());
            nudger.lock().unwrap().due(&b_open, NOW);
            let jobs = nudger.lock().unwrap().due(&b_changes, NOW);
            let (engine, archived) = Handle::for_tests_archiving(b_changes.clone());
            let mut followed = false;
            let went = send_all(
                &engine,
                &nudger,
                jobs,
                |_| Ok(detail(vec![], vec![])),
                |_| false,
                |_, _| Ok(returned.clone()),
                |_, _, _| {
                    followed = true;
                    Ok(())
                },
                || NOW,
            );
            assert_eq!(went, Ok(()));
            assert!(!followed, "same-key or None resume must not follow: {returned:?}");
            assert!(archived.lock().unwrap().is_empty(), "same-key or None resume must archive nothing: {returned:?}");
        }
    }

    #[test]
    fn bot_comments_are_ignored_unless_allowlisted_and_non_actionable_comments_are_skipped() {
        let open = pr("o/r#1", PrState::Open, &[A]);
        let why = Why { since: Some(UPDATED), ..Why::default() };
        let vercel = PrComment { bot: true, ..comment("b1", "vercel[bot]", "Preview deployed", UPDATED + 1, None, false) };
        let praise = comment("h1", "ana", "Nice work!", UPDATED + 2, None, false);
        let ask = comment("h2", "bo", "Please add a test for the empty case.", UPDATED + 3, Some("src/a.ts"), false);
        let bot_review = PrReview { author: "codecov".into(), state: "COMMENTED".into(), at: Some(UPDATED + 4), mine: false, bot: true };
        let d = detail(vec![bot_review], vec![vercel.clone(), praise.clone(), ask.clone()]);

        // Default: bots ignored, non-actionable comment h1 skipped, actionable comment h2 kept.
        let ignored = HashSet::from(["h1".to_string()]);
        let (text, _) = news_filtered(&open, &why, Some(&d), Some("me"), NudgeAbout::Feedback, None, &[], &ignored).unwrap();
        assert!(!text.contains("vercel"), "{text}");
        assert!(!text.contains("codecov"), "{text}");
        assert!(!text.contains("Nice work!"), "{text}");
        assert!(text.contains("bo commented on src/a.ts"), "{text}");

        // Only bot + non-actionable comments: nothing to send.
        let quiet = detail(vec![], vec![vercel.clone(), praise]);
        assert!(news_filtered(&open, &why, Some(&quiet), Some("me"), NudgeAbout::Feedback, None, &[], &ignored).is_none());

        // Allowlisting vercel lets its comment through.
        let (allowed, _) = news_filtered(&open, &why, Some(&quiet), Some("me"), NudgeAbout::Feedback, None, &["vercel".into()], &ignored).unwrap();
        assert!(allowed.contains("vercel[bot] commented"), "{allowed}");
    }

    #[test]
    fn coalesces_burst_of_updates_into_one_nudge_while_approvals_go_immediately() {
        let mut nudger = Nudger::new();
        let open = pr("o/r#1", PrState::Open, &[A]);
        assert!(nudger.due(&board(vec![open.clone()], vec![live(A)]), NOW).is_empty());

        // First check failure arrives: held for COALESCE_MS and schedules a wake.
        let fail1 = PrItem { checks: Checks { failed: 1, failing: vec!["lint".into()], ..Checks::default() }, updated_at: UPDATED + 1, ..open.clone() };
        assert!(nudger.due(&board(vec![fail1.clone()], vec![live(A)]), NOW + 1_000).is_empty());
        assert_eq!(nudger.wake(), Some(NOW + 1_000 + filter::COALESCE_MS));

        // Another comment arrives 20s later: coalesced, extending the quiet deadline.
        let more = PrItem { updated_at: UPDATED + 5, ..fail1 };
        let b_more = board(vec![more.clone()], vec![live(A)]);
        assert!(nudger.due(&b_more, NOW + 21_000).is_empty());
        let wake_at = NOW + 21_000 + filter::COALESCE_MS;
        assert!(nudger.woke(NOW + 1_000 + filter::COALESCE_MS, &b_more, NOW + 1_000 + filter::COALESCE_MS).0.is_empty());
        let (jobs, next) = nudger.woke(wake_at, &b_more, wake_at);
        assert_eq!((jobs.len(), next), (1, None));
        assert_eq!(jobs[0].why.since, Some(UPDATED));
        assert_eq!(jobs[0].why.failed, vec!["lint".to_string()]);
        assert!(!nudger.told(&jobs[0], true, wake_at));

        // Approval arrives: goes immediately without waiting for COALESCE_MS.
        let approved = PrItem { state: PrState::Approved, updated_at: UPDATED + 9, ..more };
        let jobs = nudger.due(&board(vec![approved], vec![live(A)]), wake_at + 1_000);
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].why.approved);
    }

    const MIN: i64 = 60_000;

    /// A session Codealong runs, taking a turn: what's sent to it waits in its queue till the
    /// turn ends.
    fn hosted_in_turn(key: &str) -> Session {
        Session { hosted: true, status: crate::model::Status::Working, ..live(key) }
    }

    /// Checks of which `failing` fail.
    fn failing(failing: &[&str]) -> Checks {
        Checks { failed: failing.len() as u32, failing: failing.iter().map(|c| c.to_string()).collect(), ..Checks::default() }
    }

    /// News for a session Codealong runs stays owed while it takes a turn, rather than queued a
    /// message an update: two comments, a check failing on one shard and then on another, each
    /// passing on its rerun, and an approval, all in one turn, go as one message once it ends,
    /// of the PR as it stands then, and nothing of the checks that passed. A terminal session
    /// taking a turn is told as before, at its next step.
    #[test]
    fn updates_during_a_hosted_turn_go_as_one_message_at_its_end() {
        use crate::acp::LONG_WAIT_MS;
        let mut nudger = Nudger::default();
        let open = pr("o/r#1", PrState::Open, &[A]);
        let at = |p: &PrItem| board(vec![p.clone()], vec![hosted_in_turn(A)]);
        sent(&mut nudger, &at(&open));
        let updates = [
            PrItem { updated_at: UPDATED + 1, ..open.clone() },
            PrItem { updated_at: UPDATED + 2, checks: failing(&["test (shard 1)"]), ..open.clone() },
            PrItem { updated_at: UPDATED + 3, ..open.clone() },
            PrItem { updated_at: UPDATED + 4, checks: failing(&["test (shard 2)"]), ..open.clone() },
            PrItem { updated_at: UPDATED + 5, state: PrState::Approved, ..open.clone() },
        ];
        for (n, update) in updates.iter().enumerate() {
            assert!(nudger.due(&at(update), NOW + n as i64 * 30_000).is_empty(), "update {n} waits for the turn's end");
        }
        assert_eq!(nudger.wake(), Some(NOW + LONG_WAIT_MS), "or till it has waited five minutes");
        let ended = Session { hosted: true, status: crate::model::Status::Unread, ..live(A) };
        let jobs = nudger.due(&board(vec![updates[4].clone()], vec![ended]), NOW + 3 * MIN);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].why, Why { since: Some(UPDATED), approved: true, ..Why::default() }, "neither shard, which both passed again");
        assert_eq!((jobs[0].pr.state, jobs[0].now), (PrState::Approved, false));

        let mut nudger = Nudger::default();
        let working = Session { status: crate::model::Status::Working, ..live(A) };
        sent(&mut nudger, &board(vec![open], vec![working.clone()]));
        assert_eq!(nudger.due(&board(vec![updates[0].clone()], vec![working]), NOW).len(), 1, "a terminal session's");
    }

    /// News owed to a session Codealong runs once its turn has kept it five minutes goes into the
    /// turn, as Send now puts a message (`Job::now`), looked at then though no board comes; what
    /// comes after waits five minutes of its own.
    #[test]
    fn news_owed_five_minutes_into_a_hosted_turn_goes_into_it() {
        use crate::acp::LONG_WAIT_MS;
        let mut nudger = Nudger::default();
        let open = pr("o/r#1", PrState::Open, &[A]);
        let at = |updated: i64| board(vec![PrItem { updated_at: updated, ..open.clone() }], vec![hosted_in_turn(A)]);
        sent(&mut nudger, &at(UPDATED));
        assert!(nudger.due(&at(UPDATED + 1), NOW).is_empty());
        let wake = nudger.wake().expect("looked at again at five minutes");
        assert_eq!(wake, NOW + LONG_WAIT_MS);
        assert!(nudger.due(&at(UPDATED + 1), wake - 1).is_empty());
        let (jobs, next) = nudger.woke(wake, &at(UPDATED + 1), wake);
        assert_eq!((jobs.len(), next), (1, None));
        assert!(jobs[0].now, "into the turn, as Send now");
        assert!(!nudger.told(&jobs[0], true, wake));
        assert!(nudger.due(&at(UPDATED + 2), wake + MIN).is_empty(), "the next waits five minutes of its own");
        assert_eq!(nudger.wake(), Some(wake + MIN + LONG_WAIT_MS));
    }

    /// A check that failed and passed, or runs again, before it could be told (its session waited
    /// on you, or on its turn) isn't told; one still failing is.
    #[test]
    fn a_failed_check_that_passed_before_it_could_be_told_is_not() {
        let waiting = Session { status: crate::model::Status::Needs, ..live(A) };
        let at = |checks: &[&str], s: &Session| board(vec![PrItem { checks: failing(checks), ..pr("o/r#1", PrState::Open, &[A]) }], vec![s.clone()]);
        let mut nudger = Nudger::default();
        sent(&mut nudger, &at(&[], &waiting));
        assert!(sent(&mut nudger, &at(&["lint", "test"], &waiting)).is_empty());
        assert!(sent(&mut nudger, &at(&["test"], &waiting)).is_empty(), "lint passed");
        assert_eq!(sent(&mut nudger, &at(&["test"], &live(A)))[0].why, Why { failed: vec!["test".into()], ..Why::default() }, "test still fails");
        let mut nudger = Nudger::default();
        sent(&mut nudger, &at(&[], &waiting));
        sent(&mut nudger, &at(&["lint"], &waiting));
        assert!(sent(&mut nudger, &at(&[], &live(A))).is_empty(), "running again");
        // One that took the place of the first, with nothing green between: the PR is still red.
        let mut nudger = Nudger::default();
        sent(&mut nudger, &at(&[], &waiting));
        sent(&mut nudger, &at(&["lint"], &waiting));
        sent(&mut nudger, &at(&["lint", "test"], &waiting));
        assert_eq!(sent(&mut nudger, &at(&["test"], &live(A)))[0].why, Why { failed: vec!["test".into()], ..Why::default() }, "lint passed on its rerun");
    }

    /// An approval taken back before it could be told (new commits dismissed it, or changes were
    /// asked for) isn't told; what was said with it still is.
    #[test]
    fn an_approval_taken_back_before_it_could_be_told_is_not() {
        let waiting = Session { status: crate::model::Status::Needs, ..live(A) };
        let at = |state: PrState, updated: i64, s: &Session| board(vec![PrItem { updated_at: updated, ..pr("o/r#1", state, &[A]) }], vec![s.clone()]);
        let mut nudger = Nudger::default();
        sent(&mut nudger, &at(PrState::Open, UPDATED, &waiting));
        assert!(sent(&mut nudger, &at(PrState::Approved, UPDATED + 1, &waiting)).is_empty());
        assert!(sent(&mut nudger, &at(PrState::Open, UPDATED + 2, &waiting)).is_empty());
        assert_eq!(sent(&mut nudger, &at(PrState::Open, UPDATED + 2, &live(A)))[0].why, Why { since: Some(UPDATED), ..Why::default() });
    }

    /// News for a session Codealong runs whose turn was stopped, or ended on an error, waits for a
    /// later turn to end as it should rather than start one nobody asked for: what came before
    /// the stop and after it is told once the next turn its user starts has ended, held during
    /// that turn as any turn's news is, five minutes from its start.
    #[test]
    fn news_held_over_a_stopped_or_failed_turn_waits_for_the_next_turns_end() {
        use crate::acp::LONG_WAIT_MS;
        use crate::model::Status;
        for ended in [Status::Idle, Status::Error] {
            let mut nudger = Nudger::default();
            let open = pr("o/r#1", PrState::Open, &[A]);
            let at = |updated: i64, s: Session| board(vec![PrItem { updated_at: updated, ..open.clone() }], vec![s]);
            let short = Session { hosted: true, status: ended, ended_short: true, ..live(A) };
            sent(&mut nudger, &at(UPDATED, hosted_in_turn(A)));
            assert!(nudger.due(&at(UPDATED + 1, hosted_in_turn(A)), NOW).is_empty());
            assert!(nudger.due(&at(UPDATED + 1, short.clone()), NOW + MIN).is_empty(), "{ended:?}: stopped, it starts no turn");
            assert!(nudger.due(&at(UPDATED + 2, short.clone()), NOW + 10 * MIN).is_empty(), "{ended:?}: nor for what comes after");
            assert_eq!(nudger.wake(), None, "the board says when it's no longer so");
            assert!(nudger.due(&at(UPDATED + 2, hosted_in_turn(A)), NOW + 11 * MIN).is_empty(), "{ended:?}: its user's next turn");
            assert_eq!(nudger.wake(), Some(NOW + 10 * MIN + LONG_WAIT_MS));
            let jobs = nudger.due(&at(UPDATED + 2, Session { hosted: true, status: Status::Unread, ..live(A) }), NOW + 12 * MIN);
            assert_eq!(jobs.len(), 1, "{ended:?}");
            assert_eq!((jobs[0].why.since, jobs[0].now), (Some(UPDATED), false));
        }
    }
}
