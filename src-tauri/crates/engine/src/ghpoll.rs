//! The engine's side of GitHub: what it has read of each repo's PRs, when it asks again and
//! for what, and what GitHub calls each repo now. github.rs talks to `gh`; this decides when
//! it's asked, keeps the answers and says what went wrong. It holds no part of the engine:
//! the worktrees and the time come in with each call, and what it asks in the background comes
//! back as an `Event` for the engine to hand to `on_event`. So its rules are tested with
//! made-up clocks and without `gh`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::board::{self, LaneSeed};
use crate::github::{self, Failure, Glance, Made, Points, PrRaw, RepoPrs, Requested, Stamp, Verdict};
use crate::model::{LastReview, LastReviewState, Notice, PrState};
use crate::throttle;
use crate::util::now_ms;

/// GitHub is polled this often.
const EVERY: Duration = Duration::from_secs(60);
/// A poll a window asks for isn't sent this soon after the last one.
const ASKED_LATELY: Duration = Duration::from_secs(20);
/// How long GitHub is left alone once it says the account's rate limit is used up, when no
/// glance before said when the hour ends (`Schedule::out_of_points`). A refusal needn't say, and
/// asking again costs nothing.
const HOLD_MS: i64 = 10 * 60 * 1000;
/// How long GitHub is left alone once it says the account asked for too much in a short time (its
/// secondary rate limit), when it doesn't say how long: the least it asks for. Twice as long each
/// time what's asked next is turned down too, `HOLD_MS` at most.
const PAUSE_MS: i64 = 60 * 1000;
/// How long before a repo GitHub didn't give the name of is asked about again.
const NAME_RETRY: Duration = Duration::from_secs(60 * 60);
/// What a glance's failure is kept under, beside each repo's slug and the search's
/// `github::REQUESTED`.
const GLANCE: &str = "glance";
/// The most PRs sessions made that are read by their numbers (`GhPoll::made_to_read`): the
/// latest marked. A repo whose worktrees left their branches can have hundreds marked in the
/// month its sessions' records are kept.
const MADE_MAX: usize = 60;

/// The time, both ways it's told here: for waits, and as GitHub's answers tell it, in
/// milliseconds. Every rule takes it rather than reading a clock, so tests make it up.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub at: Instant,
    pub ms: i64,
}

impl Now {
    pub fn real() -> Now {
        Now { at: Instant::now(), ms: now_ms() }
    }
}

/// What comes back from the background, for `GhPoll::on_event`.
pub enum Event {
    /// What a poll saw at a glance, before its answers.
    Glance(Result<Glance, Failure>),
    /// A repo's PRs and what they were read at.
    Repo(String, Result<RepoPrs, Failure>, Option<Stamp>),
    /// The PRs that wait on your review anywhere, from the same poll.
    Requested(Result<Requested, Failure>, Option<Stamp>),
    /// The PRs sessions made in repos whose PRs aren't read, from the same poll.
    Made(Result<Made, Failure>, Option<Stamp>),
    /// The poll is over, however it ended: everything it had to say has been sent.
    PollEnded,
    /// What GitHub calls each repo now, by the slug its remote has (lowercase); None where
    /// GitHub didn't answer. The asking is over: it comes empty when it fell over.
    RepoNames(Vec<(String, Option<String>)>),
    /// What each repo's asking about merged PRs brought (`GhPoll::ask_heads`). The asking is
    /// over: it comes empty when it fell over.
    Heads(Vec<HeadsAsked>),
}

impl From<github::Answer> for Event {
    fn from(answer: github::Answer) -> Event {
        match answer {
            github::Answer::Glance(seen) => Event::Glance(seen),
            github::Answer::Repo(slug, result, stamp) => Event::Repo(slug, result, stamp),
            github::Answer::Requested(result, stamp) => Event::Requested(result, stamp),
            github::Answer::Made(result, stamp) => Event::Made(result, stamp),
        }
    }
}

/// How events get back to whoever owns the `GhPoll`, from any thread.
pub type Back = Arc<dyn Fn(Event) + Send + Sync>;

/// When GitHub is polled, and how thriftily: what's on its way, what each answer was read at,
/// and what GitHub has said of the account's points.
#[derive(Default)]
struct Schedule {
    /// A poll is on its way.
    inflight: bool,
    /// Poll again once the one on its way returns (`refetch`).
    again: bool,
    /// When the latest poll was sent: the one on its way is the latest.
    last: Option<Instant>,
    /// What each repo's PRs were read at, by slug, the search's under `github::REQUESTED` and
    /// the made PRs' under `github::MADE`: a poll reads again only those whose glance has changed
    /// since (github.rs).
    stamps: HashMap<String, Stamp>,
    /// The next poll reads everything, whatever its glance says (`refetch`).
    all: bool,
    /// The GraphQL points GitHub said were left, at its glances, for each hour of the account's
    /// that hasn't ended (`github::Points`): the fewest are what's left.
    points: Vec<Points>,
    /// GitHub said the account's rate limit is used up: it's left alone until then, by the
    /// clock, as GitHub's hour goes. An `Instant` stands still while a Mac sleeps, and ten
    /// minutes of it on a laptop dozing with its lid closed were thirty-five (2026-12-14).
    hold: Option<i64>,
    /// When the hour of that rate limit ends, where GitHub or a glance before said, for the
    /// notice.
    resets: Option<i64>,
    /// GitHub asked for a pause, its secondary limit: it's left alone until then, by the clock.
    pause: Option<i64>,
    /// How many times in a row GitHub has turned down what was asked for one of its limits, and
    /// when it last did: a poll's reads are sent together, so theirs count once (`refused`).
    refusals: u32,
    refused_at: Option<Instant>,
}

impl Schedule {
    /// Whether the regular poll is due: a minute after the last was sent, or none has been.
    fn due(&self, now: Instant) -> bool {
        self.last.is_none_or(|t| now.duration_since(t) >= EVERY)
    }

    /// Whether a poll may be sent now: none is on its way, GitHub isn't being left alone, and
    /// unless it's the engine's own (`force`), the last wasn't sent a moment ago.
    fn may_start(&self, force: bool, now: Now) -> bool {
        if self.inflight {
            return false;
        }
        if !force && self.last.is_some_and(|t| now.at.duration_since(t) < ASKED_LATELY) {
            return false;
        }
        !self.held(now.ms)
    }

    /// GitHub is being left alone, for want of points or for the pause it asked for.
    fn held(&self, now_ms: i64) -> bool {
        self.hold.is_some_and(|until| now_ms < until) || self.pausing(now_ms)
    }

    /// The pause GitHub asked for isn't over.
    fn pausing(&self, now_ms: i64) -> bool {
        self.pause.is_some_and(|until| now_ms < until)
    }

    /// A poll is sent: what it goes by, for these repos and made PRs, `busy` being those whose
    /// checks run.
    fn start(&mut self, slugs: Vec<String>, made: Vec<String>, busy: BTreeSet<String>, now: Now) -> github::Ask {
        self.inflight = true;
        self.last = Some(now.at);
        github::Ask { slugs, made, have: self.stamps.clone(), busy, all: std::mem::take(&mut self.all), thrifty: self.thrifty(now.ms) }
    }

    /// Few points are left in an hour that hasn't ended: only a changed glance gets a repo read.
    fn thrifty(&self, now_ms: i64) -> bool {
        self.points.iter().any(|p| p.resets > now_ms && p.left < github::RESERVE)
    }

    /// The poll on its way is over. True when another was asked for meanwhile, which goes now.
    fn ended(&mut self) -> bool {
        self.inflight = false;
        // Nothing it asked was turned down, so a refusal after it is the first again.
        if self.refused_at.is_none_or(|t| self.last.is_some_and(|sent| t < sent)) {
            self.refusals = 0;
        }
        std::mem::take(&mut self.again)
    }

    /// Something you just did on GitHub is read in full: its glance may not have moved yet.
    /// True when a poll can go now; else it goes once the one on its way returns, which may
    /// have been answered before the change.
    fn refetch(&mut self) -> bool {
        self.all = true;
        if self.inflight {
            self.again = true;
        }
        !self.inflight
    }

    /// A glance was answered: the points it tells of are noted, and GitHub isn't left alone
    /// any longer, but for a pause it asked for since: a glance is one small query, answered while
    /// the reads beside it are turned down.
    fn answered(&mut self, points: Option<Points>, now_ms: i64) {
        if let Some(points) = points {
            self.points.retain(|p| p.resets > now_ms && p.resets != points.resets);
            self.points.push(points);
        }
        self.hold = None;
        self.resets = None;
        self.pause = self.pause.filter(|until| now_ms < *until);
    }

    /// GitHub turned down something sent at `asked` for one of its limits (`failure`), and is
    /// left alone (`out_of_points`, `paused`). What `server.log` says of it, once for all that was
    /// sent together: what was sent before the last refusal was heard is that refusal again.
    fn refused(&mut self, failure: &Failure, asked: Option<Instant>, now: Now) -> Option<String> {
        let again = self.refused_at.zip(asked).is_some_and(|(heard, sent)| sent <= heard);
        if !again {
            self.refusals += 1;
        }
        self.refused_at = Some(now.at);
        let (said, until) = match failure {
            Failure::RateLimited { resets, said } => (said, self.out_of_points(*resets, now)),
            Failure::SecondaryLimit { wait, said } => (said, self.paused(*wait, now)),
            _ => return None,
        };
        (!again).then(|| format!("{}, so it's left alone for {} s: {said}", failure.title(), (until - now.ms) / 1000))
    }

    /// GitHub refused for want of points: it's left alone until the hour ends, as the refusal
    /// said (`resets`), else as the glances said of the counter that was nearly spent, or for
    /// `HOLD_MS` when nothing said. Until when.
    fn out_of_points(&mut self, resets: Option<i64>, now: Now) -> i64 {
        let spent = || self.points.iter().filter(|p| p.left < github::RESERVE).map(|p| p.resets).min();
        self.resets = resets.or_else(spent).filter(|at| *at > now.ms).or(self.resets.filter(|at| *at > now.ms));
        *self.hold.insert(self.resets.map_or(now.ms + HOLD_MS, |at| at + 5_000))
    }

    /// GitHub asked for a pause: for as long as it said (`wait`), else for `PAUSE_MS`; once it
    /// turns down what's asked after one too, for twice as long each time, or as long as it says
    /// where that's longer. Until when: the latest of what a poll's reads were told.
    fn paused(&mut self, wait: Option<i64>, now: Now) -> i64 {
        let grown = (PAUSE_MS << self.refusals.saturating_sub(1).min(8)).min(HOLD_MS);
        let least = if self.refusals > 1 { grown } else { 0 };
        let until = now.ms.saturating_add(wait.unwrap_or(grown).max(least));
        *self.pause.insert(self.pause.map_or(until, |was| was.max(until)))
    }
}

/// What GitHub calls each repo now: asked once a launch for each repo, and again after an hour
/// for one it didn't answer for.
#[derive(Default)]
struct Names {
    /// Slug a remote has (lowercase) → what GitHub calls the repo now (`github::current_slug`).
    now: HashMap<String, String>,
    /// When each slug was last asked about, so one GitHub didn't answer is asked again later.
    asked: HashMap<String, Instant>,
    inflight: bool,
}

impl Names {
    /// The repos to ask GitHub about now, of those with these slugs, marked as asked. None
    /// while an asking is on its way, or when there's nothing to ask.
    fn to_ask<'a>(&mut self, slugs: impl Iterator<Item = &'a String>, now: Instant) -> Option<BTreeSet<String>> {
        if self.inflight {
            return None;
        }
        let slugs: BTreeSet<String> = slugs
            .map(|slug| slug.to_lowercase())
            .filter(|slug| !self.now.contains_key(slug))
            .filter(|slug| self.asked.get(slug).is_none_or(|t| now.duration_since(*t) >= NAME_RETRY))
            .collect();
        if slugs.is_empty() {
            return None;
        }
        for slug in &slugs {
            self.asked.insert(slug.clone(), now);
        }
        self.inflight = true;
        Some(slugs)
    }

    /// The asking is over, with what it found. True when a repo isn't called what its remote
    /// says, which the board shows.
    fn answered(&mut self, names: Vec<(String, Option<String>)>) -> bool {
        self.inflight = false;
        let mut renamed = false;
        for (slug, name) in names {
            let Some(name) = name else { continue };
            renamed |= !name.eq_ignore_ascii_case(&slug);
            self.now.insert(slug, name);
        }
        renamed
    }
}

/// Worktrees with commits on no remote are asked about at most this often (`Heads`).
const HEADS_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long GitHub's no stands for a commit before it's asked again: its PR may merge since,
/// though a merge among the PRs a poll reads is seen at once (`Heads::learn`).
const HEAD_RETRY_MS: i64 = 24 * 60 * 60 * 1000;
/// How long before a commit GitHub didn't answer for is asked about again.
const HEAD_FAILED_RETRY_MS: i64 = 60 * 60 * 1000;
/// What a refusal of the asking about merged PRs is kept under, among the failures the notice
/// says, beside each repo's slug.
const HEADS: &str = "merged-heads";

/// What one repo's asking about merged PRs brought (`GhPoll::ask_heads`).
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsAsked {
    /// The repo, by the name its remote has.
    pub slug: String,
    /// The commits asked about.
    pub heads: Vec<String>,
    /// What GitHub said of those it answered for: the merged PR whose last commit each is.
    pub said: Vec<(String, Option<String>)>,
    /// Why the asking stopped, when it did.
    pub failure: Option<Failure>,
}

/// Which worktrees' HEADs are the last commit of a PR that merged on GitHub (`github::merged_heads`):
/// their commits on no remote are GitHub's to keep, which deletes a merged PR's branch, so
/// removing the worktree loses nothing (`board::cleanup`). Asked only of HEADs with commits on no
/// remote (`board::heads_on_no_remote`), a repo's in one query, and kept between launches where
/// the engine says (`file`), which cleanup.rs reads when it checks a worktree again.
#[derive(Default)]
struct Heads {
    /// What GitHub said of a commit, by `github::head_key`: a merged PR's last commit is one in
    /// any repo that has it, a no is for the repo asked.
    known: HashMap<String, github::Head>,
    /// The commits `known` says are merged PRs' last, for the board.
    merged: HashSet<String>,
    /// What the asking on its way asked about, by `head_key`: a merge a poll brings meanwhile is
    /// taken, and the asking's no, from before it, doesn't take it back (`note`).
    pending: HashSet<String>,
    /// When GitHub was last asked, whatever came of it.
    asked: Option<Instant>,
    inflight: bool,
    /// Where `known` is kept; none keeps it nowhere.
    file: Option<std::path::PathBuf>,
}

impl Heads {
    /// The commits to ask about now, by repo, of `wanted` (repo slug, commit): those GitHub hasn't
    /// said of in that repo, or said no to a day ago; never a merged PR's last commit, which
    /// stands. None while an asking is on its way or the last went lately, or with nothing to ask.
    fn to_ask(&mut self, wanted: &[(String, String)], now: Now) -> Option<BTreeMap<String, Vec<String>>> {
        if self.inflight || self.asked.is_some_and(|t| now.at.duration_since(t) < HEADS_EVERY) {
            return None;
        }
        let mut ask: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (slug, head) in wanted {
            let stands = self.merged.contains(head) || self.known.get(&github::head_key(slug, head)).is_some_and(|k| now.ms - k.at < HEAD_RETRY_MS);
            let heads = ask.entry(slug.clone()).or_default();
            if !stands && !heads.contains(head) {
                heads.push(head.clone());
            }
        }
        ask.retain(|_, heads| !heads.is_empty());
        if ask.is_empty() {
            return None;
        }
        self.pending = ask.iter().flat_map(|(slug, heads)| heads.iter().map(|head| github::head_key(slug, head))).collect();
        self.inflight = true;
        self.asked = Some(now.at);
        Some(ask)
    }

    /// The asking is over, with what each repo's answer said. A commit an answer said nothing
    /// of, as one that stopped or didn't answer leaves it, is asked about again in an hour. True
    /// when a commit is a merged PR's that wasn't.
    fn answered(&mut self, asked: Vec<HeadsAsked>, now_ms: i64) -> bool {
        self.inflight = false;
        self.pending.clear();
        let mut found = Vec::new();
        for a in asked {
            for head in a.heads {
                let said = match a.said.iter().find(|(h, _)| *h == head) {
                    Some((_, pr)) => github::Head { pr: pr.clone(), at: now_ms },
                    None => github::Head { pr: None, at: now_ms - HEAD_RETRY_MS + HEAD_FAILED_RETRY_MS },
                };
                found.push((github::head_key(&a.slug, &head), said));
            }
        }
        self.note(found, now_ms)
    }

    /// The merged PRs among a repo's PRs a poll read (`slug`): a commit asked about, or being
    /// asked about, that's one's last is a merged PR's now. True when one wasn't.
    fn learn(&mut self, slug: &str, prs: &[PrRaw], now_ms: i64) -> bool {
        let found: Vec<(String, github::Head)> = prs
            .iter()
            .filter(|p| p.state == PrState::Merged)
            .filter_map(|p| Some((github::head_key(slug, p.head_oid.as_deref()?), p.number)))
            .filter(|(key, _)| self.pending.contains(key) || self.known.get(key).is_some_and(|k| k.pr.is_none()))
            .map(|(key, number)| (key, github::Head { pr: Some(format!("{slug}#{number}")), at: now_ms }))
            .collect();
        !found.is_empty() && self.note(found, now_ms)
    }

    /// Takes in what GitHub said, drops what's been kept too long, and keeps the rest in `file`.
    /// A merged PR's last commit stays so: a no, or no answer, comes from an asking before the
    /// merge, or before a poll brought it. True when the merged PRs' commits changed.
    fn note(&mut self, found: Vec<(String, github::Head)>, now_ms: i64) -> bool {
        for (key, said) in found {
            if said.pr.is_none() && self.known.get(&key).is_some_and(|k| k.pr.is_some()) {
                continue;
            }
            self.known.insert(key, said);
        }
        self.known.retain(|_, k| now_ms - k.at < github::HEAD_KEPT_MS);
        let merged: HashSet<String> = self.known.iter().filter(|(_, k)| k.pr.is_some()).filter_map(|(key, _)| github::head_of_key(key).map(String::from)).collect();
        if let Some(file) = &self.file {
            github::keep_heads(file, &self.known);
        }
        std::mem::replace(&mut self.merged, merged) != self.merged
    }
}

/// GitHub as the engine has it. The engine calls `poll`, `tick` and the `on_*` methods, each
/// with the worktrees and the time, and publishes when one returns true; `compose` reads the
/// rest.
pub struct GhPoll {
    back: Back,
    prs: HashMap<String, Vec<PrRaw>>,
    /// What each polled repo's deploys go by, by slug, read with its PRs (deploys.rs).
    deploys: HashMap<String, github::Deploys>,
    /// The open PRs GitHub's search says wait on your review, by the slug a project's repo has
    /// here: the board lists them for the repos `prs` doesn't read (`board::pr_items`).
    requested: HashMap<String, Vec<PrRaw>>,
    /// The repos that search last found such PRs in, as GitHub names them now: those with no
    /// checkout here are left out of `requested` (`not_here`).
    found_in: BTreeSet<String>,
    /// The PRs sessions here made or changed in repos `prs` doesn't read, by the slug they were
    /// asked for by (`set_marked`, codealong-github's `parse_made_with`).
    made: HashMap<String, Vec<PrRaw>>,
    /// Every PR sessions' records show they made or changed, or that's linked to one by hand, as
    /// `owner/name#number`, the latest marked first (`board::worked_prs`).
    marked: Vec<String>,
    /// What went wrong, by what was asked (`GLANCE`, a repo's slug, `github::REQUESTED`): the
    /// repos and the search are read at once, so each failure stays until what failed answers
    /// again, whatever else answers meanwhile.
    failures: BTreeMap<String, Failure>,
    /// What the poll on its way has answered for, and whether its glance was answered: at its
    /// end, what a poll answered at a glance didn't read stands as it was, with nothing wrong.
    heard: (bool, HashSet<String>),
    /// PRs you reviewed here (slug, number), when, and your review as the board shows it, until
    /// GitHub is asked after it.
    approved_here: HashMap<(String, u64), (Instant, Option<LastReview>)>,
    /// PRs you merged here (slug, number), when, and when by the clock, until GitHub is asked
    /// after it.
    merged_here: HashMap<(String, u64), (Instant, i64)>,
    /// When GitHub last answered.
    at: Option<i64>,
    /// When the poll on its way was sent, by the clock, and the repos it asks about.
    asked_ms: Option<i64>,
    asked_slugs: Vec<String>,
    /// When each repo's PRs here were last as GitHub had them, by slug: the time a poll was sent
    /// that read them, or whose glance found them unchanged. A repo whose read fails, or is still
    /// on its way, keeps its earlier time.
    current: HashMap<String, i64>,
    /// Count of local approvals/merges confirmed by a later GitHub answer, so the board publishes
    /// with the confirmed `github_current` even when the optimistic PR state already matched.
    confirmed: u64,
    /// Its search for the PRs that wait on your review has answered, once at least.
    searched: bool,
    /// A poll has ended since the search first answered, so every answer that poll brought is
    /// in: the search and each repo's read, which come at once and in any order.
    polled: bool,
    /// At least one poll has finished (whether it succeeded or failed): until then, peer feeds
    /// hold off on replacing peers' cached PR lists with an empty or partial startup list.
    ended_once: bool,
    login: Option<String>,
    schedule: Schedule,
    names: Names,
    heads: Heads,
}

/// A PR as the board shows it once you've reviewed it here, until GitHub's answer has your review:
/// an approval of the commit it's at leaves none of its approvals stale.
fn shown_review(pr: &mut PrRaw, review: LastReview) {
    if review.state == LastReviewState::Approved && review.commit.is_some() && review.commit == pr.head_oid {
        pr.stale_approval = None;
    }
    pr.last_review = Some(review);
}

/// A PR as the board shows it once you've merged it here: merged then, and waiting on no review.
fn shown_merged(pr: &mut PrRaw, ms: i64) {
    if pr.state != PrState::Merged {
        pr.state = PrState::Merged;
        pr.merged_at = Some(ms);
        pr.closed_at = Some(ms);
        pr.updated_at = pr.updated_at.max(ms);
    }
    pr.review_requested = false;
}

impl GhPoll {
    pub fn new(back: Back) -> GhPoll {
        GhPoll {
            back,
            prs: HashMap::new(),
            deploys: HashMap::new(),
            requested: HashMap::new(),
            found_in: BTreeSet::new(),
            made: HashMap::new(),
            marked: Vec::new(),
            failures: BTreeMap::new(),
            heard: (false, HashSet::new()),
            approved_here: HashMap::new(),
            merged_here: HashMap::new(),
            at: None,
            asked_ms: None,
            asked_slugs: Vec::new(),
            current: HashMap::new(),
            confirmed: 0,
            searched: false,
            polled: false,
            ended_once: false,
            login: None,
            schedule: Schedule::default(),
            names: Names::default(),
            heads: Heads::default(),
        }
    }

    /// Keeps what GitHub said of worktrees' HEADs in `file` between launches (`Heads`), starting
    /// from what's there. The server's engine is the one that keeps it.
    pub fn keep_heads_in(&mut self, file: std::path::PathBuf) {
        self.read_heads_from(&file);
        self.heads.file = Some(file);
    }

    /// Starts from what's kept in `file`, writing nothing: what `--snapshot` learns stays its own,
    /// or it would write over what the server's engine learned meanwhile.
    pub fn read_heads_from(&mut self, file: &std::path::Path) {
        self.heads.note(github::kept_heads(file).into_iter().collect(), now_ms());
    }

    /// The commits GitHub says are the last of a PR that merged (`Heads`), for the board.
    pub fn merged_heads(&self) -> &HashSet<String> {
        &self.heads.merged
    }

    /// GitHub turned down something sent at `asked` for one of its limits: it's left alone, and
    /// `server.log` has what it said, which the board doesn't say.
    fn refused(&mut self, failure: &Failure, asked: Option<Instant>, now: Now) {
        if let Some(line) = self.schedule.refused(failure, asked, now) {
            eprintln!("{line}");
        }
    }

    /// Asks GitHub in the background which of `wanted`, worktrees' HEADs with commits on no remote
    /// (repo slug, commit), are the last commit of a PR that merged, when it may be: not while
    /// it's left alone for want of points or they're few (`Heads::to_ask`). The answer comes back
    /// as `Event::Heads`.
    pub fn ask_heads(&mut self, wanted: &[(String, String)], now: Now) {
        if self.schedule.held(now.ms) || self.schedule.thrifty(now.ms) {
            return;
        }
        let Some(ask) = self.heads.to_ask(wanted, now) else { return };
        // Asked by the name GitHub has for the repo now, where it isn't the remote's.
        let names = self.names.now.clone();
        let back = self.back.clone();
        let work = move || {
            crate::os::system::utility_thread();
            let mut refused: Option<Failure> = None;
            ask.into_iter()
                .map(|(slug, heads)| {
                    let name = names.get(&slug.to_lowercase()).cloned().unwrap_or_else(|| slug.clone());
                    // At one of GitHub's limits, the rest would be refused too.
                    let (said, failure) = match &refused {
                        Some(no) => (Vec::new(), Some(no.clone())),
                        None => github::merged_heads(&name, &heads),
                    };
                    if refused.is_none() {
                        refused = failure.clone().filter(Failure::rate_limited);
                    }
                    HeadsAsked { slug, heads, said, failure }
                })
                .collect::<Vec<_>>()
        };
        // However the asking ends, it's over: one that fell over answered for nothing.
        throttle::background("codealong-merged-heads", work, move |asked| back(Event::Heads(asked.unwrap_or_default())));
    }

    /// What an asking about merged PRs brought (`Event::Heads`). A refusal for one of GitHub's
    /// limits leaves it alone and says so, as a poll's does. True when the board has changed.
    fn on_heads(&mut self, asked: Vec<HeadsAsked>, now: Now) -> bool {
        let refused = asked.iter().find_map(|a| a.failure.clone().filter(Failure::rate_limited));
        let noticed = match refused {
            Some(no) => {
                self.refused(&no, self.heads.asked, now);
                self.answered(HEADS, Some(no));
                true
            }
            None => self.failures.remove(HEADS).is_some(),
        };
        self.heads.answered(asked, now.ms) || noticed
    }

    /// Each polled repo's PRs, by slug.
    pub fn prs(&self) -> &HashMap<String, Vec<PrRaw>> {
        &self.prs
    }

    /// What each polled repo's deploys go by, by slug (deploys.rs).
    pub fn deploys(&self) -> &HashMap<String, github::Deploys> {
        &self.deploys
    }

    /// The PRs that wait on your review, by the slug their repo has here.
    pub fn requested(&self) -> &HashMap<String, Vec<PrRaw>> {
        &self.requested
    }

    /// The repos GitHub's search last found PRs that wait on your review in with no checkout
    /// here, as GitHub names them now, by the repos here and their names as they are now: a
    /// rename heard of after the search answered counts (clones.rs clones the ones a project
    /// covers).
    pub fn not_here(&self, seeds: &[LaneSeed]) -> BTreeSet<String> {
        let here = self.here(seeds);
        self.found_in.iter().filter(|s| !here.contains_key(&s.to_lowercase())).cloned().collect()
    }

    /// The repos here by what GitHub calls them now (lowercase), each to the slug its remote has.
    fn here(&self, seeds: &[LaneSeed]) -> HashMap<String, String> {
        let mut here: HashMap<String, String> = HashMap::new();
        for slug in seeds.iter().filter_map(|s| s.repo_slug.as_ref()) {
            let now = self.names.now.get(&slug.to_lowercase()).unwrap_or(slug);
            here.entry(now.to_lowercase()).or_insert_with(|| slug.clone());
        }
        here
    }

    /// The PRs sessions made in repos whose PRs aren't read, by the slug they were asked
    /// for by.
    pub fn made(&self) -> &HashMap<String, Vec<PrRaw>> {
        &self.made
    }

    /// The PRs sessions made or changed, the latest marked first (`board::worked_prs`). True when
    /// one is new, which the caller asks GitHub about now rather than at the next poll.
    pub fn set_marked(&mut self, keys: Vec<String>) -> bool {
        let new = keys.iter().any(|k| !self.marked.contains(k));
        self.marked = keys;
        new
    }

    /// The PRs sessions made that polls read by their numbers: those in repos whose PRs aren't
    /// read, by the name a repo's remote has or the one GitHub has for it now, the latest marked
    /// first and `MADE_MAX` at most, then in order, so the same PRs are asked for alike.
    pub fn made_to_read(&self, seeds: &[LaneSeed]) -> Vec<String> {
        let mut read: HashSet<String> = HashSet::new();
        for slug in board::polled_slugs(seeds) {
            let lower = slug.to_lowercase();
            if let Some(now) = self.names.now.get(&lower) {
                read.insert(now.to_lowercase());
            }
            read.insert(lower);
        }
        let outside = |k: &&String| k.split_once('#').is_some_and(|(slug, _)| !read.contains(&slug.to_lowercase()));
        let mut made: Vec<String> = self.marked.iter().filter(outside).take(MADE_MAX).cloned().collect();
        made.sort();
        made
    }

    /// When GitHub last answered.
    pub fn at(&self) -> Option<i64> {
        self.at
    }

    /// Monotonic counter bumped whenever a later GitHub poll confirms an optimistic local review
    /// or merge (`approved_here` / `merged_here`), so the published board advances `github_current`
    /// for `changes::since` even if the PR payload already matched the optimistic edit.
    pub fn confirmed(&self) -> u64 {
        self.confirmed
    }

    /// Whether a poll has ended since GitHub's search for the PRs that wait on your review first
    /// answered. Before that, the PRs here are what's come so far: a review requested in a repo
    /// whose read hasn't come isn't here yet, though the search's answer has come
    /// (`board::pr_items` lists a read repo's from its read), and a poll that failed brought
    /// none. A repo whose read fails then is left to bring its reviews when it answers.
    pub fn polled(&self) -> bool {
        self.polled
    }

    /// Whether the first GitHub poll has ended, whether it succeeded or failed.
    pub fn ended_once(&self) -> bool {
        self.ended_once
    }

    /// When each repo's PRs here were last as GitHub had them, by slug (`current`), with the
    /// repos polls ask about that it hasn't been yet.
    pub fn current(&self) -> BTreeMap<String, Option<i64>> {
        let asked = self.asked_slugs.iter().map(|s| (s.clone(), None));
        asked.chain(self.current.iter().map(|(k, v)| (k.clone(), Some(*v)))).collect()
    }

    /// Who `gh` is signed in as.
    pub fn login(&self) -> Option<&str> {
        self.login.as_deref()
    }

    /// Slug a remote has (lowercase) → what GitHub calls the repo now.
    pub fn repo_names(&self) -> &HashMap<String, String> {
        &self.names.now
    }

    /// Whether GitHub has said what it calls each repo here now (`github::current_slug`, a repo it
    /// doesn't have for you by its own name): until it has, a renamed repo's checkout isn't known
    /// by the name the search gives it, and would be in `not_here` (clones.rs). A repo it didn't
    /// answer for is asked again within the hour.
    pub fn names_known(&self, seeds: &[LaneSeed]) -> bool {
        seeds.iter().filter_map(|s| s.repo_slug.as_deref()).all(|s| self.names.now.contains_key(&s.to_lowercase()))
    }

    /// What GitHub calls a repo now, when that isn't the name its remote has.
    pub fn renamed(&self, slug: &str) -> Option<&String> {
        self.names.now.get(&slug.to_lowercase()).filter(|now| !now.eq_ignore_ascii_case(slug))
    }

    /// What isn't working, as the windows say it: every failure still outstanding, titled by
    /// the one that says most (`gh` missing or signed out explains the rest). A rate limit says
    /// when its hour ends, or the pause GitHub asked for.
    pub fn notice(&self) -> Option<Notice> {
        let rank = |f: &Failure| match f {
            Failure::NotInstalled => 0,
            Failure::SignedOut => 1,
            Failure::RateLimited { .. } => 2,
            Failure::SecondaryLimit { .. } => 3,
            Failure::Other(_) => 4,
        };
        let mut failures: Vec<&Failure> = self.failures.values().collect();
        failures.sort_by_key(|f| rank(f));
        let first = *failures.first()?;
        let until = match first {
            Failure::RateLimited { .. } => self.schedule.resets,
            Failure::SecondaryLimit { .. } => self.schedule.pause,
            _ => None,
        };
        let mut said: Vec<String> = Vec::new();
        for text in failures.iter().map(|f| f.to_string()) {
            if !said.contains(&text) {
                said.push(text);
            }
        }
        Some(Notice { key: "github".into(), title: first.title().into(), text: said.join(" "), until, ..Default::default() })
    }

    /// What `key` asked brought: a failure is kept until it answers again.
    fn answered(&mut self, key: &str, failure: Option<Failure>) {
        self.heard.1.insert(key.to_string());
        match failure {
            Some(e) => self.failures.insert(key.to_string(), e),
            None => self.failures.remove(key),
        };
    }

    /// Polls GitHub in the background when it may be (`ask`). Each answer comes back as an
    /// event as it lands, and `Event::PollEnded` last.
    pub fn poll(&mut self, seeds: &[LaneSeed], force: bool, now: Now) {
        let Some(ask) = self.ask(seeds, force, now) else { return };
        // A glance at every repo, then one request for each repo it says changed and one
        // for your review requests, all at once; each result is applied as it lands.
        self.run_poll(move |back| github::poll(&ask, &|answer| back(answer.into())));
    }

    /// What a poll sent now goes by, marking it on its way; None when none may be sent, or no
    /// worktree's repo is on GitHub.
    fn ask(&mut self, seeds: &[LaneSeed], force: bool, now: Now) -> Option<github::Ask> {
        let made = self.made_to_read(seeds);
        // None left to read: the ones read before are in repos read now, or no longer marked. What
        // they were read at goes with them, so the same ones marked again are read again.
        if made.is_empty() {
            self.made.clear();
            self.schedule.stamps.remove(github::MADE);
        }
        if !self.schedule.may_start(force, now) || (!seeds.iter().any(|s| s.repo_slug.is_some()) && made.is_empty()) {
            return None;
        }
        let mut busy: BTreeSet<String> = self.prs.iter().filter(|(_, prs)| github::busy(prs, now.ms)).map(|(slug, _)| slug.clone()).collect();
        // A deploy on its way is followed as closely as running checks.
        busy.extend(self.deploys.iter().filter(|(_, d)| d.going(now.ms)).map(|(slug, _)| slug.clone()));
        if self.made.values().any(|prs| github::busy(prs, now.ms)) {
            busy.insert(github::MADE.to_string());
        }
        self.heard = (false, HashSet::new());
        self.asked_ms = Some(now.ms);
        // A repo whose deploy is on its way is read until it ends, though the worktree of the PR it
        // deploys went once that merged: its PRs would say Deploying till it's read again.
        let mut slugs = board::polled_slugs(seeds);
        let here = |slug: &str| seeds.iter().any(|s| s.repo_slug.as_deref() == Some(slug));
        slugs.extend(self.deploys.iter().filter(|(slug, d)| d.going(now.ms) && here(slug)).map(|(slug, _)| slug.clone()));
        let slugs: Vec<String> = slugs.into_iter().collect();
        self.asked_slugs = slugs.clone();
        Some(self.schedule.start(slugs, made, busy, now))
    }

    /// Runs a poll's work on a thread of its own. `Event::PollEnded` follows it however it
    /// ends, so a poll that falls over doesn't stay on its way for good.
    fn run_poll(&self, work: impl FnOnce(&Back) + Send + 'static) {
        let (back, ended) = (self.back.clone(), self.back.clone());
        throttle::background("codealong-github", move || work(&back), move |_| ended(Event::PollEnded));
    }

    /// The engine's ten-second tick: the regular poll when it's due, and the names of repos
    /// not asked about yet.
    pub fn tick(&mut self, seeds: &[LaneSeed], now: Now) {
        if self.schedule.due(now.at) {
            self.poll(seeds, true, now);
            self.ask_names(seeds, now);
        }
    }

    /// Asks GitHub what each repo is called now: once a launch for each repo, and again after
    /// an hour for one it didn't answer for. A worktree carries the answer when it isn't the name
    /// its remote has, so your other devices know a renamed repo for the same one (peers.rs). It
    /// takes none of GitHub's points, but a pause is from all that the account asks, and one turned
    /// down then wouldn't be asked for again for an hour: it waits for a later tick.
    pub fn ask_names(&mut self, seeds: &[LaneSeed], now: Now) {
        if self.schedule.pausing(now.ms) {
            return;
        }
        let Some(slugs) = self.names.to_ask(seeds.iter().filter_map(|s| s.repo_slug.as_ref()), now.at) else { return };
        let back = self.back.clone();
        let ask = move || {
            crate::os::system::utility_thread();
            slugs
                .into_iter()
                .map(|slug| {
                    let name = github::current_slug(&slug);
                    (slug, name)
                })
                .collect::<Vec<_>>()
        };
        // However the asking ends, it's over: one that fell over found nothing.
        throttle::background("codealong-repo-names", ask, move |names| back(Event::RepoNames(names.unwrap_or_default())));
    }

    /// Takes in what came back from the background. True when the board has changed.
    pub fn on_event(&mut self, event: Event, seeds: &[LaneSeed], now: Now) -> bool {
        let before_notice = self.notice();
        let changed = match event {
            Event::Glance(seen) => self.on_glance(seen, now),
            Event::Repo(slug, result, stamp) => {
                // Current as of when its answer was read from GitHub: a kept one, given while
                // GitHub refuses, is as old as its stamp.
                let asked = self.asked_ms.unwrap_or(now.ms);
                let read_at = result.is_ok().then(|| stamp.as_ref().map_or(asked, |s| s.at.min(asked)));
                let newly_current = read_at.is_some() && !self.current.contains_key(&slug);
                self.on_read(&slug, result.as_ref().err(), stamp, now);
                if let Some(at) = read_at {
                    self.current.insert(slug.clone(), at);
                }
                self.on_repo(slug, result, now) || newly_current
            }
            Event::Requested(result, stamp) => {
                self.on_read(github::REQUESTED, result.as_ref().err(), stamp, now);
                self.on_requested(result, seeds, now)
            }
            Event::Made(result, stamp) => {
                self.on_read(github::MADE, result.as_ref().err(), stamp, now);
                self.on_made(result, now)
            }
            Event::PollEnded => {
                // The board says so at once (sounds.rs counts reviews from then).
                let ready = !self.polled && self.search_answered();
                self.polled |= ready;
                self.ended_once = true;
                // A glance was answered, and what it didn't have read stands: nothing is wrong
                // with that now, and a repo that's no longer polled isn't either.
                let (glanced, heard) = std::mem::take(&mut self.heard);
                let cleared = glanced && {
                    let before = self.failures.len();
                    self.failures.retain(|key, _| heard.contains(key));
                    self.failures.len() != before
                };
                if self.schedule.ended() {
                    self.poll(seeds, true, now);
                }
                cleared || ready
            }
            Event::RepoNames(names) => self.names.answered(names),
            Event::Heads(asked) => self.on_heads(asked, now),
        };
        changed || self.notice() != before_notice
    }

    /// The end of the one pass `take` was handed, which asked about `asked` (`--snapshot`), as
    /// `Event::PollEnded` ends a poll, without asking again: the board then says what GitHub had
    /// is all in, and which of the repos it never read (`current`), as a poll's does.
    pub fn took_all(&mut self, asked: Vec<String>) {
        self.asked_slugs = asked;
        self.polled |= self.search_answered();
        self.ended_once = true;
    }

    /// The search for the PRs that wait on your review has answered, and its last answer
    /// didn't fail.
    fn search_answered(&self) -> bool {
        self.searched && !self.failures.contains_key(github::REQUESTED)
    }

    /// One answer of `github::read_once`, for an engine that makes one pass and starts with
    /// nothing (`--snapshot`).
    pub fn take(&mut self, answer: github::Answer, seeds: &[LaneSeed], now: Now) {
        match answer {
            github::Answer::Glance(seen) => {
                self.on_glance(seen, now);
            }
            github::Answer::Repo(slug, Ok(repo), stamp) => {
                self.heads.learn(&slug, &repo.prs, now.ms);
                self.answered(&slug, None);
                self.current.insert(slug.clone(), stamp.map_or(now.ms, |s| s.at));
                self.deploys.insert(slug.clone(), repo.deploys);
                self.prs.insert(slug, repo.prs);
                if repo.login.is_some() {
                    self.login = repo.login;
                }
                self.at = Some(now.ms);
            }
            github::Answer::Repo(slug, Err(e), _) => self.answered(&slug, Some(e)),
            github::Answer::Requested(result, _) => {
                self.on_requested(result, seeds, now);
            }
            github::Answer::Made(result, _) => {
                self.on_made(result, now);
            }
        }
    }

    /// What a poll saw at a glance: advances `at` and unchanged repos' `current` timestamps, and
    /// returns true only when something visible on the board changed (first answer, login change,
    /// or a repo becoming current for the first time; notice changes are checked in `on_event`).
    fn on_glance(&mut self, seen: Result<Glance, Failure>, now: Now) -> bool {
        match seen {
            Ok(seen) => {
                let mut changed = false;
                if seen.login.is_some() && seen.login != self.login {
                    self.login = seen.login;
                    changed = true;
                }
                self.schedule.answered(seen.points, now.ms);
                // A repo whose mark is the one it was read at hasn't changed since.
                let asked = self.asked_ms.unwrap_or(now.ms);
                for (slug, mark) in &seen.repos {
                    if mark.as_ref().is_some_and(|m| self.schedule.stamps.get(slug).is_some_and(|s| &s.glance == m)) && self.prs.contains_key(slug) {
                        changed |= self.current.insert(slug.clone(), asked).is_none();
                    }
                }
                // GitHub answered, so a refusal for want of points is over, whatever refused, as is
                // one for a pause that has passed. A repo GitHub doesn't show you says so next, at
                // every poll.
                self.failures.remove(GLANCE);
                let pausing = self.schedule.pausing(now.ms);
                self.failures.retain(|_, f| !f.rate_limited() || pausing && matches!(f, Failure::SecondaryLimit { .. }));
                self.heard.0 = true;
                changed |= self.at.replace(now.ms).is_none();
                changed
            }
            Err(e) => {
                if e.rate_limited() {
                    self.refused(&e, self.schedule.last, now);
                }
                self.failures.insert(GLANCE.to_string(), e);
                false
            }
        }
    }

    /// A poll's answer for a repo, or for the search (`github::REQUESTED`): what it was read at
    /// is noted, so the next polls leave it be until its glance changes. A refusal for one of
    /// GitHub's limits holds it off, as one of a glance does.
    fn on_read(&mut self, key: &str, failure: Option<&Failure>, stamp: Option<Stamp>, now: Now) {
        match (failure, stamp) {
            (None, Some(stamp)) => {
                self.schedule.stamps.insert(key.to_string(), stamp);
            }
            (Some(e), _) if e.rate_limited() => self.refused(e, self.schedule.last, now),
            _ => {}
        }
    }

    /// `gh` has reviewed a PR as you, any verdict: the board stops asking you to review it and
    /// shows your review, of `commit` (a draft's, else the commit the PR's at), and GitHub is asked
    /// for the rest (it may be approved now, and ready to merge). True when the board has changed.
    pub fn on_approved(&mut self, slug: String, number: u64, verdict: Verdict, commit: Option<String>, seeds: &[LaneSeed], now: Now) -> bool {
        let mut dirty = false;
        let mut shown = None;
        let review_of = |pr: &PrRaw| LastReview { state: verdict.into(), commit: commit.clone().or_else(|| pr.head_oid.clone()), at: Some(now.ms), words: false };
        let made = self.made.iter_mut().filter(|(s, _)| s.eq_ignore_ascii_case(&slug)).flat_map(|(_, prs)| prs.iter_mut());
        if let Some(pr) = self.prs.get_mut(&slug).into_iter().flatten().chain(made).find(|p| p.number == number) {
            pr.review_requested = false;
            let review = review_of(pr);
            shown_review(pr, review.clone());
            shown = Some(review);
            dirty = true;
        }
        if let Some(prs) = self.requested.get_mut(&slug) {
            // One the board lists from the search alone (`board::pr_items`) has its review kept
            // all the same, for its repo's first read, asked for before it (`as_done_here`).
            shown = shown.or_else(|| prs.iter().find(|p| p.number == number).map(&review_of));
            prs.retain(|p| p.number != number);
            dirty = true;
        }
        self.approved_here.insert((slug, number), (now.at, shown));
        self.on_changed(seeds, now);
        dirty
    }

    /// `gh` has merged a PR: the board shows it merged now, not at the next poll, and waiting on
    /// no review, and GitHub is asked for the rest. GitHub's search for the PRs that wait on your
    /// review lists only open ones, so one it found is kept, merged, until GitHub is asked again.
    /// True when the board has changed.
    pub fn on_merged(&mut self, slug: String, number: u64, seeds: &[LaneSeed], now: Now) -> bool {
        let mut dirty = false;
        let made = self.made.iter_mut().filter(|(s, _)| s.eq_ignore_ascii_case(&slug)).map(|(_, prs)| prs);
        let lists = self.prs.get_mut(&slug).into_iter().chain(self.requested.get_mut(&slug)).chain(made);
        for pr in lists.flat_map(|prs| prs.iter_mut()).filter(|p| p.number == number) {
            shown_merged(pr, now.ms);
            dirty = true;
        }
        self.merged_here.insert((slug, number), (now.at, now.ms));
        self.on_changed(seeds, now);
        dirty
    }

    /// Something you did changed a PR on GitHub (merged it, queued it, updated its branch):
    /// PRs are read again in full, now or as soon as the poll on its way returns.
    pub fn on_changed(&mut self, seeds: &[LaneSeed], now: Now) {
        if self.schedule.refetch() {
            self.poll(seeds, true, now);
        }
    }

    /// What you did here to the PRs of `slug`'s repo that an answer GitHub was asked for before
    /// doesn't have yet. One sent before you reviewed a PR here still asks for your review,
    /// without it, and one sent before you merged it still has it open; one sent after has
    /// GitHub's word on them, and what was done here is let go. True when an optimistic entry was
    /// confirmed and retired by a later poll.
    fn as_done_here(&mut self, slug: &str, prs: &mut [PrRaw]) -> bool {
        let asked = self.schedule.last;
        let before = (self.approved_here.len(), self.merged_here.len());
        self.approved_here.retain(|(s, n), (at, review)| {
            if !s.eq_ignore_ascii_case(slug) {
                return true;
            }
            if asked.is_some_and(|t| t >= *at) {
                return false;
            }
            if let Some(pr) = prs.iter_mut().find(|p| p.number == *n) {
                pr.review_requested = false;
                if let Some(review) = review {
                    shown_review(pr, review.clone());
                }
            }
            true
        });
        self.merged_here.retain(|(s, n), (at, ms)| {
            if !s.eq_ignore_ascii_case(slug) {
                return true;
            }
            if asked.is_some_and(|t| t >= *at) {
                return false;
            }
            if let Some(pr) = prs.iter_mut().find(|p| p.number == *n) {
                shown_merged(pr, *ms);
            }
            true
        });
        let confirmed = (self.approved_here.len(), self.merged_here.len()) != before;
        if confirmed {
            self.confirmed += 1;
        }
        confirmed
    }

    fn on_repo(&mut self, slug: String, result: Result<RepoPrs, Failure>, now: Now) -> bool {
        match result {
            Ok(mut repo) => {
                // From GitHub's answer as it came: a merge done here is shown before GitHub
                // has it, at the head the answer had, which may not be the one that merged.
                let mut changed = self.heads.learn(&slug, &repo.prs, now.ms);
                changed |= self.as_done_here(&slug, &mut repo.prs);
                self.answered(&slug, None);
                changed |= self.deploys.get(&slug) != Some(&repo.deploys);
                self.deploys.insert(slug.clone(), repo.deploys);
                changed |= self.prs.get(&slug) != Some(&repo.prs);
                self.prs.insert(slug, repo.prs);
                if repo.login.is_some() && repo.login != self.login {
                    self.login = repo.login;
                    changed = true;
                }
                changed |= self.at.replace(now.ms).is_none();
                changed
            }
            Err(e) => {
                self.answered(&slug, Some(e));
                false
            }
        }
    }

    /// The PRs sessions made in repos whose PRs aren't read, filed under the repo each was asked
    /// for by, which is how the sessions' links name it (codealong-github's `parse_made_with`).
    fn on_made(&mut self, result: Result<Made, Failure>, now: Now) -> bool {
        let found = match result {
            Ok(found) => found,
            Err(e) => {
                self.answered(github::MADE, Some(e));
                return false;
            }
        };
        let mut made: HashMap<String, Vec<PrRaw>> = HashMap::new();
        for (slug, pr) in found.prs {
            made.entry(slug).or_default().push(pr);
        }
        let mut changed = false;
        for (slug, prs) in made.iter_mut() {
            // From GitHub's answer as it came, as `on_repo` learns.
            changed |= self.heads.learn(slug, prs, now.ms);
            changed |= self.as_done_here(slug, prs);
        }
        // A repo no longer read keeps its last read (`board::pr_items`), which a PR read by its
        // number brings up to date: once later PRs crowd it out of the ones read, the board shows
        // it as that read had it, which was open for one merged after the repo stopped being read.
        // Only a copy as new as the read's: an answer kept on disk can be older than the read.
        for (slug, read) in &made {
            for prs in self.prs.iter_mut().filter(|(s, _)| s.eq_ignore_ascii_case(slug)).map(|(_, prs)| prs) {
                for pr in prs.iter_mut() {
                    if let Some(now) = read.iter().find(|p| p.number == pr.number && p.updated_at >= pr.updated_at) {
                        if *pr != *now {
                            *pr = now.clone();
                            changed = true;
                        }
                    }
                }
            }
        }
        changed |= self.made != made;
        self.made = made;
        if found.login.is_some() && found.login != self.login {
            self.login = found.login;
            changed = true;
        }
        self.answered(github::MADE, None);
        changed |= self.at.replace(now.ms).is_none();
        changed
    }

    /// GitHub's search for the PRs that wait on your review, each filed under the repo it's in
    /// here, by the name GitHub has for it now; a repo with no checkout here is left out, as its
    /// PRs are (`not_here`).
    fn on_requested(&mut self, result: Result<Requested, Failure>, seeds: &[LaneSeed], now: Now) -> bool {
        let found = match result {
            Ok(found) => found,
            Err(e) => {
                self.answered(github::REQUESTED, Some(e));
                return false;
            }
        };
        let here = self.here(seeds);
        self.found_in = found.prs.iter().map(|(slug, _)| slug.clone()).collect();
        let mut requested: HashMap<String, Vec<PrRaw>> = HashMap::new();
        for (slug, pr) in found.prs {
            if let Some(local) = here.get(&slug.to_lowercase()) {
                requested.entry(local.clone()).or_default().push(pr);
            }
        }
        // As with a repo's own PRs (`on_repo`): an answer asked for before you approved a PR
        // here still lists it.
        let asked = self.schedule.last;
        let before = (self.approved_here.len(), self.merged_here.len());
        self.approved_here.retain(|(s, n), (at, _)| {
            if asked.is_some_and(|t| t >= *at) {
                return false;
            }
            if let Some(prs) = requested.get_mut(s) {
                prs.retain(|p| p.number != *n);
            }
            true
        });
        // One merged here stays, merged: one asked for after has GitHub's word, which no longer
        // lists it.
        let previous = std::mem::take(&mut self.requested);
        self.merged_here.retain(|(s, n), (at, ms)| {
            if asked.is_some_and(|t| t >= *at) {
                return false;
            }
            let list = requested.entry(s.clone()).or_default();
            match list.iter_mut().find(|p| p.number == *n) {
                Some(pr) => shown_merged(pr, *ms),
                None => {
                    if let Some(was) = previous.get(s).and_then(|prs| prs.iter().find(|p| p.number == *n)) {
                        list.push(was.clone());
                    }
                }
            }
            true
        });
        requested.retain(|_, prs| !prs.is_empty());
        let mut changed = (self.approved_here.len(), self.merged_here.len()) != before;
        if changed {
            self.confirmed += 1;
        }
        changed |= requested != previous;
        self.requested = requested;
        if found.login.is_some() && found.login != self.login {
            self.login = found.login;
            changed = true;
        }
        self.answered(github::REQUESTED, None);
        changed |= self.at.replace(now.ms).is_none();
        self.searched = true;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Checks, LastReviewState, Merge, Origin, PrState, StaleApproval};
    use std::path::PathBuf;
    use std::sync::mpsc::channel;

    /// A made-up time, and one so many seconds on.
    fn clock() -> Now {
        Now { at: Instant::now(), ms: 1_800_000_000_000 }
    }

    fn after(now: Now, secs: u64) -> Now {
        Now { at: now.at + Duration::from_secs(secs), ms: now.ms + secs as i64 * 1000 }
    }

    /// GitHub with nobody listening for what it asks in the background.
    fn quiet() -> GhPoll {
        GhPoll::new(Arc::new(|_| {}))
    }

    /// A worktree of `slug`'s repo on `branch`, whose default branch is main.
    fn seed(path: &str, slug: &str, branch: &str) -> LaneSeed {
        LaneSeed {
            path: PathBuf::from(path),
            project: "P".into(),
            repo: "repo".into(),
            repo_slug: Some(slug.into()),
            head_owners: Vec::new(),
            callsign: "repo".into(),
            origin: Origin::Main,
            branch: Some(branch.into()),
            head: None,
            default_branch: Some("main".into()),
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        }
    }

    fn pr(number: u64) -> PrRaw {
        PrRaw {
            number,
            title: "Tune issue verification".into(),
            url: "u".into(),
            state: PrState::Open,
            head_ref: "app4".into(),
            head_owner: None,
            writes: None,
            merging: false,
            head_oid: None,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            checks: Checks::default(),
            merge: Merge::Clean,
            author: Some("sam-reviewer".into()),
            base_ref: Some("main".into()),
            created_at: 0,
            additions: 0,
            deletions: 0,
            changed_files: 0,
            review_requested: true,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            assigned: None,
            authored_by: None,
            labels: Vec::new(),
            last_review: None,
            stale_approval: None,
            head_at: None,
            said: Vec::new(),
            said_from: None,
            changes_asked: Vec::new(),
        }
    }

    #[test]
    fn a_poll_goes_once_a_minute_and_a_refresh_not_right_after_one() {
        let mut s = Schedule::default();
        let t = clock();
        assert!(s.due(t.at) && s.may_start(false, t), "nothing sent yet");
        s.start(vec![], vec![], BTreeSet::new(), t);
        assert!(!s.may_start(true, t), "one is on its way");
        assert!(!s.ended(), "nothing was asked for meanwhile");

        // The engine's own poll goes when the minute is up; a window's refresh needs only
        // twenty seconds to have passed.
        assert!(!s.due(t.at + Duration::from_secs(59)) && s.due(t.at + EVERY));
        assert!(!s.may_start(false, after(t, 19)));
        assert!(s.may_start(true, after(t, 19)));
        assert!(s.may_start(false, after(t, ASKED_LATELY.as_secs())));

        // While GitHub is left alone nothing goes, forced or not.
        s.out_of_points(None, t);
        assert!(!s.may_start(true, after(t, 599)));
        assert!(s.may_start(true, after(t, 600)));
        // A laptop that slept through most of it: only the clock went on, and the hold is over.
        assert!(s.may_start(true, Now { at: after(t, 60).at, ms: t.ms + HOLD_MS }));
    }

    #[test]
    fn a_repo_whose_deploy_is_on_its_way_is_read_till_it_ends() {
        let t = clock();
        let slug = "sprucehq/spark".to_string();
        // Its PR merged and its worktree went: only the main checkout is left, which alone has no
        // PRs read.
        let seeds = [seed("/x/spark", &slug, "main")];
        let going = github::Deployment { environment: "production".into(), commit: "c1".into(), went: github::Went::Going, created_at: t.ms - 60_000, live_at: None, description: None, log_url: None };
        let with = |d: github::Deployment| {
            let mut gh = quiet();
            gh.deploys.insert(slug.clone(), github::Deploys { deployments: vec![d], merged: HashMap::new() });
            gh
        };
        let ask = with(going.clone()).ask(&seeds, true, t).unwrap();
        assert_eq!(ask.slugs, [slug.clone()]);
        assert!(ask.busy.contains(&slug), "and read as often as running checks");
        let ended = github::Deployment { went: github::Went::Deployed, ..going.clone() };
        assert!(with(ended).ask(&seeds, true, t).unwrap().slugs.is_empty());
        // Nor one with no checkout here any more.
        assert!(with(going).ask(&[seed("/x/spur", "spurhq/spur", "main")], true, t).unwrap().slugs.is_empty());
    }

    #[test]
    fn a_poll_asks_by_what_was_read_and_what_points_are_left() {
        let mut gh = quiet();
        let t = clock();
        let stamp = Stamp { glance: "a".into(), at: t.ms };

        // No worktree's repo is on GitHub: nothing is asked, and nothing is on its way.
        let plain = LaneSeed { repo_slug: None, ..seed("/x/notes", "", "main") };
        assert!(gh.ask(&[plain.clone()], true, t).is_none());
        assert!(!gh.schedule.inflight && gh.schedule.last.is_none());

        // Only a repo with a worktree off its default branch has its PRs read; the search goes
        // for any.
        let seeds = [seed("/x/spark", "sprucehq/spark", "main"), seed("/x/spark-app4", "sprucehq/spark", "app4"), seed("/x/spur", "spurhq/spur", "main"), plain];
        gh.schedule.stamps.insert("sprucehq/spark".into(), stamp.clone());
        gh.prs.insert("sprucehq/spark".into(), vec![PrRaw { checks: Checks { pending: 1, ..Checks::default() }, updated_at: t.ms - 60_000, ..pr(1) }]);
        gh.prs.insert("spurhq/spur".into(), vec![pr(2)]);
        let ask = gh.ask(&seeds, true, t).unwrap();
        assert_eq!(ask.slugs, ["sprucehq/spark"]);
        assert_eq!(ask.have.get("sprucehq/spark"), Some(&stamp));
        assert_eq!(ask.busy.iter().collect::<Vec<_>>(), ["sprucehq/spark"], "its checks are running");
        assert!(!ask.all && !ask.thrifty);
        assert_eq!((gh.schedule.inflight, gh.schedule.last), (true, Some(t.at)));
        assert!(gh.ask(&seeds, true, after(t, 60)).is_none(), "one is on its way");

        // Something you did on GitHub from here: everything is read, once.
        gh.schedule.ended();
        gh.schedule.refetch();
        assert!(gh.ask(&seeds, true, after(t, 60)).unwrap().all);
        gh.schedule.ended();
        assert!(!gh.ask(&seeds, true, after(t, 120)).unwrap().all);
        gh.schedule.ended();

        // Few points left in an hour that hasn't ended: the poll is told to be thrifty.
        gh.schedule.answered(Some(Points { left: github::RESERVE - 1, resets: t.ms + 600_000 }), t.ms);
        assert!(gh.ask(&seeds, true, after(t, 180)).unwrap().thrifty);
        gh.schedule.ended();
        assert!(!gh.ask(&seeds, true, after(t, 601)).unwrap().thrifty, "that hour has ended");
    }

    #[test]
    fn github_is_left_alone_once_its_points_are_gone() {
        let mut gh = quiet();
        let now = clock();
        let stamp = Stamp { glance: "a".into(), at: 1 };
        let unloaded = || Failure::Other("GitHub: couldn't load PRs for a/b".into());
        let glance = |gh: &mut GhPoll, seen: Result<Glance, Failure>, now: Now, changed: bool| {
            assert_eq!(gh.on_event(Event::Glance(seen), &[], now), changed);
        };

        // A glance: GitHub answered, whatever is read after it. A repo's failure is the repo's
        // to clear.
        gh.failures.insert(GLANCE.into(), Failure::Other("GitHub didn't answer".into()));
        gh.failures.insert("a/b".into(), unloaded());
        let points = |left: u64, resets: i64| Some(Points { left, resets: now.ms + resets });
        glance(&mut gh, Ok(Glance { login: Some("gwen".into()), points: points(120, 60_000), ..Glance::default() }), now, true);
        assert_eq!((gh.failures.keys().map(String::as_str).collect::<Vec<_>>(), gh.login()), (vec!["a/b"], Some("gwen")));
        assert_eq!(gh.at(), Some(now.ms));
        // GitHub's other counter answers, with plenty left; then the first again, with fewer.
        // What's left is the fewest, until that hour ends. Points alone change nothing on the board.
        glance(&mut gh, Ok(Glance { points: points(4800, 1_800_000), ..Glance::default() }), now, false);
        glance(&mut gh, Ok(Glance { points: points(110, 60_000), ..Glance::default() }), now, false);
        gh.schedule.points.sort_by_key(|p| p.left);
        assert_eq!(gh.schedule.points.iter().map(|p| p.left).collect::<Vec<_>>(), vec![110, 4800]);
        assert!(gh.schedule.thrifty(now.ms));
        // A counter whose hour has ended is forgotten at the next glance.
        glance(&mut gh, Ok(Glance { points: points(4790, 1_800_000), ..Glance::default() }), after(now, 61), false);
        assert_eq!(gh.schedule.points.iter().map(|p| p.left).collect::<Vec<_>>(), vec![4790]);
        // A repo GitHub doesn't show you: its failure, which comes next, isn't cleared first.
        glance(&mut gh, Ok(Glance { repos: HashMap::from([("a/b".to_string(), None)]), ..Glance::default() }), now, false);
        assert!(gh.failures.contains_key("a/b"));
        // Until it answers.
        gh.on_event(Event::Repo("a/b".into(), Ok(RepoPrs { deploys: Default::default(), login: None, prs: vec![] }), None), &[], now);
        assert!(gh.failures.is_empty());

        // What an answer was read at is noted; a failure keeps the one before.
        gh.on_read("a/b", None, Some(stamp.clone()), now);
        gh.on_read("a/b", Some(&unloaded()), None, now);
        assert_eq!(gh.schedule.stamps.get("a/b"), Some(&stamp));
        assert!(gh.schedule.hold.is_none());

        // Out of points, said by a glance or by a read: GitHub is left alone for a while.
        let refused = Failure::RateLimited { resets: None, said: String::new() };
        gh.on_read("a/b", Some(&refused), None, now);
        assert_eq!(gh.schedule.hold, Some(now.ms + HOLD_MS));
        gh.schedule.hold = None;
        let refusal = |resets: Option<i64>| Err(Failure::RateLimited { resets, said: String::new() });
        glance(&mut gh, refusal(None), now, true);
        assert_eq!(gh.schedule.hold, Some(now.ms + HOLD_MS), "nothing said when the hour ends");
        assert_eq!(gh.failures.get(GLANCE), Some(&refused));
        let said = gh.notice().unwrap();
        assert_eq!((said.key.as_str(), said.title.as_str(), said.until), ("github", "GitHub rate limit reached", None));
        assert_eq!(said.text, "GitHub: your account's rate limit is used up, so PRs wait until it resets. `gh` and your agents draw on the same limit.");
        // A glance had said the hour was nearly spent, and when it ends: asked again then, and
        // the notice says when.
        let ends = now.ms + 120_000;
        gh.schedule.points = vec![Points { left: 4000, resets: now.ms + 60_000 }, Points { left: 12, resets: ends }];
        glance(&mut gh, refusal(None), now, true);
        assert_eq!(gh.schedule.hold, Some(ends + 5_000), "until the hour ends, and a moment more");
        assert_eq!(gh.notice().unwrap().until, Some(ends));
        // The refusal itself says when: that's GitHub's word.
        glance(&mut gh, refusal(Some(ends + 60_000)), now, true);
        assert_eq!(gh.notice().unwrap().until, Some(ends + 60_000));
        assert_eq!(gh.schedule.hold, Some(ends + 65_000));
        // No poll goes meanwhile, and one does once the hour has ended.
        let seeds = [seed("/x/spark-app4", "sprucehq/spark", "app4")];
        assert!(gh.ask(&seeds, true, after(now, 184)).is_none());
        assert!(!gh.schedule.inflight);
        // Another failure of GitHub's has no hour to wait out.
        let refusal_was = gh.failures.remove(GLANCE).unwrap();
        gh.failures.insert("a/b".into(), unloaded());
        let said = gh.notice().unwrap();
        assert_eq!((said.title.as_str(), said.text.as_str(), said.until), ("GitHub didn't answer", "GitHub: couldn't load PRs for a/b", None));
        gh.failures.clear();
        gh.failures.insert(GLANCE.into(), refusal_was);
        // A read refused the same way: the next glance that's answered ends both.
        gh.on_event(Event::Repo("a/b".into(), Err(refused.clone()), None), &[], now);
        glance(&mut gh, Ok(Glance::default()), now, true);
        assert!(gh.schedule.hold.is_none() && gh.failures.is_empty() && gh.notice().is_none());
        assert!(gh.ask(&seeds, true, now).is_some());
    }

    fn burst(wait: Option<i64>) -> Failure {
        Failure::SecondaryLimit { wait, said: "gh gh: You have exceeded a secondary rate limit. (HTTP 403)".into() }
    }

    /// Four polls' reads were turned down on 2026-12-29 with points left, each a few seconds after
    /// the poll's glance was answered: the notice said the hour's points were used up, and GitHub
    /// was left alone for ten minutes.
    #[test]
    fn a_pause_github_asks_for_is_waited_out_and_said_as_what_it_is() {
        let mut gh = quiet();
        let t = clock();
        let seeds = [seed("/x/app-dev", "northwind/app", "dev")];
        let glance = |left: u64| Event::Glance(Ok(Glance { points: Some(Points { left, resets: t.ms + 1_800_000 }), ..Glance::default() }));
        gh.ask(&seeds, true, t).unwrap();
        gh.on_event(glance(4000), &seeds, after(t, 5));
        assert!(gh.on_event(Event::Repo("northwind/app".into(), Err(burst(None)), None), &seeds, after(t, 10)));
        gh.on_event(Event::Requested(Err(burst(None)), None), &seeds, after(t, 12));
        gh.on_event(Event::PollEnded, &seeds, after(t, 12));
        let said = gh.notice().unwrap();
        assert_eq!((said.key.as_str(), said.title.as_str(), said.until), ("github", "GitHub asked for a pause", Some(after(t, 72).ms)));
        assert_eq!(said.text, burst(None).to_string(), "once, however many reads were turned down");
        // A minute, GitHub's least, from the last it turned down: not ten, nor till the hour ends.
        assert!(gh.ask(&seeds, true, after(t, 71)).is_none());
        gh.heads.asked = None;
        gh.ask_heads(&[want("northwind/app", "a1")], after(t, 71));
        assert!(!gh.heads.inflight, "nor is it asked about merged PRs");
        gh.tick(&seeds, after(t, 71));
        assert!(!gh.schedule.inflight && !gh.names.inflight, "nor what a repo is called now");
        assert!(gh.ask(&seeds, true, after(t, 72)).is_some());
        gh.on_event(glance(3990), &seeds, after(t, 75));
        assert_eq!(gh.notice(), None, "GitHub answers again");
    }

    #[test]
    fn a_pause_is_as_long_as_github_says_and_longer_each_time_its_asked_again() {
        let t = clock();
        // One poll after another, each sent as the pause before it ends, whose reads are turned
        // down, told these waits: how long each pause is, in seconds.
        let pauses = |s: &mut Schedule, mut at: Now, polls: &[&[Option<i64>]]| -> Vec<i64> {
            polls
                .iter()
                .map(|waits| {
                    s.start(vec![], vec![], BTreeSet::new(), at);
                    let heard = after(at, 1);
                    let lines = waits.iter().filter_map(|wait| s.refused(&burst(*wait), s.last, heard)).count();
                    assert_eq!(lines, 1, "server.log has it once for all a poll asked");
                    s.ended();
                    let until = s.pause.unwrap();
                    assert!(s.held(until - 1) && !s.held(until));
                    let secs = (until - heard.ms) / 1000;
                    at = after(heard, secs as u64);
                    secs
                })
                .collect()
        };
        let mut s = Schedule::default();
        // Without a word of how long: a minute, then twice as long each time, ten minutes at most.
        // The reads of one poll are turned down together, which is once.
        let none: &[Option<i64>] = &[None, None, None];
        assert_eq!(pauses(&mut s, t, &[none, none, none, none, none, none]), [60, 120, 240, 480, 600, 600]);
        // A poll that's answered: the next is the first again.
        let later = after(t, 7200);
        s.start(vec![], vec![], BTreeSet::new(), later);
        s.answered(None, later.ms);
        s.ended();
        assert!(!s.held(later.ms));
        assert_eq!(pauses(&mut s, after(later, 60), &[none]), [60]);

        // As long as GitHub says, the longest a poll was told, and never shorter for being asked
        // for again.
        let mut s = Schedule::default();
        assert_eq!(pauses(&mut s, t, &[&[Some(30_000)], &[Some(30_000), None], &[Some(900_000), Some(5_000)]]), [30, 120, 900]);

        // What's logged is GitHub's words, and how long it's left alone.
        let mut s = Schedule::default();
        assert_eq!(s.refused(&burst(Some(90_000)), None, t).unwrap(), "GitHub asked for a pause, so it's left alone for 90 s: gh gh: You have exceeded a secondary rate limit. (HTTP 403)");
        let spent = Failure::RateLimited { resets: Some(t.ms + 600_000), said: "gh gh: API rate limit exceeded for user ID 1.".into() };
        let mut s = Schedule::default();
        assert_eq!(s.refused(&spent, None, t).unwrap(), "GitHub rate limit reached, so it's left alone for 605 s: gh gh: API rate limit exceeded for user ID 1.");
    }

    /// The asking about merged PRs goes beside a poll: what one is told holds for the other.
    #[test]
    fn a_glance_answered_during_a_pause_doesnt_end_it() {
        let mut gh = quiet();
        let t = clock();
        let seeds = [seed("/x/app-dev", "northwind/app", "dev")];
        gh.ask(&seeds, true, t).unwrap();
        gh.heads.asked = Some(t.at);
        gh.on_event(Event::Heads(vec![asked("northwind/app", &["a1"], &[], Some(burst(Some(300_000))))]), &seeds, after(t, 1));
        gh.on_event(Event::Glance(Ok(Glance::default())), &seeds, after(t, 2));
        gh.on_event(Event::PollEnded, &seeds, after(t, 3));
        assert_eq!(gh.notice().and_then(|n| n.until), Some(after(t, 301).ms));
        assert!(gh.ask(&seeds, true, after(t, 300)).is_none());
        // Out of points isn't so: an answer means there are some.
        let mut gh = quiet();
        gh.on_event(Event::Glance(Err(Failure::RateLimited { resets: Some(t.ms + 600_000), said: String::new() })), &seeds, t);
        gh.on_event(Event::Glance(Ok(Glance::default())), &seeds, after(t, 1));
        assert!(gh.notice().is_none() && !gh.schedule.held(after(t, 1).ms));
    }

    /// The repos and the search are read at once, each answer applied as it lands: which lands
    /// last mustn't decide whether a failure is said.
    #[test]
    fn a_failure_stays_until_what_failed_answers_again() {
        let mut gh = quiet();
        let t = clock();
        let seeds = [seed("/x/a-dev", "o/a", "dev"), seed("/x/b-dev", "o/b", "dev")];
        let ok = |slug: &str| Event::Repo(slug.into(), Ok(RepoPrs { deploys: Default::default(), login: None, prs: vec![] }), None);
        let failed = |slug: &str| Event::Repo(slug.into(), Err(Failure::Other(format!("GitHub: couldn't load PRs for {slug}"))), None);
        let text = |gh: &GhPoll| gh.notice().map(|n| n.text);
        gh.ask(&seeds, true, t).unwrap();
        gh.on_event(Event::Glance(Ok(Glance::default())), &seeds, t);
        gh.on_event(failed("o/a"), &seeds, t);
        gh.on_event(ok("o/b"), &seeds, t);
        gh.on_event(Event::Requested(Ok(Requested::default()), None), &seeds, t);
        assert_eq!(text(&gh).as_deref(), Some("GitHub: couldn't load PRs for o/a"), "o/b and the search answering don't clear o/a's");
        // The search fails too: both are said, and o/a answering leaves the search's.
        let search = Failure::Other("GitHub: couldn't load your review requests".into());
        gh.on_event(Event::Requested(Err(search.clone()), None), &seeds, t);
        assert!(!gh.on_event(Event::PollEnded, &seeds, t), "what failed in this poll still stands");
        assert_eq!(text(&gh).as_deref(), Some("GitHub: couldn't load PRs for o/a GitHub: couldn't load your review requests"));
        gh.ask(&seeds, true, after(t, 60)).unwrap();
        gh.on_event(Event::Glance(Ok(Glance::default())), &seeds, after(t, 60));
        gh.on_event(ok("o/a"), &seeds, after(t, 60));
        assert_eq!(text(&gh), Some(search.to_string()));
        // A poll whose glance was answered and which had no need to read the search again: its
        // answer stands as it is, so nothing is wrong with it now.
        assert!(gh.on_event(Event::PollEnded, &seeds, after(t, 60)), "the notice goes");
        assert_eq!(gh.notice(), None);
        // Without a glance answered nothing is known to stand: a failure not read again stays.
        gh.on_event(failed("o/b"), &seeds, after(t, 120));
        gh.ask(&seeds, true, after(t, 120)).unwrap();
        gh.on_event(Event::Glance(Err(Failure::Other("GitHub didn't answer".into()))), &seeds, after(t, 120));
        gh.on_event(Event::PollEnded, &seeds, after(t, 120));
        assert_eq!(gh.failures.keys().collect::<Vec<_>>(), [GLANCE, "o/b"]);
        // `gh` signed out explains the rest, so it titles the notice.
        gh.on_event(Event::Requested(Err(Failure::SignedOut), None), &seeds, after(t, 120));
        assert_eq!(gh.notice().unwrap().title, "Signed out of GitHub");
    }

    #[test]
    fn a_repo_is_current_as_of_the_poll_that_read_it_or_found_it_unchanged() {
        let mut gh = quiet();
        let t = clock();
        let seeds = [seed("/x/a-dev", "o/a", "dev"), seed("/x/b-dev", "o/b", "dev")];
        let read = |slug: &str, mark: &str, at: i64| Event::Repo(slug.into(), Ok(RepoPrs { deploys: Default::default(), login: None, prs: vec![] }), Some(Stamp { glance: mark.into(), at }));
        let glance = |a: &str, b: &str| Event::Glance(Ok(Glance { repos: HashMap::from([("o/a".to_string(), Some(a.to_string())), ("o/b".to_string(), Some(b.to_string()))]), ..Glance::default() }));
        let current = |a: Option<i64>, b: Option<i64>| BTreeMap::from([("o/a".to_string(), a), ("o/b".to_string(), b)]);
        // A poll on its way that hasn't read them: both are asked about, neither current yet.
        gh.ask(&seeds, true, t).unwrap();
        assert_eq!(gh.current(), current(None, None));
        // It reads both: each is current as of when the poll was sent.
        gh.on_event(glance("1", "1"), &seeds, after(t, 1));
        gh.on_event(read("o/a", "1", t.ms), &seeds, after(t, 2));
        gh.on_event(read("o/b", "1", t.ms), &seeds, after(t, 3));
        gh.on_event(Event::PollEnded, &seeds, after(t, 3));
        assert_eq!(gh.current(), current(Some(t.ms), Some(t.ms)));
        // The next glance finds o/a as it was read and o/b changed: o/a is current as of this poll,
        // and o/b only once its read comes, which here fails.
        let next = after(t, 60);
        gh.ask(&seeds, true, next).unwrap();
        gh.on_event(glance("1", "2"), &seeds, after(next, 1));
        assert_eq!(gh.current(), current(Some(next.ms), Some(t.ms)));
        gh.on_event(Event::Repo("o/b".into(), Err(Failure::Other("GitHub: couldn't load PRs for o/b".into())), None), &seeds, after(next, 2));
        assert_eq!(gh.current(), current(Some(next.ms), Some(t.ms)));
    }

    #[test]
    fn a_kept_answer_given_while_github_refuses_is_only_as_current_as_its_stamp() {
        let mut gh = quiet();
        let t = clock();
        let seeds = [seed("/x/a-dev", "o/a", "dev")];
        // After a restart with no points left, the poll hands over what was kept from an hour ago.
        gh.ask(&seeds, true, t).unwrap();
        let hour_ago = t.ms - 3_600_000;
        gh.on_event(Event::Repo("o/a".into(), Ok(RepoPrs { deploys: Default::default(), login: None, prs: vec![pr(1)] }), Some(Stamp { glance: "1".into(), at: hour_ago })), &seeds, t);
        gh.on_event(Event::Glance(Err(Failure::RateLimited { resets: Some(t.ms + 600_000), said: String::new() })), &seeds, t);
        assert_eq!(gh.current(), BTreeMap::from([("o/a".to_string(), Some(hour_ago))]));
    }

    #[test]
    fn each_failure_has_its_own_few_words() {
        let mut gh = quiet();
        assert_eq!(gh.notice(), None);
        for (failure, title) in [(Failure::NotInstalled, "GitHub CLI isn't installed"), (Failure::SignedOut, "Signed out of GitHub")] {
            gh.on_event(Event::Requested(Err(failure.clone()), None), &[], clock());
            let said = gh.notice().unwrap();
            assert_eq!((said.key.as_str(), said.title.as_str(), said.until), ("github", title, None));
            assert_eq!(said.text, failure.to_string());
        }
    }

    #[test]
    fn github_is_asked_once_what_each_repo_is_called_now() {
        let mut gh = quiet();
        let t = Instant::now();
        let seeds = [seed("/x/spark", "SparkHQ/spark", "main"), seed("/x/spur", "spurhq/spur", "main")];
        let slugs = || seeds.iter().filter_map(|s| s.repo_slug.as_ref());
        // Until GitHub's asked, and has answered, a renamed repo here isn't known by its new name,
        // and clones.rs mustn't take it for one with no checkout.
        assert!(!gh.names_known(&seeds), "not asked yet");
        let asked = gh.names.to_ask(slugs(), t).unwrap();
        assert_eq!(asked.iter().collect::<Vec<_>>(), ["sparkhq/spark", "spurhq/spur"], "by the slug a remote has, lowercase");
        assert!(gh.names.to_ask(slugs(), t).is_none(), "an asking is on its way");
        assert!(!gh.names_known(&seeds), "on its way");

        // GitHub answered for one repo, which has another name now.
        assert!(gh.on_event(Event::RepoNames(vec![("sparkhq/spark".into(), Some("sprucehq/spark".into())), ("spurhq/spur".into(), None)]), &seeds, clock()), "a rename changes the board");
        assert_eq!(gh.renamed("SparkHQ/spark").map(String::as_str), Some("sprucehq/spark"));
        assert_eq!(gh.renamed("spurhq/spur"), None);
        assert!(!gh.names_known(&seeds), "one it didn't answer for may be renamed yet");
        assert!(gh.names_known(&seeds[..1]));
        assert!(!gh.names_known(&[seed("/x/new", "acme/new", "main")]), "a repo here since isn't");
        // The one it didn't answer for is asked about again after an hour, and only that one.
        assert!(gh.names.to_ask(slugs(), t + NAME_RETRY - Duration::from_secs(1)).is_none());
        assert!(!gh.names.inflight);
        assert_eq!(gh.names.to_ask(slugs(), t + NAME_RETRY).unwrap().iter().collect::<Vec<_>>(), ["spurhq/spur"]);
        assert!(!gh.on_event(Event::RepoNames(vec![("spurhq/spur".into(), Some("spurhq/spur".into()))]), &seeds, clock()), "a repo that kept its name changes nothing");
        assert_eq!(gh.renamed("spurhq/spur"), None, "a repo that kept its name says nothing more");
        assert!(gh.names_known(&seeds));
        // Every repo has its answer, so there's nothing to ask GitHub.
        gh.ask_names(&seeds, Now { at: t + NAME_RETRY * 3, ms: 0 });
        assert!(!gh.names.inflight);

        // An asking that fell over found nothing, and is over: its repos are asked about later.
        let mut gh = quiet();
        gh.names.to_ask(slugs(), t).unwrap();
        assert!(!gh.on_event(Event::RepoNames(Vec::new()), &seeds, clock()));
        assert!(!gh.names.inflight);
        assert!(!gh.names_known(&seeds));
        assert_eq!(gh.names.to_ask(slugs(), t + NAME_RETRY).map(|s| s.len()), Some(2));
        gh.on_event(Event::RepoNames(Vec::new()), &seeds, clock());
        assert!(!gh.names_known(&seeds), "however often it goes unanswered");
    }

    #[test]
    fn a_repo_the_search_found_is_here_once_a_rename_says_its_checkout_is_it() {
        let mut gh = quiet();
        let seeds = [seed("/x/old", "acme/old", "main")];
        gh.names.to_ask(seeds.iter().filter_map(|s| s.repo_slug.as_ref()), Instant::now()).unwrap();
        // The search answers before GitHub says what acme/old is called now.
        gh.on_event(Event::Requested(Ok(Requested { login: Some("gwen".into()), prs: vec![("acme/new".into(), pr(7))] }), None), &seeds, clock());
        assert_eq!(gh.not_here(&seeds).iter().collect::<Vec<_>>(), ["acme/new"]);
        assert!(!gh.names_known(&seeds));
        gh.on_event(Event::RepoNames(vec![("acme/old".into(), Some("acme/new".into()))]), &seeds, clock());
        assert!(gh.names_known(&seeds));
        assert!(gh.not_here(&seeds).is_empty(), "its checkout is the one here");
    }

    #[test]
    fn it_has_polled_only_once_a_poll_ends_whatever_answered_first() {
        let mut gh = quiet();
        let seeds = [seed("/r/spark", "sprucehq/spark", "feature")];
        let asked = PrRaw { review_requested: true, ..pr(7) };
        let reviews = |gh: &GhPoll| board::pr_items(&seeds, &[], gh.prs(), gh.requested(), gh.made(), Some("gwen"), &Default::default()).into_iter().filter(|p| p.waits_on_review()).count();
        // The search answers first: the board lists the review from it until the repo's read,
        // still to come, lists it instead (`board::pr_items`), so a repo whose reads fail still
        // shows what waits on you.
        let found = Requested { login: Some("gwen".into()), prs: vec![("sprucehq/spark".into(), asked.clone())] };
        gh.on_event(Event::Requested(Ok(found), None), &seeds, clock());
        assert_eq!(reviews(&gh), 1);
        assert!(!gh.polled());
        gh.on_event(Event::Repo("sprucehq/spark".into(), Ok(RepoPrs { deploys: Default::default(), login: Some("gwen".into()), prs: vec![asked] }), None), &seeds, clock());
        assert_eq!(reviews(&gh), 1, "once, from the repo's read");
        assert!(!gh.polled());
        assert!(gh.on_event(Event::PollEnded, &seeds, clock()), "the board says so at once");
        assert!(gh.polled(), "and the poll that brought both has ended");
        assert!(!gh.on_event(Event::PollEnded, &seeds, after(clock(), 60)), "and only once");
    }

    #[test]
    fn a_poll_whose_search_failed_hasnt_polled_until_one_answers() {
        let mut gh = quiet();
        let seeds = [seed("/r/spark", "sprucehq/spark", "feature")];
        // Offline at launch: nothing came, so what waits on you isn't known.
        gh.on_event(Event::Requested(Err(Failure::Other("GitHub didn't answer".into())), None), &seeds, clock());
        gh.on_event(Event::PollEnded, &seeds, clock());
        assert!(!gh.polled());
        // Back online, the next poll brings it.
        gh.on_event(Event::Requested(Ok(Requested::default()), None), &seeds, after(clock(), 60));
        assert!(!gh.polled(), "not before its poll ends");
        gh.on_event(Event::PollEnded, &seeds, after(clock(), 60));
        assert!(gh.polled());
    }

    #[test]
    fn a_snapshots_one_pass_has_polled_once_its_search_answered() {
        let seeds = [seed("/r/spark", "sprucehq/spark", "feature"), seed("/r/web", "sprucehq/web", "feature")];
        fn refused<T>() -> Result<T, Failure> {
            Err(Failure::Other("GitHub didn't answer".into()))
        }
        let pass =|search: Result<Requested, Failure>, web: Result<RepoPrs, Failure>| {
            let mut gh = quiet();
            gh.take(github::Answer::Requested(search, None), &seeds, clock());
            gh.take(github::Answer::Repo("sprucehq/spark".into(), Ok(RepoPrs::default()), None), &seeds, clock());
            gh.take(github::Answer::Repo("sprucehq/web".into(), web, None), &seeds, clock());
            gh.took_all(vec!["sprucehq/spark".into(), "sprucehq/web".into()]);
            gh
        };
        let all = pass(Ok(Requested::default()), Ok(RepoPrs::default()));
        assert!(all.polled(), "everything GitHub had came in the one pass");
        assert!(all.current().values().all(Option::is_some));
        assert!(!pass(refused(), Ok(RepoPrs::default())).polled(), "what waits on you isn't known");
        // A repo whose read failed is one asked about and never read, as after a poll.
        let failed = pass(Ok(Requested::default()), refused());
        assert!(failed.polled());
        assert_eq!(failed.current().get("sprucehq/web"), Some(&None));
        assert!(failed.current()["sprucehq/spark"].is_some());
    }

    #[test]
    fn a_pr_approved_here_stops_asking_at_once() {
        let mut gh = quiet();
        let slug = "sprucehq/spark".to_string();
        let asked = |gh: &GhPoll| gh.prs()[&slug][0].review_requested;
        let answer = |requested: bool| Event::Repo(slug.clone(), Ok(RepoPrs { deploys: Default::default(), login: Some("gwen".into()), prs: vec![PrRaw { review_requested: requested, head_oid: Some("c0ffee1".into()), ..pr(1089) }] }), None);
        gh.prs.insert(slug.clone(), vec![PrRaw { head_oid: Some("c0ffee1".into()), ..pr(1089) }]);
        let yours = |gh: &GhPoll| gh.prs()[&slug][0].last_review.clone();
        let sent = clock();

        // A poll is on its way when you approve.
        gh.schedule.inflight = true;
        gh.schedule.last = Some(sent.at);
        assert!(gh.on_approved(slug.clone(), 1089, Verdict::Approve, None, &[], after(sent, 1)));
        assert!(!asked(&gh), "the board stops asking at once");
        let approved = LastReview { state: LastReviewState::Approved, commit: Some("c0ffee1".into()), at: Some(after(sent, 1).ms), words: false };
        assert_eq!(yours(&gh), Some(approved.clone()), "and shows your approval, of the commit it's at");
        assert!(gh.schedule.again, "GitHub is asked again once the poll returns");
        // That poll was answered before GitHub had your review.
        assert!(gh.on_event(answer(true), &[], after(sent, 2)));
        assert!(!asked(&gh), "an answer asked for before the approval doesn't bring it back");
        assert_eq!(yours(&gh), Some(approved), "nor take your review away");
        assert!(!gh.on_event(Event::PollEnded, &[], after(sent, 2)), "the end of a poll changes nothing on the board");
        assert!(!gh.schedule.inflight && !gh.schedule.again);
        assert!(gh.schedule.all, "and everything is read then, whatever its glance says");

        // An answer asked for after it is GitHub's word, a new request included.
        gh.schedule.last = Some(after(sent, 3).at);
        gh.on_event(answer(true), &[], after(sent, 4));
        assert!(asked(&gh));
        assert_eq!(yours(&gh), None);
        assert!(gh.approved_here.is_empty());

        // A draft's review is of the commit the draft was begun on.
        assert!(gh.on_approved(slug.clone(), 1089, Verdict::RequestChanges, Some("bead123".into()), &[], after(sent, 5)));
        assert_eq!(yours(&gh).map(|r| (r.state, r.commit)), Some((LastReviewState::Changes, Some("bead123".into()))));
    }

    #[test]
    fn an_approval_here_of_the_commit_a_pr_is_at_leaves_none_stale() {
        let mut gh = quiet();
        let slug = "sprucehq/spark".to_string();
        let stale = Some(StaleApproval { by: vec!["ana".into()], commit: "a11ce55".into() });
        let shown = |gh: &GhPoll| gh.prs()[&slug][0].stale_approval.clone();
        gh.prs.insert(slug.clone(), vec![PrRaw { head_oid: Some("c0ffee1".into()), stale_approval: stale.clone(), ..pr(1089) }]);
        let sent = clock();
        // A comment, or a review of a draft begun on an earlier commit, approves nothing new.
        gh.on_approved(slug.clone(), 1089, Verdict::Comment, None, &[], after(sent, 1));
        gh.on_approved(slug.clone(), 1089, Verdict::Approve, Some("a11ce55".into()), &[], after(sent, 2));
        assert_eq!(shown(&gh), stale);
        gh.on_approved(slug.clone(), 1089, Verdict::Approve, None, &[], after(sent, 3));
        assert_eq!(shown(&gh), None, "an approval of the commit it's at");
        // And so does an answer asked for before GitHub had it.
        gh.schedule.last = Some(sent.at);
        let answer = Event::Repo(slug.clone(), Ok(RepoPrs { deploys: Default::default(), login: Some("gwen".into()), prs: vec![PrRaw { head_oid: Some("c0ffee1".into()), stale_approval: stale, ..pr(1089) }] }), None);
        gh.on_event(answer, &[], after(sent, 4));
        assert_eq!(shown(&gh), None, "an answer from before it");
    }

    #[test]
    fn a_pr_approved_here_leaves_the_ones_that_wait_on_you() {
        let mut gh = quiet();
        let seeds = [seed("/x/spark", "SparkHQ/spark", "main")];
        gh.names.now.insert("sparkhq/spark".into(), "sprucehq/spark".into());
        let found = || Event::Requested(Ok(Requested { login: Some("gwen".into()), prs: vec![("sprucehq/spark".into(), pr(7)), ("else/where".into(), pr(8))] }), None);
        let sent = clock();
        gh.schedule.last = Some(sent.at);

        // Filed under the slug the repo has here, by the name GitHub has for it now; a repo with
        // no checkout here is left out, and named for clones.rs.
        assert!(gh.on_event(found(), &seeds, sent));
        assert_eq!(gh.requested().keys().collect::<Vec<_>>(), ["SparkHQ/spark"]);
        assert_eq!(gh.not_here(&seeds).iter().collect::<Vec<_>>(), ["else/where"]);
        assert_eq!((gh.login(), gh.at()), (Some("gwen"), Some(sent.ms)));

        // Approved here: gone at once, and an answer asked for before doesn't bring it back.
        gh.schedule.inflight = true;
        assert!(gh.on_approved("SparkHQ/spark".into(), 7, Verdict::Comment, None, &seeds, after(sent, 1)));
        assert!(gh.requested()["SparkHQ/spark"].is_empty());
        gh.on_event(found(), &seeds, after(sent, 2));
        assert!(gh.requested().get("SparkHQ/spark").is_none_or(|prs| prs.is_empty()));
        // One asked for after is GitHub's word.
        gh.schedule.last = Some(after(sent, 3).at);
        gh.on_event(found(), &seeds, after(sent, 4));
        assert_eq!(gh.requested()["SparkHQ/spark"].len(), 1);
    }

    #[test]
    fn a_review_here_of_a_pr_listed_from_the_search_alone_outlasts_its_repos_first_read() {
        let mut gh = quiet();
        let slug = "sprucehq/spark".to_string();
        let seeds = [seed("/r/spark", "sprucehq/spark", "feature")];
        // Assigned to you, and found by the search before the repo's first read has come, so the
        // board lists it from the search (`board::pr_items`).
        let assigned = PrRaw { head_oid: Some("c0ffee1".into()), assigned: Some(github::Assigned { by: "ken".into(), at: 10 }), ..pr(7) };
        let sent = clock();
        gh.schedule.last = Some(sent.at);
        gh.on_event(Event::Requested(Ok(Requested { login: Some("gwen".into()), prs: vec![(slug.clone(), assigned.clone())] }), None), &seeds, sent);
        gh.schedule.inflight = true;
        assert!(gh.on_approved(slug.clone(), 7, Verdict::Comment, None, &seeds, after(sent, 1)));
        // The repo's first read, asked for before your review, comes after it: your review
        // answers the assignment all the same.
        gh.on_event(Event::Repo(slug.clone(), Ok(RepoPrs { deploys: Default::default(), login: Some("gwen".into()), prs: vec![assigned] }), None), &seeds, after(sent, 2));
        let pr = &gh.prs()[&slug][0];
        assert_eq!(pr.last_review.as_ref().map(|r| (r.state, r.commit.as_deref())), Some((LastReviewState::Commented, Some("c0ffee1"))));
        assert_eq!(pr.assigned_review(Some("gwen")), None);
    }

    #[test]
    fn a_pr_merged_here_shows_merged_at_once() {
        let mut gh = quiet();
        let slug = "sprucehq/spark".to_string();
        let state = |gh: &GhPoll| (gh.prs()[&slug][0].state, gh.prs()[&slug][0].merged_at.is_some(), gh.prs()[&slug][0].review_requested);
        let answer = || Event::Repo(slug.clone(), Ok(RepoPrs { deploys: Default::default(), login: Some("gwen".into()), prs: vec![PrRaw { review_requested: true, ..pr(1089) }] }), None);
        gh.prs.insert(slug.clone(), vec![PrRaw { review_requested: true, ..pr(1089) }]);
        let sent = clock();

        // A poll is on its way when you merge.
        gh.schedule.inflight = true;
        gh.schedule.last = Some(sent.at);
        assert!(gh.on_merged(slug.clone(), 1089, &[], after(sent, 1)));
        assert_eq!(state(&gh), (PrState::Merged, true, false), "merged at once, and waiting on no review");
        assert_eq!(gh.prs()[&slug][0].merged_at, Some(after(sent, 1).ms));
        assert!(gh.schedule.again, "GitHub is asked again once the poll returns");
        // That poll was answered before GitHub had merged it.
        gh.on_event(answer(), &[], after(sent, 2));
        assert_eq!(state(&gh), (PrState::Merged, true, false), "an answer asked for before the merge doesn't open it again");

        // An answer asked for after it is GitHub's word.
        gh.schedule.last = Some(after(sent, 3).at);
        gh.on_event(answer(), &[], after(sent, 4));
        assert_eq!(state(&gh).0, PrState::Open);
        assert!(gh.merged_here.is_empty());
    }

    #[test]
    fn a_pr_merged_here_stays_merged_among_the_ones_that_waited_on_you() {
        let mut gh = quiet();
        let seeds = [seed("/x/spark", "SparkHQ/spark", "main")];
        gh.names.now.insert("sparkhq/spark".into(), "sprucehq/spark".into());
        let found = |prs: Vec<PrRaw>| Event::Requested(Ok(Requested { login: Some("gwen".into()), prs: prs.into_iter().map(|p| ("sprucehq/spark".to_string(), p)).collect() }), None);
        let asked = || PrRaw { review_requested: true, ..pr(7) };
        let sent = clock();
        gh.schedule.last = Some(sent.at);
        gh.on_event(found(vec![asked()]), &seeds, sent);

        // Merged here: it stays listed, merged, as the search lists only open PRs.
        gh.schedule.inflight = true;
        assert!(gh.on_merged("SparkHQ/spark".into(), 7, &seeds, after(sent, 1)));
        let seven = |gh: &GhPoll| gh.requested().get("SparkHQ/spark").and_then(|prs| prs.iter().find(|p| p.number == 7)).map(|p| (p.state, p.review_requested));
        assert_eq!(seven(&gh), Some((PrState::Merged, false)));
        // A search asked for before the merge still lists it open, or already doesn't list it.
        gh.on_event(found(vec![asked()]), &seeds, after(sent, 2));
        assert_eq!(seven(&gh), Some((PrState::Merged, false)));
        gh.on_event(found(vec![]), &seeds, after(sent, 2));
        assert_eq!(seven(&gh), Some((PrState::Merged, false)));
        // One asked for after is GitHub's word, which no longer lists it.
        gh.schedule.last = Some(after(sent, 3).at);
        gh.on_event(found(vec![]), &seeds, after(sent, 4));
        assert_eq!(seven(&gh), None);
        assert!(gh.merged_here.is_empty());
    }

    /// A poll runs on a thread nobody watches. If it fell over without a word, the poll would
    /// stay on its way and GitHub would never be asked again.
    #[test]
    fn a_poll_that_falls_over_is_over() {
        let (tx, rx) = channel();
        let tx = std::sync::Mutex::new(tx);
        let mut gh = GhPoll::new(Arc::new(move |event| {
            let _ = tx.lock().unwrap().send(event);
        }));
        let t = clock();
        gh.schedule.start(vec![], vec![], BTreeSet::new(), t);
        gh.run_poll(|back| {
            back(Event::Glance(Ok(Glance::default())));
            // Without the hook's report on stderr, as a panic would unwind.
            std::panic::resume_unwind(Box::new("gh fell over"));
        });
        let wait = Duration::from_secs(30);
        assert!(matches!(rx.recv_timeout(wait), Ok(Event::Glance(_))));
        let Ok(ended) = rx.recv_timeout(wait) else { panic!("the poll never said it was over") };
        assert!(matches!(ended, Event::PollEnded));
        gh.on_event(ended, &[], t);
        assert!(!gh.schedule.inflight && gh.schedule.may_start(true, t));
    }

    #[test]
    fn the_prs_sessions_made_are_read_where_their_repo_isnt() {
        let mut gh = quiet();
        let t = clock();
        // sprucehq/spark has a worktree on a branch of its own, so its PRs are read; spurhq/spur is
        // checked out on its default branch alone, and the upstream project not at all.
        let seeds = [seed("/x/spark-app4", "SparkHQ/spark", "app4"), seed("/x/spur", "spurhq/spur", "main")];
        gh.names.now.insert("sparkhq/spark".into(), "sprucehq/spark".into());
        let marked = vec!["upstream/orm#8580".to_string(), "sprucehq/spark#1037".to_string(), "sparkhq/spark#1036".to_string(), "spurhq/spur#12".to_string()];
        assert!(gh.set_marked(marked.clone()), "every one is new");
        assert!(!gh.set_marked(marked.iter().rev().cloned().collect()), "the same ones in another order");
        // By the name its remote has and by GitHub's name for it now, spark's are read with its
        // repo; the rest are asked for in order.
        assert_eq!(gh.made_to_read(&seeds), ["spurhq/spur#12", "upstream/orm#8580"]);

        // The latest marked are read, and no more than so many.
        let many: Vec<String> = (0..MADE_MAX + 5).map(|n| format!("upstream/orm#{}", 9000 - n)).collect();
        gh.set_marked(many.clone());
        let read = gh.made_to_read(&seeds);
        assert_eq!(read.len(), MADE_MAX);
        assert!(read.contains(&many[0]) && !read.contains(&many[MADE_MAX]));

        // With no repo of a project's on GitHub, a poll still goes for them, and the ones whose
        // checks run keep it busy.
        gh.set_marked(vec!["upstream/orm#8580".to_string()]);
        let plain = [LaneSeed { repo_slug: None, ..seed("/x/notes", "", "main") }];
        let running = PrRaw { url: "https://github.com/Upstream/orm/pull/8580".into(), checks: Checks { pending: 1, ..Checks::default() }, updated_at: t.ms - 60_000, ..pr(8580) };
        assert!(gh.on_event(Event::Made(Ok(Made { login: Some("gwen".into()), prs: vec![("Upstream/orm".into(), running)], asked: vec!["upstream/orm#8580".into()] }), Some(Stamp { glance: "m".into(), at: t.ms })), &plain, t));
        assert_eq!(gh.made()["Upstream/orm"][0].number, 8580);
        assert_eq!(gh.login(), Some("gwen"));
        assert_eq!(gh.schedule.stamps.get(github::MADE).map(|s| s.glance.as_str()), Some("m"));
        let ask = gh.ask(&plain, true, after(t, 60)).unwrap();
        assert_eq!(ask.made, ["upstream/orm#8580"]);
        assert!(ask.slugs.is_empty());
        assert!(ask.busy.contains(github::MADE), "its checks are running");

        // Merged here while that poll is on its way, it shows merged at once, by the repo's name
        // in any case.
        assert!(gh.on_merged("upstream/orm".into(), 8580, &plain, after(t, 61)));
        assert_eq!(gh.made()["Upstream/orm"][0].state, PrState::Merged);
        gh.schedule.ended();

        // A read that failed keeps what was read, and says so until one answers.
        gh.on_event(Event::Made(Err(Failure::Other("GitHub: couldn't load the PRs sessions made".into())), None), &plain, after(t, 62));
        assert_eq!(gh.made().len(), 1);
        assert!(gh.notice().is_some());

        // Once none is left to read, the ones read before go, with what they were read at: marked
        // again, they're read again.
        gh.set_marked(Vec::new());
        assert!(gh.ask(&plain, true, after(t, 180)).is_none());
        assert!(gh.made().is_empty());
        assert!(!gh.schedule.stamps.contains_key(github::MADE));
    }

    #[test]
    fn a_pr_read_by_its_number_brings_its_repos_last_read_up_to_date() {
        let mut gh = quiet();
        let t = clock();
        // spurhq/spur was read while a worktree was on a branch, with #12 open; then the worktree
        // went back to main, and #12 was merged.
        let seeds = [seed("/x/spur", "spurhq/spur", "main")];
        gh.prs.insert("spurhq/spur".into(), vec![pr(12), pr(11)]);
        gh.set_marked(vec!["spurhq/spur#12".to_string()]);
        assert_eq!(gh.made_to_read(&seeds), ["spurhq/spur#12"]);
        let made = |p: PrRaw| Event::Made(Ok(Made { login: None, prs: vec![("SpurHQ/spur".into(), p)], asked: vec!["spurhq/spur#12".into()] }), None);
        let merged = PrRaw { state: PrState::Merged, merged_at: Some(t.ms), updated_at: t.ms, ..pr(12) };
        gh.on_event(made(merged), &seeds, t);
        assert_eq!(gh.made()["SpurHQ/spur"][0].state, PrState::Merged);
        // An older copy, an answer kept on disk from before the merge, leaves the newer one.
        gh.on_event(made(PrRaw { updated_at: t.ms - 60_000, ..pr(12) }), &seeds, after(t, 1));
        // Its copy in the repo's last read is merged too, so it stays merged once it's no longer
        // read, and the rest of that read stands.
        gh.set_marked(Vec::new());
        gh.ask(&seeds, true, after(t, 180));
        assert!(gh.made().is_empty());
        let states: Vec<(u64, PrState)> = gh.prs()["spurhq/spur"].iter().map(|p| (p.number, p.state)).collect();
        assert_eq!(states, [(12, PrState::Merged), (11, PrState::Open)]);
    }

    fn want(slug: &str, head: &str) -> (String, String) {
        (slug.to_string(), head.to_string())
    }

    /// What a repo's asking about merged PRs brought.
    fn asked(slug: &str, heads: &[&str], said: &[(&str, Option<&str>)], failure: Option<Failure>) -> HeadsAsked {
        let said = said.iter().map(|(head, pr)| (head.to_string(), pr.map(String::from))).collect();
        HeadsAsked { slug: slug.into(), heads: heads.iter().map(|h| h.to_string()).collect(), said, failure }
    }

    fn asks(pairs: &[(&str, &[&str])]) -> Option<BTreeMap<String, Vec<String>>> {
        Some(pairs.iter().map(|(slug, heads)| (slug.to_string(), heads.iter().map(|h| h.to_string()).collect())).collect())
    }

    #[test]
    fn asks_github_which_heads_are_a_merged_prs_last_commit() {
        let now = clock();
        let mut heads = Heads::default();
        let wanted = vec![want("northwind/app", "a1"), want("northwind/app", "b2"), want("northwind/app", "a1"), want("atlas/api", "c3")];
        // Each repo's commits, each once, in a query of its own.
        assert_eq!(heads.to_ask(&wanted, now), asks(&[("atlas/api", &["c3"]), ("northwind/app", &["a1", "b2"])]));
        // Not again while that's on its way.
        assert_eq!(heads.to_ask(&wanted, after(now, 600)), None);
        // a1 is merged PR #42's last commit, b2 is no merged PR's, and atlas didn't answer.
        let failed = Failure::Other("GitHub: couldn't load merged PRs".into());
        assert!(heads.answered(vec![asked("northwind/app", &["a1", "b2"], &[("a1", Some("northwind/app#42")), ("b2", None)], None), asked("atlas/api", &["c3"], &[], Some(failed))], now.ms));
        assert_eq!(heads.merged, HashSet::from(["a1".to_string()]));
        // Not within five minutes of the last asking; then what didn't answer, once an hour has gone.
        assert_eq!(heads.to_ask(&wanted, after(now, 60)), None);
        assert_eq!(heads.to_ask(&wanted, after(now, 360)), None);
        assert_eq!(heads.to_ask(&wanted, after(now, 3600)), asks(&[("atlas/api", &["c3"])]));
        assert!(!heads.answered(vec![asked("atlas/api", &["c3"], &[("c3", None)], None)], after(now, 3600).ms));
        // GitHub's no stands for a day, a merged PR for good.
        assert_eq!(heads.to_ask(&wanted, after(now, 23 * 3600)), None);
        assert_eq!(heads.to_ask(&wanted, after(now, 24 * 3600)), asks(&[("northwind/app", &["b2"])]));
    }

    #[test]
    fn a_merged_pr_a_poll_reads_answers_for_its_last_commit() {
        let now = clock();
        let mut heads = Heads::default();
        heads.answered(vec![asked("northwind/app", &["a1", "b2"], &[("a1", None), ("b2", None)], None)], now.ms);
        let merged = |n: u64, head: &str| PrRaw { state: PrState::Merged, head_oid: Some(head.into()), ..pr(n) };
        // An open PR, and a merged one at a commit nobody asked about, say nothing.
        assert!(!heads.learn("northwind/app", &[PrRaw { head_oid: Some("b2".into()), ..pr(9) }, merged(8, "z9")], now.ms));
        assert!(heads.learn("northwind/app", &[merged(7, "a1")], now.ms));
        assert_eq!(heads.known[&github::head_key("northwind/app", "a1")].pr.as_deref(), Some("northwind/app#7"));
        assert_eq!(heads.merged, HashSet::from(["a1".to_string()]));
        // What's been kept a month drops out.
        assert!(heads.note(vec![], after(now, 31 * 24 * 3600).ms));
        assert!(heads.known.is_empty() && heads.merged.is_empty());
    }

    #[test]
    fn a_merged_prs_last_commit_stays_so() {
        let now = clock();
        let mut heads = Heads::default();
        let merged = PrRaw { state: PrState::Merged, head_oid: Some("a1".into()), ..pr(7) };
        // Asked about for the first time; a poll brings its merge while that's on its way, which
        // then says no.
        assert_eq!(heads.to_ask(&[want("northwind/app", "a1")], now), asks(&[("northwind/app", &["a1"])]));
        assert!(heads.learn("northwind/app", std::slice::from_ref(&merged), now.ms));
        assert!(!heads.answered(vec![asked("northwind/app", &["a1"], &[("a1", None)], None)], now.ms));
        // Nor does an asking that failed take it back.
        let failed = Failure::Other("GitHub: couldn't load merged PRs".into());
        assert!(!heads.answered(vec![asked("northwind/app", &["a1"], &[], Some(failed))], now.ms));
        assert_eq!(heads.merged, HashSet::from(["a1".to_string()]));
    }

    #[test]
    fn githubs_no_is_for_the_repo_it_was_asked_of() {
        let now = clock();
        let mut heads = Heads::default();
        heads.to_ask(&[want("atlas/fork", "a1")], now);
        heads.answered(vec![asked("atlas/fork", &["a1"], &[("a1", None)], None)], now.ms);
        // The same commit in another repo is still asked about there.
        assert_eq!(heads.to_ask(&[want("atlas/fork", "a1"), want("northwind/app", "a1")], after(now, 300)), asks(&[("northwind/app", &["a1"])]));
    }

    #[test]
    fn a_commit_an_answer_leaves_out_is_asked_again_in_an_hour() {
        let now = clock();
        let mut heads = Heads::default();
        let wanted = [want("northwind/app", "a1"), want("northwind/app", "b2")];
        heads.to_ask(&wanted, now);
        // An error under b2's alias leaves it out of the answer.
        heads.answered(vec![asked("northwind/app", &["a1", "b2"], &[("a1", None)], None)], now.ms);
        assert_eq!(heads.to_ask(&wanted, after(now, 3599)), None);
        assert_eq!(heads.to_ask(&wanted, after(now, 3600)), asks(&[("northwind/app", &["b2"])]));
    }

    #[test]
    fn a_refusal_for_want_of_points_leaves_github_alone_and_says_so() {
        let now = clock();
        let mut gh = quiet();
        let refused = Failure::RateLimited { resets: Some(now.ms + 600_000), said: String::new() };
        assert!(gh.on_event(Event::Heads(vec![asked("northwind/app", &["a1"], &[], Some(refused))]), &[], now));
        assert!(gh.schedule.hold.is_some_and(|until| until > after(now, 590).ms));
        assert!(gh.notice().is_some_and(|n| n.title == "GitHub rate limit reached"), "{:?}", gh.notice());
        // Nor is it asked about merged PRs meanwhile.
        gh.heads.asked = None;
        gh.ask_heads(&[want("northwind/app", "b2")], after(now, 60));
        assert!(!gh.heads.inflight);
        // Its next answer takes the notice away.
        gh.on_event(Event::Heads(vec![asked("northwind/app", &["b2"], &[("b2", None)], None)]), &[], after(now, 700));
        assert_eq!(gh.notice(), None);
    }

    #[test]
    fn heads_wait_while_github_is_left_alone() {
        let now = clock();
        let mut gh = quiet();
        gh.schedule.hold = Some(after(now, 600).ms);
        gh.ask_heads(&[want("northwind/app", "a1")], now);
        assert!(!gh.heads.inflight && gh.heads.asked.is_none());
    }

    #[test]
    fn what_github_said_of_heads_is_kept_between_launches() {
        let dir = std::env::temp_dir().join(format!("codealong-merged-heads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("merged-heads.json");
        let mut gh = quiet();
        gh.keep_heads_in(file.clone());
        assert!(!file.exists(), "reading what's kept writes nothing");
        assert!(gh.on_event(Event::Heads(vec![asked("northwind/app", &["a1"], &[("a1", Some("northwind/app#42"))], None)]), &[], Now::real()));
        let mut again = quiet();
        again.keep_heads_in(file.clone());
        assert_eq!(again.merged_heads(), &HashSet::from(["a1".to_string()]));
        // What's been kept too long isn't read, here or by cleanup.rs.
        let old = github::Head { pr: Some("northwind/app#9".into()), at: now_ms() - github::HEAD_KEPT_MS };
        github::keep_heads(&file, &HashMap::from([(github::head_key("northwind/app", "b2"), old)]));
        assert!(github::kept_heads(&file).is_empty());
        // A snapshot reads what's kept and writes nothing.
        let mut snapshot = quiet();
        snapshot.read_heads_from(&file);
        snapshot.on_event(Event::Heads(vec![asked("northwind/app", &["c3"], &[("c3", Some("northwind/app#43"))], None)]), &[], Now::real());
        assert_eq!(snapshot.merged_heads(), &HashSet::from(["c3".to_string()]));
        assert!(github::kept_heads(&file).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ended_once_flips_on_first_poll_end_even_when_search_failed() {
        let now = clock();
        let mut gh = quiet();
        assert!(!gh.ended_once() && !gh.polled());
        // Failed first poll still marks `ended_once` so peers don't wait forever, while leaving
        // `polled` false and `on_event` returning false (matching its existing board contract).
        gh.on_event(Event::Requested(Err(Failure::SignedOut), None), &[], now);
        assert!(!gh.on_event(Event::PollEnded, &[], now));
        assert!(gh.ended_once() && !gh.polled());

        // One-shot snapshots (`took_all`) also mark `ended_once`.
        let mut snap = quiet();
        snap.took_all(vec![]);
        assert!(snap.ended_once());
    }

    #[test]
    fn unchanged_polls_advance_times_without_dirtying_the_board() {
        let mut gh = quiet();
        let t = clock();
        let slug = "sprucehq/spark".to_string();
        let seeds = [seed("/x/spark-app4", &slug, "app4")];
        let p = PrRaw { review_requested: true, ..pr(42) };
        let stamp = Stamp { glance: "m1".into(), at: t.ms };
        let glance_ok = || Event::Glance(Ok(Glance { login: Some("gwen".into()), repos: HashMap::from([(slug.clone(), Some("m1".into()))]), ..Glance::default() }));
        let repo_ok = |prs: Vec<PrRaw>, s: Stamp| Event::Repo(slug.clone(), Ok(RepoPrs { deploys: Default::default(), login: Some("gwen".into()), prs }), Some(s));
        let req_ok = |prs: Vec<(String, PrRaw)>| Event::Requested(Ok(Requested { login: Some("gwen".into()), prs }), None);

        // Initial poll: first answer, first repo read, and PollEnded all dirty the board.
        gh.ask(&seeds, true, t).unwrap();
        assert!(gh.on_event(glance_ok(), &seeds, after(t, 1)));
        assert!(gh.on_event(repo_ok(vec![p.clone()], stamp.clone()), &seeds, after(t, 2)));
        assert!(!gh.on_event(req_ok(vec![]), &seeds, after(t, 2)));
        assert!(gh.on_event(Event::PollEnded, &seeds, after(t, 3)));

        // Quiet next poll: glance and requested find nothing changed. Times advance, board stays clean.
        let t2 = after(t, 60);
        gh.ask(&seeds, true, t2).unwrap();
        assert!(!gh.on_event(glance_ok(), &seeds, after(t2, 1)));
        assert!(!gh.on_event(req_ok(vec![]), &seeds, after(t2, 2)));
        assert!(!gh.on_event(Event::PollEnded, &seeds, after(t2, 3)));
        assert_eq!(gh.at(), Some(after(t2, 2).ms));
        assert_eq!(gh.current().get(&slug), Some(&Some(t2.ms)));

        // Identical repo answer also stays clean.
        let t3 = after(t, 120);
        gh.ask(&seeds, true, t3).unwrap();
        assert!(!gh.on_event(repo_ok(vec![p.clone()], Stamp { glance: "m1".into(), at: t3.ms }), &seeds, after(t3, 1)));
        assert!(!gh.on_event(Event::PollEnded, &seeds, after(t3, 2)));

        // Optimistic merge confirmed by a later poll bumps `confirmed()` and dirties even if the
        // PR payload matches the optimistic merged state.
        let t4 = after(t, 180);
        assert!(gh.on_merged(slug.clone(), 42, &seeds, t4));
        let merged = gh.prs()[&slug][0].clone();
        let confirmed_before = gh.confirmed();
        // `on_merged` kicked off a refetch poll (`schedule.last = Some(t4.at)`), so end it or
        // deliver its answer directly as the later poll.
        assert!(gh.on_event(repo_ok(vec![merged], Stamp { glance: "m2".into(), at: t4.ms }), &seeds, after(t4, 1)));
        assert_eq!(gh.confirmed(), confirmed_before + 1);
    }
}
