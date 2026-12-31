//! Telling a session what its helpers do, for the helpers it started with `codealong start
//! --helper --report` (origins.json, `Helper::report`): when a helper's turn ends, and when it
//! starts waiting on its user (a call to allow, a question, an error), or its provider's safety
//! filter ends its turn, its session is sent a message saying so, as Codealong's own and not yours
//! (send.rs `tell`), on a thread of its own, as PR nudges are (nudges.rs). The message says which helper it is and how to
//! read what it wrote (`codealong session wait`), and not what it wrote: a helper's words reach
//! its session as that command's output, never typed in as if you'd written them, and a session
//! that skips permission prompts takes a message from Codealong without holding it for you.
//!
//! Every board the engine publishes is looked at. A helper first seen is only noted, so a restart
//! doesn't tell a turn that ended before it; after that, a turn that ends or a wait on you that
//! begins is owed to its session while that session runs on this Mac, or is one Codealong runs
//! itself and hasn't been archived (`Session::hosted`: a server restart ends its adapter process,
//! and sending to it picks it up again in a new one, acp.rs `send`). A stopped unarchived parent
//! on this Mac is also resumed out of sight (`send::tell_waking`) when
//! `[sessions] resume_for_sessions_it_started` or `resume_for_any_session` is on, for news that
//! warrants waking it (`wakes_stopped`: a turn ending or blocked, a start that never showed up, or a
//! helper stopped at another account's usage limit), handing over to any copy Claude Code makes
//! (`actions::hand_over`, `went_on_as`); a helper waiting on its user (`OnUser`, `Unstarted`)
//! already shows in Needs you and doesn't wake a stopped parent. A session waiting on you to
//! answer a prompt isn't sent anything (what's typed would answer it) and is told once it isn't;
//! what's owed to one session goes in one message, gathered for up to `GATHER_MS` while another of
//! its reporting helpers is at work (serve.rs wakes it then, though no board comes); a wait on its
//! user that's over by the time it goes is no news, nor is an ended turn once the helper has
//! started another turn, nor any report on a helper its user has taken over (`Helper::yours`); a
//! send that fails is tried again a little later, a few times.
//!
//! A turn that ended with a message from the helper to its session (`codealong session send`,
//! kept in chatter.rs) isn't told of: that message was its report. Helpers aren't told that their
//! turn's end is, and most send their session what they found as they finish, so it heard of
//! each twice and spent a turn saying it knew (2026-11-25: 30 of 55 such ends, on one Mac). News
//! that changes nothing for a session (it had the reply already, say) is marked seen by it, as the
//! skill's *Messages from Codealong* says of any of Codealong's news, so its user isn't left that
//! turn to read.
//!
//! A helper started in a terminal whose session hasn't shown a few minutes on is told of too,
//! once (`origins::Pending::stuck`): its terminal UI likely sits on a screen of its own, and the
//! session that started it, which has no key to wait on, would otherwise wait on it unseen. What
//! that screen shows goes with it where its tab could be read (`Board.starting`, starting.rs).
//! So is one whose start knew its session's key (a background job's, say) and whose session
//! hasn't shown `UNSEEN_MS` on (`News::Unseen`): its start likely failed before it made one, and
//! its session would wait on it for nothing. So is one whose start's process ended without making
//! its session (`News::Closed`, origins.rs `Store::ended`): its tab was closed, or its harness quit
//! or was stopped, and its start is forgotten once that's told (`origins::told_closed`). One that has shown (live on the board or already in
//! the archive) is never told of — and is noted in origins.json (`Store::seen`) so a server
//! started since doesn't report it after it's archived or removed — nor is one that shows before
//! the news goes, and one told of is noted in origins.json (`Store::unseen`), so a server started
//! since doesn't tell it again.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::automate::{CopyTracker, RetryBackoff, WakeTimer, COPY_MS};
use crate::engine::{Handle, Trouble};
use crate::model::{Board, OriginHow, Session, Status};
use crate::origins::{Entry, Store};
#[cfg(test)]
use crate::origins::Pending;

/// How many times a send is tried before it's given up on, and how long after a failed one it's
/// tried again: the first wait, doubled each time.
const TRIES: u32 = 4;
const RETRY_MS: i64 = 30_000;
/// How long a stuck start's report waits for what its terminal shows (`Board.starting`) from when
/// this reporter first finds it stuck: a server that starts with it stuck already reads its
/// terminal only afterwards, a few reads' time (starting.rs `READ_EVERY_MS`). A terminal that
/// can't be read is told of without.
const SCREEN_WAIT_MS: i64 = 60_000;
/// How long news owed to a session waits while another of its reporting helpers is still at work,
/// from the first of it: a bot or session running several helpers
/// hears of the ones that end close together in one message, rather than a turn for each.
const GATHER_MS: i64 = 60_000;
/// How long a reporting helper whose start knew its session's key (`origins::Entry::known`) may
/// go without that session on the board before its session is told: a start in the background
/// that failed before it made one (a worktree its repo's hook couldn't make, a harness that
/// quit) leaves nothing else to say so. Long enough for a slow worktree hook's few minutes.
const UNSEEN_MS: i64 = 10 * 60_000;
/// How long after `UNSEEN_MS` such a start is still looked for: a restart finds older ones in
/// origins.json, whose sessions may be gone from the board for other reasons by now.
const UNSEEN_LOOK_MS: i64 = 60 * 60_000;
/// How long before a helper's turn ended it may have messaged its session for that message to be
/// its report (`reported`): long enough for a closing reply that says it again, short of a further
/// step's work, whose end its session is still told of.
const SAID_MS: i64 = 2 * 60_000;

/// When one session last messaged another (chatter.rs `last_sent`).
type LastSent = Arc<dyn Fn(&str, &str) -> Option<i64> + Send + Sync>;
/// Whether a stopped session can be reached out of sight (send.rs `reaches_stopped`).
type ReachesStopped = Arc<dyn Fn(&Session) -> bool + Send + Sync>;
/// Config loader for boundary checks (`config::current`), overridable in tests.
type LoadConfig = Arc<dyn Fn() -> Option<crate::config::Config> + Send + Sync>;

/// Where a helper stands, as a board shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stand {
    Working,
    /// Waiting on its user, since then.
    OnUser(i64),
    /// Its provider's safety filter ended its turn then (`Session::blocked`), which no answer of
    /// its user's gets it past.
    Blocked(i64),
    /// Not in a turn, its last prompt then.
    Still(i64),
}

fn stand(s: &Session) -> Stand {
    match s.status {
        Status::Working => Stand::Working,
        _ => match &s.blocked {
            Some(b) => Stand::Blocked(b.at),
            None if s.waits_on_its_user() => Stand::OnUser(s.status_since.unwrap_or(s.last_activity)),
            None => Stand::Still(s.last_prompt_at),
        },
    }
}

/// What a helper did, to tell its session.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// Its turn ended.
    Ended,
    /// It waits on its user: what for, as the board says, when it does.
    OnUser(Option<String>),
    /// Its account hit a usage limit (`Session::limit`), with which limit, when it resets, and
    /// whether Codealong will carry it on once the limit lifts (`SessionLimit::continues`).
    Limited { account: String, limit: String, resets_in: Option<String>, continues: bool },
    /// Its provider's safety filter ended its turn (`Session::blocked`): whose it was, where that's
    /// known, and whether what its session sends it still reaches it (`SessionsCfg::blocks`), which
    /// only its own machine knows of another's. It can't say so itself, its replies being what's blocked, and its user can't answer for it
    /// either: its session does the part itself, or gives it to another provider's.
    Blocked { by: Option<String>, reachable: Option<bool> },
    /// Started in a terminal some minutes ago, it hasn't made its session yet
    /// (`origins::Pending::stuck`): its terminal likely waits on its user, on what it shows
    /// (`screen`) where that was read.
    Unstarted { account: String, place: String, terminal: String, minutes: i64, screen: Option<String> },
    /// Started with its session's key known some minutes ago, that session hasn't shown up
    /// (`UNSEEN_MS`): its start likely failed.
    Unseen { account: String, minutes: i64 },
    /// Started in a terminal some minutes ago (`at`, its `Pending::at`), its process ended
    /// without making its session (origins.rs `Store::ended`).
    Closed { at: i64, account: String, place: String, terminal: String, minutes: i64 },
}

/// News of one helper.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub helper: String,
    pub title: String,
    pub news: News,
}

/// What a session is still to be told.
#[derive(Debug, Default)]
struct Owed {
    /// By helper: the latest news of each.
    notes: BTreeMap<String, Note>,
    /// What's gone to a send that hasn't said how it went.
    sending: Option<Vec<Note>>,
    /// Consecutive send failures and next retry time (ms).
    retry: RetryBackoff,
    /// When the first of `notes` came (ms), for gathering (`GATHER_MS`).
    since: i64,
}

impl Owed {
    /// Owes a helper's latest news, noting when the first came.
    fn owe(&mut self, note: Note, now: i64) {
        if self.notes.is_empty() {
            self.since = now;
        }
        self.notes.insert(note.helper.clone(), note);
    }
}

/// A message to send a session: what its helpers did.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub session: String,
    pub notes: Vec<Note>,
    /// Its session isn't running (and isn't hosted by Codealong), so it's resumed out of sight to
    /// be told (`send::tell_waking`).
    pub stopped: bool,
}

/// Whether `news` is worth resuming a stopped parent `parent` out of sight for:
/// - its turn ended (`Ended`): the parent is waiting to read the reply and carry on;
/// - its provider's safety filter ended it (`Blocked`): the part is the parent's to do or hand on;
/// - its start never showed up (`Unseen`) or ended before it made its session (`Closed`):
///   nothing else tells anyone, and the parent can retry or tell its user;
/// - its helper stopped at another account's usage limit (`Limited`): the parent can switch
///   accounts or tell its user, whereas one on the same account would hit that limit too.
/// A helper waiting on its user (`OnUser`, `Unstarted`) already shows in Needs you for them to
/// answer, and the parent can't answer for them.
fn wakes_stopped(news: &News, parent: &Session) -> bool {
    match news {
        News::Ended | News::Blocked { .. } | News::Unseen { .. } | News::Closed { .. } => true,
        News::Limited { account, .. } => parent.account != *account,
        News::OnUser(_) | News::Unstarted { .. } => false,
    }
}

/// Where each reporting helper stood on the last board, so each change is noticed once, and what
/// each session is still to be told.
#[derive(Default)]
pub struct Reporter {
    seen: HashMap<String, Stand>,
    /// By the session told.
    owed: HashMap<String, Owed>,
    /// Sessions resumed as a copy, each with its copy and when (`went_on_as`).
    copies: CopyTracker,
    /// The copies sessions went on as (`copies`, origins.json's handovers) that have shown on the
    /// board, with when each was made, for `COPY_MS`: off the board again (marked done or
    /// archived: the board keeps no archived sessions), one isn't waited for as one still to show
    /// is.
    shown: HashMap<String, i64>,
    /// The stuck starts told of, by the session that asked and when it did.
    told_stuck: HashSet<(String, i64)>,
    /// The ended starts owed or told of (`News::Closed`), the same way.
    told_closed: HashSet<(String, i64)>,
    /// When each stuck start was first found stuck here, by the session that asked and when it
    /// did, for the wait for its screen.
    stuck_seen: HashMap<(String, i64), i64>,
    /// The starts that knew their session's key that are settled, by that key: owed or told as
    /// unseen (`News::Unseen`) since the server started, or seen on the board / archive.
    settled_starts: HashSet<String>,
    /// Known reporting starts seen on the board or archive since the last `take_seen_starts()`,
    /// to persist in `origins.json` (`origins::noted_seen`) across server restarts.
    seen_starts: Vec<String>,
    /// Follow-up wake timer for gather and unseen-start deadlines (`wake`/`woke`).
    wake: WakeTimer,
    /// When a helper last messaged its session (`new()`), for a turn that ended with its report
    /// (`reported`); none in `default()`, which tells of every end.
    last_sent: Option<LastSent>,
    /// Whether `send::tell_waking` can reach a stopped session out of sight (`new()`), so
    /// unreachable stopped parents (e.g. Claude app) don't settle unseen starts or queue futile
    /// sends; none in `default()`, which assumes reachable unless overridden.
    reaches_stopped: Option<ReachesStopped>,
    /// Config loader for boundary checks; none uses `config::current()`.
    load_cfg: Option<LoadConfig>,
}

fn merge_owed(to: &mut Owed, from: Owed) {
    for (k, n) in from.notes {
        to.notes.entry(k).or_insert(n);
    }
    if from.since > 0 && (to.since == 0 || from.since < to.since) {
        to.since = from.since;
    }
    to.sending = to.sending.take().or(from.sending);
}

/// Whether helper `s`'s turn, just ended, ended with a message to `parent`: one sent since the
/// prompt it was answering, `SAID_MS` or less before its last activity.
fn reported(last_sent: Option<&LastSent>, s: &Session, parent: &str) -> bool {
    let Some(at) = last_sent.and_then(|f| f(&s.key, parent)) else { return false };
    reported_at(at, s.last_prompt_at, s.last_activity)
}

pub(crate) fn reported_at(at: i64, prompt: i64, activity: i64) -> bool {
    at >= prompt && activity - at <= SAID_MS
}

/// Whether helper `s` reported to its parent (by `parent_raw`, current `parent`, recorded starter
/// in `starts`, or any alias in its move lineage via `origins::MoveIndex`, covering both explicit
/// `chains` and legacy fork-move entries), where chatter records the requested key before
/// forwarding.
fn reported_to_parent(last_sent: Option<&LastSent>, starts: &Store, moves: &crate::origins::MoveIndex<'_>, s: &Session, parent_raw: &str, parent: &str) -> bool {
    let Some(f) = last_sent else { return false };
    let mut checked: HashSet<&str> = HashSet::new();
    let orig = starts.helper_of(&s.key).map(|(p, _)| p);
    let mut seeds: Vec<&str> = Vec::with_capacity(3);
    for to in [Some(parent), Some(parent_raw), orig].into_iter().flatten() {
        if checked.insert(to) {
            if reported(Some(f), s, to) {
                return true;
            }
            seeds.push(to);
        }
    }
    if moves.is_empty() {
        return false;
    }
    for seed in seeds {
        for alias in moves.aliases(seed) {
            if checked.insert(alias) && reported(Some(f), s, alias) {
                return true;
            }
        }
    }
    false
}

/// Whether `parent` may read text from a helper on `helper_account` (boundary.rs). Never passes
/// `None` to `boundary::may_read` (which means a human reader): an unresolved parent (such as a
/// resumed copy not yet on the board) is treated as an agent with unverified access.
fn parent_may_read_account(cfg: Option<&crate::config::Config>, board: &Board, parent: &str, helper_account: &str, now: i64) -> bool {
    let Some(cfg) = cfg else { return false };
    let reader = match board.session(parent) {
        Some((_, p)) => crate::boundary::Reader { account: p.account.clone(), qualifies: qualifies(Some(cfg), &p.account, now) },
        None => crate::boundary::Reader { account: String::new(), qualifies: false },
    };
    crate::boundary::may_read(cfg, Some(&reader), helper_account)
}

/// Whether `parent` (a session key, a bot's current session, or a bot stand-in key `bot:<id>`)
/// was explicitly allowed by the user to read `helper` across a boundary (`letout.rs`).
fn letout_for(board: &Board, parent: &str, helper: &str) -> bool {
    crate::letout::lets(parent, helper)
        || parent.strip_prefix(crate::bots::PREFIX).is_some_and(|id| crate::letout::lets_bot(id, helper))
        || crate::bots::active_bot_id(board, parent).is_some_and(|id| crate::letout::lets_bot(id, helper))
}

/// Strips `News::OnUser` excerpts that `parent` is not authorized to read under `cfg`'s boundary
/// groups (for example when a parent moves to an outside account while an excerpt is queued).
fn strip_unauthorized_excerpts(cfg: Option<&crate::config::Config>, board: &Board, parent: &str, notes: &mut [Note], now: i64) {
    strip_excerpts(board, notes, |helper, account| letout_for(board, parent, helper) || parent_may_read_account(cfg, board, parent, account, now));
}

/// Strips `News::OnUser` excerpts of helpers that `may_read`, given the helper's key and account,
/// says no to.
fn strip_excerpts(board: &Board, notes: &mut [Note], may_read: impl Fn(&str, &str) -> bool) {
    for n in notes {
        if let News::OnUser(excerpt @ Some(_)) = &mut n.news {
            let account = board
                .session(&n.helper)
                .map(|(_, s)| s.account.as_str())
                .or_else(|| crate::boundary::account_of_key(&n.helper));
            if account.is_none_or(|a| !may_read(&n.helper, a)) {
                *excerpt = None;
            }
        }
    }
}

/// Whether a bot may have what a session on `helper_account` says, as an orchestrator may
/// (orchestrate.rs `found`): it goes to the session the bot keeps going, whose account a move can
/// have changed, or to one it starts on its account, wherever among a group's members that lands
/// (`boundary::start_may_read`: `auto` may land outside). `qualifies` says whether an account's
/// sign-in qualifies for a boundary.
pub(crate) fn bot_may_read(cfg: Option<&crate::config::Config>, board: &Board, bot: &crate::bots::Item, helper_account: &str, qualifies: impl Fn(&str) -> bool) -> bool {
    let Some(cfg) = cfg else { return false };
    let reads_now = bot.session.as_deref().is_none_or(|cur| {
        let account = board.session(cur).map_or("", |(_, s)| s.account.as_str());
        crate::boundary::may_read(cfg, Some(&crate::boundary::Reader { account: account.to_string(), qualifies: qualifies(account) }), helper_account)
    });
    reads_now && crate::boundary::start_may_read(cfg, &bot.bot.account, helper_account, &qualifies)
}

/// Whether an account's sign-in qualifies it for a boundary group, as `config check` reads it.
pub(crate) fn qualifies(cfg: Option<&crate::config::Config>, account: &str, now: i64) -> bool {
    cfg.and_then(|c| c.accounts.iter().find(|a| a.name == account)).is_some_and(|a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies())
}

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

impl Reporter {
    /// A reporter that knows which helpers messaged their sessions, from the server's record of
    /// what sessions send each other (chatter.rs), and which stopped sessions can be resumed out
    /// of sight (send.rs `reaches_stopped`), for the server.
    pub fn new() -> Reporter {
        Reporter {
            last_sent: Some(Arc::new(crate::chatter::last_sent)),
            reaches_stopped: Some(Arc::new(|s: &Session| {
                crate::config::current().is_ok_and(|cfg| crate::send::reaches_stopped(&cfg, s))
            })),
            ..Reporter::default()
        }
    }

    /// The messages due now, at `now` (ms). A reporting helper's turn ends when the last board
    /// had it working or waiting on its user and this one has it still, or when it's still on
    /// both with a newer prompt it has answered since (a turn quicker than a board apart); a
    /// wait on its user begins when this board has it waiting and the last didn't, or not since
    /// then. A reporting helper started in a terminal that's stuck before it made its session
    /// (`pending`, `Pending::stuck`) is told of once, with what its terminal shows once that's
    /// read, or once `SCREEN_WAIT_MS` has gone without it. One started with its session's key
    /// known whose session still isn't on the board `UNSEEN_MS` on is told of once too. Each is
    /// owed to the helper's session while that runs on this Mac, or is hosted by Codealong and
    /// unarchived (`Session::hosted`); when `[sessions] resume_for_sessions_it_started` or
    /// `resume_for_any_session` is on, a stopped unarchived parent on this Mac is also owed news
    /// worth resuming it for (`wakes_stopped`). `starts` is origins.json.
    #[cfg(test)]
    pub fn due(&mut self, starts: &Store, board: &Board, now: i64) -> Vec<Job> {
        self.due_with(starts, board, &crate::archived::ArchivedIndex::default(), now)
    }

    /// Like `due`, also checking `archived` for sessions extracted off `board` into `ArchivedIndex`
    /// so a completed, archived helper is recognized as having shown up even after a server restart.
    pub fn due_with(&mut self, starts: &Store, board: &Board, archived: &crate::archived::ArchivedIndex, now: i64) -> Vec<Job> {
        let pending = &starts.pending[..];
        self.wake.observe(board.rev);
        self.copies.prune(now);
        self.shown.retain(|_, at| now - *at < COPY_MS);
        let heads = starts.chains.iter().filter(|c| c.legs.len() >= 2).filter_map(|c| c.legs.last()).map(|h| (h.key.as_str(), h.at));
        for (copy, at) in self.copies.iter().map(|(_, c)| c).chain(heads).filter(|(copy, at)| now - at < COPY_MS && board.session(copy).is_some()) {
            self.shown.insert(copy.to_string(), at);
        }
        // Combine this reporter's own copies with recent external handovers in `starts.chains`
        // whose active head hasn't appeared on the board yet (e.g. the intermediate `"handover"`
        // board published right after `actions::hand_over` archives `from`). Newer timestamps win
        // so an entry already recorded in `self.copies` isn't overwritten by an older chain.
        let mut pending_copies: HashMap<&str, (&str, i64)> = self.copies.iter().collect();
        for chain in &starts.chains {
            let Some(head) = chain.legs.last() else { continue };
            if chain.legs.len() < 2 || now - head.at >= COPY_MS || board.session(&head.key).is_some() {
                continue;
            }
            for leg in &chain.legs[..chain.legs.len() - 1] {
                if leg.key == head.key {
                    continue;
                }
                if pending_copies.get(leg.key.as_str()).is_none_or(|(_, at)| head.at > *at) {
                    pending_copies.insert(leg.key.as_str(), (head.key.as_str(), head.at));
                }
            }
        }
        let goes_to = |k: &str| -> String {
            let mut at = k;
            for _ in 0..8 {
                match pending_copies.get(at) {
                    Some((next, _)) if *next != at => at = next,
                    _ => break,
                }
            }
            at.to_string()
        };
        let moves = starts.move_index();
        let on_board = |k: &str| board.session(k).is_some();
        let bot_now = |k: &str| {
            crate::bots::id_of_stand_in(k)
                .and_then(|id| board.bots.iter().find(|b| b.bot.id == id))
                .and_then(|b| b.session.as_deref())
                .filter(|cur| on_board(cur))
        };
        let moved_of = |from: &str| moves.follow(from, on_board);
        let parent_of = |from: &str| goes_to(&moved_of(bot_now(from).unwrap_or(from)));
        // Transfer owed notes that aren't mid-send when their session moved externally (e.g. a PR
        // nudge or direct message resumed it as a copy while notes were gathered).
        let moved_owed: Vec<(String, String)> = self
            .owed
            .iter()
            .filter(|(_, o)| o.sending.is_none())
            .filter_map(|(k, _)| {
                let to = parent_of(k);
                (to != *k).then(|| (k.clone(), to))
            })
            .collect();
        for (from, to) in moved_owed {
            if let Some(o) = self.owed.remove(&from) {
                merge_owed(self.owed.entry(to).or_default(), o);
            }
        }
        // A session Codealong runs stays open here when a server restart ends its adapter process:
        // sending to it picks it up again in a new one (acp.rs `send`, reconnect.rs `open_where_it_stopped`).
        let may_resume = board.sessions.resume_for_sessions_it_started || board.sessions.resume_for_any_session;
        let reaches_stopped = self.reaches_stopped.as_ref();
        let resumes = |s: &Session| may_resume && !board.sessions.blocks(s) && reaches_stopped.is_none_or(|f| f(s));
        // Where news for a session goes (`route`). A copy a bot's session was handed over to that
        // hasn't shown yet is waited for, as any session's copy is: its runs name it at once, and
        // sent to the bot meanwhile, the bot would start a second session. One that has shown
        // and gone again isn't coming (`shown`).
        let shown = &self.shown;
        let route_of = |k: &str| route(board, archived, k, !shown.contains_key(k) && pending_copies.values().any(|(copy, _)| *copy == k), &resumes);
        let can_owe = |k: &str, news: &News| match route_of(k) {
            Route::Runs | Route::Copy | Route::Bot(_) => true,
            Route::Resumes(s) => wakes_stopped(news, s),
            Route::Nowhere => false,
        };
        let screen_of = |from: &str, at: i64| board.starting.get(from).and_then(|starts| starts.iter().find(|s| s.at == at)).and_then(|s| s.screen.clone());
        self.told_stuck.retain(|(from, at)| pending.iter().any(|p| parent_of(&p.from) == *from && p.at == *at));
        self.stuck_seen.retain(|(from, at), _| pending.iter().any(|p| parent_of(&p.from) == *from && p.at == *at));
        // One not told yet whose start found its session (or stopped waiting) has nothing to say:
        // its session was waiting on you, say, while the helper started and ran. One still stuck
        // says what its terminal shows now.
        for (from, o) in self.owed.iter_mut() {
            o.notes.retain(|_, n| !matches!(n.news, News::Unstarted { .. }) || pending.iter().any(|p| parent_of(&p.from) == *from && n.helper == format!("start@{}", p.at) && p.stuck(now) && !starts.ended.contains(&p.at)));
            for n in o.notes.values_mut() {
                let Some(p) = pending.iter().find(|p| parent_of(&p.from) == *from && n.helper == format!("start@{}", p.at)) else { continue };
                if let (News::Unstarted { screen, .. }, Some(read)) = (&mut n.news, screen_of(&moved_of(&p.from), p.at)) {
                    *screen = Some(read);
                }
            }
        }
        for p in pending.iter().filter(|p| p.report && p.stuck(now) && !starts.ended.contains(&p.at)) {
            let board_from = moved_of(&p.from);
            let from = goes_to(&board_from);
            if !matches!(route_of(&from), Route::Runs | Route::Copy | Route::Bot(_)) {
                continue;
            }
            let screen = screen_of(&board_from, p.at);
            // Without its screen yet, it waits a little for one from when it was first found stuck.
            let seen = *self.stuck_seen.entry((from.clone(), p.at)).or_insert(now);
            if (screen.is_none() && now - seen < SCREEN_WAIT_MS) || !self.told_stuck.insert((from.clone(), p.at)) {
                continue;
            }
            let place = crate::origins::place_of(board, &p.lane);
            let news = News::Unstarted { account: p.account.clone(), place, terminal: board.apps.terminal.clone(), minutes: p.minutes(now), screen };
            self.owed.entry(from).or_default().owe(Note { helper: format!("start@{}", p.at), title: String::new(), news }, now);
        }
        owe_closed(&mut self.told_closed, &mut self.owed, starts, board, now, |from| goes_to(&moved_of(from)), &can_owe);
        let has_shown = |k: &str| board.session(k).is_some() || archived.contains(k);
        let unseen_due = check_unseen_starts(
            &mut self.settled_starts,
            &mut self.seen_starts,
            &mut self.owed,
            starts,
            board,
            archived,
            now,
            &parent_of,
            |from| !matches!(route_of(from), Route::Nowhere),
        );
        let mut seen_now = HashMap::new();
        // What a helper in a boundary group says isn't told to a parent outside it (boundary.rs):
        // only that it waits on its user.
        let cfg = self.load_cfg.as_ref().map_or_else(|| crate::config::current().ok(), |f| f().map(Arc::new));
        // Whether a parent may have a helper's words (boundary.rs). What goes to a bot is judged as
        // it goes, by the bot's accounts (`plan_delivery`, `bot_may_read`): its session done with,
        // there's no reader here to go by.
        let reads = |parent: &str, account: &str| matches!(route_of(parent), Route::Bot(_)) || parent_may_read_account(cfg.as_deref(), board, parent, account, now);
        let bots_own = |parent: &str| board.session(parent).is_some_and(|(_, s)| s.bot.is_some()) || matches!(route_of(parent), Route::Bot(_));
        for lane in board.lanes.iter().filter(|l| l.device.is_none()) {
            for s in lane.sessions.iter().filter(|s| s.visitor.is_none() && !s.archived) {
                let Some(helper) = s.helper.as_ref().filter(|h| h.report) else { continue };
                let Some(parent_raw) = helper.parent.as_deref() else { continue };
                let parent = parent_of(parent_raw);
                let at = stand(s);
                seen_now.insert(s.key.clone(), at);
                // While the user is talking to a helper themselves (`Helper::yours`), keep
                // tracking its stand so its own turns aren't reported later if an agent takes
                // it back, without reporting turns or waits to its parent meanwhile.
                if helper.yours {
                    continue;
                }
                let Some(was) = self.seen.get(&s.key).copied() else { continue };
                let news = match (was, at) {
                    (was, Stand::Blocked(_)) => news_of_block(board, s).filter(|_| was != at),
                    (Stand::Working | Stand::OnUser(_) | Stand::Blocked(_), Stand::Still(_)) => Some(News::Ended),
                    (Stand::Still(before), Stand::Still(prompt)) if prompt > before && s.last_activity > prompt => Some(News::Ended),
                    (was, Stand::OnUser(_)) if was != at => match &s.limit {
                        Some(lim) => Some(News::Limited {
                            account: s.account.clone(),
                            limit: crate::exhausted::limit_noun(lim.meter.as_deref()),
                            resets_in: lim.resets_at.filter(|&r| r > now).map(|r| crate::exhausted::in_words(r - now)),
                            continues: lim.continues,
                        }),
                        // A bot isn't told its helper waits on you: you see the helper in Needs
                        // you, and its bot's telling you so again is noise (bots/voice.rs).
                        None if bots_own(&parent) => None,
                        None => Some(News::OnUser(s.excerpt.as_deref().filter(|_| reads(&parent, &s.account)).map(|e| crate::board::excerpt_at(e, now)))),
                    },
                    _ => None,
                };
                // Its message to its session as it finished was its report: its end is no news.
                // Check only on `News::Ended` so unchanged helpers don't lock/scan chatter, and
                // check all aliases in the handover lineage (explicit chains and legacy fork moves).
                let news = news.filter(|n| *n != News::Ended || !reported_to_parent(self.last_sent.as_ref(), starts, &moves, s, parent_raw, &parent));
                if let Some(news) = news {
                    if can_owe(&parent, &news) {
                        self.owed.entry(parent).or_default().owe(Note { helper: s.key.clone(), title: s.title.clone(), news }, now);
                    } else if let Some(o) = self.owed.get_mut(&parent) {
                        // A newer event supersedes any older queued note for this helper even
                        // when the newer event does not warrant waking a stopped parent.
                        o.notes.remove(&s.key);
                    }
                }
            }
        }
        self.seen = seen_now;
        // A session that stopped is told only what's worth resuming it for (when allowed), or
        // nothing once both resume settings are off; a copy one went on as is waited for until the
        // board lists it. Clear `settled_starts` for any undelivered `News::Unseen` note pruned
        // here so reopening the session later within the reporting window still delivers it.
        let settled = &mut self.settled_starts;
        self.owed.retain(|k, o| {
            if o.sending.is_some() {
                return true;
            }
            match route_of(k) {
                Route::Runs | Route::Copy | Route::Bot(_) => true,
                Route::Resumes(s) => {
                    o.notes.retain(|_, n| {
                        let keep = wakes_stopped(&n.news, s);
                        if !keep && matches!(n.news, News::Unseen { .. }) {
                            settled.remove(&n.helper);
                        }
                        keep
                    });
                    !o.notes.is_empty()
                }
                Route::Nowhere => {
                    for n in o.notes.values().filter(|n| matches!(n.news, News::Unseen { .. })) {
                        settled.remove(&n.helper);
                    }
                    false
                }
            }
        });
        let waits = |k: &str, to: &Route| {
            board.automation_blocked(k)
                || (!matches!(to, Route::Bot(b) if b.session.as_deref() != Some(k)) && board.session(k).is_some_and(|(_, s)| crate::send::waits_on_you(s)))
        };
        let at_work = |k: &str| {
            board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).any(|s| {
                !s.archived
                    && s.status == Status::Working
                    && s.helper.as_ref().is_some_and(|h| h.report && !h.yours && h.parent.as_deref().is_some_and(|p| parent_of(p) == k))
            })
        };
        let seen = &self.seen;
        let seen_starts = &mut self.seen_starts;
        let mut gathering = None;
        let mut copy_due = None;
        let mut out = Vec::new();
        for (k, o) in self.owed.iter_mut() {
            // A helper the user took over (`Helper::yours`) is theirs to talk to, not reporting
            // to its parent; drop any queued turn/wait news for it.
            o.notes.retain(|_, n| {
                !matches!(n.news, News::Ended | News::OnUser(_) | News::Limited { .. } | News::Blocked { .. })
                    || board.session(&n.helper).is_some_and(|(_, s)| !s.archived && s.helps_an_agent())
            });
            // It may have moved on while its news was held (gathered, or its session waiting on you).
            o.notes.retain(|_, n| still_stands(&n.news, seen.get(&n.helper)));
            // A session that hadn't shown is no news once it has (live or archived).
            o.notes.retain(|_, n| {
                let shown = matches!(n.news, News::Unseen { .. }) && has_shown(&n.helper);
                if shown && !starts.seen.contains(&n.helper) {
                    seen_starts.push(n.helper.clone());
                }
                !shown
            });
            let to = route_of(k);
            // Held for a copy until it shows, or until it's waited for no longer: looked at again
            // then, though no board comes by.
            if matches!(to, Route::Copy) {
                let until = pending_copies.values().filter(|(copy, _)| *copy == k).map(|(_, at)| at + COPY_MS).max();
                copy_due = until.into_iter().chain(copy_due).min();
            }
            // Hold news for a pending copy or archived bot. The checks above retire stale notes.
            if o.sending.is_some() || o.notes.is_empty() || o.retry.is_waiting(now) || waits(k, &to) || !to.ready() {
                continue;
            }
            if now - o.since < GATHER_MS && at_work(k) {
                gathering = Some(gathering.map_or(o.since + GATHER_MS, |g: i64| g.min(o.since + GATHER_MS)));
                continue;
            }
            let mut notes: Vec<Note> = std::mem::take(&mut o.notes).into_values().collect();
            // Recheck excerpt boundary access for the destination parent (e.g. if the parent
            // moved to an outside account while `OnUser` was queued).
            // Or one you let it read (letout.rs).
            strip_excerpts(board, &mut notes, |helper, account| letout_for(board, k, helper) || reads(k, account));
            o.sending = Some(notes.clone());
            out.push(Job { session: k.clone(), notes, stopped: !matches!(to, Route::Runs) });
        }
        self.wake.schedule([gathering, unseen_due, copy_due].into_iter().flatten().min());
        out.sort_by(|a, b| a.session.cmp(&b.session));
        out
    }

    /// When to look again for news gathered on the last board (`due`), or for a helper's session
    /// that hasn't shown, though no board comes by then: a helper's silent command can keep the
    /// board as it is for long after. Once for each time: none while one asked for comes no
    /// later.
    pub fn wake(&mut self) -> Option<i64> {
        self.wake.take_wake()
    }

    /// Known reporting helper starts seen on the board or archive since the last call, for the
    /// server to persist into `origins.json` (`origins::noted_seen`).
    pub fn take_seen_starts(&mut self) -> Vec<String> {
        std::mem::take(&mut self.seen_starts)
    }

    /// The wake asked for at `at` came, with the board as it is then: what's due on it, unless a
    /// later board was looked at meanwhile, which had it due then, and when to wake next.
    #[cfg(test)]
    pub fn woke(&mut self, at: i64, starts: &Store, board: &Board, now: i64) -> (Vec<Job>, Option<i64>) {
        self.woke_with(at, starts, board, &crate::archived::ArchivedIndex::default(), now)
    }

    /// Like `woke`, also checking `archived` for extracted archived sessions.
    pub fn woke_with(&mut self, at: i64, starts: &Store, board: &Board, archived: &crate::archived::ArchivedIndex, now: i64) -> (Vec<Job>, Option<i64>) {
        let due = if self.wake.on_woke(at, board.rev) { self.due_with(starts, board, archived, now) } else { Vec::new() };
        (due, self.wake())
    }

    /// How a job went, at `now` (ms). What was told is owed no longer; what wasn't is owed again,
    /// less what's newer about the same helper, and tried again later. Whether it will be.
    pub fn told(&mut self, job: &Job, ok: bool, now: i64) -> bool {
        let key = self.copies.get(&job.session).filter(|_| !self.owed.contains_key(&job.session)).unwrap_or(job.session.as_str()).to_string();
        let Some(o) = self.owed.get_mut(&key) else { return false };
        let sent = o.sending.take().unwrap_or_default();
        let again = !ok && o.retry.fail(now, RETRY_MS, None, TRIES);
        if again {
            for n in sent {
                o.notes.entry(n.helper.clone()).or_insert(n);
            }
        } else {
            // Told, or given up on: what's come in since starts afresh.
            o.retry.reset();
            if o.notes.is_empty() {
                self.owed.remove(&key);
            }
        }
        again
    }

    /// The session `from` went on as `copy` as it was resumed (Claude Code copies a session a
    /// background job had into a new job): what it's owed, and what comes for its helpers while
    /// the board catches up, is the copy's, which is waited for until the board has it.
    pub fn went_on_as(&mut self, from: &str, copy: &str, now: i64) {
        if from == copy {
            return;
        }
        self.copies.record(from, copy, now);
        if let Some(o) = self.owed.remove(from) {
            merge_owed(self.owed.entry(copy.to_string()).or_default(), o);
        }
    }

    /// A job was skipped at delivery (parent unreachable or resume settings turned off meanwhile):
    /// leave any `News::Unseen` start eligible again if the parent later becomes reachable.
    fn skipped(&mut self, job: &Job) {
        for n in job.notes.iter().filter(|n| matches!(n.news, News::Unseen { .. })) {
            self.settled_starts.remove(&n.helper);
        }
    }

    /// A job's parent moved externally to `copy`, which isn't on the board yet: re-queue the
    /// job's notes onto `copy` without counting a failure or raising a notice.
    fn defer(&mut self, job: &Job, copy: &str, now: i64) {
        let key = self.copies.get(&job.session).filter(|_| !self.owed.contains_key(&job.session)).unwrap_or(job.session.as_str()).to_string();
        if let Some(o) = self.owed.get_mut(&key) {
            let sent = o.sending.take().unwrap_or_default();
            for n in sent {
                o.notes.entry(n.helper.clone()).or_insert(n);
            }
            o.retry.reset();
        }
        self.went_on_as(&key, copy, now);
    }
}

/// Checks reporting helpers started with a known session key (`OriginHow::Started`, `known`):
/// settles ones that have shown up (live on `board` or extracted into `archived`) so they are
/// recorded in `origins.json` (`seen_starts`), and queues `News::Unseen` once `UNSEEN_MS` has
/// elapsed without them appearing. Returns the earliest upcoming `UNSEEN_MS` deadline to wake for.
#[allow(clippy::too_many_arguments)]
fn check_unseen_starts(
    settled_starts: &mut HashSet<String>,
    seen_starts: &mut Vec<String>,
    owed: &mut HashMap<String, Owed>,
    starts: &Store,
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    now: i64,
    parent_of: impl Fn(&str) -> String,
    has_route: impl Fn(&str) -> bool,
) -> Option<i64> {
    let looked_for = |e: &Entry| e.helper && e.report && e.known && e.how == OriginHow::Started && now - e.at <= UNSEEN_MS + UNSEEN_LOOK_MS;
    settled_starts.retain(|k| starts.sessions.get(k).is_some_and(|e| looked_for(e)));
    if board.loading {
        return None;
    }
    let open: Vec<(&String, &Entry)> = starts
        .sessions
        .iter()
        .filter(|(k, e)| looked_for(e) && !settled_starts.contains(*k) && !starts.unseen.contains(*k) && !starts.seen.contains(*k))
        .collect();
    let mut unseen_due = None;
    for (key, e) in open {
        // Shown once (live or archived), it's not unseen, wherever it went since.
        if board.session(key).is_some() || archived.contains(key) {
            settled_starts.insert(key.clone());
            seen_starts.push(key.clone());
            continue;
        }
        if now - e.at < UNSEEN_MS {
            unseen_due = Some(unseen_due.map_or(e.at + UNSEEN_MS, |d: i64| d.min(e.at + UNSEEN_MS)));
            continue;
        }
        let from = parent_of(&e.from);
        if !has_route(&from) {
            continue;
        }
        settled_starts.insert(key.clone());
        let account = key.split(':').nth(1).unwrap_or_default().to_string();
        let news = News::Unseen { account, minutes: (now - e.at) / 60_000 };
        owed.entry(from).or_default().owe(Note { helper: key.clone(), title: String::new(), news }, now);
    }
    unseen_due
}

/// Owes the session that asked for each reporting helper whose start ended without making its
/// session (origins.rs `Store::ended`) news of it (`News::Closed`), once (`told`): nothing else
/// will tell that session, which waits on its report. `parent_of` is where its news goes now, and
/// `can_owe` whether it can go there.
fn owe_closed(told: &mut HashSet<(String, i64)>, owed: &mut HashMap<String, Owed>, starts: &Store, board: &Board, now: i64, parent_of: impl Fn(&str) -> String, can_owe: impl Fn(&str, &News) -> bool) {
    told.retain(|(_, at)| starts.ended.contains(at));
    for p in starts.pending.iter().filter(|p| p.report && starts.ended.contains(&p.at)) {
        let from = parent_of(&p.from);
        let news = News::Closed { at: p.at, account: p.account.clone(), place: crate::origins::place_of(board, &p.lane), terminal: board.apps.terminal.clone(), minutes: p.minutes(now) };
        if can_owe(&from, &news) && told.insert((from.clone(), p.at)) {
            owed.entry(from).or_default().owe(Note { helper: format!("start@{}", p.at), title: String::new(), news }, now);
        }
    }
}

/// One helper's news, as the message has it: what it's called, then what happened. What a session
/// does with it (`session wait <key>` for its reply, `session done <key>` once it has what it
/// needs, telling its user of what a helper waits on them for, not retrying at a usage limit) is
/// said once, in the skill's *Messages from Codealong*, rather than in each message with the key
/// spelled out in each command.
fn line(n: &Note) -> String {
    let (title, key) = (n.title.trim(), &n.helper);
    match &n.news {
        News::Ended => format!("“{title}” ({key}) ended its turn."),
        News::OnUser(what) => match what.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
            Some(what) => format!("“{title}” ({key}) waits on your user: {what}"),
            None => format!("“{title}” ({key}) waits on your user."),
        },
        News::Limited { account, limit, resets_in, continues } => {
            let when = match resets_in {
                Some(when) => format!(" (resets in {when})"),
                None => String::new(),
            };
            let carry = if *continues { " Codealong will carry it on when the limit lifts." } else { "" };
            format!("“{title}” ({key}) stopped at {account}'s {limit}{when}.{carry}")
        }
        News::Blocked { by, reachable } => {
            let whose = by.as_deref().map_or("its provider's".to_string(), |by| format!("{by}'s"));
            let then = match reachable {
                Some(true) => "Sent more of the same, it would likely be blocked again",
                Some(false) => "Messages to it are blocked now",
                None => "Messages to it may be blocked now",
            };
            format!("“{title}” ({key}) was stopped by {whose} safety filter, which ended its turn. What it did before that stands. {then}, so do that part yourself or give it to a helper on another provider.")
        }
        News::Unstarted { account, place, terminal, minutes, screen: None } => format!(
            "you started on {account} in {terminal} {minutes} minutes ago, in {place}, hasn't made its session yet: its terminal may wait on your user on a screen of its own (an update offer, say). Your session shows them it waits on it, and its line under your session's title shows its tab or stops it: tell them."
        ),
        // Set in, so it stays within a list's item when there's other news.
        News::Unstarted { account, place, terminal, minutes, screen: Some(screen) } => format!(
            "you started on {account} in {terminal} {minutes} minutes ago, in {place}, hasn't made its session yet: its terminal waits on your user to answer what it shows:\n\n{}\n\nYour session shows them it waits on it, and its line under your session's title answers it, shows its tab or stops it: tell them what it asks.",
            screen.lines().map(|l| if l.is_empty() { String::new() } else { format!("    {l}") }).collect::<Vec<_>>().join("\n")
        ),
        News::Closed { account, place, terminal, minutes, .. } => format!(
            "you started on {account} in {terminal} {minutes} minutes ago, in {place}, ended before it made its session: its tab was closed, or it quit or was stopped. Start that part again if it's still needed, or tell your user."
        ),
        News::Unseen { account, minutes } => format!(
            "{key}, which you started on {account} {minutes} minutes ago, hasn't shown up in Codealong: its start likely failed (a worktree that couldn't be made, say), or its terminal waits on a screen of its own. Start the part again, or tell your user if it fails again."
        ),
    }
}

/// The message for a session's helpers' news.
pub fn words(notes: &[Note]) -> String {
    let named = |n: &Note| match n.news {
        News::Unstarted { .. } | News::Unseen { .. } | News::Closed { .. } => format!("The helper {}", line(n)),
        _ => line(n),
    };
    match notes {
        [one] => format!("Your helper {}", line(one)),
        // A note's further lines (what a helper waits on) go under it, so they don't read as
        // another helper's news (`glance`).
        _ => format!("About your helpers:\n{}", notes.iter().map(|n| crate::glance::item(&named(n))).collect::<Vec<_>>().join("\n")),
    }
}

/// What a message of helpers' news (`words`) comes to on its card in the conversation (glance.rs):
/// the helper, as a link to its session, and what happened, without the commands that go with it.
/// Several helpers' news is each in a few words.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    use crate::glance::{About, Glance, Named, Part};
    // One helper's news (`line`), after "Your helper " or "The helper ": what happened, and the
    // helper where the news names its session, as “title” (key), a title holding quotes and
    // parentheses of its own.
    let one = |s: &str| -> Option<Part> {
        // The last place one is said that has “title” (key) before it: a key has no spaces or
        // parentheses, and a title, which comes before, may say any of them.
        let mut ats: Vec<usize> = [") ended its turn", ") waits on your user", ") stopped at ", ") was stopped by "].iter().flat_map(|m| s.match_indices(m).map(|(at, _)| at)).collect();
        ats.sort_unstable();
        // The key is a `harness:account:id` key right before what happened. A message before
        // 2026-12-05 named it again in the command after the news (`codealong session wait
        // <key>`), which a key it reads has to be the one of. Only its own wording is held to
        // that: what a helper waits on now may name another session's (review of #599).
        let named = |at: usize| {
            let rest = &s[at..];
            let before = rest.starts_with(") ended its turn: `codealong session wait ") || rest.contains(". They answer it in Codealong");
            s[..at]
                .strip_prefix('“')?
                .rsplit_once("” (")
                .filter(|(_, key)| {
                    let well_formed = !key.is_empty() && !key.contains(char::is_whitespace) && key.contains(':');
                    well_formed && (!before || rest.contains(&format!("codealong session wait {key}")))
                })
                .map(|n| (at, n))
        };
        if let Some((at, (title, key))) = ats.into_iter().rev().find_map(named) {
            let rest = &s[at + 2..];
            let line = if let Some(waits) = rest.strip_prefix("waits on your user") {
                // What it waits on runs to the end, or to what a message before 2026-12-05 said next.
                let what = waits.split(". They answer it in Codealong").next().unwrap_or("").trim_start_matches(':').trim();
                match if what == "." { "" } else { what } {
                    "" => "needs you".to_string(),
                    said => format!("needs you: {said}"),
                }
            } else if let Some(filter) = rest.strip_prefix("was stopped by ") {
                format!("stopped by {}", filter.split(',').next().unwrap_or(filter))
            } else if let Some(limit) = rest.strip_prefix("stopped at ") {
                let limit = limit.split('.').next().unwrap_or(limit).trim();
                match limit.strip_suffix(')').and_then(|r| r.rsplit_once(" (resets in ")) {
                    Some((what, when)) => format!("hit {what} · resets {when}"),
                    None => format!("hit {limit}"),
                }
            } else {
                "finished".to_string()
            };
            return Some(Part { session: Some(Named { key: key.to_string(), title: title.to_string() }), line: crate::glance::cut(&line), ..Part::default() });
        }
        let line = if s.starts_with("you started on ") {
            "Helper hasn't started".to_string()
        } else {
            let (key, _) = s.split_once(", which you started on ").filter(|(_, rest)| rest.contains("hasn't shown up"))?;
            format!("{key} didn't appear")
        };
        Some(Part { line, ..Part::default() })
    };
    let parts: Vec<Part> = match text.strip_prefix("Your helper ") {
        Some(s) => vec![one(s)?],
        // Each note starts a line with "- ", its further lines indented under it.
        None => format!("\n{}", text.strip_prefix("About your helpers:\n")?).split("\n- ").skip(1).filter_map(|l| one(l.strip_prefix("The helper ").unwrap_or(l))).collect(),
    };
    (!parts.is_empty()).then_some(Glance { about: About::Helper, parts, ..Glance::default() })
}

/// How delivering one job went.
#[derive(Debug, PartialEq)]
enum Delivered {
    /// Sent to the session, or resumed it (with `(from, copy)` when resuming made a copy).
    Sent(Option<(String, String)>),
    /// The parent moved externally to a copy not yet on the board: re-queue onto that copy without
    /// counting a failure or raising a notice.
    Deferred(String),
    /// Nothing to send: the session is now blocked, archived, can't be resumed out of sight,
    /// or the resume settings were turned off meanwhile.
    Skipped,
}

/// Where what a session's helpers say goes, as the board has that session: one rule for what
/// `Reporter::due` owes and holds and for what `plan_delivery` sends, so the two can't disagree.
#[derive(Debug)]
enum Route<'a> {
    /// It runs on this Mac, or Codealong hosts it: sent to it.
    Runs,
    /// It's stopped on this Mac and may be resumed out of sight for news worth it
    /// (`wakes_stopped`).
    Resumes(&'a Session),
    /// A copy a session went on as that hasn't shown on the board yet: held for it.
    Copy,
    /// A bot's session it's done with (marked done, or gone, with none taken over yet), or the one
    /// it keeps once that has grown past the context cap (`bots::outgrown`): to the bot, which
    /// starts a session for it (`DeliveryPlan::Bot`) when its turn is over. Its words are judged
    /// then, by the bot's accounts (`bot_may_read`).
    Bot(&'a crate::bots::Item),
    /// Nobody here to tell: archived and no bot's, on another Mac, or stopped where it can't be
    /// resumed.
    Nowhere,
}

impl Route<'_> {
    fn ready(&self) -> bool {
        match self {
            Self::Copy | Self::Nowhere => false,
            Self::Bot(bot) => bot.bot.archived_at.is_none(),
            Self::Runs | Self::Resumes(_) => true,
        }
    }
}

/// Where news for `key` goes: `copy` says it's a copy a session went on as (`Reporter::due`'s
/// pending copies), `resumes` whether a stopped session here may be resumed for news.
fn route<'a>(board: &'a Board, archived: &crate::archived::ArchivedIndex, key: &str, copy: bool, resumes: impl Fn(&Session) -> bool) -> Route<'a> {
    if let Some(bot) = crate::bots::had_in(board, archived, key).filter(|b| b.bot.archived_at.is_some()) {
        return Route::Bot(bot);
    }
    match board.session(key) {
        Some((lane, s)) if !s.archived => {
            if lane.device.is_some() {
                Route::Nowhere
            } else if let Some(bot) = crate::bots::outgrown(board, key).or_else(|| crate::bots::gone_on_from_in(board, archived, key)) {
                Route::Bot(bot)
            } else if s.live || s.hosted {
                Route::Runs
            } else if resumes(s) {
                Route::Resumes(s)
            } else {
                Route::Nowhere
            }
        }
        None if copy => Route::Copy,
        _ => crate::bots::had_in(board, archived, key).map_or(Route::Nowhere, Route::Bot),
    }
}

/// Whether a helper that stands `at` still is where `news` had it. A wait on its user they've
/// answered is no news: it would have its session tell them of a question that's done with. Nor is
/// an ended turn, or one a safety filter ended, once the helper has started another (or left the
/// board): `session wait` would then be pointed at a turn that's still running.
fn still_stands(news: &News, at: Option<&Stand>) -> bool {
    match news {
        News::OnUser(_) | News::Limited { .. } => matches!(at, Some(Stand::OnUser(_))),
        News::Ended => matches!(at, Some(Stand::Still(_))),
        News::Blocked { .. } => matches!(at, Some(Stand::Blocked(_))),
        News::Unstarted { .. } | News::Unseen { .. } | News::Closed { .. } => true,
    }
}

/// The news of a helper whose provider's safety filter ended its turn (`Session::blocked`).
fn news_of_block(board: &Board, s: &Session) -> Option<News> {
    s.blocked.as_ref().map(|b| News::Blocked { by: b.by.clone(), reachable: Some(!board.sessions.blocks(s)) })
}

/// Whether a note is still news as the board has its helper right before it's sent: a helper that
/// moved on, was archived, or was taken over by the user between `due` and `deliver` isn't
/// reported with stale news.
fn still_news(board: &Board, archived: &crate::archived::ArchivedIndex, origins: &Store, n: &Note) -> bool {
    match board.session(&n.helper) {
        Some((_, h)) => match n.news {
            News::Unseen { .. } => false,
            News::Unstarted { .. } | News::Closed { .. } => true,
            _ => !h.archived && h.helps_an_agent() && still_stands(&n.news, Some(&stand(h))),
        },
        None => !matches!(n.news, News::Unseen { .. }) || (!board.loading && !archived.contains(&n.helper) && !origins.seen.contains(&n.helper)),
    }
}

/// What `deliver` should do for `job` given the current origins, board, and config.
#[derive(Debug, PartialEq)]
enum DeliveryPlan {
    Send { target: String, live_or_hosted: bool, notes: Vec<Note> },
    /// The session is an earlier one of a bot's, gone, or its own grown past the context cap: the
    /// bot takes what its helpers say, as what another session sends it (bots.rs), and its session
    /// gets it, or a new one starts for it.
    Bot { bot: String, notes: Vec<Note> },
    Defer(String),
    Skip,
}

#[cfg(test)]
fn plan_delivery(origins: &Store, board: &Board, cfg: Option<&crate::config::Config>, job: &Job, now: i64) -> DeliveryPlan {
    plan_delivery_with(origins, board, &crate::archived::ArchivedIndex::default(), cfg, job, now)
}

fn plan_delivery_with(origins: &Store, board: &Board, archived: &crate::archived::ArchivedIndex, cfg: Option<&crate::config::Config>, job: &Job, now: i64) -> DeliveryPlan {
    let target = origins.follow_move(&job.session, |k| board.session(k).is_some());
    // If an external handover just archived the target before its copy appeared on the board,
    // defer rather than skipping and discarding the report.
    if let Some(copy) = pending_handover_head(origins, board, &target, now) {
        return DeliveryPlan::Defer(copy);
    }
    if board.automation_blocked(&target) {
        return DeliveryPlan::Skip;
    }
    let may_resume = board.sessions.resume_for_sessions_it_started || board.sessions.resume_for_any_session;
    // A copy the target went on as is deferred to above, and `due` holds news for one itself
    // until it shows: no copy is waited for here.
    let (live_or_hosted, mut kept_notes): (bool, Vec<Note>) = match route(board, archived, &target, false, |_| may_resume) {
        Route::Runs => (true, job.notes.clone()),
        Route::Resumes(s) => (false, job.notes.iter().filter(|n| wakes_stopped(&n.news, s)).cloned().collect()),
        // It may have been archived since the reporter gathered these notes.
        Route::Bot(bot) if bot.bot.archived_at.is_some() => return DeliveryPlan::Defer(target),
        Route::Bot(bot) => {
            let mut notes: Vec<Note> = job.notes.iter().filter(|n| still_news(board, archived, origins, n)).cloned().collect();
            strip_excerpts(board, &mut notes, |helper, account| {
                crate::letout::lets_bot(&bot.bot.id, helper) || bot_may_read(cfg, board, bot, account, |a| qualifies(cfg, a, now))
            });
            return if notes.is_empty() { DeliveryPlan::Skip } else { DeliveryPlan::Bot { bot: bot.bot.id.clone(), notes } };
        }
        Route::Copy | Route::Nowhere => return DeliveryPlan::Skip,
    };
    if kept_notes.is_empty() {
        return DeliveryPlan::Skip;
    }
    kept_notes.retain(|n| still_news(board, archived, origins, n));
    if kept_notes.is_empty() {
        return DeliveryPlan::Skip;
    }
    strip_unauthorized_excerpts(cfg, board, &target, &mut kept_notes, now);
    DeliveryPlan::Send { target, live_or_hosted, notes: kept_notes }
}

/// Sends a job's message to its session as a window's send does (`send::tell`), or resumes a
/// stopped parent out of sight (`send::tell_waking`) when the current board still allows it.
fn deliver(engine: &Handle, job: &Job) -> Result<Delivered, String> {
    let origins = crate::origins::current();
    let cfg = crate::config::current().ok();
    let now = crate::util::now_ms();
    let (board, archived) = engine.try_snapshot().map_err(|e| format!("{e:#}"))?;
    let plan = plan_delivery_with(&origins, &board, &archived, cfg.as_deref(), job, now);
    match plan {
        DeliveryPlan::Skip => Ok(Delivered::Skipped),
        DeliveryPlan::Defer(copy) => Ok(Delivered::Deferred(copy)),
        DeliveryPlan::Bot { bot, notes } => tell_bot(&bot, &notes, now).map(|_| Delivered::Sent(None)),
        DeliveryPlan::Send { target, live_or_hosted, notes } => {
            let text = words(&notes);
            if live_or_hosted {
                crate::send::tell(engine, &target, &text).map(|_| Delivered::Sent(None)).map_err(|e| format!("{e:#}"))
            } else {
                match crate::send::tell_waking(engine, &target, &text).map_err(|e| format!("{e:#}"))? {
                    Some(resumed) => Ok(Delivered::Sent(resumed.key.filter(|k| *k != target).map(|copy| (target, copy)))),
                    None => Ok(Delivered::Skipped),
                }
            }
        }
    }
}

pub(crate) fn tell_bot(id: &str, notes: &[Note], now: i64) -> Result<(), String> {
    let asked = crate::schedules::Fired { id: crate::schedules::fired_id(), schedule: id.into(), at: now, title: "Its helpers".into(), text: words(notes), by_hand: true, codealong: true, ..Default::default() };
    crate::bots::post(asked).map_err(|e| format!("{e:#}"))
}

/// The home device reuses local delivery, including moves and wake settings.
/// A blocked parent or a pending handover can take the same news on a later look.
pub(crate) fn deliver_remote(engine: &Handle, job: &Job) -> Result<bool, String> {
    match deliver(engine, job)? {
        Delivered::Sent(copy) => {
            if let Some((from, to)) = copy { crate::actions::hand_over(engine, &from, &to); }
            Ok(true)
        }
        Delivered::Deferred(_) | Delivered::Skipped => Ok(false),
    }
}

/// Sends each job's message to its session as a window's send does (resuming a stopped parent out
/// of sight when allowed), hands over to any copy that resume made, tells `reporter` how each
/// went, and tells the engine, which says so in a notice when one didn't.
pub fn send_now(engine: &Handle, reporter: &Mutex<Reporter>, jobs: Vec<Job>) {
    send_all_with(engine, reporter, jobs, |job| deliver(engine, job), noted_told, crate::util::now_ms);
}

/// Notes for good that a session was told of a helper that nothing will tell it of again: one
/// that hadn't shown up (`origins::told_unseen`), or whose start ended (`origins::told_closed`).
fn noted_told(n: &Note) {
    match n.news {
        News::Unseen { .. } => crate::origins::told_unseen(&n.helper),
        News::Closed { at, .. } => crate::origins::told_closed(at),
        _ => {}
    }
}

fn send_all_with(
    engine: &Handle,
    reporter: &Mutex<Reporter>,
    jobs: Vec<Job>,
    mut send_one: impl FnMut(&Job) -> Result<Delivered, String>,
    mut mark_told: impl FnMut(&Note),
    now: impl Fn() -> i64,
) {
    let mut failed = Vec::new();
    for job in jobs {
        // One that falls over is told as failed, so its session isn't left waiting on a send
        // that never says how it went.
        let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| send_one(&job)))
            .unwrap_or_else(|_| Err("telling it stopped partway".to_string()));
        let copy = match &went {
            Ok(Delivered::Sent(Some((from, copy)))) if copy != from => Some((from.clone(), copy.clone())),
            _ => None,
        };
        let again = {
            let mut r = reporter.lock().unwrap_or_else(|e| e.into_inner());
            let at = now();
            if let Ok(Delivered::Deferred(dest)) = &went {
                r.defer(&job, dest, at);
                false
            } else {
                let again = r.told(&job, went.is_ok(), at);
                if matches!(went, Ok(Delivered::Skipped)) {
                    r.skipped(&job);
                }
                if let Some((_, copy)) = &copy {
                    r.went_on_as(&job.session, copy, at);
                }
                again
            }
        };
        if let Some((from, copy)) = copy {
            crate::actions::hand_over(engine, &from, &copy);
        }
        // Told that a helper hadn't shown up, or that its start ended, for good: a server started
        // since doesn't again.
        if matches!(went, Ok(Delivered::Sent(_))) {
            for n in job.notes.iter().filter(|n| matches!(n.news, News::Unseen { .. } | News::Closed { .. })) {
                mark_told(n);
            }
        }
        if let Err(e) = went {
            let title = engine.read(|b| b.session(&job.session).map(|(_, s)| s.title.clone())).unwrap_or_else(|| job.session.clone());
            let then = if again { " Codealong tries again in a minute or two." } else { "" };
            failed.push(format!("“{title}” wasn't told what its helpers did: {e}.{then}"));
        }
    }
    engine.went(Trouble::Helpers, if failed.is_empty() { Ok(()) } else { Err(failed.join(" ")) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Helper;

    #[test]
    fn its_news_reads_back_in_a_few_words_with_the_helper_as_a_link() {
        use crate::glance::{About, Named};
        let note = |key: &str, title: &str, news: News| Note { helper: key.into(), title: title.into(), news };
        let read = |notes: &[Note]| glance(&words(notes)).unwrap();
        let ended = note("codex:codex:rev", "Review the diff", News::Ended);
        let g = read(std::slice::from_ref(&ended));
        assert_eq!((g.about, g.words().as_str()), (About::Helper, "“Review the diff” finished"));
        assert_eq!(g.parts[0].session, Some(Named { key: "codex:codex:rev".into(), title: "Review the diff".into() }));
        let asks = note("claude:claude:q", "Check staging", News::OnUser(Some("Allow `curl`?".into())));
        assert_eq!(read(std::slice::from_ref(&asks)).parts[0].line, "needs you: Allow `curl`?");
        assert_eq!(read(&[note("claude:claude:q", "Check staging", News::OnUser(None))]).parts[0].line, "needs you");
        let unstarted = note("start@1", "", News::Unstarted { account: "codex".into(), place: "~/app".into(), terminal: "Ghostty".into(), minutes: 4, screen: Some("Update?".into()) });
        assert_eq!(read(std::slice::from_ref(&unstarted)).words(), "Helper hasn't started");
        let unseen = note("claude:claude2:gone", "", News::Unseen { account: "claude2".into(), minutes: 10 });
        assert_eq!(read(std::slice::from_ref(&unseen)).words(), "claude:claude2:gone didn't appear");
        // A title with quotes and parentheses of its own, and one that says what news says.
        let says = note("codex:codex:why", "Why (CI) waits on your user", News::Ended);
        assert_eq!(read(&[says.clone(), says]).parts.iter().map(|p| p.session.as_ref().map(|n| n.title.as_str())).collect::<Vec<_>>(), [Some("Why (CI) waits on your user"); 2]);
        let staging = note("codex:codex:stg", "Why “CI” (staging) waits on your user", News::Ended);
        let g = read(std::slice::from_ref(&staging));
        assert_eq!((g.parts[0].session.as_ref().map(|n| n.key.as_str()), g.parts[0].line.as_str()), (Some("codex:codex:stg"), "finished"));
        let quoted = note("codex:codex:ci", "Check “cache” (CI)", News::Ended);
        assert_eq!(read(std::slice::from_ref(&quoted)).parts[0].session, Some(Named { key: "codex:codex:ci".into(), title: "Check “cache” (CI)".into() }));
        // Several helpers' news, each in a few words and each named helper a link; what one waits
        // on over several lines, a list among them, stays its.
        let listing = note("claude:claude:l", "List", News::OnUser(Some("Pick one:\n- A\n- B".into())));
        let g = read(&[ended, asks, unseen, quoted, listing]);
        assert_eq!(g.words(), "“Review the diff” finished · “Check staging” needs you: Allow `curl`? · claude:claude2:gone didn't appear · “Check “cache” (CI)” finished · “List” needs you: Pick one: - A - B");
        let keys: Vec<Option<&str>> = g.parts.iter().map(|p| p.session.as_ref().map(|n| n.key.as_str())).collect();
        assert_eq!(keys, [Some("codex:codex:rev"), Some("claude:claude:q"), None, Some("codex:codex:ci"), Some("claude:claude:l")]);
    }

    /// origins.json with `pending` its starts waiting for their sessions, and no session noted.
    fn starts(pending: &[Pending]) -> Store {
        Store { pending: pending.to_vec(), ..Store::default() }
    }

    const NOW: i64 = 1_800_000_000_000;
    const BOSS: &str = "claude:claude:boss";
    const REV: &str = "codex:codex:rev";

    fn boss(status: Status) -> Session {
        Session { status, live: true, ..crate::fixtures::session(BOSS) }
    }

    fn rev(status: Status, prompt: i64, activity: i64) -> Session {
        let helper = Some(Helper { parent: Some(BOSS.into()), pr: None, report: true, yours: false });
        Session { status, live: true, title: "Review the diff".into(), helper, last_prompt_at: prompt, last_activity: activity, status_since: Some(activity), excerpt: Some("Bash · `gh pr diff 12`".into()), ..crate::fixtures::session(REV) }
    }

    fn board(sessions: Vec<Session>) -> Board {
        Board { lanes: vec![crate::fixtures::lane("/r/app", sessions)], ..Board::default() }
    }

    fn news(jobs: &[Job]) -> Vec<(String, News)> {
        jobs.iter().flat_map(|j| j.notes.iter().map(move |n| (j.session.clone(), n.news.clone()))).collect()
    }

    #[test]
    fn a_turn_that_ends_is_told_to_its_session_once() {
        let mut r = Reporter::default();
        // First seen working: only noted.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]), NOW).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 30)]), NOW).is_empty());
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40)]), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
        assert_eq!(words(&jobs[0].notes), "Your helper “Review the diff” (codex:codex:rev) ended its turn.");
        assert!(!r.told(&jobs[0], true, NOW));
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40)]), NOW).is_empty(), "once");
        // A turn quicker than a board apart: a newer prompt it has answered.
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 50, 60)]), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
        r.told(&jobs[0], true, NOW);
        // A prompt it hasn't answered yet isn't a turn's end.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 70, 70)]), NOW).is_empty());
    }

    /// A helper that messaged its session as it finished had reported already: its session was
    /// told of its end as well, and spent a turn saying it knew (2026-11-25).
    #[test]
    fn a_turn_that_ended_with_a_message_to_its_session_isnt_told_again() {
        let sent = |to: &'static str, at: Option<i64>| Reporter { last_sent: Some(Arc::new(move |from: &str, whom: &str| at.filter(|_| from == REV && whom == to))), ..Reporter::default() };
        let ends = |mut r: Reporter, activity: i64| {
            assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]), NOW).is_empty());
            news(&r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, activity)]), NOW))
        };
        let told = [(BOSS.to_string(), News::Ended)];
        // Sent to its session as it finished, or after its last activity as the board read it: no news.
        assert!(ends(sent(BOSS, Some(35)), 40).is_empty());
        assert!(ends(sent(BOSS, Some(45)), 40).is_empty());
        // Sent in an earlier turn, or long enough before the end for a further step, to another
        // session, or never: its end is told.
        assert_eq!(ends(sent(BOSS, Some(5)), 40), told);
        assert_eq!(ends(sent(BOSS, Some(15)), 15 + SAID_MS + 1), told);
        assert_eq!(ends(sent("claude:claude:other", Some(35)), 40), told);
        assert_eq!(ends(sent(BOSS, None), 40), told);
        assert_eq!(ends(Reporter::default(), 40), told);
        // That it waits on its user after its message is told all the same.
        let mut r = sent(BOSS, Some(25));
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]), NOW);
        assert!(matches!(news(&r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Needs, 10, 30)]), NOW))[..], [(_, News::OnUser(_))]));
    }

    /// A bot's session isn't told its helper waits on you, who see the helper in Needs you: its
    /// bot's telling you so again is noise. That the helper ended, or stopped at a limit, still is.
    #[test]
    fn a_bots_session_isnt_told_its_helper_waits_on_you() {
        let bots = || Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), n: 1, current: true, ..Default::default() }), ..boss(Status::Idle) };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![bots(), rev(Status::Working, 10, 20)]), NOW);
        assert_eq!(news(&r.due(&starts(&[]), &board(vec![bots(), rev(Status::Needs, 10, 30)]), NOW)), []);
        assert!(matches!(news(&r.due(&starts(&[]), &board(vec![bots(), rev(Status::Idle, 10, 40)]), NOW))[..], [(_, News::Ended)]));
    }

    /// A helper's news names it once, by its key, and says what happened: what to do with it (the
    /// commands, marking a turn it changes nothing for seen) is the skill's to say, once, rather
    /// than each message's with the key spelled out three times (2026-12-05). Its card reads it.
    #[test]
    fn a_helpers_news_names_it_once_and_its_card_reads_it() {
        let note = |key: &str, news: News| Note { helper: key.into(), title: "Review the diff".into(), news };
        let one = words(&[note(REV, News::Ended)]);
        assert_eq!(one, format!("Your helper “Review the diff” ({REV}) ended its turn."));
        let two = words(&[note(REV, News::Ended), note("codex:codex:two", News::OnUser(Some("Bash · `gh pr diff 12`".into())))]);
        assert_eq!(two, format!("About your helpers:\n- “Review the diff” ({REV}) ended its turn.\n- “Review the diff” (codex:codex:two) waits on your user: Bash · `gh pr diff 12`"));
        assert_eq!(glance(&one).unwrap().words(), "“Review the diff” finished");
        assert_eq!(glance(&two).unwrap().parts.iter().map(|p| p.session.as_ref().map(|n| n.key.as_str())).collect::<Vec<_>>(), [Some(REV), Some("codex:codex:two")]);
        assert_eq!(glance(&two).unwrap().words(), "“Review the diff” finished · “Review the diff” needs you: Bash · `gh pr diff 12`");
        assert_eq!(glance(&words(&[note(REV, News::OnUser(None))])).unwrap().words(), "“Review the diff” needs you");
        for news in [News::Ended, News::OnUser(None), News::Limited { account: "codex".into(), limit: "5-hour limit".into(), resets_in: None, continues: false }] {
            assert!(!words(&[note(REV, news)]).contains("codealong session"));
        }
        // As worded before 2026-12-05, with the commands after the news.
        let before = format!("About your helpers:\n- “Review the diff” ({REV}) ended its turn: `codealong session wait {REV}` prints its reply, and `codealong session done {REV}` ends it once you have what you need.\n- “Fix” (codex:codex:two) waits on your user: Bash · `ls`. They answer it in Codealong, so you may want to tell them; `codealong session wait codex:codex:two --until-done` waits on to the end of its turn.");
        assert_eq!(glance(&before).unwrap().words(), "“Review the diff” finished · “Fix” needs you: Bash · `ls`");
        // What a helper waits on may name another session's wait: still that helper's (review of #599).
        let waits = words(&[note(REV, News::Ended), note("codex:codex:two", News::OnUser(Some("Bash · `codealong session wait codex:work:child`".into())))]);
        assert_eq!(glance(&waits).unwrap().parts.iter().map(|p| p.session.as_ref().map(|n| n.key.as_str())).collect::<Vec<_>>(), [Some(REV), Some("codex:codex:two")]);
        assert_eq!(glance(&words(&[note("codex:codex:two", News::OnUser(Some("Bash · `codealong session wait codex:work:child`".into())))])).unwrap().about, crate::glance::About::Helper);
        // A title that names another key isn't taken for the helper's, then or now.
        for quoting in [format!("Your helper “Ask “x” (codex:codex:other) ended its turn” ({REV}) ended its turn: `codealong session wait {REV}` prints its reply."), format!("Your helper “Ask “x” (codex:codex:other) ended its turn” ({REV}) ended its turn.")] {
            assert_eq!(glance(&quoting).unwrap().parts[0].session.as_ref().map(|n| n.key.as_str()), Some(REV), "{quoting}");
        }
    }

    /// As it was found (2026-12-29): a helper its provider's filter stopped was said to wait on its
    /// user, with an error cut off before what mattered, though nobody's answer could take it on.
    #[test]
    fn a_helper_its_providers_filter_stopped_is_told_of_as_that_once() {
        let blocked = |status, at: i64| Session { flagged: true, blocked: Some(crate::model::Blocked { at, by: Some("Google".into()), said: "Blocked by Gemini's filters.".into() }), ..rev(status, 10, at) };
        let stopped = |reachable| News::Blocked { by: Some("Google".into()), reachable: Some(reachable) };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]), NOW);
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), blocked(Status::Error, 30)]), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), stopped(false))]);
        let said = words(&jobs[0].notes);
        assert_eq!(said, format!("Your helper “Review the diff” ({REV}) was stopped by Google's safety filter, which ended its turn. What it did before that stands. Messages to it are blocked now, so do that part yourself or give it to a helper on another provider."));
        assert_eq!(glance(&said).unwrap().words(), "“Review the diff” stopped by Google's safety filter");
        r.told(&jobs[0], true, NOW);
        // Its user looking at the error isn't its turn ending.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), blocked(Status::Idle, 30)]), NOW).is_empty());
        // Sent something by its user and done, it is.
        assert_eq!(news(&r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 50, 60)]), NOW)), [(BOSS.to_string(), News::Ended)]);

        // One that reads as a finished turn (Claude Code's) is told of the same way, and so is a
        // bot's session, or one that stopped, which a helper waiting on its user isn't told to.
        let bots = || Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), n: 1, current: true, ..Default::default() }), ..boss(Status::Idle) };
        let gone = || Session { live: false, ..boss(Status::Stopped) };
        for parent in [&boss as &dyn Fn(Status) -> Session, &|_| bots(), &|_| gone()] {
            let mut r = Reporter::default();
            r.due(&starts(&[]), &board(vec![parent(Status::Idle), rev(Status::Working, 10, 20)]), NOW);
            assert_eq!(news(&r.due(&starts(&[]), &board(vec![parent(Status::Idle), blocked(Status::Unread, 30)]), NOW)), [(BOSS.to_string(), stopped(false))]);
        }

        // With automations let through to flagged sessions, a message would reach it.
        let mut r = Reporter::default();
        let open = |s| { let mut b = board(vec![boss(Status::Idle), s]); b.sessions.block_flagged_sessions = false; b };
        r.due(&starts(&[]), &open(rev(Status::Working, 10, 20)), NOW);
        let jobs = r.due(&starts(&[]), &open(blocked(Status::Error, 30)), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), stopped(true))]);
        assert!(!words(&jobs[0].notes).contains("Messages to it are blocked"));
    }

    /// A turn its account's sign-in stopped didn't end: its session hears it waits on its user,
    /// and that its turn ended only once it's carried on and done.
    #[test]
    fn a_helper_stopped_on_its_sign_in_waits_on_its_user() {
        let mut r = Reporter::default();
        let out = |activity| Session { signed_out: Some(crate::model::SignedOut { at: activity, said: "OAuth token revoked · Please run /login".into(), continues: true, ..Default::default() }), ..rev(Status::Idle, 10, activity) };
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]), NOW).is_empty());
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), out(30)]), NOW);
        assert!(matches!(news(&jobs)[..], [(_, News::OnUser(_))]), "{:?}", news(&jobs));
        r.told(&jobs[0], true, NOW);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 40)]), NOW).is_empty());
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 50)]), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
    }

    #[test]
    fn a_turn_that_ends_while_another_helper_works_waits_a_little_to_go_with_its_news() {
        let mut r = Reporter::default();
        let other = |status: Status| Session { key: "codex:codex:other".into(), title: "Fix the docs".into(), ..rev(status, 10, 20) };
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        // One ends while the other works: it waits.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW).is_empty());
        // The other ends within the minute: both go in one message.
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Idle)]), NOW + 20_000);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended), (BOSS.to_string(), News::Ended)]);
        r.told(&jobs[0], true, NOW + 20_000);
        // One that ends while the other works on past the minute goes then, alone.
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW + GATHER_MS - 1).is_empty());
        assert_eq!(news(&r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW + GATHER_MS)).len(), 1);
    }

    #[test]
    fn what_it_gathers_asks_to_be_looked_at_again_once_at_its_time() {
        let mut r = Reporter::default();
        let other = |status: Status| Session { key: "codex:codex:other".into(), ..rev(status, 10, 20) };
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        assert_eq!(r.wake(), None, "nothing gathered");
        let held = board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Working)]);
        assert!(r.due(&starts(&[]), &held, NOW).is_empty());
        assert_eq!(r.wake(), Some(NOW + GATHER_MS));
        // Asked for once, however many boards come meanwhile.
        assert!(r.due(&starts(&[]), &held, NOW + 5_000).is_empty());
        assert_eq!(r.wake(), None);
        // When it comes, the same board, looked at again, has it due.
        let (jobs, next) = r.woke(NOW + GATHER_MS, &starts(&[]), &held, NOW + GATHER_MS);
        assert_eq!((news(&jobs).len(), next), (1, None));
    }

    #[test]
    fn a_wake_asks_for_the_next_and_never_looks_at_an_older_board() {
        let mut r = Reporter::default();
        let other = |status: Status| Session { key: "codex:codex:other".into(), ..rev(status, 10, 20) };
        let third = |status: Status| Session { key: "codex:codex:third".into(), ..rev(status, 10, 20) };
        let at = |rev_: u64, a: Status, b: Status, c: Status| Board { rev: rev_, ..board(vec![boss(Status::Idle), rev(a, 10, 40), other(b), third(c)]) };
        use Status::{Idle, Needs, Working};
        r.due(&starts(&[]), &at(1, Working, Working, Working), NOW);
        // It waits on your user while the others work: a wake for a minute on.
        assert!(r.due(&starts(&[]), &at(2, Needs, Working, Working), NOW).is_empty());
        assert_eq!(r.wake(), Some(NOW + GATHER_MS));
        // Answered; then the third ends 20 seconds on, while the other works: its time is later
        // than the wake asked for, which comes first.
        assert!(r.due(&starts(&[]), &at(3, Working, Working, Working), NOW + 10_000).is_empty());
        assert!(r.due(&starts(&[]), &at(4, Working, Working, Idle), NOW + 20_000).is_empty());
        assert_eq!(r.wake(), None);
        // The wake comes with a board older than the last looked at: it looks at nothing, and
        // asks for the next, the third's time.
        let (jobs, next) = r.woke(NOW + GATHER_MS, &starts(&[]), &at(3, Working, Working, Working), NOW + GATHER_MS);
        assert!(jobs.is_empty());
        assert_eq!(next, Some(NOW + 20_000 + GATHER_MS));
        // Then the third's news goes, and only it: the wait on your user was answered.
        let (jobs, next) = r.woke(NOW + 20_000 + GATHER_MS, &starts(&[]), &at(4, Working, Working, Idle), NOW + 20_000 + GATHER_MS);
        assert_eq!((news(&jobs), next), (vec![(BOSS.to_string(), News::Ended)], None));
    }

    #[test]
    fn a_wait_on_its_user_answered_while_its_news_was_held_isnt_told() {
        let mut r = Reporter::default();
        let other = |status: Status| Session { key: "codex:codex:other".into(), ..rev(status, 10, 20) };
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        // It waits on your user while the other works: held.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Needs, 10, 30), other(Status::Working)]), NOW).is_empty());
        // Answered, it works again: nothing to tell, then or once the other ends.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 35), other(Status::Working)]), NOW + 10_000).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 35), other(Status::Working)]), NOW + GATHER_MS).is_empty());
    }

    #[test]
    fn a_wait_on_its_user_is_told_and_a_helper_first_seen_isnt() {
        let mut r = Reporter::default();
        // Ended already when first seen, as after a restart: nothing.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40)]), NOW).is_empty());
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Working), rev(Status::Needs, 50, 60)]), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::OnUser(Some("Bash · `gh pr diff 12`".into())))]);
        assert!(words(&jobs[0].notes).ends_with("waits on your user: Bash · `gh pr diff 12`"));
        r.told(&jobs[0], true, NOW);
        // Still waiting: not again.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Working), rev(Status::Needs, 50, 60)]), NOW).is_empty());
    }

    /// A session was sent the windows' own mark for a live time, "No activity for {for:1798121620480}"
    /// (2026-12-24).
    #[test]
    fn a_helper_gone_quiet_is_told_with_how_long_in_words() {
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Working), rev(Status::Working, 10, 20)]), NOW);
        let quiet = Session { excerpt: Some(crate::board::stalled_excerpt(NOW - 131 * 60_000, None)), ..rev(Status::Needs, 10, 30) };
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Working), quiet]), NOW);
        assert!(words(&jobs[0].notes).ends_with("waits on your user: No activity for 2h 11m"), "{}", words(&jobs[0].notes));
    }

    #[test]
    fn only_a_reporting_helpers_running_session_is_told_and_not_while_it_waits_on_you() {
        let quiet = |s: Session| Session { helper: s.helper.map(|h| Helper { report: false, ..h }), ..s };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), quiet(rev(Status::Working, 10, 20))]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), quiet(rev(Status::Idle, 10, 40))]), NOW).is_empty(), "started without --report");
        // Its session stopped with resuming turned off: nobody to tell.
        let mut r = Reporter::default();
        let no_resume = |sessions: Vec<Session>| {
            let mut b = board(sessions);
            b.sessions.resume_for_sessions_it_started = false;
            b.sessions.resume_for_any_session = false;
            b
        };
        let stopped = Session { live: false, ..boss(Status::Idle) };
        r.due(&starts(&[]), &no_resume(vec![stopped.clone(), rev(Status::Working, 10, 20)]), NOW);
        assert!(r.due(&starts(&[]), &no_resume(vec![stopped, rev(Status::Idle, 10, 40)]), NOW).is_empty());
        // Its session waits on you to answer a prompt: told once it doesn't.
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Needs), rev(Status::Working, 10, 20)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Needs), rev(Status::Idle, 10, 40)]), NOW).is_empty());
        assert_eq!(news(&r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40)]), NOW)), [(BOSS.to_string(), News::Ended)]);
    }

    /// As it was found (2026-11-24): a session Codealong runs itself started a reporting helper,
    /// Codealong's server relaunched while the helper worked (ending the parent's adapter process
    /// so `live` was false), and when the helper finished its turn the parent wasn't told.
    #[test]
    fn a_hosted_session_is_told_though_a_restart_ended_its_process() {
        let hosted = Session { hosted: true, live: false, ..boss(Status::Idle) };
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[]), &board(vec![hosted.clone(), rev(Status::Working, 10, 20)]), NOW).is_empty());
        let jobs = r.due(&starts(&[]), &board(vec![hosted.clone(), rev(Status::Idle, 10, 40)]), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
        r.told(&jobs[0], true, NOW);

        // Waiting on its user, stuck before its session, and never showing up are told too.
        let jobs = r.due(&starts(&[]), &board(vec![hosted.clone(), rev(Status::Needs, 50, 60)]), NOW);
        assert!(matches!(news(&jobs)[..], [(_, News::OnUser(_))]), "{:?}", news(&jobs));

        let stuck = Pending { from: BOSS.into(), how: crate::model::OriginHow::Started, lane: "/r/app".into(), account: "codex".into(), at: NOW - 4 * 60_000, helper: true, report: true, opens: Some("Review the branch".into()), terminal: true, incognito: false };
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[stuck.clone()]), &board(vec![hosted.clone()]), NOW - SCREEN_WAIT_MS).is_empty());
        assert!(matches!(news(&r.due(&starts(&[stuck]), &board(vec![hosted.clone()]), NOW))[..], [(_, News::Unstarted { .. })]));

        let mut store = Store::default();
        store.sessions.insert("claude:claude2:gone".into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true });
        assert_eq!(news(&Reporter::default().due(&store, &board(vec![hosted.clone()]), NOW + UNSEEN_MS)), [(BOSS.to_string(), News::Unseen { account: "claude2".into(), minutes: 10 })]);

        // Archived or on another Mac: nobody here to tell.
        let archived = Session { archived: true, ..hosted.clone() };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![archived.clone(), rev(Status::Working, 10, 20)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![archived, rev(Status::Idle, 10, 40)]), NOW).is_empty());

        let mut remote_lane = crate::fixtures::lane("/r/other", vec![hosted]);
        remote_lane.device = Some(crate::model::DeviceTag { name: "Studio".into(), short: "st".into(), color: "blue".into(), online: true, last_seen: None });
        let mut remote = Board { lanes: vec![remote_lane, crate::fixtures::lane("/r/app", vec![rev(Status::Working, 10, 20)])], ..Board::default() };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &remote, NOW);
        remote.lanes[1].sessions[0] = rev(Status::Idle, 10, 40);
        assert!(r.due(&starts(&[]), &remote, NOW).is_empty());
    }

    /// A reporting helper whose start's process ended before it made its session, its tab closed
    /// two minutes in, before it was stuck: its session, which waits on its report, is told so
    /// once, and its start is forgotten once that's sent (2026-12-16).
    #[test]
    fn a_reporting_helper_whose_start_ended_is_told_of_once() {
        let start = Pending {
            from: BOSS.into(),
            how: crate::model::OriginHow::Started,
            lane: "/r/app".into(),
            account: "codex".into(),
            at: NOW - 2 * 60_000,
            helper: true,
            report: true,
            opens: Some("Review the branch".into()),
            terminal: true,
            incognito: false,
        };
        let mut ended = starts(&[start.clone()]);
        ended.ended.insert(start.at);
        let mut b = board(vec![boss(Status::Idle)]);
        b.apps.terminal = "Ghostty".into();
        let place = b.lanes[0].callsign.clone();
        let mut r = Reporter::default();
        let jobs = r.due(&ended, &b, NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Closed { at: start.at, account: "codex".into(), place: place.clone(), terminal: "Ghostty".into(), minutes: 2 })]);
        let text = words(&jobs[0].notes);
        assert!(text.starts_with(&format!("Your helper you started on codex in Ghostty 2 minutes ago, in {place}, ended before it made its session")), "{text}");
        assert!(r.due(&ended, &b, NOW + 60_000).is_empty(), "once");
        // Past the time it would be stuck, it's still that, and not that it waits on your user.
        assert!(matches!(&news(&Reporter::default().due(&ended, &b, NOW + 5 * 60_000))[..], [(_, News::Closed { .. })]));
        // Sent, it's noted as told, which forgets the start (`noted_told`).
        let (engine, _) = Handle::for_tests_archiving(b.clone());
        let reporter = Mutex::new(Reporter::default());
        let jobs = reporter.lock().unwrap().due(&ended, &b, NOW);
        let mut marked = Vec::new();
        send_all_with(&engine, &reporter, jobs, |_| Ok(Delivered::Sent(None)), |n: &Note| marked.push(n.news.clone()), || NOW);
        assert!(matches!(&marked[..], [News::Closed { at, .. }] if *at == start.at), "{marked:?}");
        // Its session stopped, it's resumed out of sight to be told, as of one that never showed up
        // (`wakes_stopped`), where that's allowed; else there's nobody to tell. Nor is there for
        // one started without --report.
        let mut stopped = board(vec![Session { live: false, ..boss(Status::Idle) }]);
        let woken = Reporter::default().due(&ended, &stopped, NOW);
        assert!(matches!(&woken[..], [j] if j.stopped && matches!(j.notes[..], [Note { news: News::Closed { .. }, .. }])), "{woken:?}");
        stopped.sessions.resume_for_sessions_it_started = false;
        stopped.sessions.resume_for_any_session = false;
        assert!(Reporter::default().due(&ended, &stopped, NOW).is_empty());
        let mut quiet = starts(&[Pending { report: false, ..start.clone() }]);
        quiet.ended.insert(start.at);
        assert!(Reporter::default().due(&quiet, &b, NOW).is_empty());
    }

    /// A Codex helper started in a terminal sat an hour on a screen of its own before it made its
    /// session, and the session that started it was never told (2026-10-14).
    #[test]
    fn a_reporting_helper_stuck_before_its_session_is_told_of_once() {
        let start = Pending {
            from: BOSS.into(),
            how: crate::model::OriginHow::Started,
            lane: "/r/app".into(),
            account: "codex".into(),
            at: NOW - 4 * 60_000,
            helper: true,
            report: true,
            opens: Some("Review the branch".into()),
            terminal: true,
            incognito: false,
        };
        let mut b = board(vec![boss(Status::Idle)]);
        b.apps.terminal = "Ghostty".into();
        let mut r = Reporter::default();
        // Not yet stuck a minute after it was started; found stuck, it waits a while for its screen,
        // and is told of without one when none comes.
        assert!(r.due(&starts(&[Pending { at: NOW - 60_000, ..start.clone() }]), &b, NOW).is_empty());
        assert!(r.due(&starts(&[start.clone()]), &b, NOW - SCREEN_WAIT_MS).is_empty());
        let jobs = r.due(&starts(&[start.clone()]), &b, NOW);
        let place = b.lanes[0].callsign.clone();
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Unstarted { account: "codex".into(), place: place.clone(), terminal: "Ghostty".into(), minutes: 4, screen: None })]);
        let text = words(&jobs[0].notes);
        assert!(text.starts_with(&format!("Your helper you started on codex in Ghostty 4 minutes ago, in {place}, hasn't made its session yet: its terminal may wait on your user")), "{text}");
        r.told(&jobs[0], true, NOW);
        assert!(r.due(&starts(&[start.clone()]), &b, NOW + 60_000).is_empty(), "once");
        // Where its tab was read (`Board.starting`), what it shows goes with it, set in
        // (2026-11-15: Codex's review of a repo's hooks).
        let mut read = b.clone();
        let screen = "Hooks need review\n\n› 1. Review hooks".to_string();
        read.starting.insert(BOSS.into(), vec![crate::starting::Starting { at: start.at, screen: Some(screen.clone()), ..Default::default() }]);
        let jobs = Reporter::default().due(&starts(&[start.clone()]), &read, NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Unstarted { account: "codex".into(), place: place.clone(), terminal: "Ghostty".into(), minutes: 4, screen: Some(screen.clone()) })]);
        let text = words(&jobs[0].notes);
        assert!(text.contains("hasn't made its session yet: its terminal waits on your user to answer what it shows:\n\n    Hooks need review\n\n    › 1. Review hooks\n\nYour session shows them it waits on it, and its line under your session's title answers it"), "{text}");
        // Found stuck long after it was started (a server started meanwhile, which has read no
        // screen yet), it waits from then: told as soon as its screen is read, else a minute on
        // without it.
        let old = Pending { at: NOW - 10 * 60_000, ..start.clone() };
        let mut read_old = b.clone();
        read_old.starting.insert(BOSS.into(), vec![crate::starting::Starting { at: old.at, screen: Some(screen.clone()), ..Default::default() }]);
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[old.clone()]), &b, NOW).is_empty());
        assert!(matches!(&news(&r.due(&starts(&[old.clone()]), &read_old, NOW + 15_000))[..], [(_, News::Unstarted { screen: Some(_), .. })]));
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[old.clone()]), &b, NOW).is_empty());
        assert!(matches!(&news(&r.due(&starts(&[old.clone()]), &b, NOW + SCREEN_WAIT_MS))[..], [(_, News::Unstarted { screen: None, .. })]));
        // Held while its session waited on you, it says what was read meanwhile.
        let mut r = Reporter::default();
        let needs = board(vec![boss(Status::Needs)]);
        assert!(r.due(&starts(&[start.clone()]), &needs, NOW - SCREEN_WAIT_MS).is_empty());
        assert!(r.due(&starts(&[start.clone()]), &needs, NOW).is_empty());
        assert!(matches!(&news(&r.due(&starts(&[start.clone()]), &read, NOW + 30_000))[..], [(_, News::Unstarted { screen: Some(_), .. })]));
        // Started without --report, or by a session that isn't running: nobody to tell.
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[Pending { report: false, ..start.clone() }]), &b, NOW).is_empty());
        assert!(r.due(&starts(&[start.clone()]), &board(vec![Session { live: false, ..boss(Status::Idle) }]), NOW).is_empty());
        // Due while its session waited on you to answer a prompt, and the helper started meanwhile:
        // nothing's left to say.
        let mut r = Reporter::default();
        let waiting = board(vec![boss(Status::Needs)]);
        assert!(r.due(&starts(&[start.clone()]), &waiting, NOW).is_empty());
        assert!(r.due(&starts(&[]), &b, NOW + 60_000).is_empty());
        // With another helper's news it's a line of the one message.
        let mut r = Reporter::default();
        r.due(&starts(&[start.clone()]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]), NOW - SCREEN_WAIT_MS);
        let jobs = r.due(&starts(&[start]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40)]), NOW);
        let text = words(&jobs[0].notes);
        assert!(text.contains("\n- The helper you started on codex in") && text.contains("\n- “Review the diff” (codex:codex:rev) ended its turn"), "{text}");
    }

    #[test]
    fn a_send_that_fails_is_tried_again_later_and_several_go_in_one_message() {
        let mut r = Reporter::default();
        let other = |status, activity| Session { title: "Check the migration".into(), ..Session { key: "codex:codex:two".into(), ..rev(status, 10, activity) } };
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working, 20)]), NOW);
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Error, 40)]), NOW);
        assert_eq!(jobs.len(), 1);
        let text = words(&jobs[0].notes);
        assert!(text.starts_with("About your helpers:\n- “Review the diff” (codex:codex:rev) ended its turn") && text.contains("\n- “Check the migration” (codex:codex:two) waits on your user"), "{text}");
        assert!(r.told(&jobs[0], false, NOW));
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Error, 40)]), NOW + 1).is_empty(), "not yet");
        let again = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Error, 40)]), NOW + RETRY_MS);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].notes.len(), 2);
        // Given up on after a few.
        let mut job = again[0].clone();
        let mut at = NOW + RETRY_MS;
        for _ in 0..TRIES {
            if !r.told(&job, false, at) {
                break;
            }
            at += RETRY_MS << 10;
            job = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Error, 40)]), at).pop().expect("tried again");
        }
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Error, 40)]), at + (RETRY_MS << 10)).is_empty());
    }

    /// A helper started with its session's key known (in the background, say) whose session never
    /// shows: its session is told once its time is up, woken for it though no board comes, and
    /// only for a reporting helper of a session that runs here, started lately.
    #[test]
    fn a_helper_whose_session_never_shows_is_told_of_once_its_time_is_up() {
        let entry = |at: i64, report: bool| Entry { from: BOSS.into(), how: OriginHow::Started, at, helper: true, report, known: true };
        let mut store = Store::default();
        store.sessions.insert("claude:claude2:gone".into(), entry(NOW, true));
        let b = board(vec![boss(Status::Idle)]);
        let looked = Reporter::default;
        let mut r = looked();
        assert!(r.due(&store, &b, NOW + 60_000).is_empty());
        assert_eq!(r.wake(), Some(NOW + UNSEEN_MS));
        let jobs = r.due(&store, &b, NOW + UNSEEN_MS);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Unseen { account: "claude2".into(), minutes: 10 })]);
        assert!(words(&jobs[0].notes).starts_with("Your helper claude:claude2:gone, which you started on claude2 10 minutes ago, hasn't shown up"), "{}", words(&jobs[0].notes));
        assert!(!r.told(&jobs[0], true, NOW + UNSEEN_MS));
        assert!(r.due(&store, &b, NOW + UNSEEN_MS + 60_000).is_empty(), "once");

        // Its session shown, a helper that doesn't report, one whose session its harness picked
        // (only likely), and one started long before: nothing.
        let mut others = Store::default();
        others.sessions.insert(REV.into(), entry(NOW, true));
        others.sessions.insert("claude:claude:quiet".into(), entry(NOW, false));
        others.sessions.insert("claude:claude:guessed".into(), Entry { known: false, ..entry(NOW, true) });
        others.sessions.insert("claude:claude:old".into(), entry(NOW - UNSEEN_LOOK_MS - 60_000, true));
        let shown = board(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]);
        assert!(looked().due(&others, &shown, NOW + UNSEEN_MS).is_empty());
        // Nor while the session that started it isn't running and resuming is off.
        let mut stopped = board(vec![Session { live: false, ..boss(Status::Idle) }]);
        stopped.sessions.resume_for_sessions_it_started = false;
        stopped.sessions.resume_for_any_session = false;
        assert!(looked().due(&store, &stopped, NOW + UNSEEN_MS).is_empty());

        // One that showed and left the board since was never unseen.
        let mut r = looked();
        let mut came = Store::default();
        came.sessions.insert(REV.into(), entry(NOW, true));
        assert!(r.due(&came, &shown, NOW + 60_000).is_empty());
        assert!(r.due(&came, &b, NOW + UNSEEN_MS).is_empty());
        // One that shows while its news waits for its session, waiting on you, is no news.
        let mut r = looked();
        let waiting = board(vec![boss(Status::Needs)]);
        assert!(r.due(&came, &waiting, NOW + UNSEEN_MS).is_empty(), "held while its session waits on you");
        assert!(r.due(&came, &shown, NOW + UNSEEN_MS + 60_000).is_empty());
        // One a server before this told of isn't told again; one it hadn't yet is.
        let told = Store { unseen: ["claude:claude2:gone".to_string()].into(), ..store.clone() };
        assert!(looked().due(&told, &b, NOW + UNSEEN_MS).is_empty());
        assert_eq!(news(&Reporter::default().due(&store, &b, NOW + UNSEEN_MS + 60_000)).len(), 1);
    }

    #[test]
    fn a_helper_stopped_at_a_usage_limit_names_the_account_limit_and_reset() {
        let mut r = Reporter::default();
        let helper = |status: Status, limit: Option<crate::model::SessionLimit>| Session {
            key: "claude:claude-work:h1".into(),
            account: "claude-work".into(),
            limit,
            ..rev(status, 10, 30)
        };
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), helper(Status::Working, None)]), NOW).is_empty());
        let lim = crate::model::SessionLimit { meter: Some("session".into()), at: NOW, resets_at: Some(NOW + 75 * 60_000), continues: false, ..Default::default() };
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), helper(Status::Error, Some(lim))]), NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Limited { account: "claude-work".into(), limit: "5-hour limit".into(), resets_in: Some("1h 15m".into()), continues: false })]);
        let msg = words(&jobs[0].notes);
        assert!(msg.ends_with("stopped at claude-work's 5-hour limit (resets in 1h 15m)."), "{msg}");
        let g = glance(&msg).unwrap();
        assert_eq!(g.parts[0].session.as_ref().map(|n| n.key.as_str()), Some("claude:claude-work:h1"));
        assert_eq!(g.parts[0].line, "hit claude-work's 5-hour limit · resets 1h 15m");

        // When Codealong will carry the helper on once the limit lifts (`continues`), the news says
        // so without breaking `glance`.
        let mut r_carry = Reporter::default();
        let northwind = |status: Status, limit: Option<crate::model::SessionLimit>| Session {
            key: "claude:northwind:h1".into(),
            account: "northwind".into(),
            limit,
            ..rev(status, 10, 30)
        };
        r_carry.due(&starts(&[]), &board(vec![boss(Status::Idle), northwind(Status::Working, None)]), NOW);
        let lim_carry = crate::model::SessionLimit { meter: Some("session".into()), at: NOW, resets_at: Some(NOW + 24 * 60_000), continues: true, ..Default::default() };
        let jobs_carry = r_carry.due(&starts(&[]), &board(vec![boss(Status::Idle), northwind(Status::Error, Some(lim_carry))]), NOW);
        assert_eq!(news(&jobs_carry), [(BOSS.to_string(), News::Limited { account: "northwind".into(), limit: "5-hour limit".into(), resets_in: Some("24m".into()), continues: true })]);
        let msg_carry = words(&jobs_carry[0].notes);
        assert!(msg_carry.ends_with("stopped at northwind's 5-hour limit (resets in 24m). Codealong will carry it on when the limit lifts."), "{msg_carry}");
        let g_carry = glance(&msg_carry).unwrap();
        assert_eq!(g_carry.parts[0].session.as_ref().map(|n| n.key.as_str()), Some("claude:northwind:h1"));
        assert_eq!(g_carry.parts[0].line, "hit northwind's 5-hour limit · resets 24m");

        // Without a reset time, says so without inventing one.
        let mut r2 = Reporter::default();
        r2.due(&starts(&[]), &board(vec![boss(Status::Idle), helper(Status::Working, None)]), NOW);
        let lim2 = crate::model::SessionLimit { meter: None, at: NOW, resets_at: None, ..Default::default() };
        let jobs2 = r2.due(&starts(&[]), &board(vec![boss(Status::Idle), helper(Status::Error, Some(lim2))]), NOW);
        let msg2 = words(&jobs2[0].notes);
        assert!(msg2.ends_with("stopped at claude-work's usage limit."), "{msg2}");
    }

    #[test]
    fn stuck_and_unseen_starts_report_to_a_moved_parent() {
        let moved = "claude:claude2:boss-moved";
        let mut store = Store::default();
        store.sessions.insert(moved.into(), Entry { from: BOSS.into(), how: OriginHow::Fork, at: NOW - 1000, helper: false, report: false, known: true });
        store.sessions.insert("claude:claude2:gone".into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true });
        let start = Pending {
            from: BOSS.into(),
            how: OriginHow::Started,
            lane: "/r/app".into(),
            account: "codex".into(),
            at: NOW - 4 * 60_000,
            helper: true,
            report: true,
            opens: Some("Review the branch".into()),
            terminal: true,
            incognito: false,
        };
        store.pending.push(start.clone());
        let moved_boss = Session { key: moved.into(), account: "claude2".into(), ..boss(Status::Idle) };
        let archived_boss = Session { archived: true, ..boss(Status::Idle) };
        let mut b = board(vec![archived_boss, moved_boss]);
        b.apps.terminal = "Ghostty".into();
        let mut r = Reporter::default();
        assert!(r.due(&store, &b, NOW - SCREEN_WAIT_MS).is_empty());
        let jobs = r.due(&store, &b, NOW);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].session, moved);
        assert!(matches!(jobs[0].notes[0].news, News::Unstarted { .. }));

        let mut r2 = Reporter::default();
        let unseen = r2.due(&store, &b, NOW + UNSEEN_MS);
        assert!(unseen.iter().any(|j| j.session == moved && j.notes.iter().any(|n| n.helper == "claude:claude2:gone" && matches!(n.news, News::Unseen { .. }))), "{unseen:?}");
    }

    /// As it was found (2026-11-28): a parent in Claude Code's background service started a
    /// `--report` helper and ended its turn to wait; the background service retired the parent
    /// after an hour idle, then the helper finished its turn without `codealong session send`.
    /// When `resume_for_sessions_it_started` or `resume_for_any_session` is on, a stopped
    /// unarchived parent on this Mac is resumed out of sight for news worth waking it for
    /// (`Ended`, `Unseen`, `Limited` on another account), never for `OnUser`, `Unstarted`, or a
    /// limit on its own account, and never when archived, flagged, remote, or both settings off.
    #[test]
    fn a_stopped_parent_is_resumed_for_actionable_helper_news_when_allowed() {
        let stopped = Session { live: false, ..boss(Status::Idle) };
        let with_cfg = |started: bool, any: bool, sessions: Vec<Session>| {
            let mut b = board(sessions);
            b.sessions.resume_for_sessions_it_started = started;
            b.sessions.resume_for_any_session = any;
            b
        };

        // Works when either resume setting is on (default both, started-only, or any-only).
        for (started, any) in [(true, true), (true, false), (false, true)] {
            let mut r = Reporter::default();
            assert!(r.due(&starts(&[]), &with_cfg(started, any, vec![stopped.clone(), rev(Status::Working, 10, 20)]), NOW).is_empty());
            let jobs = r.due(&starts(&[]), &with_cfg(started, any, vec![stopped.clone(), rev(Status::Idle, 10, 40)]), NOW);
            assert_eq!(jobs.len(), 1, "started={started} any={any}");
            assert_eq!((jobs[0].session.as_str(), jobs[0].stopped, news(&jobs)), (BOSS, true, vec![(BOSS.to_string(), News::Ended)]));
        }

        // Unseen helper wakes a stopped parent too.
        let mut store = Store::default();
        store.sessions.insert("claude:northwind:gone".into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true });
        let jobs = Reporter::default().due(&store, &board(vec![stopped.clone()]), NOW + UNSEEN_MS);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].stopped, news(&jobs)), (true, vec![(BOSS.to_string(), News::Unseen { account: "northwind".into(), minutes: 10 })]));

        // Usage limit on another account wakes the stopped parent; on its own account doesn't.
        let lim = crate::model::SessionLimit { meter: Some("session".into()), at: NOW, resets_at: Some(NOW + 60 * 60_000), ..Default::default() };
        let mut r = Reporter::default();
        let other_acc = |status: Status, limit: Option<crate::model::SessionLimit>| Session { key: "codex:atlas:h1".into(), account: "atlas".into(), limit, ..rev(status, 10, 30) };
        r.due(&starts(&[]), &board(vec![stopped.clone(), other_acc(Status::Working, None)]), NOW);
        let jobs = r.due(&starts(&[]), &board(vec![stopped.clone(), other_acc(Status::Error, Some(lim.clone()))]), NOW);
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].stopped && matches!(jobs[0].notes[0].news, News::Limited { ref account, .. } if account == "atlas"));

        let mut r = Reporter::default();
        let same_acc = |status: Status, limit: Option<crate::model::SessionLimit>| Session { key: "claude:claude:h2".into(), account: stopped.account.clone(), limit, ..rev(status, 10, 30) };
        r.due(&starts(&[]), &board(vec![stopped.clone(), same_acc(Status::Working, None)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), same_acc(Status::Error, Some(lim))]), NOW).is_empty(), "same account is exhausted");

        // Waiting on user (`OnUser`) and stuck start (`Unstarted`) don't wake a stopped parent:
        // they already show in Needs you for the user to answer.
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Working, 10, 20)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Needs, 10, 30)]), NOW).is_empty());

        let stuck = Pending { from: BOSS.into(), how: OriginHow::Started, lane: "/r/app".into(), account: "codex".into(), at: NOW - 4 * 60_000, helper: true, report: true, opens: Some("Check tests".into()), terminal: true, incognito: false };
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[stuck.clone()]), &board(vec![stopped.clone()]), NOW - SCREEN_WAIT_MS).is_empty());
        assert!(r.due(&starts(&[stuck]), &board(vec![stopped.clone()]), NOW).is_empty());

        // Held `OnUser` drops if the parent stops during gather, while held `Ended` stays and wakes it.
        let other = |status: Status| Session { key: "codex:codex:kestrel".into(), title: "Check docs".into(), ..rev(status, 10, 20) };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Needs, 10, 30), other(Status::Working)]), NOW).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Needs, 10, 30), other(Status::Working)]), NOW + GATHER_MS).is_empty());

        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW).is_empty());
        let jobs = r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW + GATHER_MS);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].stopped, news(&jobs)), (true, vec![(BOSS.to_string(), News::Ended)]));

        // Archived (or marked done), flagged, and remote parents are never woken.
        for blocked in [
            Session { archived: true, ..stopped.clone() },
            Session { flagged: true, ..stopped.clone() },
        ] {
            let mut r = Reporter::default();
            r.due(&starts(&[]), &board(vec![blocked.clone(), rev(Status::Working, 10, 20)]), NOW);
            assert!(r.due(&starts(&[]), &board(vec![blocked, rev(Status::Idle, 10, 40)]), NOW).is_empty());
        }
        let mut remote_lane = crate::fixtures::lane("/r/other", vec![stopped]);
        remote_lane.device = Some(crate::model::DeviceTag { name: "Studio".into(), short: "st".into(), color: "blue".into(), online: true, last_seen: None });
        let mut remote = Board { lanes: vec![remote_lane, crate::fixtures::lane("/r/app", vec![rev(Status::Working, 10, 20)])], ..Board::default() };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &remote, NOW);
        remote.lanes[1].sessions[0] = rev(Status::Idle, 10, 40);
        assert!(r.due(&starts(&[]), &remote, NOW).is_empty());
    }

    /// Two reporting helpers ending close together wake a stopped parent once, in one message,
    /// rather than resuming it once per helper.
    #[test]
    fn a_stopped_parent_is_woken_once_for_gathered_helper_news() {
        let stopped = Session { live: false, ..boss(Status::Idle) };
        let other = |status: Status| Session { key: "codex:codex:kestrel".into(), title: "Fix the docs".into(), ..rev(status, 10, 20) };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        // First ends while the second works: held for gathering.
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW).is_empty());
        assert_eq!(r.wake(), Some(NOW + GATHER_MS));
        // Second ends within GATHER_MS: one job, one resume, both notes.
        let jobs = r.due(&starts(&[]), &board(vec![stopped, rev(Status::Idle, 10, 40), other(Status::Idle)]), NOW + 15_000);
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].stopped);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended), (BOSS.to_string(), News::Ended)]);
    }

    /// Resuming a stopped parent as a copy (Claude Code background jobs) archives the old parent
    /// (`hand_over`), moves owed news and incoming helper events to the copy, waits until the copy
    /// appears on the board, and then delivers to the copy without resuming again. A skipped send
    /// (unreachable or archived meanwhile) raises no notice and doesn't mark unseen starts told.
    #[test]
    fn resuming_a_stopped_parent_as_a_copy_hands_over_and_routes_later_news_to_the_copy() {
        const COPY: &str = "claude:claude:boss-copy";
        let stopped = Session { live: false, ..boss(Status::Idle) };
        let other = |status: Status, parent: &str| Session {
            key: "codex:codex:kestrel".into(),
            title: "Check docs".into(),
            helper: Some(Helper { parent: Some(parent.into()), pr: None, report: true, yours: false }),
            ..rev(status, 10, 20)
        };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Working, 10, 20), other(Status::Working, BOSS)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40), other(Status::Working, BOSS)]), NOW).is_empty());
        let jobs = r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40), other(Status::Working, BOSS)]), NOW + GATHER_MS);
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].stopped);

        // Second helper finishes while the resume is in flight.
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40), other(Status::Idle, BOSS)]), NOW + GATHER_MS + 1_000).is_empty());

        let (engine, archived) = Handle::for_tests_archiving(board(vec![stopped.clone()]));
        let reporter = Mutex::new(r);
        let mut marked = Vec::new();
        send_all_with(
            &engine,
            &reporter,
            jobs,
            |_| Ok(Delivered::Sent(Some((BOSS.into(), COPY.into())))),
            |n: &Note| marked.push(n.helper.clone()),
            || NOW + GATHER_MS + 2_000,
        );
        assert_eq!(*archived.lock().unwrap(), vec![(BOSS.to_string(), true)]);
        assert!(marked.is_empty());

        // Before the copy shows on the board (and with old parent archived), the second helper's
        // news is held for the copy, not dropped or sent prematurely.
        let archived_old = Session { archived: true, ..stopped };
        let mut r = reporter.into_inner().unwrap();
        assert!(r.due(&starts(&[]), &board(vec![archived_old.clone(), rev(Status::Idle, 10, 40), other(Status::Idle, BOSS)]), NOW + GATHER_MS + 3_000).is_empty());

        // Once the copy appears live on the board, it gets the held news directly (`stopped: false`).
        let live_copy = Session { key: COPY.into(), ..boss(Status::Idle) };
        let jobs = r.due(&starts(&[]), &board(vec![archived_old, live_copy, rev(Status::Idle, 10, 40), other(Status::Idle, COPY)]), NOW + GATHER_MS + 4_000);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].session.as_str(), jobs[0].stopped), (COPY, false));
        assert_eq!(jobs[0].notes.len(), 1);
        assert_eq!(jobs[0].notes[0].helper, "codex:codex:kestrel");

        // A skipped send (e.g. parent can't be resumed out of sight) doesn't mark unseen told
        // and leaves the unseen start eligible if the parent later reopens.
        let mut store = Store::default();
        store.sessions.insert("claude:northwind:gone".into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true });
        let skipped_parent = Session { live: false, ..boss(Status::Idle) };
        let reporter = Mutex::new(Reporter::default());
        let jobs = reporter.lock().unwrap().due(&store, &board(vec![skipped_parent.clone()]), NOW + UNSEEN_MS);
        let (engine, _) = Handle::for_tests_archiving(board(vec![skipped_parent]));
        let mut marked = Vec::new();
        send_all_with(&engine, &reporter, jobs, |_| Ok(Delivered::Skipped), |n: &Note| marked.push(n.helper.clone()), || NOW + UNSEEN_MS);
        assert!(marked.is_empty());
        let reopened = reporter.lock().unwrap().due(&store, &board(vec![boss(Status::Idle)]), NOW + UNSEEN_MS + 60_000);
        assert_eq!(news(&reopened), [(BOSS.to_string(), News::Unseen { account: "northwind".into(), minutes: 11 })]);
    }

    /// Finding 1 (PR #142 review): a boundary-protected helper entering `OnUser` while its
    /// parent's resumed copy isn't on the board yet must not leak its excerpt to a copy outside
    /// the boundary group (`boundary::may_read` treats `None` as a human reader).
    #[test]
    fn a_boundary_helper_waiting_before_copy_appears_omits_its_excerpt() {
        const COPY: &str = "claude:claude:boss-copy";
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "northwind".into(),
            accounts: vec!["atlas".into()],
            ..Default::default()
        });
        let helper = |status: Status, activity: i64| Session {
            key: "codex:atlas:secret".into(),
            account: "atlas".into(),
            excerpt: Some("Run secret deploy command?".into()),
            ..rev(status, 10, activity)
        };
        let mut r = Reporter { load_cfg: Some(Arc::new(move || Some(cfg.clone()))), ..Reporter::default() };
        let stopped = Session { live: false, ..boss(Status::Idle) };
        r.due(&starts(&[]), &board(vec![stopped.clone(), helper(Status::Working, 20)]), NOW);
        r.went_on_as(BOSS, COPY, NOW + 1_000);
        // Copy isn't on the board yet while the protected helper enters `Needs`.
        let archived_old = Session { archived: true, ..stopped };
        assert!(r.due(&starts(&[]), &board(vec![archived_old.clone(), helper(Status::Needs, 30)]), NOW + 2_000).is_empty());
        // Once the outside-group copy appears, the delivered report omits the excerpt.
        let copy = Session { key: COPY.into(), account: "claude".into(), ..boss(Status::Idle) };
        let jobs = r.due(&starts(&[]), &board(vec![archived_old, copy, helper(Status::Needs, 30)]), NOW + 3_000);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].session.as_str(), news(&jobs)), (COPY, vec![(COPY.to_string(), News::OnUser(None))]));
    }

    /// Finding 3 (PR #142 review) & PR #143 review: an external move (e.g. a PR nudge or direct
    /// send resuming the parent as a copy while helper news is gathering) transfers queued notes to
    /// the copy across the intermediate `"handover"` board before the copy appears on the board,
    /// and routes incoming helper events and `at_work` to the copy as well.
    #[test]
    fn queued_notes_follow_an_external_move_during_gather() {
        const COPY: &str = "claude:claude:boss-copy";
        let other = |status: Status, parent: &str| Session {
            key: "codex:codex:kestrel".into(),
            title: "Check docs".into(),
            helper: Some(Helper { parent: Some(parent.into()), pr: None, report: true, yours: false }),
            ..rev(status, 10, 20)
        };
        let third = |status: Status, parent: &str| Session {
            key: "codex:codex:atlas".into(),
            title: "Check lint".into(),
            helper: Some(Helper { parent: Some(parent.into()), pr: None, report: true, yours: false }),
            ..rev(status, 10, 20)
        };
        let mut r = Reporter::default();
        let stopped = Session { live: false, ..boss(Status::Idle) };
        r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Working, 10, 20), other(Status::Working, BOSS), third(Status::Working, BOSS)]), NOW);
        // Helper 1 finishes during gather while Helper 2 and 3 are still working.
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40), other(Status::Working, BOSS), third(Status::Working, BOSS)]), NOW).is_empty());
        // External resume moves BOSS -> COPY and archives BOSS, publishing the intermediate
        // `"handover"` board before COPY appears on the board. Helper 3 also finishes on that board.
        let mut store = Store::default();
        store.record_move(BOSS, COPY, NOW + 5_000, None);
        let archived_old = Session { archived: true, ..stopped };
        assert!(
            r.due(&store, &board(vec![archived_old.clone(), rev(Status::Idle, 10, 40), other(Status::Working, BOSS), third(Status::Idle, BOSS)]), NOW + 6_000).is_empty(),
            "held across intermediate handover board until copy appears"
        );
        // Once COPY appears live while Helper 2 is still working (still pointing to BOSS on a
        // pre-apply_origins wake board), `at_work` still holds until GATHER_MS.
        let live_copy = Session { key: COPY.into(), ..boss(Status::Idle) };
        assert!(
            r.due(&store, &board(vec![archived_old.clone(), live_copy.clone(), rev(Status::Idle, 10, 40), other(Status::Working, BOSS), third(Status::Idle, BOSS)]), NOW + 10_000).is_empty(),
            "at_work follows external move to copy"
        );
        // At GATHER_MS, COPY receives both Helper 1's and Helper 3's Ended notes in one job.
        let jobs = r.due(&store, &board(vec![archived_old, live_copy, rev(Status::Idle, 10, 40), other(Status::Working, COPY), third(Status::Idle, COPY)]), NOW + GATHER_MS);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].session.as_str(), jobs[0].stopped, news(&jobs)), (COPY, false, vec![(COPY.to_string(), News::Ended), (COPY.to_string(), News::Ended)]));
    }

    /// Finding 4 (PR #142 review): a stopped parent that `tell_waking` cannot reach unattended
    /// (e.g. a Claude app session) must not settle an unseen start, so reopening the parent later
    /// with the same reporter still delivers the unseen report.
    #[test]
    fn unreachable_stopped_parent_does_not_settle_unseen_start_and_hears_once_reopened() {
        let mut store = Store::default();
        store.sessions.insert("claude:northwind:gone".into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true });
        let mut r = Reporter { reaches_stopped: Some(Arc::new(|_| false)), ..Reporter::default() };
        let stopped = Session { live: false, ..boss(Status::Idle) };
        assert!(r.due(&store, &board(vec![stopped]), NOW + UNSEEN_MS).is_empty());
        // User reopens the parent within the reporting window: the same reporter now delivers it.
        let jobs = r.due(&store, &board(vec![boss(Status::Idle)]), NOW + UNSEEN_MS + 60_000);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Unseen { account: "northwind".into(), minutes: 11 })]);
    }

    /// Finding 5 (PR #142 review): after a handover, a helper that still sends its final report to
    /// the original parent key (which chatter records under the requested key) must not trigger a
    /// redundant `News::Ended`, and unchanged helpers must not scan the chatter log.
    #[test]
    fn reported_checks_original_starter_after_handover_and_only_on_ended() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        const COPY: &str = "claude:claude:boss-copy";
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = calls.clone();
        let mut r = Reporter {
            last_sent: Some(Arc::new(move |from: &str, to: &str| {
                calls_ref.fetch_add(1, Ordering::SeqCst);
                (from == REV && to == BOSS).then_some(35)
            })),
            ..Reporter::default()
        };
        let mut store = Store::default();
        store.sessions.insert(REV.into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW - 10_000, helper: true, report: true, known: true });
        store.record_move(BOSS, COPY, NOW - 5_000, None);
        let copy = Session { key: COPY.into(), ..boss(Status::Idle) };
        let helper = |status: Status, activity: i64| Session {
            helper: Some(Helper { parent: Some(COPY.into()), pr: None, report: true, yours: false }),
            ..rev(status, 10, activity)
        };
        assert!(r.due(&store, &board(vec![copy.clone(), helper(Status::Working, 20)]), NOW).is_empty());
        assert!(r.due(&store, &board(vec![copy.clone(), helper(Status::Working, 25)]), NOW + 1_000).is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0, "must not scan chatter when no turn ended");
        // Helper ends after messaging BOSS (original starter): suppressed.
        assert!(r.due(&store, &board(vec![copy, helper(Status::Idle, 40)]), NOW + 2_000).is_empty());
        assert!(calls.load(Ordering::SeqCst) > 0);

        // Multi-hop handover (BOSS -> COPY1 -> COPY2): helper replied to intermediate leg COPY1.
        const COPY1: &str = "claude:claude:boss-copy-1";
        const COPY2: &str = "claude:claude:boss-copy-2";
        let mut r2 = Reporter {
            last_sent: Some(Arc::new(|from: &str, to: &str| (from == REV && to == COPY1).then_some(35))),
            ..Reporter::default()
        };
        let mut chain_store = Store::default();
        chain_store.sessions.insert(REV.into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW - 20_000, helper: true, report: true, known: true });
        chain_store.record_move(BOSS, COPY1, NOW - 10_000, None);
        chain_store.record_move(COPY1, COPY2, NOW - 5_000, None);
        let copy2 = Session { key: COPY2.into(), ..boss(Status::Idle) };
        let helper2 = |status: Status, activity: i64| Session {
            helper: Some(Helper { parent: Some(COPY2.into()), pr: None, report: true, yours: false }),
            ..rev(status, 10, activity)
        };
        assert!(r2.due(&chain_store, &board(vec![copy2.clone(), helper2(Status::Working, 20)]), NOW).is_empty());
        assert!(r2.due(&chain_store, &board(vec![copy2, helper2(Status::Idle, 40)]), NOW + 1_000).is_empty(), "suppressed via intermediate chain leg COPY1");

        // Legacy 2-hop fork-move chain (A -> B -> C in `starts.sessions`, empty `starts.chains`):
        // helper started by A replied to intermediate leg B, which forwards to C.
        const LEG_A: &str = "claude:northwind:leg-a";
        const LEG_B: &str = "codex:atlas:leg-b";
        const LEG_C: &str = "claude:kestrel:leg-c";
        let mut r3 = Reporter {
            last_sent: Some(Arc::new(|from: &str, to: &str| (from == REV && to == LEG_B).then_some(35))),
            ..Reporter::default()
        };
        let mut legacy = Store::default();
        legacy.sessions.insert(REV.into(), Entry { from: LEG_A.into(), how: OriginHow::Started, at: NOW - 30_000, helper: true, report: true, known: true });
        legacy.sessions.insert(LEG_B.into(), Entry { from: LEG_A.into(), how: OriginHow::Fork, at: NOW - 20_000, helper: false, report: false, known: true });
        legacy.sessions.insert(LEG_C.into(), Entry { from: LEG_B.into(), how: OriginHow::Fork, at: NOW - 10_000, helper: false, report: false, known: true });
        let leg_c = Session { key: LEG_C.into(), account: "kestrel".into(), ..boss(Status::Idle) };
        let helper3 = |status: Status, activity: i64| Session {
            helper: Some(Helper { parent: Some(LEG_C.into()), pr: None, report: true, yours: false }),
            ..rev(status, 10, activity)
        };
        assert!(r3.due(&legacy, &board(vec![leg_c.clone(), helper3(Status::Working, 20)]), NOW).is_empty());
        assert!(r3.due(&legacy, &board(vec![leg_c, helper3(Status::Idle, 40)]), NOW + 1_000).is_empty(), "suppressed via legacy intermediate leg LEG_B");
    }

    /// Finding 1 (PR #144 review): an in-flight job whose parent is archived by an external
    /// handover before `deliver` runs is deferred onto the pending copy (not skipped and lost),
    /// and delivered once when the copy appears on the board.
    #[test]
    fn in_flight_job_deferred_across_intermediate_handover_board_delivers_once_to_copy() {
        const COPY: &str = "claude:claude:boss-copy";
        let mut r = Reporter::default();
        let stopped = Session { live: false, ..boss(Status::Idle) };
        r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Working, 10, 20)]), NOW);
        let jobs = r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40)]), NOW);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].session, BOSS);

        // External handover archives BOSS and publishes the intermediate board before `deliver`
        // runs and before COPY appears on the board.
        let mut store = Store::default();
        store.record_move(BOSS, COPY, NOW + 1_000, None);
        let archived_old = Session { archived: true, ..stopped };
        let mid_board = board(vec![archived_old.clone(), rev(Status::Idle, 10, 40)]);
        assert!(r.due(&store, &mid_board, NOW + 1_500).is_empty());

        let plan = plan_delivery(&store, &mid_board, None, &jobs[0], NOW + 2_000);
        assert_eq!(plan, DeliveryPlan::Defer(COPY.to_string()));

        let (engine, archived) = Handle::for_tests_archiving(mid_board.clone());
        let reporter = Mutex::new(r);
        let mut marked = Vec::new();
        send_all_with(
            &engine,
            &reporter,
            jobs,
            |j| match plan_delivery(&store, &mid_board, None, j, NOW + 2_000) {
                DeliveryPlan::Defer(dest) => Ok(Delivered::Deferred(dest)),
                _ => panic!("expected deferral"),
            },
            |n: &Note| marked.push(n.helper.clone()),
            || NOW + 2_000,
        );
        assert!(archived.lock().unwrap().is_empty(), "external handover already happened");
        assert!(marked.is_empty());

        // Still held while COPY hasn't appeared; delivered once as soon as COPY is live.
        let mut r = reporter.into_inner().unwrap();
        assert!(r.due(&store, &mid_board, NOW + 3_000).is_empty());
        let live_copy = Session { key: COPY.into(), ..boss(Status::Idle) };
        let copy_board = board(vec![archived_old, live_copy, rev(Status::Idle, 10, 40)]);
        let delivered = r.due(&store, &copy_board, NOW + 4_000);
        assert_eq!(delivered.len(), 1);
        assert_eq!((delivered[0].session.as_str(), delivered[0].stopped, news(&delivered)), (COPY, false, vec![(COPY.to_string(), News::Ended)]));
        assert!(!r.told(&delivered[0], true, NOW + 4_500));
        assert!(r.due(&store, &copy_board, NOW + 5_000).is_empty(), "delivered once");

        // A superseded unresolved chain [A, B] must not override a newer live chain [A, C] or a
        // newer move-back [A, D, A].
        const LIVE_C: &str = "claude:claude:boss-c";
        const BACK_D: &str = "codex:atlas:boss-d";
        let mut superseded = Store::default();
        superseded.record_move(BOSS, COPY, NOW + 1_000, None);
        superseded.record_move(BOSS, LIVE_C, NOW + 2_000, None);
        let board_c = board(vec![Session { archived: true, ..boss(Status::Idle) }, Session { key: LIVE_C.into(), ..boss(Status::Idle) }]);
        assert_eq!(pending_handover_head(&superseded, &board_c, BOSS, NOW + 3_000), None);
        let job_a = Job { session: BOSS.into(), notes: vec![Note { helper: REV.into(), title: "Review".into(), news: News::Ended }], stopped: false };
        assert_eq!(
            plan_delivery(&superseded, &board_c, None, &job_a, NOW + 3_000),
            DeliveryPlan::Send { target: LIVE_C.into(), live_or_hosted: true, notes: job_a.notes.clone() }
        );

        let mut move_back = Store::default();
        move_back.record_move(BOSS, COPY, NOW + 1_000, None);
        move_back.record_move(BOSS, BACK_D, NOW + 2_000, None);
        move_back.record_move(BACK_D, BOSS, NOW + 3_000, None);
        let board_back = board(vec![boss(Status::Idle)]);
        assert_eq!(pending_handover_head(&move_back, &board_back, BOSS, NOW + 4_000), None);
    }

    /// Finding 2 (PR #144 review): a boundary-protected `OnUser` excerpt queued before the parent
    /// moves to an outside account is stripped before dispatch in `due` and before send in
    /// `plan_delivery`.
    #[test]
    fn queued_boundary_excerpt_is_stripped_when_parent_moves_to_outside_account() {
        const ORIG: &str = "codex:atlas:boss";
        const OUTSIDE: &str = "claude:claude:boss-outside";
        let mut protected_cfg = crate::config::Config::default();
        protected_cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "northwind".into(),
            accounts: vec!["atlas".into()],
            ..Default::default()
        });
        let cfg_slot: Arc<Mutex<crate::config::Config>> = Arc::new(Mutex::new(crate::config::Config::default()));
        let cfg_ref = cfg_slot.clone();
        let mut r = Reporter { load_cfg: Some(Arc::new(move || Some(cfg_ref.lock().unwrap().clone()))), ..Reporter::default() };

        let parent = |key: &str, account: &str, archived: bool| Session { key: key.into(), account: account.into(), archived, ..boss(Status::Idle) };
        let helper = |status: Status, activity: i64| Session {
            key: "codex:atlas:secret".into(),
            account: "atlas".into(),
            helper: Some(Helper { parent: Some(ORIG.into()), pr: None, report: true, yours: false }),
            excerpt: Some("Run secret deploy?".into()),
            ..rev(status, 10, activity)
        };
        let other = |status: Status| Session {
            key: "codex:atlas:kestrel".into(),
            account: "atlas".into(),
            helper: Some(Helper { parent: Some(ORIG.into()), pr: None, report: true, yours: false }),
            ..rev(status, 10, 20)
        };
        // Helper enters `OnUser` while `ORIG` is authorized, queuing `OnUser(Some(excerpt))` during gather.
        r.due(&starts(&[]), &board(vec![parent(ORIG, "atlas", false), helper(Status::Working, 20), other(Status::Working)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![parent(ORIG, "atlas", false), helper(Status::Needs, 30), other(Status::Working)]), NOW).is_empty());
        assert!(matches!(r.owed.get(ORIG).and_then(|o| o.notes.get("codex:atlas:secret")), Some(Note { news: News::OnUser(Some(_)), .. })));

        // Enable the boundary group and move parent to an outside account across an intermediate board.
        *cfg_slot.lock().unwrap() = protected_cfg.clone();
        let mut store = Store::default();
        store.record_move(ORIG, OUTSIDE, NOW + 5_000, None);
        assert!(r.due(&store, &board(vec![parent(ORIG, "atlas", true), helper(Status::Needs, 30), other(Status::Working)]), NOW + 6_000).is_empty());

        // When OUTSIDE appears and GATHER_MS elapses, `due` strips the unauthorized excerpt.
        let jobs = r.due(&store, &board(vec![parent(ORIG, "atlas", true), parent(OUTSIDE, "claude", false), helper(Status::Needs, 30), other(Status::Working)]), NOW + GATHER_MS);
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].session.as_str(), news(&jobs)), (OUTSIDE, vec![(OUTSIDE.to_string(), News::OnUser(None))]));

        // `plan_delivery` also strips an unauthorized excerpt if a job was already dispatched before the move.
        let stale_job = Job {
            session: ORIG.into(),
            notes: vec![Note { helper: "codex:atlas:secret".into(), title: "Review".into(), news: News::OnUser(Some("Run secret deploy?".into())) }],
            stopped: false,
        };
        let after_move = board(vec![parent(ORIG, "atlas", true), parent(OUTSIDE, "claude", false), helper(Status::Needs, 30)]);
        assert_eq!(
            plan_delivery(&store, &after_move, Some(&protected_cfg), &stale_job, NOW + GATHER_MS),
            DeliveryPlan::Send {
                target: OUTSIDE.into(),
                live_or_hosted: true,
                notes: vec![Note { helper: "codex:atlas:secret".into(), title: "Review".into(), news: News::OnUser(None) }],
            }
        );
    }

    /// Finding 3 (PR #144 review): if an unseen start is queued on an intermediate handover board
    /// and the copy then appears stopped with resumes disabled, pruning the undelivered note
    /// clears `settled_starts` so reopening the copy later still delivers the unseen report.
    #[test]
    fn pruned_undelivered_unseen_note_stays_eligible_when_copy_reopens() {
        const COPY: &str = "claude:claude:boss-copy";
        let mut store = Store::default();
        store.sessions.insert("claude:northwind:gone".into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true });
        store.record_move(BOSS, COPY, NOW + UNSEEN_MS - 1_000, None);
        let archived_old = Session { live: false, archived: true, ..boss(Status::Idle) };
        let mut r = Reporter::default();
        // Start crosses UNSEEN_MS on the intermediate board (COPY not yet on the board): queued
        // under COPY via `waited_for`.
        assert!(r.due(&store, &board(vec![archived_old.clone()]), NOW + UNSEEN_MS).is_empty());
        assert!(r.settled_starts.contains("claude:northwind:gone"));

        // COPY appears stopped with resumes disabled: `owed.retain` prunes the undelivered note
        // and clears `settled_starts`.
        let mut no_resume = board(vec![archived_old.clone(), Session { key: COPY.into(), live: false, ..boss(Status::Idle) }]);
        no_resume.sessions.resume_for_sessions_it_started = false;
        no_resume.sessions.resume_for_any_session = false;
        assert!(r.due(&store, &no_resume, NOW + UNSEEN_MS + 10_000).is_empty());
        assert!(!r.settled_starts.contains("claude:northwind:gone"));

        // User reopens COPY within the reporting window: the unseen report is delivered.
        let reopened = board(vec![archived_old, Session { key: COPY.into(), ..boss(Status::Idle) }]);
        let jobs = r.due(&store, &reopened, NOW + UNSEEN_MS + 60_000);
        assert_eq!(news(&jobs), [(COPY.to_string(), News::Unseen { account: "northwind".into(), minutes: 11 })]);
    }

    /// Finding 6 (PR #142 review): when an `Ended` note is gathering for a stopped parent and that
    /// helper starts a new turn and enters `OnUser` before `GATHER_MS`, the newer event clears the
    /// obsolete `Ended` note rather than waking the stopped parent with a stale finish claim.
    #[test]
    fn a_newer_non_waking_event_clears_a_queued_ended_note_for_a_stopped_parent() {
        let stopped = Session { live: false, ..boss(Status::Idle) };
        let other = |status: Status| Session { key: "codex:codex:kestrel".into(), title: "Check docs".into(), ..rev(status, 10, 20) };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        // Helper 1 finishes while Helper 2 works: `Ended` queued for gathering.
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Idle, 10, 40), other(Status::Working)]), NOW).is_empty());
        // Helper 1 starts a new turn and hits a permission prompt (`OnUser`), which doesn't wake a
        // stopped parent and supersedes the older `Ended` note.
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Working, 50, 55), other(Status::Working)]), NOW + 10_000).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![stopped.clone(), rev(Status::Needs, 50, 60), other(Status::Working)]), NOW + 20_000).is_empty());
        // When `GATHER_MS` elapses, nothing wakes the stopped parent with the stale `Ended`.
        assert!(r.due(&starts(&[]), &board(vec![stopped, rev(Status::Needs, 50, 60), other(Status::Working)]), NOW + GATHER_MS).is_empty());
    }

    #[test]
    fn a_queued_ended_note_is_dropped_when_the_helper_starts_another_turn() {
        let mut r = Reporter::default();
        // Parent waits on the user while helper finishes turn 1.
        r.due(&starts(&[]), &board(vec![boss(Status::Needs), rev(Status::Working, 10, 20)]), NOW);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Needs), rev(Status::Idle, 10, 40)]), NOW + 1_000).is_empty());
        // Helper starts turn 2 before the parent is free.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Needs), rev(Status::Working, 50, 55)]), NOW + 2_000).is_empty());
        // Parent becomes free while helper is working on turn 2: stale turn-1 `Ended` is dropped
        // instead of pointing `session wait` at the live turn.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 50, 55)]), NOW + 3_000).is_empty());
        // Once turn 2 ends, the fresh `Ended` is delivered.
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 50, 80)]), NOW + 4_000);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
    }

    #[test]
    fn a_helper_taken_over_by_the_user_stops_reporting_until_taken_back() {
        let yours = |s: Session| Session {
            helper: s.helper.map(|h| Helper { yours: true, ..h }),
            ..s
        };
        let other = |status: Status| Session { key: "codex:codex:other".into(), title: "Other".into(), ..rev(status, 10, 20) };

        // 1. Taken over while working: neither its turn end nor a wait on the user reports, and
        //    its working state doesn't delay gathering for a sibling reporting helper.
        let mut r = Reporter::default();
        r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 10, 20), other(Status::Working)]), NOW);
        let jobs = r.due(&starts(&[]), &board(vec![boss(Status::Idle), yours(rev(Status::Working, 10, 25)), other(Status::Idle)]), NOW + 1_000);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)], "sibling reports at once without waiting on taken-over helper");
        r.told(&jobs[0], true, NOW + 1_000);
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), yours(rev(Status::Idle, 10, 40)), other(Status::Idle)]), NOW + 2_000).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), yours(rev(Status::Needs, 50, 60)), other(Status::Idle)]), NOW + 3_000).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), yours(rev(Status::Idle, 50, 70)), other(Status::Idle)]), NOW + 4_000).is_empty());

        // When an agent takes it back without starting a new turn, the user's finished turn isn't
        // reported; once a new turn runs and finishes, reporting resumes.
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 50, 70), other(Status::Idle)]), NOW + 5_000).is_empty());
        assert!(r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Working, 80, 85), other(Status::Idle)]), NOW + 6_000).is_empty());
        let resumed = r.due(&starts(&[]), &board(vec![boss(Status::Idle), rev(Status::Idle, 80, 95), other(Status::Idle)]), NOW + 7_000);
        assert_eq!(news(&resumed), [(BOSS.to_string(), News::Ended)]);

        // 2. A queued `Ended` note is dropped if the user takes over the helper before delivery.
        let mut r2 = Reporter::default();
        r2.due(&starts(&[]), &board(vec![boss(Status::Needs), rev(Status::Working, 10, 20)]), NOW);
        assert!(r2.due(&starts(&[]), &board(vec![boss(Status::Needs), rev(Status::Idle, 10, 40)]), NOW + 1_000).is_empty());
        assert!(r2.due(&starts(&[]), &board(vec![boss(Status::Idle), yours(rev(Status::Idle, 10, 40))]), NOW + 2_000).is_empty());
    }

    #[test]
    fn what_a_helper_says_to_an_earlier_session_of_a_bots_goes_to_the_bot() {
        let store = Store::default();
        let job = Job { session: "claude:claude:old".into(), notes: vec![Note { helper: REV.into(), title: "Review".into(), news: News::Ended }], stopped: false };
        let mut b = board(vec![rev(Status::Idle, 10, 40)]);
        assert_eq!(plan_delivery(&store, &b, None, &job, NOW), DeliveryPlan::Skip, "a session that's gone and no bot's");
        let past = crate::schedules::PastSession { key: "claude:claude:old".into(), n: 1, ..Default::default() };
        b.bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), ..crate::bots::Bot::default() }, past: vec![past], ..Default::default() }];
        assert_eq!(plan_delivery(&store, &b, None, &job, NOW), DeliveryPlan::Bot { bot: "b-1".into(), notes: job.notes.clone() });
        // What it no longer has to say, it doesn't: archived since.
        let mut archived = rev(Status::Idle, 10, 40);
        archived.archived = true;
        let gone = Board { lanes: vec![crate::fixtures::lane("/r/app", vec![archived])], bots: b.bots.clone(), ..Board::default() };
        assert_eq!(plan_delivery(&store, &gone, None, &job, NOW), DeliveryPlan::Skip);
    }

    /// A bot's session marked done before another took over: what its helpers say is still owed,
    /// and goes to the bot, which starts a session for it.
    #[test]
    fn a_helpers_report_waits_for_restore_without_waking_an_archived_bot() {
        let mut r = Reporter::default();
        let mut b = board(vec![rev(Status::Working, 10, 20)]);
        b.bots.push(crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), archived_at: Some(NOW), ..Default::default() },
            kept: Some(BOSS.into()), ..Default::default()
        });
        assert!(r.due(&starts(&[]), &b, NOW).is_empty());
        b.lanes = board(vec![rev(Status::Idle, 10, 40)]).lanes;
        assert!(r.due(&starts(&[]), &b, NOW).is_empty());
        b.bots[0].bot.archived_at = None;
        let jobs = r.due(&starts(&[]), &b, NOW + 1);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
        b.bots[0].bot.archived_at = Some(NOW + 2);
        assert_eq!(plan_delivery(&Store::default(), &b, None, &jobs[0], NOW + 2), DeliveryPlan::Defer(BOSS.into()));
    }

    #[test]
    fn a_helper_of_a_bots_session_marked_done_reports_to_the_bot() {
        let done = Session { archived: true, live: false, ..boss(Status::Idle) };
        let bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), ..crate::bots::Bot::default() }, kept: Some(BOSS.into()), ..Default::default() }];
        // As boards are published: archived sessions off them (publish.rs).
        let published = |sessions: Vec<Session>, bots: Vec<crate::bots::Item>| {
            let mut b = Board { bots, ..board(sessions) };
            crate::archived::ArchivedIndex::extract(&mut b);
            b
        };
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[]), &published(vec![done.clone(), rev(Status::Working, 10, 20)], bots.clone()), NOW).is_empty());
        let now_done = published(vec![done.clone(), rev(Status::Idle, 10, 40)], bots.clone());
        assert!(now_done.session(BOSS).is_none());
        let jobs = r.due(&starts(&[]), &now_done, NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
        assert_eq!(plan_delivery(&Store::default(), &now_done, None, &jobs[0], NOW), DeliveryPlan::Bot { bot: "b-1".into(), notes: jobs[0].notes.clone() });
        // A helper's start that stuck, or whose session never showed, is the bot's to hear of too.
        let only_done = published(vec![done.clone()], bots.clone());
        let stuck = Pending { from: BOSS.into(), how: OriginHow::Started, lane: "/r/app".into(), account: "codex".into(), at: NOW - 4 * 60_000, helper: true, report: true, opens: Some("Review the branch".into()), terminal: true, incognito: false };
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[stuck.clone()]), &only_done, NOW - SCREEN_WAIT_MS).is_empty());
        assert!(matches!(news(&r.due(&starts(&[stuck]), &only_done, NOW))[..], [(_, News::Unstarted { .. })]));
        let mut store = Store::default();
        store.sessions.insert("claude:claude2:gone".into(), Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true });
        assert_eq!(news(&Reporter::default().due(&store, &only_done, NOW + UNSEEN_MS)), [(BOSS.to_string(), News::Unseen { account: "claude2".into(), minutes: 10 })]);
        // No bot's, a session marked done is told nothing.
        let mut r = Reporter::default();
        r.due(&starts(&[]), &published(vec![done.clone(), rev(Status::Working, 10, 20)], Vec::new()), NOW);
        assert!(r.due(&starts(&[]), &published(vec![done, rev(Status::Idle, 10, 40)], Vec::new()), NOW).is_empty());
    }

    /// An existing session attached under a bot with no live session yet (`parent = "bot:<id>"`)
    /// still reports its ended turn to the bot (starting a session via `DeliveryPlan::Bot`), and a
    /// follow-up reply to an already-idle helper reports its new turn end too.
    #[test]
    fn attached_helper_under_stand_in_bot_reports_to_bot_and_user_follow_up_still_reports() {
        let stand_in = crate::bots::stand_in_key("b-1");
        let bot_item = crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), ..Default::default() }, ..Default::default() };
        let attached = |status: Status, prompt: i64, act: i64| Session {
            helper: Some(crate::model::Helper { parent: Some(stand_in.clone()), pr: None, report: true, yours: false }),
            ..rev(status, prompt, act)
        };
        let b1 = Board { bots: vec![bot_item.clone()], ..board(vec![attached(Status::Idle, 10, 20)]) };
        let mut r = Reporter::default();
        assert!(r.due(&starts(&[]), &b1, NOW).is_empty(), "first seen only noted");
        // User sends a follow-up to the idle helper (stays yours: false under Option A) and it finishes.
        let b2 = Board { bots: vec![bot_item], ..board(vec![attached(Status::Idle, 30, 50)]) };
        let jobs = r.due(&starts(&[]), &b2, NOW);
        assert_eq!(news(&jobs), [(stand_in.clone(), News::Ended)]);
        assert_eq!(plan_delivery(&Store::default(), &b2, None, &jobs[0], NOW), DeliveryPlan::Bot { bot: "b-1".into(), notes: jobs[0].notes.clone() });
    }

    #[test]
    fn news_for_a_session_goes_to_it_its_copy_or_its_bot() {
        let stopped = Session { live: false, ..boss(Status::Idle) };
        let on = |s: Session| board(vec![s]);
        let empty = crate::archived::ArchivedIndex::default();
        let route_of = |b: &Board, copy: bool, resumes: bool| match route(b, &empty, BOSS, copy, |_| resumes) {
            Route::Runs => "Runs",
            Route::Resumes(_) => "Resumes",
            Route::Copy => "Copy",
            Route::Bot(_) => "Bot",
            Route::Nowhere => "Nowhere",
        };
        assert_eq!(route_of(&on(boss(Status::Idle)), false, false), "Runs");
        assert_eq!(route_of(&on(Session { hosted: true, ..stopped.clone() }), false, false), "Runs", "hosted by Codealong");
        assert_eq!(route_of(&on(stopped.clone()), false, true), "Resumes");
        assert_eq!(route_of(&on(stopped.clone()), false, false), "Nowhere", "stopped, not to be resumed");
        let mut elsewhere = on(boss(Status::Idle));
        elsewhere.lanes[0].device = Some(crate::model::DeviceTag { name: "Studio".into(), short: "st".into(), color: "blue".into(), online: true, last_seen: None });
        assert_eq!(route_of(&elsewhere, false, true), "Nowhere", "another Mac's");
        let none = board(Vec::new());
        assert_eq!(route_of(&none, true, false), "Copy", "a copy not shown yet");
        assert_eq!(route_of(&none, false, false), "Nowhere", "gone, no bot's");
        let bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), ..crate::bots::Bot::default() }, kept: Some(BOSS.into()), ..Default::default() }];
        let bots_gone = Board { bots: bots.clone(), ..board(Vec::new()) };
        assert_eq!(route_of(&bots_gone, false, false), "Bot", "a bot's, done with");
        assert_eq!(route_of(&bots_gone, true, false), "Copy", "a bot's copy not shown yet");
        let archived = Board { bots, ..on(Session { archived: true, ..boss(Status::Idle) }) };
        assert_eq!(route_of(&archived, true, false), "Bot", "a bot's, archived on a board that has it");
        // An unarchived live earlier bot session (or its moved copy) still routes to the bot,
        // never back into the superseded session.
        let moved_past_bot = vec![crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), ..crate::bots::Bot::default() },
            session: Some("claude:claude:current".into()),
            kept: Some("claude:claude:current".into()),
            past: vec![crate::schedules::PastSession { key: "claude:claude:past-7".into(), n: 7, ..Default::default() }],
            ..Default::default()
        }];
        let zombie = Session {
            bot: Some(crate::model::SessionBot { id: "b-1".into(), slug: "spotbot".into(), name: "Spotbot".into(), n: 7, current: false, ..Default::default() }),
            ..boss(Status::Idle)
        };
        let on_zombie = Board { bots: moved_past_bot.clone(), ..on(zombie.clone()) };
        assert_eq!(route_of(&on_zombie, false, false), "Bot", "live superseded bot copy routes to the bot");
        // End-to-end: a helper whose parent is a live superseded bot copy (even if that copy is
        // waiting on you) delivers its report to the bot rather than sending to the old copy.
        let mut r = Reporter::default();
        let zombie_waiting = Session { status: Status::Needs, ..zombie };
        let b1 = Board { bots: moved_past_bot.clone(), ..board(vec![zombie_waiting.clone(), rev(Status::Working, 10, 20)]) };
        assert!(r.due(&starts(&[]), &b1, NOW).is_empty());
        let b2 = Board { bots: moved_past_bot, ..board(vec![zombie_waiting, rev(Status::Idle, 10, 40)]) };
        let jobs = r.due(&starts(&[]), &b2, NOW);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Ended)]);
        assert_eq!(plan_delivery(&Store::default(), &b2, None, &jobs[0], NOW), DeliveryPlan::Bot { bot: "b-1".into(), notes: jobs[0].notes.clone() });
    }

    /// A report to the session a bot keeps going, once that has grown past the context cap, goes to
    /// the bot, whose next run starts another session from its notes with it (runner.rs `full`),
    /// rather than to that session, whether it runs, at work or not, or would be resumed. Under the
    /// cap, or where its harness doesn't say, it goes to the session as before.
    #[test]
    fn a_report_to_a_bots_session_grown_past_the_cap_goes_to_the_bot() {
        let bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), ..crate::bots::Bot::default() }, session: Some(BOSS.into()), kept: Some(BOSS.into()), ..Default::default() }];
        let used = |used: Option<u64>, s: Session| Session { context: used.map(|used| crate::model::ContextUse { used, window: Some(1_000_000) }), ..s };
        let on = |s: Session| Board { bots: bots.clone(), ..board(vec![s, rev(Status::Idle, 10, 40)]) };
        let job = Job { session: BOSS.into(), notes: vec![Note { helper: REV.into(), title: "Review".into(), news: News::Ended }], stopped: false };
        let over = Some(crate::bots::CONTEXT_CAP + 1);
        for (why, s) in [("idle", boss(Status::Idle)), ("at work", boss(Status::Working)), ("stopped", Session { live: false, ..boss(Status::Idle) })] {
            let b = on(used(over, s));
            assert_eq!(plan_delivery(&Store::default(), &b, None, &job, NOW), DeliveryPlan::Bot { bot: "b-1".into(), notes: job.notes.clone() }, "{why}");
        }
        for under in [Some(crate::bots::CONTEXT_CAP), None] {
            let b = on(used(under, boss(Status::Idle)));
            assert_eq!(plan_delivery(&Store::default(), &b, None, &job, NOW), DeliveryPlan::Send { target: BOSS.into(), live_or_hosted: true, notes: job.notes.clone() }, "{under:?}");
        }
        // A session that's no bot's goes on whatever its size.
        let plain = board(vec![used(over, boss(Status::Idle)), rev(Status::Idle, 10, 40)]);
        assert!(matches!(plan_delivery(&Store::default(), &plain, None, &job, NOW), DeliveryPlan::Send { .. }));
    }

    /// A bot's session handed over to a copy (a Claude Code background job's resume): its runs
    /// name the copy before the board has it, and the copy is waited for as any session's is,
    /// not taken for a session the bot is done with, which would start it a second one.
    #[test]
    fn a_bots_session_handed_over_to_a_copy_waits_for_the_copy() {
        const COPY: &str = "claude:claude:boss-copy";
        let bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), ..crate::bots::Bot::default() }, kept: Some(COPY.into()), ..Default::default() }];
        let published = |sessions: Vec<Session>| {
            let mut b = Board { bots: bots.clone(), ..board(sessions) };
            crate::archived::ArchivedIndex::extract(&mut b);
            b
        };
        let mut r = Reporter::default();
        r.due(&starts(&[]), &published(vec![boss(Status::Idle), rev(Status::Working, 10, 20)]), NOW);
        let mut store = Store::default();
        store.record_move(BOSS, COPY, NOW + 5_000, None);
        let archived = Session { archived: true, live: false, ..boss(Status::Idle) };
        assert!(r.due(&store, &published(vec![archived.clone(), rev(Status::Idle, 10, 40)]), NOW + 6_000).is_empty(), "held for the copy");
        let shown = published(vec![archived, Session { key: COPY.into(), ..boss(Status::Idle) }, rev(Status::Idle, 10, 40)]);
        let jobs = r.due(&store, &shown, NOW + 7_000);
        assert_eq!(news(&jobs), [(COPY.to_string(), News::Ended)]);
        assert!(matches!(plan_delivery(&store, &shown, None, &jobs[0], NOW + 7_000), DeliveryPlan::Send { ref target, .. } if target == COPY));
    }

    /// A bot's copy that showed, then was marked done or retired by the bot's next session within
    /// `COPY_MS` of its handover, isn't coming back: what its helpers say goes to the bot, not held
    /// for the copy as one still to show is.
    #[test]
    fn a_bots_copy_that_showed_and_went_isnt_waited_for() {
        const COPY: &str = "claude:claude:boss-copy";
        let helper = |status: Status, activity: i64| Session { helper: Some(Helper { parent: Some(COPY.into()), pr: None, report: true, yours: false }), ..rev(status, 10, activity) };
        let past = |k: &str| crate::schedules::PastSession { key: k.into(), n: 1, ..Default::default() };
        let item = |kept: &str, was: Vec<crate::schedules::PastSession>| crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), ..crate::bots::Bot::default() }, kept: Some(kept.into()), past: was, ..Default::default() };
        let published = |sessions: Vec<Session>, bot: crate::bots::Item| {
            let mut b = Board { bots: vec![bot], ..board(sessions) };
            crate::archived::ArchivedIndex::extract(&mut b);
            b
        };
        let mut store = Store::default();
        store.record_move(BOSS, COPY, NOW, None);
        let copy = Session { key: COPY.into(), ..boss(Status::Idle) };
        let gone = Session { archived: true, live: false, ..copy.clone() };
        for (bot, why) in [(item(COPY, Vec::new()), "marked done"), (item("claude:claude:next", vec![past(COPY)]), "retired by the bot's next session")] {
            let mut r = Reporter::default();
            r.due(&store, &published(vec![copy.clone(), helper(Status::Working, 20)], bot.clone()), NOW + 1_000);
            let b = published(vec![gone.clone(), helper(Status::Idle, 40)], bot);
            let jobs = r.due(&store, &b, NOW + 60_000);
            assert_eq!(news(&jobs), [(COPY.to_string(), News::Ended)], "{why}");
            assert!(matches!(plan_delivery(&store, &b, None, &jobs[0], NOW + 60_000), DeliveryPlan::Bot { .. }), "{why}");
        }
    }

    /// News held for a copy that hasn't shown is looked at again once it's waited for no longer,
    /// though no board comes by then.
    #[test]
    fn news_held_for_a_copy_is_looked_at_again_once_its_wait_is_over() {
        const COPY: &str = "claude:claude:boss-copy";
        let mut store = Store::default();
        store.record_move(BOSS, COPY, NOW, None);
        let mut r = Reporter::default();
        r.due(&store, &board(vec![rev(Status::Working, 10, 20)]), NOW + 1_000);
        assert!(r.due(&store, &board(vec![rev(Status::Idle, 10, 40)]), NOW + 2_000).is_empty(), "held for the copy");
        assert_eq!(r.wake(), Some(NOW + COPY_MS));
    }

    /// Whether a bot has a boundary helper's words is said as they go, by its accounts
    /// (`bot_may_read`): with its session done with and off the board, there's no reader to go by
    /// before, which would have them stripped whatever the bot may read.
    #[test]
    fn a_boundary_helpers_words_to_a_bot_are_judged_as_they_go() {
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "northwind".into(),
            accounts: vec!["codex".into()],
            ..Default::default()
        });
        let helper = |status: Status, activity: i64| Session { key: "codex:codex:secret".into(), account: "codex".into(), excerpt: Some("Run the deploy?".into()), ..rev(status, 10, activity) };
        let bots = vec![crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), account: "atlas".into(), ..crate::bots::Bot::default() }, kept: Some(BOSS.into()), ..Default::default() }];
        let done = Session { archived: true, live: false, ..boss(Status::Idle) };
        let published = |sessions: Vec<Session>| {
            let mut b = Board { bots: bots.clone(), ..board(sessions) };
            crate::archived::ArchivedIndex::extract(&mut b);
            b
        };
        let reads = cfg.clone();
        let mut r = Reporter { load_cfg: Some(Arc::new(move || Some(reads.clone()))), ..Reporter::default() };
        r.due(&starts(&[]), &published(vec![done.clone(), helper(Status::Working, 20)]), NOW);
        let asking = published(vec![done, helper(Status::Needs, 30)]);
        let jobs = r.due(&starts(&[]), &asking, NOW);
        assert_eq!(news(&jobs), [], "a bot isn't told its helper waits on you, who see the helper");
        // Told it anyway (a note owed from before), a bot that starts outside the group has it
        // without the words.
        let owed = Job { session: BOSS.into(), notes: vec![Note { helper: "codex:codex:secret".into(), title: "Review".into(), news: News::OnUser(Some("Run the deploy?".into())) }], stopped: false };
        let plan = plan_delivery(&Store::default(), &asking, Some(&cfg), &owed, NOW);
        assert!(matches!(&plan, DeliveryPlan::Bot { notes, .. } if notes[0].news == News::OnUser(None)), "{plan:?}");
    }

    /// What goes to a bot is checked as what goes to a session is: still news, and said only as
    /// far as the account its session is on may read (`auto` or a group, picked as it starts, none).
    #[test]
    fn what_goes_to_a_bot_is_still_news_and_only_what_its_account_may_read() {
        let store = Store::default();
        let past = crate::schedules::PastSession { key: "claude:claude:old".into(), n: 1, ..Default::default() };
        let item = |account: &str| crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), account: account.into(), ..crate::bots::Bot::default() }, past: vec![past.clone()], ..Default::default() };
        let on = |account: &str, helper: Session| Board { bots: vec![item(account)], ..board(vec![helper]) };
        let note = |news: News| Job { session: "claude:claude:old".into(), notes: vec![Note { helper: REV.into(), title: "Review".into(), news }], stopped: false };
        // At work again by the time it would go: no news.
        assert_eq!(plan_delivery(&store, &on("atlas", rev(Status::Working, 50, 55)), None, &note(News::Ended), NOW), DeliveryPlan::Skip);
        // A question from a helper inside a boundary group: its words only for a bot inside it.
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "northwind".into(),
            accounts: vec!["codex".into()],
            ..Default::default()
        });
        let asking = Session { account: "codex".into(), ..rev(Status::Needs, 10, 30) };
        let asked = note(News::OnUser(Some("Allow?".into())));
        let plan = plan_delivery(&store, &on("atlas", asking.clone()), None, &asked, NOW);
        assert!(matches!(&plan, DeliveryPlan::Bot { notes, .. } if notes[0].news == News::OnUser(None)), "no settings to go by: {plan:?}");
        let open = crate::config::Config::default();
        assert_eq!(plan_delivery(&store, &on("atlas", asking.clone()), Some(&open), &asked, NOW), DeliveryPlan::Bot { bot: "b-1".into(), notes: asked.notes.clone() }, "no boundary");
        for account in ["atlas", "auto", "northwind"] {
            let plan = plan_delivery(&store, &on(account, asking.clone()), Some(&cfg), &asked, NOW);
            assert!(matches!(&plan, DeliveryPlan::Bot { notes, .. } if notes[0].news == News::OnUser(None)), "{account}: {plan:?}");
        }
    }

    /// A boundary helper's words reach a bot only where both the session it keeps going and one it
    /// would start may read them, as an orchestrator's (orchestrate.rs `found`).
    #[test]
    fn a_bot_reads_a_boundary_helper_only_where_its_session_and_its_starts_may() {
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "northwind".into(), accounts: vec!["codex".into(), "kestrel".into()], ..Default::default() });
        const CUR: &str = "claude:claude:cur";
        let item = |account: &str, session: Option<&str>| crate::bots::Item { bot: crate::bots::Bot { id: "b-1".into(), account: account.into(), ..crate::bots::Bot::default() }, session: session.map(str::to_string), ..Default::default() };
        let cur_on = |account: &str| board(vec![Session { account: account.into(), ..crate::fixtures::session(CUR) }]);
        let none = board(Vec::new());
        let inside = |_: &str| true;
        let reads = |b: &Board, bot: &crate::bots::Item, helper: &str| bot_may_read(Some(&cfg), b, bot, helper, inside);
        // Starting inside, with no session yet or one inside too; or on the group, each of whose members is.
        assert!(reads(&none, &item("codex", None), "codex"));
        assert!(reads(&cur_on("kestrel"), &item("codex", Some(CUR)), "codex"));
        assert!(reads(&none, &item("northwind", None), "codex"));
        // Its account inside, but the session it keeps going moved outside, or not on the board.
        assert!(!reads(&cur_on("atlas"), &item("codex", Some(CUR)), "codex"));
        assert!(!reads(&none, &item("codex", Some(CUR)), "codex"));
        // Auto may land outside; and a sign-in that doesn't qualify is outside.
        assert!(!reads(&none, &item("", None), "codex"));
        assert!(!bot_may_read(Some(&cfg), &none, &item("codex", None), "codex", |_| false));
        // A helper in no boundary group is anyone's to read.
        assert!(reads(&cur_on("atlas"), &item("", Some(CUR)), "atlas"));
    }

    #[test]
    fn plan_delivery_skips_stale_notes_when_helper_resumed_or_was_taken_over() {
        let store = Store::default();
        let ended_job = Job { session: BOSS.into(), notes: vec![Note { helper: REV.into(), title: "Review".into(), news: News::Ended }], stopped: false };
        let on_user_job = Job { session: BOSS.into(), notes: vec![Note { helper: REV.into(), title: "Review".into(), news: News::OnUser(Some("Allow?".into())) }], stopped: false };

        // Helper moved on to Working before deliver ran: skip both Ended and OnUser.
        let working_board = board(vec![boss(Status::Idle), rev(Status::Working, 50, 55)]);
        assert_eq!(plan_delivery(&store, &working_board, None, &ended_job, NOW), DeliveryPlan::Skip);
        assert_eq!(plan_delivery(&store, &working_board, None, &on_user_job, NOW), DeliveryPlan::Skip);

        // User took over the helper before deliver ran: skip.
        let mut taken = rev(Status::Idle, 10, 40);
        taken.helper.as_mut().unwrap().yours = true;
        assert_eq!(plan_delivery(&store, &board(vec![boss(Status::Idle), taken]), None, &ended_job, NOW), DeliveryPlan::Skip);

        // Helper is still Still and helping the parent: send.
        let still_board = board(vec![boss(Status::Idle), rev(Status::Idle, 10, 40)]);
        assert_eq!(
            plan_delivery(&store, &still_board, None, &ended_job, NOW),
            DeliveryPlan::Send { target: BOSS.into(), live_or_hosted: true, notes: ended_job.notes }
        );
    }

    /// A known reporting helper that showed up, completed, and was archived (extracted off `Board`
    /// into `ArchivedIndex`) must never trigger a stale `News::Unseen` notice after a server
    /// restart, and persisting it in `Store::seen` keeps it settled even if later removed from the
    /// archive too.
    #[test]
    fn archived_or_previously_seen_helper_never_triggers_stale_unseen_after_restart() {
        let entry = Entry { from: BOSS.into(), how: OriginHow::Started, at: NOW, helper: true, report: true, known: true };
        let mut store = Store::default();
        store.sessions.insert(REV.into(), entry);

        // 1. Helper finished and was archived; production `Engine::publish` extracts archived
        // sessions off `Board` into `ArchivedIndex`. A fresh `Reporter` (server restart) at
        // NOW + 20m sees it in `archived`, emits no `News::Unseen`, and records it in `seen_starts`.
        let mut archived_session = rev(Status::Idle, 10, 40);
        archived_session.archived = true;
        let mut b = board(vec![boss(Status::Idle), archived_session]);
        let archived = crate::archived::ArchivedIndex::extract(&mut b);
        assert!(b.session(REV).is_none());
        assert!(archived.contains(REV));

        let mut restarted = Reporter::default();
        assert!(restarted.due_with(&store, &b, &archived, NOW + 2 * UNSEEN_MS).is_empty());
        assert_eq!(restarted.take_seen_starts(), vec![REV.to_string()]);
        assert!(restarted.take_seen_starts().is_empty(), "drained once taken");
        // Calling again on the same reporter does not re-emit seen_starts.
        assert!(restarted.due_with(&store, &b, &archived, NOW + 2 * UNSEEN_MS + 60_000).is_empty());
        assert!(restarted.take_seen_starts().is_empty());

        // 2. Once persisted to `store.seen`, even a fresh `Reporter` after another restart with the
        // helper gone from both `Board` and `ArchivedIndex` (e.g. deleted transcript or worktree)
        // emits no `News::Unseen`.
        let mut persisted = store.clone();
        persisted.seen.insert(REV.into());
        let empty_archived = crate::archived::ArchivedIndex::default();
        assert!(Reporter::default().due_with(&persisted, &b, &empty_archived, NOW + 2 * UNSEEN_MS).is_empty());

        // 3. A queued `News::Unseen` note (held while parent waits on user) is dropped and noted as
        // seen if the helper shows up and is archived before delivery.
        let mut held = Reporter::default();
        let waiting = board(vec![boss(Status::Needs)]);
        assert!(held.due_with(&store, &waiting, &empty_archived, NOW + UNSEEN_MS).is_empty());
        assert!(held.due_with(&store, &b, &archived, NOW + UNSEEN_MS + 60_000).is_empty());
        assert_eq!(held.take_seen_starts(), vec![REV.to_string()]);

        // 4. `plan_delivery_with` skips a `News::Unseen` job if the helper is in `archived` or
        // already recorded in `origins.seen`.
        let unseen_job = Job {
            session: BOSS.into(),
            notes: vec![Note { helper: REV.into(), title: String::new(), news: News::Unseen { account: "codex".into(), minutes: 10 } }],
            stopped: false,
        };
        assert_eq!(plan_delivery_with(&store, &b, &archived, None, &unseen_job, NOW + UNSEEN_MS), DeliveryPlan::Skip);
        assert_eq!(plan_delivery_with(&persisted, &b, &empty_archived, None, &unseen_job, NOW + UNSEEN_MS), DeliveryPlan::Skip);

        // 5. A loading board never fires `News::Unseen` prematurely, and leaves the start open
        // once loading completes.
        let mut loading = board(vec![boss(Status::Idle)]);
        loading.loading = true;
        let mut on_boot = Reporter::default();
        assert!(on_boot.due_with(&store, &loading, &empty_archived, NOW + UNSEEN_MS).is_empty());
        loading.loading = false;
        let jobs = on_boot.due_with(&store, &loading, &empty_archived, NOW + UNSEEN_MS);
        assert_eq!(news(&jobs), [(BOSS.to_string(), News::Unseen { account: "codex".into(), minutes: 10 })]);
    }
}
