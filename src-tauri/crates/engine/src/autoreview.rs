//! Reviewing the pull requests that wait on your review without being asked, when config.toml
//! says to (`[reviews] auto`, Settings › Automation). Every board the engine publishes is looked
//! at for open PRs that ask for your review (someone assigning you since your last review asks it
//! too: board.rs `pr_item`) and aren't yours, a draft too while `[reviews] drafts` says so (being
//! assigned to a draft doesn't ask for your review: github.rs `assigned_review`). Each is reviewed in a
//! session of its own for that PR, on `[reviews] account` and `model` (else the account Auto would
//! start, on its own model), where `[reviews] start` says (`review_places`: by default never in a
//! terminal, under the harness's background service, else in Codealong), started in the worktree
//! that holds the PR's branch, else the repo's main checkout, as Review with… starts one. It's
//! handed the PR as Markdown and its whole diff, written by Codealong (`github::for_reading`),
//! since an agent asking `gh` itself would stop on a permission prompt; the diff has each line's
//! number in the file's new version beside it (`numbered`), so a comment can name its line. It's
//! told what to do by `[reviews] prompt`, else Codealong's own `INSTRUCTIONS`: a prompt of yours
//! may have it start subagents of its own, on other models, and combine what they find. Either
//! way it's told which PR, where it's written out, to change nothing and post nothing, and how to
//! lay out its last message, and it's linked to the PR (pr-links.json), so the PR's card lists it.
//!
//! Its review is its session's last message once its turn ends: a summary, then its comments on
//! particular lines in a `review-comments` block (`parse_reply`). It's posted where `[reviews]
//! post` says: by default a review on your GitHub account left as a draft, which only you see,
//! its comments on their lines where the PR's diff shows them (`draft_plan`), for you to finish and
//! submit; or a comment on the PR, each line comment under a link to its line; or nowhere. Never a
//! submitted review, which would settle the request to you, unless `[reviews] submit` says to
//! (below). What's posted ends with a line naming the agent it was reviewed with
//! and which commit it read, with a hidden mark (`marker`) so a review already there for that
//! commit, from another Mac or before a restart, isn't posted twice. An agent that can't review
//! it says `SKIP:` and why.
//!
//! When new commits come in while the PR still waits on your review, the same session reviews it
//! again, once the branch has held still a few minutes (an author's pushes come in runs): it's
//! sent the PR as it is now and what changed since the commit it last reviewed, and asked what of
//! its findings is fixed; a session that isn't running goes on where `[reviews] start` lets it,
//! and one that's gone, or can't go on there, is replaced by a new one, which closes it where it
//! still runs and isn't at work (`ask`). A review whose PR moved on while it was written is read
//! and posted all the same once its turn ends (`next`, `post`), opening with which commit it's of
//! (`overtaken`) and never submitted as yours, and the next round reads the commits since: thrown
//! away, its author heard nothing until the branch held still and a whole round more, and a
//! branch pushed to more often than a review takes was never reviewed. Only a round whose
//! reviewer is neither at work nor done by then makes way for the next. Its session is marked done
//! once its PR is merged, closed or no longer listed, and ended while it sits unused between
//! rounds (reviewdone.rs).
//!
//! A reviewer whose turn was cut off partway (`Session::cut_off`: what ran it ended, as Codealong
//! restarting ends the sessions it runs) is told to carry on where it runs or can go on, as
//! another round's prompt is handed to it (`hand`, `Job::CarryOn`), a few times at most
//! (`CARRY_ONS`). One stopped on purpose ends its round without a review. One whose turn stopped
//! on an error its harness recorded (`Part::errored_in`: Cursor's agent giving up on a connection
//! that kept dropping, not a usage limit or a lost connection) ends its round saying why, and the
//! commit is reviewed once more in a new session, on another account than that one's where Auto or
//! the routing group has one that can start (`Tracked::retries`, `past_error`), its card saying
//! why meanwhile (`after_error`) and the session that stopped marked done (reviewdone.rs). One
//! whose PR moved on while it worked says so too as it makes way, and the next commit's round
//! starts afresh the same way: an agent that gave up may take nothing typed into it, so no round
//! is handed to a session that shows such an error (`past_error`). A round nothing else moves that has had nothing at work on it for
//! hours is given up on (`Round::stuck`), a PR's no longer listed too, so a turn's end nothing read
//! can't hold a place for good; and a turn whose session still runs is waited on for the review
//! it didn't write only a while (`without_review`).
//!
//! A start whose harness names its session itself (Antigravity, OpenCode, Codex in a terminal)
//! leaves where to look (`Pending`): the session is the next there whose first prompt opens as a
//! review's of the PR (`found`, `opening`). One that hasn't shown in ten minutes fails its round,
//! which is taken up again should it show later with the PR still at that commit
//! (`Tracked::take_up`), so a review it wrote is still read and posted.
//!
//! A few rounds run at once at most; one whose session waits on you doesn't hold a place, nor one
//! whose reviewer has written nothing for twenty minutes (`SILENT_MS`), which goes on all the same.
//! What a reviewer waits on you to allow is offered to its harness first (`Job::Allow`,
//! `Adapter::allow_for_review`), which allows a web search, as a review looks things up and Cursor's
//! command line asks before every one; the rest stays yours to answer. That comes before a round
//! makes way for new commits too (`next`): a reviewer left at its prompt takes nothing typed, so
//! the next round would close it there and start afresh (`ask`). A round
//! that didn't get done isn't tried again for the same commit (but the one an error ended, above);
//! the next push tries again, and so
//! does Try again on the PR's card and on its notice (`again`), which posts a review that was
//! written but couldn't be posted rather than have it written again (`Reviewer::repost`), and takes
//! up a round in the session it never found, wherever that showed (`Reviewer::take_up`). A start
//! that couldn't reach GitHub to read the PR (`github::unreachable`: the network back from sleep,
//! GitHub struggling) isn't a round yet: it's tried again a few times first (`START_TRIES`), and a
//! round that never started that way is started once more after GitHub answers again, as a Mac
//! asleep with its lid closed spends those tries without a network (`Tracked::retries`). Until a
//! PR's round is done the PR is out of what waits on you (`apply`, `AutoReview::holds`), an earlier
//! approval of the agent's too: what waits on you is only what you can act on. Where
//! each PR stands is kept in reviews.json next to the config (`Store`), which this keeps in memory
//! and saves whole, and the engine reads for the PRs' cards (`apply`). A round keeps its reviewer's
//! turn as a part (`Part`), as it did when several could review one PR.
//!
//! The pull requests your own sessions open are reviewed the same way when `[reviews.own] auto`
//! says to (`wants_own`): each open PR of yours whose primary session (`PrItem::primary`, most
//! often the one that opened it) is on this Mac, and a draft only when `[reviews.own] drafts` says so,
//! on `[reviews.own]`'s account and model, else the account Auto would start among
//! those of another harness than that session's (`Seat::avoid`), so another model reads what one
//! wrote. Nothing goes on GitHub: the review is kept here (`ReviewStage::Kept`)
//! and, with `[reviews.own] send`, handed back to the PR's session once that runs here and doesn't
//! wait on you (`Job::Send`), as a file it's told to read (`review_file`, `back_message`), so the
//! other agent's words never reach it typed in as yours. A review that found nothing to raise
//! (`clean`) isn't sent, nor one of a commit the PR has moved on from: the next round's is. The
//! PR's Review tab sends one by hand (`send_now`). A review's session is a helper of its PR
//! (`reviewers`), and of a PR of yours that session's as well (`nest_own`), so it's listed under
//! the session it goes back to, and while sending is on, what it says to that session isn't held
//! for you, as a helper's isn't (`reviews_for`). Your machines share these as they share the
//! reviews of PRs that ask for yours (own.rs): one of them reviews each commit of a PR of yours,
//! and the machine with its primary session keeps the review and hands it back.
//!
//! Every review ends on what its agent would do with the PR, a `Verdict:` line (`verdict_of`):
//! approve, ask for changes, or comment, which the PR's windows suggest beside its verdicts.
//! `[reviews] submit` says which of them goes as your review once the review is posted
//! (`to_submit`, `Job::Submit`): an approval, a request for changes, or that request as a comment,
//! which doesn't hold the PR back. Your draft review is what's submitted, unless it holds words of
//! yours; without one, a comment or a request for changes points to the review posted as a comment,
//! or carries the review with posting off (`without_draft`). A PR that waits on your review is held
//! out of what waits on you until its review is submitted, when it's to be; GitHub then asks
//! nobody, until commits come after it, when it waits on you again (`asked_again`) and is reviewed
//! again, as though the author had asked GitHub for your review; so does one whose author wrote
//! after you did, though GitHub asks nobody. An agent that can't
//! tell leaves it to you. The PR's box submits it by hand, as the verdict its agent suggests, with
//! what you wrote before it (`submit_now`, through calls.rs `review_pr`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::config::{support_dir, AccountCfg, Config, ReviewPost, ReviewStart, ReviewSubmit, ReviewsCfg};
use crate::engine::Handle;
use crate::github::{LineComment, PendingReview, Verdict};
use crate::model::{AutoReview, Board, Harness, Lane, LastReviewState, PartState, PrItem, PrState, ReviewPart, ReviewStage, Session, Status, TurnKind};
use crate::prlinks::pr_key;
use crate::shared::{self, Machine, Machines};
use codealong_peer::feed::Rank;
use codealong_peer::pr::{Claim, ClaimState, SharedReview};
use crate::start::{Place, ResumeIn, StartSpec};
use crate::transcript::Item;
use crate::util::{now_ms, DAY_MS};

mod own;
pub use own::{back_message, review_file};
mod verify;

pub fn path() -> PathBuf {
    support_dir().join("reviews.json")
}

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of reviews";

/// How many rounds run at once, at most.
const AT_ONCE: usize = 2;
/// How long a round's working reviewer can go without writing anything before its round stops
/// holding one of the `AT_ONCE` places (`Part::silent`). It keeps its round: it may be at a long
/// command, or at a prompt its records don't show, as Cursor's command line writes nothing while
/// its permission prompt is up (two reviews sat at a web search's for an hour and a half,
/// 2026-11-09, holding both places while other PRs waited).
const SILENT_MS: i64 = 20 * 60_000;
/// New commits are reviewed once the PR's branch has held still this long.
const QUIET_MS: i64 = 5 * 60_000;
/// How long after a turn's end whose review isn't written yet it's read again, and the first
/// wait after a post that failed, doubled each time.
const RETRY_MS: i64 = 30_000;
/// How many times a post is tried before the round is given up on.
const POST_TRIES: u32 = 4;
/// How many times a round that couldn't reach GitHub to read its PR is started before it's given
/// up on, waiting `RETRY_MS` and twice as long each time after: a quarter of an hour, which a
/// network coming back after a wake, or a blip of GitHub's, is over in. With the lid closed the
/// Mac wakes for a few seconds every minute or two without a network, and the tries run out
/// there: the round is started once more when GitHub answers again (`Tracked::retries`).
const START_TRIES: u32 = 6;
/// How many times a reviewer whose turn was cut off is told to carry on before the round is
/// given up on: Codealong restarts often while it's being worked on, and each cuts off the
/// reviews it runs.
const CARRY_ONS: usize = 4;
/// How long a session started without a key is looked for, and a known one waited for to show
/// and to be seen taking the turn it was asked for (`Part::begun`).
const SHOW_MS: i64 = 10 * 60_000;
/// How long after its turn ended a session that still runs is waited on to write the review it
/// hasn't (`without_review`): a record written at checkpoints can come after the status that says
/// the turn ended. One that writes it later, at work again, is taken up (`Tracked::take_up`).
const WRITES_MS: i64 = 10 * 60_000;
/// Reviews of PRs that no longer wait on you are forgotten this long after their last round.
const KEEP_MS: i64 = 30 * DAY_MS;
/// How long a round under way with nothing at work on it is waited on before it's given up on
/// (`Round::stuck`): a turn takes hours only while its session is at work, as one its harness keeps
/// retrying is, so a round this quiet waits on something nothing will say (a turn's end nothing
/// read, a PR no longer listed, whose round `next` never sees).
const STUCK_MS: i64 = 6 * 60 * 60_000;
/// Why a round given up on that way (`STUCK_MS`) didn't get done.
const STUCK: &str = "Nothing was at work on it for hours, so it was given up on.";
/// GitHub takes comments of up to 65,536 characters.
const COMMENT_MAX: usize = 60_000;
/// How long a PR that waits on your review is held out of what waits on you for a review that
/// isn't done (`apply`): one that takes longer, or never starts, hands it to you.
const HOLD_MS: i64 = 2 * 60 * 60_000;
/// Why this machine's round of a commit ended without its review: another machine of yours has
/// the commit's (`reviewer_of`), done first or begun first, so only one review of it goes to GitHub
/// and only that one is submitted for you.
const ELSEWHERE: &str = "Another machine of yours reviewed this commit first, so this one's review of it isn't posted.";

/// The round ended for another machine's of its commit (`ELSEWHERE`): it holds nothing here.
fn gave_way(r: &Round) -> bool {
    r.stage == ReviewStage::Failed && r.note.as_deref() == Some(ELSEWHERE)
}

/// Why a round ended while its reviewer was neither at work nor done: commits came in meanwhile,
/// and the next round reviews them, in its session where that can go on (`next`, `ask`).
const MADE_WAY: &str = "New commits came in before it was done, so it's left for the next round.";

/// Why a review of a PR of yours isn't handed back: it found nothing that needs fixing (`clean`).
const NOTHING_TO_RAISE: &str = "It found nothing to raise, so it isn't sent.";

/// The round ended for the commits that came in meanwhile (`MADE_WAY`): the next round, of the
/// commits since, goes to the session kept for it (`Tracked::sessions`).
fn made_way(r: &Round) -> bool {
    r.stage == ReviewStage::Failed && r.note.as_deref() == Some(MADE_WAY)
}
/// How long after your review of a PR was asked for a machine ahead of this one in line that
/// doesn't list the PR yet is waited for, to review it (`reviewer_of`): each machine reads GitHub
/// at its own times, and one may not have read it yet.
const LISTS_WITHIN_MS: i64 = 5 * 60_000;
/// How much later than Codealong's clock GitHub may date a review Codealong submitted, which
/// GitHub dates before Codealong hears it went (`back_with_you`): the clocks' difference, with
/// little room for a review of yours given just after.
const SUBMITTED_SLACK_MS: i64 = 30_000;
/// How soon after its review is posted `[reviews] submit` submits it: at the next look, later only
/// when that failed and was tried again. A submission kept without saying how it went that came
/// later was the PR's box (`back_with_you`).
const SUBMITS_WITHIN_MS: i64 = 2 * 60_000;
/// What the reviewer is called when config.toml names no account: the one Auto would start.
pub const AUTO: &str = "auto";
/// What a reviewer is told to do when `[reviews] prompt` doesn't say (Settings shows it to edit).
pub const INSTRUCTIONS: &str = "Look for bugs, security and data risks, missing tests, and anything that doesn't do what the PR says it does. Read the code around the changes too, and raise where they don't fit it in a way that will cost whoever works on it next: something put where the codebase doesn't keep that kind of thing, or reaching across a boundary it keeps; a way of doing things other than the one the code around it holds to, or than the repo's written rules (a CLAUDE.md, AGENTS.md or contributing guide) ask for; something the codebase already has, written again; a tiny file peeled off only to dodge a file-length limit rather than a cohesive part; silent data-loss or concurrency traps (non-atomic or unlocked writes, overwriting corrupt files, blocking I/O on a UI thread, or test guards that fail across crate boundaries); and more machinery than the change needs. Leave out differences of taste that no rule of the repo's settles, praise and a summary of the PR, and if you find nothing worth raising, say so in a sentence.";

/// What the reviewer is told to do: `[reviews] prompt`, else `INSTRUCTIONS`.
pub fn instructions(cfg: &ReviewsCfg) -> &str {
    Some(cfg.prompt.trim()).filter(|p| !p.is_empty()).unwrap_or(INSTRUCTIONS)
}

/// What the reviewer of `pr` is told to do: `[reviews.own] prompt` for a PR of yours, else
/// `instructions`; and after it, what the repo's team adds (`.codealong/config.toml`), said as
/// theirs. `cfg` is as it goes for the PR's repo (`RepoSettings::reviews`).
fn instructions_for(cfg: &ReviewsCfg, pr: &PrItem) -> String {
    let (yours, team) = if pr.mine { (Some(cfg.own.prompt.trim()).filter(|p| !p.is_empty()).unwrap_or(INSTRUCTIONS), &cfg.own.team_instructions) } else { (instructions(cfg), &cfg.team_instructions) };
    match team.trim() {
        "" => yours.to_string(),
        team => format!("{yours}\n\n{}'s team asks this of every review there ({}):\n\n{team}", pr.repo_slug, crate::teamfile::FILE),
    }
}

/// A start that didn't say which session it made: the session is the next one of its account in
/// its worktree whose first prompt names the PR (`found`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub lane: String,
    pub account: String,
    pub at: i64,
}

/// The reviewer's turn in a round, in its session.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    /// The reviewer (`Seat::who`).
    pub who: String,
    /// Its session, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    /// When it was asked: what its session writes after this is its review.
    pub at: i64,
    pub state: PartState,
    /// Its review once read: its session's last message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// Who wrote it, as what's posted says: its harness, and its model where that's known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Why it was skipped or didn't get done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// When its session was told to carry on, each time its turn was cut off partway.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_on: Vec<i64>,
    /// When its session was first seen at work (`at_work`) since it was last asked: the turn it
    /// was asked for had begun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub began: Option<i64>,
    /// What its session waits on was offered to its harness to allow and left to you
    /// (`Job::Allow`), until the session is seen gone on from it: a round that makes way for new
    /// commits offers it once first (`next`). Not kept, so a restart offers it once more.
    #[serde(skip)]
    pub left: bool,
    /// Whether this part's review has gone through the verification pass (`Job::Verify`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verified: bool,
}

impl Part {
    pub fn asked(who: &str, session: Option<String>, pending: Option<Pending>, at: i64) -> Part {
        Part { who: who.to_string(), session, pending, at, state: PartState::Reviewing, review: None, agent: None, note: None, carried_on: Vec::new(), began: None, left: false, verified: false }
    }

    pub fn failed(who: &str, why: String, at: i64) -> Part {
        Part { state: PartState::Failed, note: Some(why), ..Part::asked(who, None, None, at) }
    }

    /// Who wrote its review, as what's posted names them.
    fn label(&self) -> String {
        self.agent.clone().unwrap_or_else(|| self.who.clone())
    }

    fn reviewing(&self) -> bool {
        self.state == PartState::Reviewing
    }

    /// The model it reviews on, as its name (`Seat::who`) has it after the account.
    fn model(&self) -> Option<&str> {
        self.on().0
    }

    /// The effort it reviews at, as its name has it last (`at xhigh`).
    fn effort(&self) -> Option<&str> {
        self.on().1
    }

    /// The model and effort its name (`Seat::who`) has after the account.
    fn on(&self) -> (Option<&str>, Option<&str>) {
        let rest = self.who.split_once(' ').map_or("", |(_, r)| r);
        let (model, effort) = match rest.strip_prefix("at ") {
            Some(e) => ("", Some(e)),
            None => rest.split_once(" at ").map_or((rest, None), |(m, e)| (m, Some(e))),
        };
        (Some(model).filter(|m| !m.is_empty()), effort)
    }

    /// When it was last asked: first, or told to carry on.
    fn last_asked(&self) -> i64 {
        self.carried_on.last().copied().unwrap_or(self.at)
    }

    /// Its session has been seen at work since it was last asked. Until then a session that
    /// reads as ended may not show the turn yet: a harness's reader can see a new session before
    /// what runs it (an `agy` the last listing of the processes didn't have, 2026-10-18).
    fn begun(&self) -> bool {
        self.began.is_some_and(|at| at >= self.last_asked())
    }

    /// Its session `s` was cut off partway through its turn, since it was asked or last told to
    /// carry on, and nothing runs it.
    fn cut_off_in(&self, s: &Session) -> bool {
        !s.live && s.cut_off.is_some_and(|at| at >= self.last_asked())
    }

    /// Its session `s`'s turn stopped on an error its harness recorded (`stopped_on_error`), since
    /// it was asked or last told to carry on. The error shows until you look at the session, which
    /// the next look here comes before.
    fn errored_in(&self, s: &Session) -> bool {
        stopped_on_error(s) && s.last_activity >= self.last_asked()
    }

    /// Nothing has been at work on it for `STUCK_MS`: its session is gone, or hasn't been at work
    /// or done anything since it was last asked that long ago, and isn't waiting on a lost
    /// connection or a sign-in Codealong carries it on from (`ConnectionLost::continues`,
    /// `SignedOut::continues`).
    fn stuck(&self, board: &Board, now: i64) -> bool {
        let quiet_since = |at: i64| now - at > STUCK_MS;
        match self.session.as_deref().and_then(|k| board.session(k)) {
            Some((_, s)) => !at_work(s) && !s.connection_lost.as_ref().is_some_and(|c| c.continues) && !s.signed_out.as_ref().is_some_and(|o| o.continues) && quiet_since(self.last_asked().max(s.last_activity)),
            None => quiet_since(self.last_asked()),
        }
    }

    /// It was asked lately, first or to carry on, and its session isn't seen at work since: the
    /// turn is starting, whatever a board from before it shows (a cut that it answers, say).
    fn starting(&self, now: i64) -> bool {
        !self.begun() && now - self.last_asked() < SHOW_MS
    }

    /// Its session `s` has written nothing for `SILENT_MS`, since it was last asked or since its
    /// last activity, whichever came later.
    fn silent(&self, s: &Session, now: i64) -> bool {
        now - self.last_asked().max(s.last_activity) > SILENT_MS
    }
}

fn fail(p: &mut Part, why: &str) {
    p.state = PartState::Failed;
    p.note = Some(why.to_string());
}

/// Session `s`'s last turn stopped on an error its harness recorded: not a usage limit, a lost
/// connection, a sign-in or a cut, which go their own ways (`Session::cut_short`).
pub(crate) fn stopped_on_error(s: &Session) -> bool {
    s.status == Status::Error && !s.cut_short()
}

/// Why a part whose start named no session failed when its session didn't show in time
/// (`SHOW_MS`), which `Tracked::take_up` goes by.
const NEVER_SHOWED: &str = "Its session never showed up.";
/// Why a part failed when its session's turn ended without a review and nothing ran it, once it
/// had begun or `SHOW_MS` passed (`Went::NoReview`), which `Tracked::take_up` goes by too.
const STOPPED: &str = "Its session stopped before it wrote a review.";
/// How a part's note opens when its session's turn stopped on an error (`Part::errored_in`,
/// `errored_note`), which `Round::errored` goes by.
const ERRORED: &str = "Its turn stopped with an error";

/// `ERRORED`, with what session `s` says went wrong (its excerpt) where it says: once, where its
/// words open by saying the turn stopped with an error themselves, as Cursor's do.
fn errored_note(s: &Session) -> String {
    let said = s.excerpt.as_deref().map(|e| crate::util::one_line(e, 300)).unwrap_or_default();
    let why = said.strip_prefix("The turn stopped with an error").map_or(said.as_str(), |rest| rest.trim_start_matches(':')).trim();
    match why {
        "" => format!("{ERRORED}."),
        why if why.ends_with(['.', '!', '?']) => format!("{ERRORED}: {why}"),
        why => format!("{ERRORED}: {why}."),
    }
}

/// What a round of a commit begun after `last`, that commit's round whose reviewer's turn stopped
/// with an error (`Round::errored`), says of it while it's under way: on account `off`, where
/// that's known.
fn after_error(last: &Round, off: Option<&str>) -> String {
    let who = off.map_or_else(|| "its last reviewer".to_string(), String::from);
    let why = last.parts.iter().find_map(|p| p.note.as_deref()?.strip_prefix(ERRORED)).unwrap_or(".");
    format!("Reviewed again after {who}'s turn stopped with an error{why}")
}

/// A round: the review of one commit of a PR.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    /// The commit it reviews.
    pub head: String,
    pub stage: ReviewStage,
    /// When it began.
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// What it posted, by its link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Why it was skipped or didn't get done, or wasn't posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The reviewer's turn: one, once asked.
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Where a review of a PR of yours went back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<Sent>,
    /// When this round's review was submitted as yours (`[reviews] submit`), and as what, or why
    /// it wasn't. `approved` in files from when only approvals were.
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "approved")]
    pub submitted: Option<Submission>,
    /// Asked for with Review with… (`review_now`): it goes on, and is posted and submitted, with
    /// `[reviews] auto` off too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
    /// The machine of yours that wrote its review, by name, for a PR of yours this one owns
    /// (`own::import`): kept here to hand to the PR's primary session, and no round of this
    /// machine's as your machines weigh them (`shared_review`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

impl Round {
    fn new(head: &str, stage: ReviewStage, at: i64) -> Round {
        let ended_at = (stage != ReviewStage::Reviewing).then_some(at);
        Round { head: head.to_string(), stage, at, ended_at, comment: None, note: None, parts: Vec::new(), sent: None, submitted: None, by_hand: false, from: None }
    }

    /// It ended because its reviewer's turn stopped with an error (`ERRORED`).
    fn errored(&self) -> bool {
        self.stage == ReviewStage::Failed && !self.parts.is_empty() && self.parts.iter().all(|p| p.state == PartState::Failed && p.note.as_deref().is_some_and(|n| n.starts_with(ERRORED)))
    }

    /// It never started because GitHub couldn't be reached to read its PR, `START_TRIES` times
    /// (`Went::Unreachable`, whose words are its note).
    fn unreached(&self) -> bool {
        self.stage == ReviewStage::Failed && self.parts.is_empty() && self.note.as_deref().is_some_and(crate::github::unreachable)
    }

    /// Under way with a part still reviewing, every one of which has had nothing at work on it
    /// for `STUCK_MS` (`Part::stuck`). A round whose parts are all done waits on its post, which
    /// `next` sees to.
    fn stuck(&self, board: &Board, now: i64) -> bool {
        self.stage == ReviewStage::Reviewing && self.parts.iter().any(Part::reviewing) && self.parts.iter().filter(|p| p.reviewing()).all(|p| p.stuck(board, now))
    }
}

/// A round's review submitted as yours (`Job::Submit`), as `verdict`, or not, and why.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Submission {
    pub at: i64,
    /// What it was submitted as; an approval in files from when only approvals were.
    #[serde(default = "approval")]
    pub verdict: Verdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// Submitted with the PR's box (`submit_now`), yours, rather than for you (`[reviews] submit`).
    /// None in a reviews.json from before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_hand: Option<bool>,
}

fn approval() -> Verdict {
    Verdict::Approve
}

/// A review of a PR of yours sent to its primary session (`Job::Send`), or given up on
/// after a few tries (`failed`, why).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub session: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

/// One PR's reviews.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Tracked {
    /// The session the reviewer reviews it in, by the reviewer's name (`Seat::who`), for the next
    /// round.
    #[serde(default)]
    pub sessions: BTreeMap<String, String>,
    /// Oldest first: the last is where it stands.
    #[serde(default)]
    pub rounds: Vec<Round>,
}

impl Tracked {
    /// Every session a round of its reviews asked, and the one kept for its next round.
    pub(crate) fn asked(&self) -> impl Iterator<Item = &str> {
        let parts = self.rounds.iter().flat_map(|r| &r.parts).filter_map(|p| p.session.as_deref());
        self.sessions.values().map(String::as_str).chain(parts)
    }

    /// The sessions its rounds asked that none goes to again: another session has the reviewer's
    /// place since (`ask` started one afresh where this one couldn't be sent a round, as one left
    /// at a prompt of its harness's can't, or was at its limit), and its latest round wasn't
    /// theirs, which a round taken up again goes back to (`take_up`). Nothing of theirs is read
    /// or waited on, so they're marked done (reviewdone.rs), for the PR's card (`apply`).
    fn replaced(&self) -> Vec<String> {
        let latest = self.rounds.last().into_iter().flat_map(|r| &r.parts).filter_map(|p| p.session.as_deref());
        let kept: HashSet<&str> = self.sessions.values().map(String::as_str).chain(latest).collect();
        let gone: BTreeSet<&str> = self.rounds.iter().flat_map(|r| &r.parts).filter_map(|p| p.session.as_deref()).filter(|k| !kept.contains(k)).collect();
        gone.into_iter().map(String::from).collect()
    }

    /// It had a round of commit `head` that holds it here: any but one that gave way to another
    /// machine's (`gave_way`). No automatic round of that commit starts again (`due`), but once
    /// after an error (`retries`).
    fn had_round_of(&self, head: &str) -> bool {
        self.rounds.iter().any(|r| r.head == head && !gave_way(r))
    }

    /// The commit its last review that got done was of, for what changed since: a round that
    /// didn't get done read nothing to start from.
    fn done_head(&self) -> Option<&str> {
        self.rounds.iter().rev().find(|r| matches!(r.stage, ReviewStage::Posted | ReviewStage::Drafted | ReviewStage::Kept)).map(|r| r.head.as_str())
    }

    /// Takes its latest round up again in the session it gave up on, which went on after: the
    /// round failed for that alone, of the commit open PR `pr` is at. Its review is then read
    /// once its turn ends, and posted, as if it had gone on in time. A session it gave up looking
    /// for (`NEVER_SHOWED`) is looked for where its start was (`Pending`); with `wide`, as Try
    /// again asks, one from before that was kept is looked for in every worktree here, on every
    /// account. One it took for stopped (`STOPPED`) before it was ever seen at work is at work
    /// again; with `wide`, any that did anything since. Not one prompted since: what it's at is
    /// someone else's. True when it was.
    fn take_up(&mut self, board: &Board, pr: &PrItem, wide: bool) -> bool {
        let gave_up_on = |p: &Part| p.state == PartState::Failed && p.note.as_deref() == Some(if p.session.is_none() { NEVER_SHOWED } else { STOPPED });
        let given_up = |r: &Round| r.stage == ReviewStage::Failed && own::reviewable_state(pr.state) && pr.head_oid.as_deref() == Some(r.head.as_str()) && !r.parts.is_empty() && r.parts.iter().all(gave_up_on);
        if !self.rounds.last().is_some_and(given_up) {
            return false;
        }
        let asked: HashSet<String> = self.asked().map(String::from).collect();
        let Some(r) = self.rounds.last_mut() else { return false };
        let since = r.ended_at.unwrap_or(r.at);
        let went_on = |p: &Part, s: &Session| s.last_prompt_at <= since && (at_work(s) && (wide || !p.begun()) || wide && s.last_activity > since);
        let here = || board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions);
        let mut took = false;
        for p in r.parts.iter_mut() {
            let shown = match (&p.session, &p.pending) {
                (Some(k), _) => board.session(k).filter(|(_, s)| went_on(p, s)).map(|_| k.clone()),
                (None, Some(pending)) => found(board, pending, pr, &asked),
                (None, None) if wide => first_naming(here(), pr, p.at),
                (None, None) => None,
            };
            let Some(s) = shown else { continue };
            self.sessions.insert(p.who.clone(), s.clone());
            p.session = Some(s);
            p.pending = None;
            p.state = PartState::Reviewing;
            p.note = None;
            took = true;
        }
        if took {
            r.stage = ReviewStage::Reviewing;
            r.ended_at = None;
            r.note = None;
        }
        took
    }

    /// Commit `head` is reviewed once more by itself: its only round (one that gave way to another
    /// machine's aside), the latest, an automatic one, ended because its reviewer's turn stopped
    /// with an error (`Round::errored`), and the next goes to another account where one can take it
    /// (`past_error`); or it never started for want of GitHub (`Round::unreached`), and GitHub has
    /// answered since, at `answered` (`Board::github_at`). Any answer will do: what failed was
    /// the network, and a repo's own time (`github_current`) stays as it was once the repo is no
    /// longer read, while the search for the reviews asked of you still answers for its PRs.
    fn retries(&self, head: &str, answered: Option<i64>) -> bool {
        let mut of = self.rounds.iter().filter(|r| r.head == head && !gave_way(r));
        let again = |r: &Round| r.errored() || (r.unreached() && answered.is_some_and(|t| t > r.ended_at.unwrap_or(r.at)));
        self.rounds.last().is_some_and(|r| r.head == head && !r.by_hand && again(r)) && of.next().is_some() && of.next().is_none()
    }
}

/// reviews.json: each PR's reviews, by its key (`prlinks::pr_key`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Store {
    #[serde(default)]
    pub prs: BTreeMap<String, Tracked>,
}

/// The reviewer a round asks, with its session for the PR when it has one.
#[derive(Debug, Clone, PartialEq)]
pub struct Seat {
    /// What it's called: its account and model (`claude opus`), `AUTO` for the account Auto
    /// would start. A session is kept for each, so naming another starts a new one.
    pub who: String,
    /// None: the one Auto would start.
    pub account: Option<String>,
    /// None: the account's own.
    pub model: Option<String>,
    /// None: the account's own, or the routing group's member's. In `who` as the model is, so a
    /// reviewer at another effort has a session of its own: one kept running would go on at the
    /// effort it has.
    pub effort: Option<String>,
    pub session: Option<String>,
    /// The harness Auto keeps off: the one of a PR of yours' primary session, so another
    /// model reviews it. Auto takes one of it only when no account of another can start.
    pub avoid: Option<Harness>,
    /// The account whose reviewer's turn of this commit stopped with an error (`past_error`): Auto
    /// or the routing group starts on another where one can.
    pub instead_of: Option<String>,
}

/// The reviewer `cfg` names, with its session for the PR in `t`.
fn seat(cfg: &ReviewsCfg, t: Option<&Tracked>) -> Seat {
    named_seat(&cfg.account, &cfg.model, &cfg.effort, t)
}

fn named_seat(account: &str, model: &str, effort: &str, t: Option<&Tracked>) -> Seat {
    let some = |s: &str| Some(s.trim()).filter(|s| !s.is_empty()).map(String::from);
    let (account, model, effort) = (some(account), some(model), some(effort));
    let at = effort.as_deref().map(|e| format!("at {e}"));
    let who = [Some(account.as_deref().unwrap_or(AUTO)), model.as_deref(), at.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    Seat { session: t.and_then(|t| t.sessions.get(&who).cloned()), who, account, model, effort, avoid: None, instead_of: None }
}

/// The harness that wrote `pr`: its primary session's here, else what its commit trailer or
/// description says (`PrItem::authored_by`).
pub fn pr_harness(lanes: &[Lane], pr: &PrItem) -> Option<Harness> {
    origin(lanes, pr).map(|(_, o)| o.harness).or(pr.authored_by)
}

/// The reviewer of `pr`: `[reviews.own]`'s for a PR of yours, else `seat`, keeping off the harness
/// that wrote the PR when `other_harness` is on.
fn seat_for(cfg: &ReviewsCfg, t: Option<&Tracked>, lanes: &[Lane], pr: &PrItem) -> Seat {
    let (mut s, other_harness) = if pr.mine {
        (named_seat(&cfg.own.account, &cfg.own.model, &cfg.own.effort, t), cfg.own.other_harness)
    } else {
        (seat(cfg, t), cfg.other_harness)
    };
    if s.account.is_none() && other_harness {
        s.avoid = pr_harness(lanes, pr);
    }
    s
}

/// Whether `key`'s account is at a usage limit: a session of it was refused, or its meters are at
/// its usage cap for the model it runs on.
fn session_at_limit(board: &Board, accounts: &[AccountCfg], key: &str, model: Option<&str>, now: i64) -> bool {
    let Some((_, s)) = board.session(key) else { return false };
    account_at_limit(board, accounts, &s.account, model.or(s.model.as_deref()), now)
}

/// Whether `account` is at a usage limit on `model`, its own for none as a group's pick has it
/// (`start::pick_from_group`), so another model's limit doesn't count: a session of it was
/// refused, it needs signing in again, or its meters are at its usage cap.
fn account_at_limit(board: &Board, accounts: &[AccountCfg], account: &str, model: Option<&str>, now: i64) -> bool {
    let all = crate::start::all_sessions(&board.lanes);
    if crate::start::refused_accounts(&all, now).contains(account) {
        return true;
    }
    let a = accounts.iter().find(|a| a.name == account);
    let model = model.map(String::from).or_else(|| a.and_then(|a| crate::harness::of(a)?.default_model(a)));
    let cap = a.and_then(|a| a.usage_cap);
    board.usage.iter().any(|u| u.account == account && (u.needs_sign_in || crate::start::near_limit(u, model.as_deref(), cap)))
}

/// `seat_for`, starting afresh when the PR's kept session is on an account at its usage limit, or
/// stopped with an error (`past_error`).
fn seat_in(cfg: &ReviewsCfg, t: Option<&Tracked>, board: &Board, pr: &PrItem, now: i64) -> Seat {
    let mut s = seat_for(cfg, t, &board.lanes, pr);
    if let Some(key) = s.session.as_deref() {
        if session_at_limit(board, &[], key, s.model.as_deref(), now) {
            s.session = None;
        }
    }
    past_error(s, t, board)
}

/// `seat` past a reviewer's turn that stopped with an error: a new session rather than the one
/// that stopped, on another account than that one's where one can start it (`instead_of`). That's
/// once the PR's latest round ended so (`Round::errored`), whether the next is of the same commit
/// (`Tracked::retries`) or of newer ones, and while the session kept for the next round shows such
/// an error however its round ended: an agent that gave up may take nothing typed into it (a Cursor
/// review's command line, handed the next round's commits after its turn stopped so, never took
/// them, and the round waited six hours on it, 2026-10-29).
fn past_error(mut seat: Seat, t: Option<&Tracked>, board: &Board) -> Seat {
    let last = t.and_then(|t| t.rounds.last()).filter(|r| r.errored());
    let kept = seat.session.as_deref().and_then(|k| board.session(k)).map(|(_, s)| s).filter(|s| stopped_on_error(s));
    if last.is_none() && kept.is_none() {
        return seat;
    }
    let stopped = last.and_then(|r| r.parts.iter().find_map(|p| board.session(p.session.as_deref()?))).map(|(_, s)| s).or(kept);
    seat.session = None;
    seat.instead_of = stopped.map(|s| s.account.clone());
    seat
}

const FLAGGED_REVIEW: &str = "Automatic reviews and follow-ups are paused because a session was flagged by its provider. You can start or send a review yourself, or change Settings › Automation.";

fn review_blocked(lanes: &[Lane], sessions: &crate::config::SessionsCfg, pr: &PrItem, seat: &Seat) -> bool {
    origin(lanes, pr).is_some_and(|(_, s)| sessions.blocks(s))
        || seat.session.as_deref().and_then(|key| crate::board::home(lanes, key)).is_some_and(|(_, s)| sessions.blocks(s))
}

/// Automatic rounds leave flagged conversations alone. A review asked for by hand can start
/// afresh without continuing the flagged reviewer or messaging the PR's flagged opener.
fn review_seat(board: &Board, pr: &PrItem, mut seat: Seat, by_hand: bool) -> Option<Seat> {
    let reviewer_blocked = seat.session.as_deref().is_some_and(|k| board.automation_blocked(k));
    if !by_hand && review_blocked(&board.lanes, &board.sessions, pr, &seat) {
        return None;
    }
    if reviewer_blocked { seat.session = None; }
    Some(seat)
}

/// What's due.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Start a round at `head`, asking `seat`. `since`: the commit the PR's last review that got
    /// done was of. `by_hand`: asked for with Review with… (`review_now`), which needs no
    /// `[reviews] auto` and reviews a commit again.
    Review { pr: PrItem, head: String, since: Option<String>, seat: Seat, by_hand: bool },
    /// The round's part `part` ended its turn in `session`: read the review it wrote after `at`.
    Read { pr: PrItem, head: String, part: usize, session: String, at: i64 },
    /// The round's part `part` was cut off partway in `session`: tell it to carry on, on `model`
    /// at `effort`.
    CarryOn { pr: PrItem, head: String, part: usize, session: String, model: Option<String>, effort: Option<String> },
    /// Verify the round's draft review (`autoreview/verify.rs`) before posting or handing back.
    Verify { pr: PrItem, head: String, part: usize, review: String },
    /// Post the round's review, written by `agent`. `round`: when the round began, which tells its
    /// review from another of the same commit in your draft (`draft_mark`). `by_hand`: the round
    /// was asked for with Review with…, which posts beside a review of the commit already there.
    Post { pr: PrItem, head: String, review: String, agent: String, round: i64, by_hand: bool },
    /// Hand a PR of yours' review of commit `head`, written by `agent`, to `session`, its
    /// primary session.
    Send { pr: PrItem, head: String, session: String, review: String, agent: String },
    /// Submit a review of a PR that waits on your review as you, as `verdict`, for its round's
    /// review of `head` (`to_submit`): your draft review, else `text` (`without_draft`; none
    /// when only the draft would do).
    /// `by_hand` when it's the PR's box that submits it (`submit_now`), not `[reviews] submit`.
    Submit { pr: PrItem, head: String, verdict: Verdict, text: Option<String>, by_hand: bool },
    /// The round's reviewer in `session` waits on you to allow something: allow it, where it's
    /// what Codealong allows a reviewer itself (`Adapter::allow_for_review`, a web search). What
    /// else it waits on stays yours (`Part::left`), and isn't looked at again for `RETRY_MS`.
    Allow { pr: PrItem, session: String },
}

impl Job {
    fn pr(&self) -> &PrItem {
        match self {
            Job::Review { pr, .. } | Job::Read { pr, .. } | Job::CarryOn { pr, .. } | Job::Verify { pr, .. } | Job::Post { pr, .. } | Job::Send { pr, .. } | Job::Submit { pr, .. } | Job::Allow { pr, .. } => pr,
        }
    }
}

/// How a job went.
#[derive(Debug, Clone, PartialEq)]
pub enum Went {
    /// A round is under way: the reviewer's part, asked or not.
    Started(Vec<Part>),
    /// Nothing was started, and why.
    NotStarted(String),
    /// Nothing was started because GitHub couldn't be reached to read the PR, and why
    /// (`github::unreachable`): it's tried again a few times (`START_TRIES`).
    Unreachable(String),
    /// Nothing was done, and nothing's wrong: the PR moved on since it was due.
    Later,
    /// A turn's review, and who wrote it.
    Read { review: String, agent: String },
    /// Result of `Job::Verify`: `Some(cleaned)` replaces the review; `None` fails open.
    Verified(Option<String>),
    /// Its review was posted, at this link (by another Mac, or before a restart, for a review
    /// that found it there).
    Posted(String),
    /// Its review was put in a draft review on your account, seen at this link.
    Drafted(String),
    /// Its review is done and left in its session: posting is off, or the PR ended before it was
    /// done (`note` says which).
    Kept(Option<String>),
    /// The agent said it couldn't review it, and why.
    Skipped(String),
    /// The turn hasn't written its review yet.
    NotYet,
    /// Its session's turn ended without a review and nothing runs it: it stopped, unless its
    /// turn hasn't shown yet (`Part::starting`), which the round tells apart.
    NoReview,
    /// A session cut off partway was told to carry on, from `at`, before it was handed the words:
    /// the session its turn is in, or where to look for it, as `hand` says.
    CarriedOn { session: Option<String>, pending: Option<Pending>, at: i64 },
    /// It didn't get done, and why.
    Failed(String),
    /// Posting didn't go through, and why: it's tried again a few times.
    PostFailed(String),
    /// Its review was sent to this session.
    Sent(String),
    /// A side-fork triage helper decided not to interrupt the primary session, with its reason.
    Triaged(String),
    /// Its review was submitted as yours.
    Submitted,
    /// It wasn't submitted, and won't be for this round: why.
    NotSubmitted(String),
    /// What its reviewer waited on was allowed, as this says; None when it was left to you.
    Allowed(Option<String>),
}

/// What a job that went wrong says as a notice (`Reviewer::told`), and the PR (its key as the
/// board has it) a review of which didn't start or wasn't posted, which the notice offers to try
/// again (`again`).
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub text: String,
    pub again: Option<String>,
}

impl From<String> for Said {
    fn from(text: String) -> Said {
        Said { text, again: None }
    }
}

/// What's next for a round under way.
enum Next {
    Job(Job),
    Changed,
    Wait,
}

/// Where each PR's reviews stand, and what's under way.
#[derive(Default)]
pub struct Reviewer {
    store: Store,
    /// Where the store is saved; none in tests.
    path: Option<PathBuf>,
    /// PRs with a job under way, by key.
    busy: HashSet<String>,
    /// Each PR's head as first seen, and when, by key: new commits wait for it to hold still.
    heads: HashMap<String, (String, i64)>,
    /// A PR isn't looked at again before this (ms), by key.
    next_at: HashMap<String, i64>,
    /// Tries that failed in a row, by key: posts, sends and submits, and starts that couldn't
    /// reach GitHub (`Went::Unreachable`). A PR has one job at a time, so one count serves them.
    post_failures: HashMap<String, u32>,
}

/// Whether Codealong reviews a PR: it's open, it asks for your review, it isn't yours, and it's
/// ready for review, or a draft while `[reviews] drafts` says to review those too. A draft asks
/// for your review only by a request for it: being assigned to one doesn't (github.rs
/// `assigned_review`), nor do its author's replies (board.rs `turn_of`) or its commits after a
/// review submitted for you (`brought_back`).
pub fn wants(cfg: &ReviewsCfg, pr: &PrItem) -> bool {
    pr.review_requested && pr.state.is_open() && (pr.state != PrState::Draft || cfg.drafts) && !pr.mine && pr.head_oid.is_some()
}

/// The session a PR of yours goes back to: its primary session (`PrItem::primary`), when it's
/// on this Mac and isn't a visitor's, an automatic review (`Helper::pr`) or archived; nor one
/// that took the PR over from a helper it started (`PrItem::taken_over`), whose work it isn't,
/// and which is told of a review through its nudge if at all. A worker helper that opened the PR
/// (`Helper::pr` none) is still its origin while it isn't archived, matching `board::pr_primary`.
/// The PR's harness is then the one its records say wrote it.
fn origin<'a>(lanes: &'a [Lane], pr: &PrItem) -> Option<(&'a Lane, &'a Session)> {
    let key = pr.primary.as_deref().filter(|_| !pr.taken_over)?;
    lanes.iter().filter(|l| l.device.is_none()).find_map(|l| l.sessions.iter().find(|s| s.key == key && s.visitor.is_none() && !s.helper.as_ref().is_some_and(|h| h.pr.is_some()) && !s.archived).map(|s| (l, s)))
}

/// Whether Codealong reviews a PR of yours (`[reviews.own]`): it's open, not a draft unless
/// `[reviews.own] drafts` says to review those too, and its primary session is here to hand
/// the review to.
pub fn wants_own(cfg: &ReviewsCfg, lanes: &[Lane], pr: &PrItem) -> bool {
    pr.mine && pr.state.is_open() && (pr.state != PrState::Draft || cfg.own.drafts) && pr.head_oid.is_some() && origin(lanes, pr).is_some()
}

/// Whether reviews of any kind are on in `cfg`: a round under way goes on only while they are,
/// or was asked for by hand.
fn on(cfg: &ReviewsCfg) -> bool {
    cfg.auto || cfg.own.auto
}

/// Whether `cfg` has Codealong review a PR: one that waits on your review while `[reviews] auto`
/// is on, one of yours while `[reviews.own] auto` is.
fn wanted(cfg: &ReviewsCfg, lanes: &[Lane], pr: &PrItem) -> bool {
    if pr.mine {
        cfg.own.auto && wants_own(cfg, lanes, pr)
    } else {
        cfg.auto && wants(cfg, pr)
    }
}

/// Whether this machine reviews a PR now, by `board`: one `cfg` has it review (`wanted`), or one
/// of yours that it reviews for the machine that owns it (`own::reviews_here`).
fn wanted_here(cfg: &ReviewsCfg, board: &Board, pr: &PrItem, now: i64) -> bool {
    wanted(cfg, &board.lanes, pr) || own::reviews_here(pr, &board.lanes, &board.machines, now)
}

/// This machine has a checkout of a PR's repo, where a review of it starts (side.rs `pr_lane`).
fn has_checkout(lanes: &[Lane], pr: &PrItem) -> bool {
    lanes.iter().any(|l| l.device.is_none() && [&l.repo_slug, &l.repo_slug_now].iter().any(|s| s.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&pr.repo_slug))))
}

/// Which of your machines reviews a PR that asks for your review, where they share automations
/// (shared.rs): this one (None), or another, with its latest round of the PR when it has one.
/// `mine` is what this machine's reviews of it come to (`shared_review`), weighed just as another
/// machine's are from its card, so every machine works out the same one; a PR of yours goes by
/// the same rules, among the machines that would review it for the one that owns it
/// (`own::reviewer`). In this order:
///
/// 1. The PR's commit goes to a machine with a round of it: one that got done, wherever it is,
///    else the first begun of those under way on machines around that would still review it, a
///    machine's key settling a tie. So a machine that went away partway is passed over, and one
///    that comes back to find another took the commit up drops its own (`due`), and takes it up
///    again should that one go away in turn. A round that didn't get done claims nothing: another
///    machine may try it, while this one tries again by itself only once, after its reviewer's
///    turn stopped with an error (`Tracked::retries`).
/// 2. The PR stays with the machine whose review of it got done last, while that machine is around
///    and would review it, and hasn't tried its commit: its session knows the PR, and reviews the
///    commits since as such.
/// 3. Else the first in line (`shared::place`) of the machines around that would review it and
///    haven't tried its commit. A machine around that comes before this one and doesn't list the
///    PR yet is waited for, a while from when your review was asked for: each machine reads GitHub
///    at its own times.
pub fn reviewer_of<'a>(pr: &PrItem, mine: &SharedReview, machines: &'a Machines, now: i64) -> Option<(&'a Machine, Option<&'a codealong_peer::pr::AutoReview>)> {
    let me = machines.me.as_ref()?;
    let head = pr.head_oid.as_deref()?;
    // Each machine as the rules weigh it, this one too: by what it says of its reviews of the PR.
    struct Seat<'a, 's> {
        machine: Option<&'a Machine>,
        key: &'a str,
        rank: Rank,
        around: bool,
        merged: bool,
        said: &'s SharedReview,
    }
    let mut seats = vec![Seat { machine: None, key: me.key.as_str(), rank: me.rank, around: true, merged: pr.state == PrState::Merged, said: mine }];
    for m in &machines.others {
        if let Some((c, said)) = m.pr(&pr.key).and_then(|c| Some((c, c.shared_review.as_ref()?))) {
            seats.push(Seat { machine: Some(m), key: m.key.as_str(), rank: m.rank, around: m.around(now), merged: c.state == PrState::Merged, said });
        }
    }
    let at_head = |s: &SharedReview| s.round.as_ref().filter(|c| c.head == head).map(|c| (c.state, c.at));
    let shown = |m: &'a Machine| (m, m.pr(&pr.key).and_then(|c| c.auto_review.as_ref()));
    // 1. A round of the commit: one done before one under way, then the first begun, then by key.
    let first = seats
        .iter()
        .filter_map(|x| match at_head(x.said)? {
            (ClaimState::Done, at) => Some(((false, at, x.key), x.machine)),
            (ClaimState::UnderWay, at) if x.around && (x.said.would || (pr.mine && x.merged)) => Some(((true, at, x.key), x.machine)),
            _ => None,
        })
        .min_by(|a, b| a.0.cmp(&b.0));
    if let Some((_, m)) = first {
        return m.map(shown);
    }
    // No machine starts a new round once a PR has ended, so a peer's stale `would: true` never
    // preempts or shows as queued after merge/close.
    if !pr.state.is_open() {
        return None;
    }
    // One here that didn't get done keeps the commit here, as it would with no other machine; one
    // that gave way to another machine's doesn't.
    if at_head(mine).is_some_and(|(state, _)| state == ClaimState::Failed) {
        return None;
    }
    // 2. The machine whose review got done last, of those around that would review it now and
    // haven't tried its commit, which they wouldn't again by themselves.
    let tried = |s: &SharedReview| at_head(s).is_some_and(|(state, _)| state == ClaimState::Failed);
    let last = seats.iter().filter(|x| x.around && x.said.would && !tried(x.said)).filter_map(|x| Some(((x.said.last_done?, std::cmp::Reverse(x.key)), x.machine))).max_by(|a, b| a.0.cmp(&b.0));
    if let Some((_, m)) = last {
        return m.map(shown);
    }
    // 3. The first in line that would review it and hasn't tried its commit, waiting a while for
    // one ahead that doesn't list the PR yet.
    let asked = pr.requested_at.unwrap_or(pr.updated_at);
    let mut line: Vec<((Rank, &str), Option<&'a Machine>)> = seats.iter().filter(|x| x.around && x.said.would && !tried(x.said)).map(|x| ((x.rank, x.key), x.machine)).collect();
    let mine_place = shared::place(me.rank, &me.key);
    line.extend(machines.others.iter().filter(|m| m.around(now) && m.pr(&pr.key).is_none() && shared::place(m.rank, &m.key) < mine_place && now - asked < LISTS_WITHIN_MS).map(|m| ((m.rank, m.key.as_str()), Some(m))));
    line.sort_by(|a, b| a.0.cmp(&b.0));
    line.into_iter().next()?.1.map(shown)
}

/// What this machine's reviews of a PR come to, for which of your machines reviews it
/// (`reviewer_of`): worked out the same way here from its own reviews and there from its card
/// (peerfeed.rs). `head` is the commit the PR is at, `would` whether this machine reviews it by
/// itself.
fn shared_review(t: Option<&Tracked>, head: &str, would: bool) -> SharedReview {
    // A review another machine wrote, kept here for a PR of yours (`Round::from`), is that one's.
    let rounds: Vec<&Round> = t.map(|t| t.rounds.iter().filter(|r| r.from.is_none()).collect()).unwrap_or_default();
    SharedReview {
        would,
        round: rounds.iter().rev().find(|r| r.head == head).map(|r| Claim { head: r.head.clone(), state: claim_state(r.stage, gave_way(r)), at: r.ended_at.unwrap_or(r.at) }),
        last_done: rounds.iter().rev().find(|r| claim_state(r.stage, false) == ClaimState::Done).map(|r| r.ended_at.unwrap_or(r.at)),
        submitted: t.and_then(submitted_for_you),
        ..SharedReview::default()
    }
}

/// How a round counts for which machine reviews its commit (`reviewer_of`).
fn claim_state(stage: ReviewStage, gave_way: bool) -> ClaimState {
    match stage {
        ReviewStage::Posted | ReviewStage::Drafted | ReviewStage::Kept | ReviewStage::Skipped => ClaimState::Done,
        ReviewStage::Reviewing => ClaimState::UnderWay,
        ReviewStage::Failed if gave_way => ClaimState::GaveWay,
        ReviewStage::Failed => ClaimState::Failed,
        // Only ever shown, never kept.
        ReviewStage::Queued => ClaimState::Other,
    }
}

/// A session can be handed a review now: it runs here and doesn't wait on you to answer
/// something, which what's typed would answer.
fn can_take(s: &Session) -> bool {
    s.live && !crate::send::waits_on_you(s)
}

/// A review that found nothing that needs fixing: its agent would approve the PR (`verdict_of`),
/// or, from before verdicts, said `LGTM:`. One of a PR of yours isn't handed back.
pub fn clean(review: &str) -> bool {
    verdict_of(review) == Some(Verdict::Approve) || review.trim_start().strip_prefix("LGTM").is_some_and(|rest| rest.is_empty() || rest.starts_with(':') || rest.starts_with(char::is_whitespace))
}

/// What the agent would do with the PR, from the `Verdict:` line its review ends on (`layout`):
/// the last such line, Markdown's emphasis and all.
pub fn verdict_of(review: &str) -> Option<Verdict> {
    review.lines().rev().find_map(verdict_line)
}

fn verdict_line(line: &str) -> Option<Verdict> {
    let marks = |c: char| c == '*' || c == '_' || c == '`';
    let t = line.trim().trim_matches(marks).trim();
    let rest = t.get(..8).filter(|p| p.eq_ignore_ascii_case("verdict:")).map(|_| &t[8..])?;
    match rest.trim().trim_matches(|c: char| marks(c) || c == '.').trim().to_ascii_lowercase().replace('-', " ").as_str() {
        "approve" => Some(Verdict::Approve),
        "request changes" => Some(Verdict::RequestChanges),
        "comment" => Some(Verdict::Comment),
        _ => None,
    }
}

/// A review's text without its `Verdict:` line, which isn't for the PR's people.
fn without_verdict(text: &str) -> String {
    text.lines().filter(|l| verdict_line(l).is_none()).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// What a round's review says to do with the PR: its done part's verdict.
fn round_verdict(r: &Round) -> Option<Verdict> {
    r.parts.iter().find(|p| p.state == PartState::Done).and_then(|p| p.review.as_deref()).and_then(verdict_of)
}

/// What's submitted as your review for an agent's verdict, as `[reviews] submit` says: an
/// approval for one that would approve, unless approvals are left to you; for one that would ask
/// for changes, that request, or a comment, which doesn't hold the PR back; nothing for one that
/// can't tell, which is yours to judge.
pub fn to_submit(submit: ReviewSubmit, verdict: Verdict) -> Option<Verdict> {
    use ReviewSubmit as S;
    match verdict {
        Verdict::Approve => matches!(submit, S::Approve | S::ApproveOrRequestChanges | S::ApproveOrComment).then_some(Verdict::Approve),
        Verdict::RequestChanges => match submit {
            S::ApproveOrRequestChanges | S::RequestChanges => Some(Verdict::RequestChanges),
            S::ApproveOrComment | S::Comment => Some(Verdict::Comment),
            S::Never | S::Approve => None,
        },
        Verdict::Comment => None,
    }
}

/// What's to be submitted as your review for round `r`, its review of `head`, if anything: the PR
/// still waits on your review at that commit, the round's review was posted where config.toml
/// says (or kept), `[reviews] submit` takes its agent's verdict (`to_submit`), and it hasn't been
/// tried; and reviews are on, or the round was asked for by hand, which goes the same way.
fn submit_due(cfg: &ReviewsCfg, pr: &PrItem, r: &Round, head: &str) -> Option<Verdict> {
    if !((cfg.auto || r.by_hand) && wants(cfg, pr) && r.head == head && r.submitted.is_none() && matches!(r.stage, ReviewStage::Drafted | ReviewStage::Posted | ReviewStage::Kept)) {
        return None;
    }
    to_submit(cfg.submit, round_verdict(r)?).filter(|v| !cfg.never_submit.contains(v))
}

/// What a review submitted as `verdict` for round `r` says when there's no draft review of yours
/// on the PR to submit: nothing, for an approval. A comment or a request for changes needs words:
/// a link to the review, posted as a comment, or the review itself with posting off, signed as a
/// posted one is. None for a review that went into a draft, which has gone since (submitted or
/// thrown away), so there's nothing of the agent's to submit.
fn without_draft(r: &Round, pr: &PrItem, head: &str, verdict: Verdict) -> Option<String> {
    if verdict == Verdict::Approve {
        return Some(String::new());
    }
    let p = r.parts.iter().find(|p| p.state == PartState::Done)?;
    match r.stage {
        // The line that points to it says what the agent said: one that asks for changes says so,
        // one that couldn't tell (submitted as a comment by hand, `submit_now`) doesn't.
        ReviewStage::Posted => {
            let says = if round_verdict(r) == Some(Verdict::RequestChanges) { "Requesting changes" } else { "Review" };
            r.comment.as_ref().map(|link| signed(&format!("{says}: {link}"), pr, head, &p.label(), "submitted"))
        }
        ReviewStage::Kept => {
            let (summary, comments) = parse_reply(p.review.as_deref()?);
            Some(review_text(&summary, &comments, pr, head, &p.label(), "submitted"))
        }
        _ => None,
    }
}

/// A round's review that's still to go back to its session: done, of commit `head`, not sent or
/// given up on, with something to raise under `own_cfg`. The review and who wrote it.
fn to_send(r: &Round, head: &str, own_cfg: &crate::config::OwnReviewsCfg) -> Option<(String, String)> {
    if r.stage != ReviewStage::Kept || r.head != head || r.sent.is_some() || r.note.is_some() {
        return None;
    }
    let p = r.parts.iter().find(|p| p.state == PartState::Done)?;
    let review = p.review.clone().filter(|v| own::should_send(v, own_cfg))?;
    Some((review, p.label()))
}

/// A session's turn ended after `at`: it's done, or waits on you only because its reply asks you
/// something. One stopped by a usage limit, a lost connection, an error or what ran it ending
/// partway (cut off), or waiting on you to allow something, isn't done.
fn turn_ended(s: &Session, at: i64) -> bool {
    let ended = match s.status {
        Status::Unread | Status::Idle | Status::Stopped => true,
        Status::Needs => s.asks,
        Status::Working | Status::Error => false,
    };
    ended && s.last_activity >= at && !s.cut_short()
}

/// A session at work on a turn: working, or waiting on you to allow something partway.
fn at_work(s: &Session) -> bool {
    s.status == Status::Working || s.status == Status::Needs && !s.asks
}

/// How a review's first prompt opens (`first_prompt`), naming its PR. A harness's reader keeps
/// only a prompt's first words (`util::one_line`'s 140 characters), which a PR with a long title
/// cuts before its link, so this is what a review's session is known by.
fn opening(pr: &PrItem) -> String {
    opening_of(pr.number, &pr.repo_slug)
}

fn opening_of(number: impl std::fmt::Display, slug: &str) -> String {
    format!("{OPENS}{number} in {slug},")
}

const OPENS: &str = "Review pull request #";

/// Whether a first prompt, as a reader keeps it, is a review of `pr`: it opens as one does
/// (`opens_review_of`), or it has the PR's link in brackets as one does (a bare link to #7 would
/// match #70's too).
fn names(first: &str, pr: &PrItem) -> bool {
    opens_review_of(first, &pr.repo_slug, pr.number) || first.contains(&format!("({})", pr.url))
}

pub(crate) fn names_pr(first: &str, slug: &str, number: &str) -> bool {
    opens_review_of(first, slug, number) || first.to_ascii_lowercase().contains(&format!("/{}/pull/{number})", slug.to_ascii_lowercase()))
}

/// Whether a first prompt, as a reader keeps it, opens as a review of PR `number` of repo `slug`
/// does, case aside as reviews.json keys a PR (`pr_key`), even cut short (`util::truncate`) where
/// a long repo name takes the opening past what's kept, so long as it goes past the PR's number.
/// A prompt of yours with the PR's link in it doesn't: that's taken for a review only where a
/// start's session is looked for (`names`).
fn opens_review_of(first: &str, slug: &str, number: impl std::fmt::Display) -> bool {
    let (first, slug) = (first.to_ascii_lowercase(), slug.to_ascii_lowercase());
    let opening = opening_of(number, &slug).to_ascii_lowercase();
    let past_number = opening.len() - slug.len() - 1;
    first.starts_with(&opening) || first.strip_suffix('…').is_some_and(|cut| cut.len() > past_number && opening.starts_with(cut))
}

/// The first session among `sessions` started since `at` (a minute's leeway) whose first prompt
/// is a review of `pr` (`names`).
fn first_naming<'a>(sessions: impl Iterator<Item = &'a Session>, pr: &PrItem, at: i64) -> Option<String> {
    sessions
        .filter(|s| s.visitor.is_none() && s.started_at.unwrap_or(s.last_activity) >= at - 60_000 && s.first_prompt.as_deref().is_some_and(|f| names(f, pr)))
        .min_by_key(|s| s.started_at.unwrap_or(s.last_activity))
        .map(|s| s.key.clone())
}

/// The session a start that named none made: the first of its account in its worktree started
/// since, whose first prompt is a review of `pr`, but one the PR's reviews asked before (`asked`,
/// `Tracked::asked`). One that stopped with an error moments before a review started afresh reads
/// as started since where its harness keeps no start time, and would be taken for it.
fn found(board: &Board, p: &Pending, pr: &PrItem, asked: &HashSet<String>) -> Option<String> {
    let matches = |s: &&Session| s.account == p.account && !asked.contains(&s.key);
    if let Some(lane) = board.lanes.iter().find(|l| l.id == p.lane && l.device.is_none()) {
        return first_naming(lane.sessions.iter().filter(matches), pr, p.at);
    }
    let same_repo = |l: &&Lane| l.device.is_none() && [&l.repo_slug, &l.repo_slug_now].iter().any(|s| s.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&pr.repo_slug)));
    first_naming(board.lanes.iter().filter(same_repo).flat_map(|l| &l.sessions).filter(matches), pr, p.at)
}

/// Whether a reviewer's session waits on you to allow something, which is offered to its harness
/// first (`Job::Allow`), rather than having ended its turn on a question (`Session::asks`).
fn waits_to_be_allowed(s: &Session) -> bool {
    s.status == Status::Needs && !s.asks
}

/// What's next for a round under way on PR `pr`, which is at `head` now. The reviewer's turn is
/// read once its session ended it, told to carry on when it was cut off partway (a few times at
/// most), and fails once its session is gone a while; once it's settled, its review is posted,
/// or the round ends without one. A turn that ended is read, and its review posted, whatever
/// commit the PR is at by then (`post`): a review finished 78 seconds after a push was thrown away
/// unread, and its PR's author waited on it (2026-11-12). A round stuck while the PR moved on,
/// its reviewer neither at work nor done, ends, for the next, once what its reviewer waits on has
/// been offered to its harness to allow.
fn next(r: &mut Round, board: &Board, pr: &PrItem, head: &str, wanted: bool, verify_on: bool, now: i64) -> Next {
    let working = |k: &str| board.session(k).is_some_and(|(_, s)| s.status == Status::Working);
    let to_allow = |k: &str| board.session(k).is_some_and(|(_, s)| waits_to_be_allowed(s));
    let ended = |p: &Part| p.session.as_deref().and_then(|k| board.session(k)).is_some_and(|(_, s)| turn_ended(s, p.at));
    let goes_on = |p: &Part| p.pending.is_some() || p.session.as_deref().is_some_and(working) || ended(p);
    if head != r.head && wanted && r.parts.iter().any(Part::reviewing) && !r.parts.iter().filter(|p| p.reviewing()).any(goes_on) {
        // A reviewer waiting on what its harness allows a review (a web search) is allowed it
        // before its round makes way: its turn goes on, and the next round is typed into it as
        // into any that worked while commits came. Ended at its prompt, the next round couldn't
        // be sent to it, closed its terminal with the prompt up and started afresh (`ask`; four
        // reviews went so in a day, 2026-11-09). Left to you, the round makes way on its next look.
        if let Some(k) = r.parts.iter().filter(|p| p.reviewing() && !p.left).find_map(|p| p.session.clone().filter(|k| to_allow(k))) {
            return Next::Job(Job::Allow { pr: pr.clone(), session: k });
        }
        // A turn that stopped with an error says so all the same, as the turn of a review whose
        // commits came in while it worked often does once it's over: the next round then starts
        // afresh, not in the session that stopped (`past_error`).
        for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
            if let Some((_, s)) = p.session.as_deref().and_then(|k| board.session(k)).filter(|(_, s)| p.errored_in(s)) {
                fail(p, &errored_note(s));
            }
        }
        end(r, ReviewStage::Failed, Some(MADE_WAY.into()), now);
        return Next::Changed;
    }
    let mut changed = false;
    for (i, p) in r.parts.iter_mut().enumerate().filter(|(_, p)| p.reviewing()) {
        let Some(k) = p.session.clone() else { continue };
        match board.session(&k) {
            Some((_, s)) if turn_ended(s, p.at) => return Next::Job(Job::Read { pr: pr.clone(), head: r.head.clone(), part: i, session: k, at: p.at }),
            Some((_, s)) if s.status != Status::Working && board.automation_blocked(&k) => {
                fail(p, "Its provider flagged the conversation, so it wasn't told to carry on.");
                changed = true;
            }
            Some((_, s)) if p.errored_in(s) => {
                fail(p, &errored_note(s));
                changed = true;
            }
            Some((_, s)) if p.cut_off_in(s) && p.carried_on.len() < CARRY_ONS => {
                return Next::Job(Job::CarryOn { pr: pr.clone(), head: r.head.clone(), part: i, session: k, model: p.model().map(String::from), effort: p.effort().map(String::from) });
            }
            Some((_, s)) if p.cut_off_in(s) => {
                fail(p, &format!("Its turn was cut off partway again after it was told to carry on {CARRY_ONS} times."));
                changed = true;
            }
            Some((_, s)) if waits_to_be_allowed(s) => return Next::Job(Job::Allow { pr: pr.clone(), session: k }),
            None if now - p.at > SHOW_MS => {
                fail(p, "Its session is gone.");
                changed = true;
            }
            _ => {}
        }
    }
    if r.parts.iter().any(Part::reviewing) {
        // Nothing above moves it, and nothing has been at work on it for hours: it's given up on.
        if changed || !r.stuck(board, now) {
            return if changed { Next::Changed } else { Next::Wait };
        }
        for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
            fail(p, STUCK);
        }
    }
    if let Some((i, p)) = r.parts.iter().enumerate().find(|(_, p)| p.state == PartState::Done) {
        let review = p.review.clone().unwrap_or_default();
        if verify_on && !p.verified && !clean(&review) {
            return Next::Job(Job::Verify { pr: pr.clone(), head: r.head.clone(), part: i, review });
        }
        return Next::Job(Job::Post { pr: pr.clone(), head: r.head.clone(), review, agent: p.label(), round: r.at, by_hand: r.by_hand });
    }
    let skip = r.parts.iter().find(|p| p.state == PartState::Skipped).and_then(|p| p.note.clone());
    let why = r.parts.iter().filter_map(|p| p.note.as_deref()).collect::<Vec<_>>().join(" ");
    match skip {
        Some(s) => end(r, ReviewStage::Skipped, Some(s), now),
        None => end(r, ReviewStage::Failed, Some(if why.is_empty() { "No review got done.".into() } else { why }), now),
    }
    Next::Changed
}

impl Reviewer {
    /// The reviews reviews.json holds, saved back there as they change.
    pub fn load() -> Reviewer {
        let path = path();
        Reviewer { store: crate::store::load_whole(&path, WHAT), path: Some(path), ..Reviewer::default() }
    }

    fn save(&self) {
        if let Some(path) = &self.path {
            // A failure is noted, and said as a notice (store::problems).
            let _ = crate::store::save_whole(path, &self.store);
        }
    }

    /// The jobs due now, at `now` (ms), with reviews on as `cfg` says. A round under way goes on
    /// (`next`); a PR that waits on your review at a commit no round has had is to be reviewed,
    /// at once the first time and once its branch has held still after that, while fewer than
    /// `AT_ONCE` rounds are under way. Nothing for a PR with a job under way, or whose wait after
    /// a try isn't over.
    pub fn due(&mut self, board: &Board, cfg: &ReviewsCfg, now: i64) -> Vec<Job> {
        // With reviews off, only what was asked for by hand goes on, plus ending stalled
        // automatic rounds whose PR has ended so reviewdone doesn't hold their sessions.
        let settings = &board.repo_settings;
        if !(settings.reviews_on(cfg) || self.store.prs.values().any(|t| t.rounds.last().is_some_and(|r| r.by_hand || r.stage == ReviewStage::Reviewing))) || board.github_login.is_none() {
            return Vec::new();
        }
        let on_for = |pr: Option<&PrItem>| pr.map_or(cfg.auto || cfg.own.auto, |p| on(&settings.reviews(cfg, p)));
        let mut changed = false;
        let listed: HashMap<String, &PrItem> = board.prs.iter().map(|p| (pr_key(&p.key), p)).collect();
        // Sessions from starts that didn't name them, once they show; one that doesn't in time
        // fails its part, and its round is taken up again should it show later (`take_up`). And
        // when each session is first seen at work on what it was asked (`Part::begun`).
        for (key, t) in self.store.prs.iter_mut() {
            let pr = listed.get(key).copied();
            let on = on_for(pr);
            let failed = t.rounds.last().filter(|r| r.stage == ReviewStage::Failed).map(|r| r.by_hand);
            if let (Some(by_hand), Some(pr)) = (failed, pr) {
                let rcfg = settings.reviews(cfg, pr);
                if by_hand || (on && (wanted_here(&rcfg, board, pr, now) || own::recover_merged(&rcfg, &board.lanes, &board.machines, pr))) {
                    changed |= t.take_up(board, pr, false);
                }
            }
            // What a start that named no session made isn't one asked before (`found`).
            let asked: HashSet<String> = t.rounds.last().filter(|r| r.parts.iter().any(|p| p.pending.is_some())).map(|_| t.asked().map(String::from).collect()).unwrap_or_default();
            let Some(r) = t.rounds.last_mut().filter(|r| r.stage == ReviewStage::Reviewing) else { continue };
            // A round `next` never looks at, a PR's that isn't listed or whose reviews were turned
            // off, would hold a place for good (and one whose PR ended with reviews off would keep
            // reviewdone from archiving its session). `next` gives up on the rest itself, once
            // nothing it does would move them: a review written while Codealong was closed is still
            // read.
            let ended_off = !(on || r.by_hand) && pr.is_some_and(|p| !p.state.is_open());
            if !self.busy.contains(key) && (ended_off || ((pr.is_none() || !(on || r.by_hand)) && r.stuck(board, now))) {
                let why = if ended_off { "Automatic reviews were turned off before it was done." } else { STUCK };
                for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
                    fail(p, why);
                }
                end(r, ReviewStage::Failed, Some(why.into()), now);
                changed = true;
                continue;
            }
            if !(on || r.by_hand) {
                continue;
            }
            for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
                if let Some(pending) = p.pending.clone() {
                    if let Some(s) = pr.and_then(|pr| found(board, &pending, pr, &asked)) {
                        t.sessions.insert(p.who.clone(), s.clone());
                        p.session = Some(s);
                        p.pending = None;
                        changed = true;
                    } else if now - pending.at > SHOW_MS {
                        // Where to look is kept: it may show yet.
                        fail(p, NEVER_SHOWED);
                        changed = true;
                    }
                }
                // A board from before it was asked says nothing of that turn.
                if let Some(k) = &p.session {
                    if !p.begun() && now >= p.last_asked() && board.session(k).is_some_and(|(_, s)| at_work(s)) {
                        p.began = Some(now);
                        changed = true;
                    }
                }
                // What was left to you is offered again once its session is seen gone on from it,
                // here on every board: `next` isn't asked for a while after an offer (`next_at`),
                // and the session may be at its next prompt by then.
                if p.left && !p.session.as_deref().is_some_and(|k| board.session(k).is_some_and(|(_, s)| waits_to_be_allowed(s))) {
                    p.left = false;
                }
            }
        }
        // PRs that no longer wait on you are forgotten a while after their last round.
        let before = self.store.prs.len();
        self.store.prs.retain(|k, t| listed.get(k).is_some_and(|p| wanted_here(&settings.reviews(cfg, p), board, p, now)) || t.rounds.last().is_some_and(|r| now - r.ended_at.unwrap_or(r.at) < KEEP_MS) || self.busy.contains(k));
        changed |= self.store.prs.len() != before;
        // A round holds a place while one of its sessions works and has written something lately
        // (`SILENT_MS`), is starting, or was cut off partway, to be told to carry on or just told.
        let holds_place = |r: &Round| {
            r.stage == ReviewStage::Reviewing
                && r.parts.iter().any(|p| p.reviewing() && match &p.session { Some(k) => board.session(k).is_none_or(|(_, s)| (s.status == Status::Working && !p.silent(s, now)) || (!board.automation_blocked(k) && (p.cut_off_in(s) || p.starting(now)))), None => p.pending.is_some() })
        };
        let mut running = self.busy.len() + self.store.prs.iter().filter(|(k, t)| !self.busy.contains(*k) && t.rounds.last().is_some_and(holds_place)).count();
        let mut jobs = Vec::new();
        let mut prs: Vec<&PrItem> = board.prs.iter().collect();
        // The longest waiting first.
        prs.sort_by_key(|p| (p.requested_at.unwrap_or(p.updated_at), p.key.clone()));
        for pr in prs {
            let key = pr_key(&pr.key);
            let Some(head) = pr.head_oid.clone() else { continue };
            let seen = self.heads.entry(key.clone()).or_insert_with(|| (head.clone(), now));
            if seen.0 != head {
                *seen = (head.clone(), now);
            }
            let held_since = seen.1;
            if self.busy.contains(&key) || self.next_at.get(&key).is_some_and(|&t| now < t) {
                continue;
            }
            let cfg = settings.reviews(cfg, pr);
            let cfg = cfg.as_ref();
            // A review another machine wrote of a PR of yours this one owns is kept here, to go
            // back to its primary session as one written here would.
            if pr.mine && origin(&board.lanes, pr).is_some() {
                changed |= own::import(&mut self.store, &key, pr, &board.machines, &cfg.own);
            }
            let want = wanted_here(cfg, board, pr, now);
            let on = on(cfg);
            // Another machine of yours has its review (`reviewer_of`).
            let elsewhere = pr.auto_review.as_ref().is_some_and(|a| a.machine.is_some());
            if let Some(r) = self.store.prs.get_mut(&key).and_then(|t| t.rounds.last_mut()).filter(|r| r.stage == ReviewStage::Reviewing && (on || r.by_hand)) {
                // That machine's round of this commit came first: this one's gives way.
                if elsewhere && !r.by_hand && r.head == head {
                    end(r, ReviewStage::Failed, Some(ELSEWHERE.into()), now);
                    changed = true;
                    continue;
                }
                match next(r, board, pr, &head, want, cfg.verify, now) {
                    Next::Job(job) => {
                        self.busy.insert(key);
                        jobs.push(job);
                    }
                    Next::Changed => changed = true,
                    Next::Wait => {}
                }
                continue;
            }
            if let Some(job) = self.send_due(board, cfg, pr, &head) {
                self.busy.insert(key);
                jobs.push(job);
                continue;
            }
            // What its repo's team sets for it (words for its reviewer, verdicts never submitted)
            // isn't read yet: its review and what's submitted for you wait for it.
            if settings.pending(pr) || elsewhere {
                continue;
            }
            if let Some((r, verdict)) = self.store.prs.get(&key).and_then(|t| t.rounds.last()).and_then(|r| Some((r, submit_due(cfg, pr, r, &head)?))) {
                let text = without_draft(r, pr, &head, verdict);
                self.busy.insert(key);
                jobs.push(Job::Submit { pr: pr.clone(), head, verdict, text, by_hand: false });
                continue;
            }
            if !want {
                continue;
            }
            let t = self.store.prs.get(&key);
            if review_seat(board, pr, seat_for(cfg, t, &board.lanes, pr), false).is_none() {
                continue;
            }
            if t.is_some_and(|t| t.had_round_of(&head) && !t.retries(&head, board.github_at)) {
                continue;
            }
            if pr.mine && own::round_capped(t, cfg.own.max_rounds) {
                continue;
            }
            let again = t.is_some_and(|t| !t.rounds.is_empty());
            if (again && now - held_since < QUIET_MS) || running >= AT_ONCE {
                continue;
            }
            running += 1;
            self.busy.insert(key);
            jobs.push(Job::Review { pr: pr.clone(), since: since_done(t, &head), head, seat: seat_in(cfg, t, board, pr, now), by_hand: false });
        }
        if changed {
            self.save();
        }
        jobs
    }

    /// Makes way for a round of PR `key` asked for by hand: not while one is under way, but an
    /// automatic round left under way when reviews were turned off (`on` false), which goes no
    /// further (`due`), is ended for it.
    fn clear_for_hand(&mut self, key: &str, on: bool, now: i64) -> Result<(), String> {
        let last = self.store.prs.get_mut(key).and_then(|t| t.rounds.last_mut()).filter(|x| x.stage == ReviewStage::Reviewing);
        if self.busy.contains(key) || last.as_ref().is_some_and(|x| on || x.by_hand) {
            return Err("A review of it is under way: its card says how that goes.".into());
        }
        if let Some(x) = last {
            end(x, ReviewStage::Failed, Some("Automatic reviews were turned off before it was done.".into()), now);
        }
        Ok(())
    }

    /// Puts PR `key`'s latest round back under way when all it missed was being posted: its agent
    /// wrote a review of `head`, the commit the PR is at now. `due` then posts it (`next`), tried a
    /// few times as any post is, rather than a new review being written; it goes on as one asked
    /// for by hand does. False for any other round.
    fn repost(&mut self, key: &str, head: &str) -> bool {
        let Some(r) = self.store.prs.get_mut(key).and_then(|t| t.rounds.last_mut()) else { return false };
        if r.stage != ReviewStage::Failed || r.head != head || !r.parts.iter().any(|p| p.state == PartState::Done) {
            return false;
        }
        r.stage = ReviewStage::Reviewing;
        r.ended_at = None;
        r.note = None;
        r.by_hand = true;
        for p in &mut r.parts {
            p.verified = true;
        }
        self.save();
        true
    }

    /// Takes PR `key`'s latest round up again in its session, which it gave up on and which went
    /// on after: one it never found in time that has shown since, looked for everywhere here, or
    /// one it took for stopped that did anything since (`Tracked::take_up`), as Try again asks,
    /// rather than have the review written again. It goes on as one asked for by hand does.
    fn take_up(&mut self, key: &str, board: &Board, pr: &PrItem) -> bool {
        let Some(t) = self.store.prs.get_mut(key) else { return false };
        if !t.take_up(board, pr, true) {
            return false;
        }
        if let Some(r) = t.rounds.last_mut() {
            r.by_hand = true;
        }
        self.save();
        true
    }

    /// The send due for a PR of yours at `head` (`to_send`): to its primary session, once
    /// that runs here and doesn't wait on you, while sending is on and the PR is open or merged.
    fn send_due(&self, board: &Board, cfg: &ReviewsCfg, pr: &PrItem, head: &str) -> Option<Job> {
        if !(pr.mine && cfg.own.send && own::reviewable_state(pr.state)) {
            return None;
        }
        // A round asked for by hand goes back as an automatic one would.
        let r = self.store.prs.get(&pr_key(&pr.key))?.rounds.last().filter(|r| cfg.own.auto || r.by_hand)?;
        let (review, agent) = to_send(r, head, &cfg.own)?;
        let (_, s) = origin(&board.lanes, pr).filter(|(_, s)| can_take(s) && !board.automation_blocked(&s.key))?;
        Some(Job::Send { pr: pr.clone(), head: head.to_string(), session: s.key.clone(), review, agent })
    }

    /// How a job went, at `now` (ms): kept, and saved. What should be said as a notice, for a
    /// review that couldn't be started or posted; one that didn't get done for its own reasons is
    /// said on its PR's card. A review that didn't start, or wasn't posted, can be tried again from
    /// the notice (`again`): nothing else would review that commit, or post its review.
    pub fn told(&mut self, job: &Job, went: Went, now: i64) -> Result<(), Said> {
        let pr = job.pr();
        let key = pr_key(&pr.key);
        self.busy.remove(&key);
        // A start that couldn't reach GitHub is tried again a few times before it's given up on;
        // one that got further, or found nothing to do, counts its tries afresh.
        let unreachable = matches!(went, Went::Unreachable(_));
        if matches!(job, Job::Review { .. }) && !unreachable {
            self.post_failures.remove(&key);
        }
        if went == Went::Later {
            return Ok(());
        }
        let t = self.store.prs.entry(key.clone()).or_default();
        let mut said: Result<(), Said> = Ok(());
        let again = |text: String| Said { text, again: Some(pr.key.clone()) };
        match (job, went) {
            (Job::Review { head, by_hand, seat, .. }, Went::Started(parts)) => {
                for p in &parts {
                    if let Some(s) = &p.session {
                        t.sessions.insert(p.who.clone(), s.clone());
                    }
                }
                let failed: Vec<String> = parts.iter().filter(|p| p.state == PartState::Failed).map(|p| p.note.clone().unwrap_or_else(|| "it didn't start".into())).collect();
                let none = failed.len() == parts.len();
                // A review of the commit again after a turn that stopped with an error says so on
                // the PR's card while it's under way.
                let after = t.rounds.last().filter(|r| r.head == *head && r.errored()).map(|r| after_error(r, seat.instead_of.as_deref()));
                let mut r = Round::new(head, if none { ReviewStage::Failed } else { ReviewStage::Reviewing }, now);
                if none {
                    r.note = Some(failed.join(" "));
                    said = Err(again(format!("Codealong couldn't start a review of {}: {}", pr.key, failed.join("; "))));
                } else {
                    r.note = after;
                }
                r.parts = parts;
                r.by_hand = *by_hand;
                t.rounds.push(r);
            }
            (Job::Review { head, .. }, Went::NotStarted(why) | Went::Unreachable(why)) => {
                if unreachable {
                    let failures = self.post_failures.entry(key.clone()).or_default();
                    *failures += 1;
                    if *failures < START_TRIES {
                        // No round yet: `due` starts it again once the wait is over.
                        self.next_at.insert(key, now + (RETRY_MS << (*failures - 1)));
                        return Err(again(format!("Codealong couldn't start a review of {}: {why} It tries again in a few minutes.", pr.key)));
                    }
                    self.post_failures.remove(&key);
                }
                let mut r = Round::new(head, ReviewStage::Failed, now);
                r.note = Some(why.clone());
                t.rounds.push(r);
                said = Err(again(format!("Codealong couldn't start a review of {}: {why}", pr.key)));
            }
            (Job::Review { head, .. }, went @ (Went::Posted(_) | Went::Drafted(_))) => {
                // Found there already: nothing to do for that commit.
                let (stage, link) = match went {
                    Went::Drafted(l) => (ReviewStage::Drafted, l),
                    Went::Posted(l) => (ReviewStage::Posted, l),
                    _ => unreachable!(),
                };
                let mut r = Round::new(head, stage, now);
                r.comment = Some(link);
                t.rounds.push(r);
            }
            (Job::Review { .. }, _) => {}
            (Job::Read { part, .. }, went) => {
                let Some(r) = t.rounds.last_mut().filter(|r| r.stage == ReviewStage::Reviewing) else { return Ok(()) };
                let Some(p) = r.parts.get_mut(*part) else { return Ok(()) };
                match went {
                    Went::Read { review, agent } => {
                        p.state = PartState::Done;
                        p.review = Some(review);
                        p.agent = Some(agent);
                    }
                    Went::Skipped(why) => {
                        p.state = PartState::Skipped;
                        p.note = Some(why);
                    }
                    Went::NotYet => {
                        self.next_at.insert(key, now + RETRY_MS);
                        return Ok(());
                    }
                    // Its turn may not show yet: read again later.
                    Went::NoReview if p.starting(now) => {
                        self.next_at.insert(key, now + RETRY_MS);
                        return Ok(());
                    }
                    Went::NoReview => fail(p, STOPPED),
                    Went::Failed(why) => fail(p, &why),
                    _ => {}
                }
            }
            (Job::CarryOn { part, .. }, went) => {
                let Some(r) = t.rounds.last_mut().filter(|r| r.stage == ReviewStage::Reviewing) else { return Ok(()) };
                let Some(p) = r.parts.get_mut(*part) else { return Ok(()) };
                match went {
                    Went::CarriedOn { session, pending, at } => {
                        // A background job's copy goes on in its place.
                        if let Some(s) = &session {
                            t.sessions.insert(p.who.clone(), s.clone());
                        }
                        p.session = session;
                        p.pending = pending;
                        p.carried_on.push(at);
                    }
                    Went::Failed(why) => fail(p, &why),
                    _ => {}
                }
            }
            (Job::Send { head, .. }, Went::Sent(session)) => {
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.sent = Some(Sent { session, at: now, failed: None });
                }
            }
            (Job::Send { head, .. }, Went::Triaged(reason)) => {
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.note = Some(format!("Triaged without interrupting the session: {reason}"));
                }
            }
            (Job::Send { head, session, .. }, Went::PostFailed(why)) => {
                let failures = self.post_failures.entry(key.clone()).or_default();
                *failures += 1;
                if *failures < POST_TRIES {
                    self.next_at.insert(key, now + (RETRY_MS << (*failures - 1)));
                    return Err(Said::from(format!("Codealong couldn't hand its review of {} to its primary session: {why} It tries again in a minute or two.", pr.key)));
                }
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.sent = Some(Sent { session: session.clone(), at: now, failed: Some(why.clone()) });
                }
                said = Err(Said::from(format!("Codealong couldn't hand its review of {} to its primary session: {why}", pr.key)));
            }
            (Job::Send { .. }, _) => {}
            (Job::Submit { head, verdict, by_hand, .. }, Went::Submitted) => {
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.submitted = Some(Submission { at: now, verdict: *verdict, failed: None, by_hand: Some(*by_hand) });
                }
            }
            (Job::Submit { head, verdict, by_hand, .. }, Went::NotSubmitted(why)) => {
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.submitted = Some(Submission { at: now, verdict: *verdict, failed: Some(why), by_hand: Some(*by_hand) });
                }
            }
            (Job::Submit { head, verdict, by_hand, .. }, Went::PostFailed(why)) => {
                let failures = self.post_failures.entry(key.clone()).or_default();
                *failures += 1;
                if *failures < POST_TRIES {
                    self.next_at.insert(key, now + (RETRY_MS << (*failures - 1)));
                    return Err(Said::from(format!("Codealong couldn't {} {} for you: {why} It tries again in a minute or two.", verdict.verb(), pr.key)));
                }
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.submitted = Some(Submission { at: now, verdict: *verdict, failed: Some(why.clone()), by_hand: Some(*by_hand) });
                }
                said = Err(Said::from(format!("Codealong couldn't {} {} for you: {why}", verdict.verb(), pr.key)));
            }
            (Job::Submit { .. }, _) => {}
            // Allowed or not, what it waits on is looked at again only after a while: what's
            // left to you stays until you answer it, and is noted as left, so a round that makes
            // way for new commits does so rather than offer it again (`next`).
            (Job::Allow { session, .. }, went) => {
                if !matches!(went, Went::Allowed(Some(_))) {
                    for p in t.rounds.last_mut().into_iter().flat_map(|r| r.parts.iter_mut()).filter(|p| p.session.as_deref() == Some(session.as_str())) {
                        p.left = true;
                    }
                }
                self.next_at.insert(key, now + RETRY_MS);
                return Ok(());
            }
            (Job::Verify { part, .. }, Went::Verified(updated)) => {
                let Some(r) = t.rounds.last_mut().filter(|r| r.stage == ReviewStage::Reviewing) else { return Ok(()) };
                let Some(p) = r.parts.get_mut(*part) else { return Ok(()) };
                p.verified = true;
                if let Some(review) = updated {
                    p.review = Some(review);
                }
            }
            (Job::Verify { .. }, _) => {}
            (Job::Post { .. }, Went::NotYet) => {
                self.next_at.insert(key, now + RETRY_MS);
                return Ok(());
            }
            (Job::Post { .. }, Went::PostFailed(why)) => {
                let failures = self.post_failures.entry(key.clone()).or_default();
                *failures += 1;
                if *failures < POST_TRIES {
                    self.next_at.insert(key, now + (RETRY_MS << (*failures - 1)));
                    return Err(Said::from(format!("Codealong couldn't post its review of {}: {why} It tries again in a minute or two.", pr.key)));
                }
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.last_mut().filter(|r| r.stage == ReviewStage::Reviewing) {
                    end(r, ReviewStage::Failed, Some(format!("It couldn't be posted: {why}")), now);
                }
                // Its Try again posts the review it has (`again`): nothing else would.
                said = Err(again(format!("Codealong couldn't post its review of {}: {why}", pr.key)));
            }
            (Job::Post { .. }, went) => {
                self.post_failures.remove(&key);
                let Some(r) = t.rounds.last_mut().filter(|r| r.stage == ReviewStage::Reviewing) else { return Ok(()) };
                match went {
                    Went::Posted(link) => {
                        r.comment = Some(link);
                        end(r, ReviewStage::Posted, None, now);
                    }
                    Went::Drafted(link) => {
                        r.comment = Some(link);
                        end(r, ReviewStage::Drafted, None, now);
                    }
                    Went::Kept(note) => end(r, ReviewStage::Kept, note, now),
                    Went::Skipped(why) => end(r, ReviewStage::Skipped, Some(why), now),
                    Went::Failed(why) | Went::NotStarted(why) => end(r, ReviewStage::Failed, Some(why), now),
                    _ => {}
                }
            }
        }
        self.next_at.remove(&key);
        self.save();
        said
    }
}

fn end(r: &mut Round, stage: ReviewStage, note: Option<String>, now: i64) {
    r.stage = stage;
    r.note = note;
    r.ended_at = Some(now);
}

/// The PR each session reviews, by the session's key: every session a round of a PR's reviews
/// asked, and the one kept for its next round; and among `sessions`, one no round holds whose
/// first prompt opens as a review of a PR here does, started since its first round
/// (`opens_review_of`). That one's start named no session and it showed only after its round
/// gave up on it, or once a later round had begun, so nothing took it up (`Tracked::take_up`);
/// it's a review of the PR all the same. Each is a helper of that PR (`Session::helper`), out of
/// your lists and queues while it doesn't need you, and listed on the PR's card.
pub fn reviewers<'a>(store: &'a Store, sessions: &[Session]) -> HashMap<String, &'a str> {
    let mut out = HashMap::new();
    for (pr, t) in &store.prs {
        for key in t.asked() {
            out.insert(key.to_string(), pr.as_str());
        }
    }
    // Only a prompt that opens as a review does is matched against each PR.
    let maybe = |f: &str| f.get(..OPENS.len()).is_some_and(|o| o.eq_ignore_ascii_case(OPENS));
    for s in sessions {
        let Some(first) = s.first_prompt.as_deref().filter(|f| s.visitor.is_none() && maybe(f)) else { continue };
        if out.contains_key(&s.key) {
            continue;
        }
        let started = s.started_at.unwrap_or(s.last_activity);
        let since = |t: &Tracked| t.rounds.iter().map(|r| r.at).min().is_some_and(|at| started >= at - 60_000);
        let review_of = |pr: &str| pr.rsplit_once('#').is_some_and(|(slug, number)| opens_review_of(first, slug, number));
        // An opening cut short in a long repo name can fit more than one: then it's none of them.
        let mut of = store.prs.iter().filter(|(pr, t)| since(t) && review_of(pr));
        if let (Some((pr, _)), None) = (of.next(), of.next()) {
            out.insert(s.key.clone(), pr.as_str());
        }
    }
    out
}

/// The reviews whose next round is to come in them, by their sessions' keys: each was its PR's
/// latest round's reviewer, the round made way for commits that came in meanwhile (`made_way`),
/// and it's the session kept for the next, which hands it the commits since once the branch holds
/// still (`ask`). One cut off partway then needs nothing from you (board.rs
/// `apply_round_to_come`): Carry on would only finish a review of a commit the PR has moved on
/// from. Only while `behind` names, for the PR by its key, the commit it's at, with this
/// machine's next round to be of newer commits than its last round's (`AutoReview::behind`), and
/// no round of that commit was had (`had_round_of`), which none would start again: not once its
/// reviews are turned off, or its branch is back at a commit reviewed before. The next round
/// starting takes it off the list too.
pub fn to_come(store: &Store, behind: impl Fn(&str) -> Option<String>) -> HashSet<&str> {
    store
        .prs
        .iter()
        .filter(|(pr, t)| behind(pr).is_some_and(|head| !t.had_round_of(&head)))
        .filter_map(|(_, t)| Some((t, t.rounds.last().filter(|r| made_way(r))?)))
        .flat_map(|(t, r)| r.parts.iter().filter_map(|p| p.session.as_deref()).filter(move |k| t.sessions.values().any(|s| s == k)))
        .collect()
}

pub use own::nest_own;

/// Whether session `from` is the automatic review of a PR of yours that goes back to session `to`
/// (`origin`), with `[reviews.own] send` on for the PR's repo. What it says to that session is
/// about the work the session is handed its review of anyway, most often an answer to what the
/// session asked it, so its message claims the session's own permission class, as a helper's
/// does (send.rs `from_its_helper`), rather than being held for you. Only a session a round of
/// the PR's reviews asked counts, in any round (`Tracked::asked`): one whose start named it, or,
/// for a harness that names its sessions itself, the one found where it started, of its account
/// (`found`). And only one whose first prompt opens in Codealong's words for a review of that PR
/// (`opens_review_of`): `found` also takes one that has the PR's link in brackets, as reviews
/// asked before that opening did, which a session of yours about the PR started then could
/// have. Not one taken for a review by its first prompt alone (`reviewers`), which any session
/// could open with; and only while it's still the PR's on the board, not one you made your own.
/// reviews.json is read only for a session the board takes for a review.
pub fn reviews_for(board: &Board, global: &ReviewsCfg, from: &str, to: &str) -> bool {
    let Some((_, review)) = board.session(from).filter(|(_, s)| s.helper.as_ref().is_some_and(|h| h.pr.is_some())) else { return false };
    asked_to_review(board, &crate::store::read_or_default(&path()), global, review, to)
}

/// `reviews_for`, with reviews.json read.
fn asked_to_review(board: &Board, store: &Store, global: &ReviewsCfg, review: &Session, to: &str) -> bool {
    let Some(key) = review.helper.as_ref().and_then(|h| h.pr.as_deref()) else { return false };
    let Some(pr) = board.prs.iter().find(|p| p.mine && pr_key(&p.key) == key) else { return false };
    let asked = store.prs.get(key).is_some_and(|t| t.asked().any(|s| s == review.key));
    let opens = review.first_prompt.as_deref().is_some_and(|f| opens_review_of(f, &pr.repo_slug, pr.number));
    asked && opens && origin(&board.lanes, pr).is_some_and(|(_, s)| s.key == to) && board.repo_settings.reviews(global, pr).own.send
}

/// Has the PRs that wait on your review again, though GitHub asks nobody, say so: commits came
/// after the review Codealong submitted for you, here or on another machine of yours
/// (`back_with_you`, `back_there`), or its author wrote after you did, you or your agent's review
/// having written on it first (`TurnKind::AuthorReplied`, board.rs `turn_of`), which waits on you
/// since then. An answer to you left where only its badge said so was lost among the PRs nobody
/// asked you of (2026-10-22). One assigned to you since your last review says so already, in every
/// repo (board.rs `pr_item`, `TurnKind::Assigned`). Before the snoozes and `apply`, which go by whether a PR waits on
/// you, so it's reviewed as any PR that does, once for each commit: an author's words alone start
/// nothing the agent hasn't done. Only for a PR the board has as GitHub has it now (`read_now`,
/// `board::read_now`: a repo whose PRs are read, or the PR read by its number): a repo no longer
/// read keeps its PRs as last read, and GitHub's search has the last word on them
/// (`board::pr_items`).
pub fn asked_again(prs: &mut [PrItem], store: &Store, read_now: impl Fn(&PrItem) -> bool, machines: &Machines) {
    for pr in prs.iter_mut().filter(|p| !p.review_requested && read_now(p)) {
        if let Some(turn) = pr.turn.as_ref().filter(|t| t.kind == TurnKind::AuthorReplied) {
            pr.requested_at = turn.since;
            pr.review_requested = true;
        } else if store.prs.get(&pr_key(&pr.key)).is_some_and(|t| back_with_you(pr, t)) || back_there(pr, machines) {
            pr.review_requested = true;
        }
    }
}

/// Whether a review another machine of yours submitted for you brings a PR back to wait on you
/// here too (`brought_back`), as it does there: so it waits on you on every machine, and if that
/// machine is away, its review of the commits since is taken up here (`reviewer_of`).
fn back_there(pr: &PrItem, machines: &Machines) -> bool {
    machines.others.iter().filter_map(|m| m.pr(&pr.key)?.shared_review.as_ref()?.submitted.as_ref()).any(|s| brought_back(pr, s))
}

/// Whether a PR that doesn't ask for your review waits on it again: Codealong submitted its
/// agent's review of it for you (`[reviews] submit`, not the PR's box), a comment or a request for
/// changes, that's still the review GitHub has of yours, and commits have come after the commit
/// it was of, the author's answer to it. GitHub ends a request to you at any review you submit,
/// and an author who pushes the fixes and asks for your approval in a comment rather than asking
/// GitHub again left a PR waiting on nobody (2026-10-20). The commit is the round's: a
/// draft begun on an earlier one keeps that one on GitHub. Only the machine that submitted it
/// knows, and tells your other machines (`back_there`); who asked, and since when, is left unsaid.
/// A submission kept before saying whether it was by hand is taken for `[reviews] submit`'s when it
/// came as soon as that submits. Where it guesses wrong (one from the box that soon, a review of
/// yours within `SUBMITTED_SLACK_MS` of Codealong's), the PR asks you to look at the author's new
/// commits, as an author asking again would; the other way, it would leave their answer waiting on
/// nobody.
fn back_with_you(pr: &PrItem, t: &Tracked) -> bool {
    submitted_for_you(t).is_some_and(|s| brought_back(pr, &s))
}

/// The latest review this machine submitted for you by itself (`[reviews] submit`), unless the
/// latest was from the PR's box: what brings the PR back to wait on you (`back_with_you`), here
/// and, through its feed, on your other machines (`back_there`).
fn submitted_for_you(t: &Tracked) -> Option<codealong_peer::pr::Submitted> {
    let (r, s) = t.rounds.iter().rev().find_map(|r| Some((r, r.submitted.as_ref().filter(|s| s.failed.is_none())?)))?;
    let by_hand = s.by_hand.unwrap_or_else(|| r.ended_at.is_none_or(|posted| s.at - posted > SUBMITS_WITHIN_MS));
    (!by_hand).then(|| codealong_peer::pr::Submitted { head: r.head.clone(), verdict: s.verdict.into(), at: s.at })
}

/// Whether review `s`, submitted for you as a comment or a request for changes, brings a PR that
/// asks nobody back to wait on you: it's still the review GitHub has of yours, and commits came
/// after its commit.
fn brought_back(pr: &PrItem, s: &codealong_peer::pr::Submitted) -> bool {
    if pr.review_requested || pr.mine || !pr.state.is_open() || pr.state == PrState::Draft {
        return false;
    }
    let Some(head) = pr.head_oid.as_deref() else { return false };
    let state = match Verdict::from(s.verdict) {
        Verdict::Comment => LastReviewState::Commented,
        Verdict::RequestChanges => LastReviewState::Changes,
        Verdict::Approve => return false,
    };
    let still = pr.last_review.as_ref().is_some_and(|l| l.state == state && l.at.is_some_and(|at| at <= s.at + SUBMITTED_SLACK_MS));
    still && s.head != head
}

/// Each PR's automatic review, for its card, from reviews.json (`Store`): its latest round, else
/// the round to come for a PR that reviews are on for (`wanted`); whether the PR has moved on
/// since that round, with another to come; and whether it's held out of what waits on you until
/// the agent's review is done. It's held while its commit has had no round yet, for `HOLD_MS` at
/// most from when your review was asked for or the PR last changed, and while its commit's round
/// is under way, for as long from when that began; a round that's done, or didn't get done, hands
/// it to you, so what waits on you is only what you can act on: a PR the agent approved before
/// its author pushed again is held for the new commits' review like any other, its approval
/// (`approved`) kept for its card to say. A PR of yours is never held: it says where its review
/// went back to, or why it hasn't, and whether its primary session can be sent it now.
pub fn apply(prs: &mut [PrItem], store: &Store, global: &ReviewsCfg, sessions: &crate::config::SessionsCfg, settings: &crate::teamfile::RepoSettings, lanes: &[Lane], machines: &Machines, now: i64) {
    for pr in prs {
        let cfg = settings.reviews(global, pr);
        let cfg = cfg.as_ref();
        let t = store.prs.get(&pr_key(&pr.key));
        let blocked = review_blocked(lanes, sessions, pr, &seat_for(cfg, t, lanes, pr));
        let wants_review = wanted(cfg, lanes, pr);
        let wanted = wants_review && !blocked;
        let head = pr.head_oid.clone().unwrap_or_default();
        let since = pr.requested_at.unwrap_or(0).max(pr.updated_at);
        let own = pr.mine;
        // A PR of yours is this machine's when its primary session is here (own.rs): another may
        // review it for this one, as this one may for another. Ownership stays on the card after
        // merge so another machine's finished review still hands back (`keeps_owner`).
        let owned = own && wanted;
        let keeps_owner = own::keeps_owner(owned, cfg, blocked, lanes, pr);
        let would = if own { (owned && has_checkout(lanes, pr)) || (!blocked && own::would_for(cfg, lanes, pr)) } else { wanted && has_checkout(lanes, pr) };
        // A review written here goes on the card only for a machine that owns the PR.
        let handed = (own && !keeps_owner && own::owner(pr, machines).is_some()).then(|| own::handed(t)).flatten();
        pr.shared_review = SharedReview { owner: keeps_owner, handed, ..shared_review(t, &head, would) };
        // This machine reviews it: one `cfg` has it review, or one of yours it reviews for another.
        let here = wanted || (!blocked && own::reviews_here(pr, lanes, machines, now));
        // Another machine of yours reviews it: its round shows here, and none starts here (`due`).
        if let Some((m, r)) = wants(cfg, pr).then(|| reviewer_of(pr, &pr.shared_review, machines, now)).flatten() {
            // What this machine's own rounds replaced before is still this machine's to finish.
            pr.auto_review = Some(AutoReview { replaced: t.map(Tracked::replaced).unwrap_or_default(), ..elsewhere(&head, m, r, since, now) });
            continue;
        }
        // One of yours: until its review is kept here (`own::import`).
        if let Some((m, r)) = own.then(|| own::elsewhere(t, pr, &head, keeps_owner, machines, now)).flatten() {
            pr.auto_review = Some(AutoReview { replaced: t.map(Tracked::replaced).unwrap_or_default(), own: true, holds: false, ..elsewhere(&head, m, r, since, now) });
            continue;
        }
        let approves = t.filter(|_| wants(cfg, pr)).and_then(approved);
        let paused = blocked && (wants_review || (own && cfg.own.send));
        let holds = wanted
            && !own
            && match t.and_then(|t| t.rounds.iter().rev().find(|r| r.head == head)) {
                // Until its review is submitted as yours, when it's to be.
                Some(r) => (r.stage == ReviewStage::Reviewing && now - r.at < HOLD_MS) || (submit_due(cfg, pr, r, &head).is_some() && now - r.at < HOLD_MS),
                None => now - since < HOLD_MS,
            };
        pr.auto_review = match t.and_then(|t| t.rounds.last().map(|r| (t, r))) {
            Some((t, r)) => Some(AutoReview {
                stage: r.stage,
                head: r.head.clone(),
                parts: parts_of(r),
                at: r.ended_at.unwrap_or(r.at),
                comment: r.comment.clone().or_else(|| t.rounds.iter().rev().find_map(|r| r.comment.clone())),
                note: {
                    let note = if own && !owned && origin(lanes, pr).is_none() { own::note(r, pr, machines) } else if own { back_note(r, cfg, &head, paused) } else { r.submitted.as_ref().and_then(not_submitted).or_else(|| r.note.clone()) };
                    if paused { Some(note.map_or_else(|| FLAGGED_REVIEW.into(), |n| format!("{n} {FLAGGED_REVIEW}"))) } else { note }
                },
                suggests: round_verdict(r),
                approves: approves.map(str::to_string),
                submitted: r.submitted.as_ref().filter(|s| s.failed.is_none()).map(|s| s.verdict),
                submitted_at: r.submitted.as_ref().filter(|s| s.failed.is_none()).map(|s| s.at),
                rounds: t.rounds.len(),
                behind: here && head != r.head,
                holds,
                own,
                sent: r.sent.as_ref().filter(|s| s.failed.is_none()).map(|s| s.session.clone()),
                sent_at: r.sent.as_ref().filter(|s| s.failed.is_none()).map(|s| s.at),
                sendable: (own && r.stage == ReviewStage::Kept).then(|| origin(lanes, pr)).flatten().filter(|(_, s)| can_take(s)).map(|(_, s)| s.key.clone()),
                machine: None,
                replaced: t.replaced(),
            }),
            None if wants_review || here => Some(AutoReview { stage: if blocked { ReviewStage::Skipped } else { ReviewStage::Queued }, head, parts: Vec::new(), at: since, comment: None, note: blocked.then(|| FLAGGED_REVIEW.into()), rounds: 0, behind: false, holds, own, sent: None, sent_at: None, sendable: None, suggests: None, approves: None, submitted: None, submitted_at: None, machine: None, replaced: Vec::new() }),
            None => None,
        };
    }
}

/// Another machine's round of a PR that waits on your review, as this machine's card shows it
/// (`reviewer_of`): the one under way or done there, else the one to come there. It holds the PR
/// out of what waits on you as a round here would, until its review of the PR's commit `head` is
/// done.
fn elsewhere(head: &str, m: &Machine, r: Option<&codealong_peer::pr::AutoReview>, since: i64, now: i64) -> AutoReview {
    use codealong_peer::pr::ReviewStage as S;
    let stage = r.map_or(ReviewStage::Queued, |r| match r.stage {
        S::Queued | S::Other => ReviewStage::Queued,
        S::Reviewing => ReviewStage::Reviewing,
        S::Posted => ReviewStage::Posted,
        S::Drafted => ReviewStage::Drafted,
        S::Kept => ReviewStage::Kept,
        S::Skipped => ReviewStage::Skipped,
        S::Failed => ReviewStage::Failed,
    });
    let of = r.map_or(head, |r| r.head.as_str());
    let at = r.map_or(since, |r| if r.at > 0 { r.at } else { since });
    let holds = match stage {
        _ if of != head => now - since < HOLD_MS,
        ReviewStage::Queued => now - since < HOLD_MS,
        ReviewStage::Reviewing => now - at < HOLD_MS,
        _ => false,
    };
    AutoReview {
        stage,
        head: of.to_string(),
        parts: Vec::new(),
        at,
        comment: None,
        note: None,
        rounds: 1,
        behind: of != head,
        holds,
        own: false,
        sent: None,
        sent_at: None,
        sendable: None,
        suggests: r.and_then(|r| r.suggests).map(Into::into),
        approves: None,
        submitted: r.and_then(|r| r.submitted).map(Into::into),
        submitted_at: None,
        machine: Some(m.name.clone()),
        replaced: Vec::new(),
    }
}

/// The commit the agent's latest written review of a PR approved, when that review approves it:
/// the PR's commit, when it waits on your sign-off; an earlier one, while the commits since are
/// reviewed. A round that wrote nothing (under way, passed on, never done) doesn't count, so a
/// review of new commits still to come or cut short leaves the earlier approval standing.
fn approved(t: &Tracked) -> Option<&str> {
    let r = t.rounds.iter().rev().find(|r| r.parts.iter().any(|p| p.state == PartState::Done && p.review.is_some()))?;
    (round_verdict(r) == Some(Verdict::Approve)).then_some(r.head.as_str())
}

/// A round's reviewers, each with its session, for a PR's card and for `codealong pr review`.
fn parts_of(r: &Round) -> Vec<ReviewPart> {
    r.parts.iter().map(|p| ReviewPart { who: p.who.clone(), session: p.session.clone(), state: p.state, note: p.note.clone() }).collect()
}

/// Why a round's review wasn't submitted as yours, when it was to be and wasn't.
fn not_submitted(s: &Submission) -> Option<String> {
    let why = s.failed.as_ref()?;
    Some(match s.verdict {
        Verdict::Approve => format!("It wasn't approved for you: {why}"),
        Verdict::RequestChanges => format!("Changes weren't requested for you: {why}"),
        Verdict::Comment => format!("It wasn't submitted as a comment for you: {why}"),
    })
}

/// Why a review of a PR of yours hasn't gone back to its session, while it hasn't: what the
/// round says (it found nothing to raise, the PR ended), else that sending is off, it was given
/// up on, the PR moved on, or it waits for its session.
fn back_note(r: &Round, cfg: &ReviewsCfg, head: &str, paused: bool) -> Option<String> {
    if r.note.is_some() || r.stage != ReviewStage::Kept {
        return r.note.clone();
    }
    match &r.sent {
        Some(Sent { failed: Some(why), .. }) => Some(format!("It couldn't be handed to the PR's primary session: {why}")),
        Some(_) => None,
        None if !cfg.own.send || !(cfg.own.auto || r.by_hand) => Some("Handing reviews back is off: send it from here.".into()),
        None if paused => None,
        None if r.head != head => Some("New commits came in since, so it isn't sent: the next review is.".into()),
        None => Some("It goes to the PR's primary session once that runs here and doesn't wait on you.".into()),
    }
}

/// A round's review as its agent wrote it, for the PR's panel to show whole: its text, and its
/// comments on particular lines (`parse_reply`), with where it went and the session that wrote it.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WrittenReview {
    /// The commit it reviewed.
    pub head: String,
    pub stage: ReviewStage,
    /// When it was done, or asked for while it isn't.
    pub at: i64,
    pub session: Option<String>,
    /// Who wrote it: its harness, and its model where that's known.
    pub agent: Option<String>,
    /// Where it went on GitHub: the PR's files, beside a draft of yours, or the comment.
    pub link: Option<String>,
    pub summary: String,
    pub comments: Vec<LineComment>,
    /// What its agent would do with the PR (`verdict_of`).
    pub verdict: Option<Verdict>,
}

/// The reviews a PR's rounds wrote, the latest first; a round whose agent wrote none (it's under
/// way, passed or didn't get done) has none here.
pub fn written(store: &Store, key: &str) -> Vec<WrittenReview> {
    let Some(t) = store.prs.get(&pr_key(key)) else { return Vec::new() };
    t.rounds
        .iter()
        .rev()
        .filter_map(|r| {
            let p = r.parts.iter().find(|p| p.review.is_some())?;
            let (summary, comments) = parse_reply(p.review.as_deref().unwrap_or_default());
            let verdict = verdict_of(p.review.as_deref().unwrap_or_default());
            Some(WrittenReview { head: r.head.clone(), stage: r.stage, at: r.ended_at.unwrap_or(r.at), session: p.session.clone(), agent: p.agent.clone(), link: r.comment.clone(), summary, comments, verdict })
        })
        .collect()
}

// ---- What the session is told, and what's posted ----

/// A commit as people read it.
fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// The mark a posted review carries, unseen on GitHub: which PR and commit it's of.
pub fn marker(pr_key_: &str, head: &str) -> String {
    format!("{}{} {head} -->", crate::github::REVIEW_MARK, pr_key(pr_key_))
}

/// What's handed to a review to read, as text refers to kept files (attachments.rs).
pub struct Reading {
    /// The PR as Markdown (`github::reading_md`).
    pub md: String,
    /// Its whole diff.
    pub diff: String,
    /// What changed since the commit its last review was of, where that follows on.
    pub changes: Option<String>,
}

/// How the review's last message is laid out, written to `to`: a summary, then the comments on
/// particular lines in a block Codealong reads (`parse_reply`).
fn layout(to: &str) -> String {
    format!("So make that message the review and nothing else, in GitHub Markdown, written to {to}: first a line on what you make of it, then the findings that aren't about particular lines, most serious first. Then put each finding about a particular line in a fenced block tagged `review-comments` holding a JSON array of objects with `path` (the file as the diff names it), `line` (the line's number in the file's new version: the diff's left column) and `body` (the comment, saying what to do about it). Only a line the diff numbers can take a comment. {VERDICT}")
}

/// The line a review ends on, saying what its agent would do with the PR (`verdict_of`).
const VERDICT: &str = "Last, on a line of its own, say what you'd do with it: `Verdict: approve` when nothing you found needs fixing before it merges (minor points at most), `Verdict: request changes` when something must be fixed first, or `Verdict: comment` when you can't tell.";

/// Where a review goes once it's done: where config.toml posts it, or back to the agent that wrote
/// a PR of yours (`[reviews.own]`), named by its session's harness and model.
#[derive(Debug, Clone, PartialEq)]
pub enum Goes {
    Post(ReviewPost),
    Back(String),
}

/// Where `pr`'s review goes. A manual review of someone else's merged/closed PR is kept locally
/// rather than posted on GitHub, so the reviewer is told so.
fn goes(cfg: &ReviewsCfg, lanes: &[Lane], pr: &PrItem) -> Goes {
    if pr.mine {
        Goes::Back(origin(lanes, pr).map(|(_, s)| agent_of(s)).unwrap_or_else(|| "the agent that wrote it".into()))
    } else if !pr.state.is_open() {
        Goes::Post(ReviewPost::None)
    } else {
        Goes::Post(cfg.post)
    }
}

/// Who a session's agent is, as a review names its author: its harness, and its model where
/// that's known.
fn agent_of(s: &Session) -> String {
    let harness = crate::harness::adapter(s.harness).harness().word();
    s.model.as_deref().map(|m| format!("{harness}, {m}")).unwrap_or_else(|| harness.to_string())
}

/// Where the review's last message goes, and how to lay it out for that.
fn last_message(login: &str, goes: &Goes) -> String {
    match goes {
        Goes::Post(ReviewPost::Draft) => format!("Codealong puts your last message on the PR as a review on {login}'s GitHub account, left as a draft that only {login} sees until they finish it there, with each line comment on its line and a line naming you and the commit you reviewed. {}", layout("the PR's author")),
        Goes::Post(ReviewPost::Comment) => format!("Codealong posts your last message on the PR as a comment from {login}'s GitHub account, with each line comment written in under a link to its line, and a line naming you and the commit you reviewed. {}", layout("the PR's author")),
        Goes::Post(ReviewPost::None) => format!("Your last message is the review, for {login} to read here; nothing is posted. Make it the review and nothing else, in Markdown: a line on what you make of it, then each finding, most serious first, with its file and line and what to do about it. {VERDICT}"),
        Goes::Back(who) => format!("Codealong hands your last message to the agent that wrote the PR ({who}) to act on, unless you'd approve it, and shows it to {login}; nothing goes on GitHub. {}", layout("that agent")),
    }
}

const SKIP: &str = "If you can't review it, make your last message `SKIP: ` and why, and nothing is posted.";
const HANDS_OFF: &str = "Don't change any files, commit, push, or post on GitHub.";
/// What the numbered diffs (`numbered`) are, said where they're handed over.
const NUMBERED: &str = "Each line of a diff has its number in the file's new version in a column on its left; a removed line has none.";

/// The commit a round of `head` reads what changed since (`first_prompt`, `again_prompt`): the
/// one its PR's last review that got done was of, when that's another (`Tracked::done_head`). A
/// round that ended without a review, one that made way for new commits say, left none among the
/// PR's comments to start from.
fn since_done(t: Option<&Tracked>, head: &str) -> Option<String> {
    t.and_then(Tracked::done_head).filter(|h| *h != head).map(String::from)
}

/// The first prompt of a review's own session. `holds`: its folder has the PR's branch checked
/// out. `since`: the commit an earlier review of it was of, by a session that's gone, with
/// `files.changes` saying what changed since where that follows on.
#[allow(clippy::too_many_arguments)]
pub fn first_prompt(pr: &PrItem, head: &str, since: Option<&str>, holds: bool, login: &str, goes: &Goes, instructions: &str, files: &Reading) -> String {
    let base = pr.base.as_deref().unwrap_or("its base branch");
    let by = pr.author.as_deref().map(|a| format!(", by {a}")).unwrap_or_default();
    let why = match goes {
        Goes::Back(who) => format!("Codealong started you to review it for {login}, who opened it with another agent ({who}): your review goes back to that agent, to act on."),
        Goes::Post(_) if pr.review_requested => format!("Codealong started you to review it for {login}, whose review it waits on."),
        Goes::Post(_) => format!("Codealong started you to review it for {login}, who asked for a review of it."),
    };
    let mut out = format!("{} “{}” ({}){by}: it merges {} into {base}, and is at commit {}. {why}\n\n", opening(pr), pr.title.trim(), pr.url, pr.head, short(head));
    out += &format!("Its description, reviews, comments and changed files are in {}, and its whole diff is in {}. {NUMBERED} ", files.md, files.diff);
    out += if holds {
        "This folder has its branch checked out, so the code here is the PR's.\n\n".to_string()
    } else {
        format!("This folder is a checkout of {} without its branch: read the code around the changes here, and the changes themselves in the diff.\n\n", pr.repo_slug)
    }
    .as_str();
    if let Some(s) = since {
        out += &format!("An earlier review of commit {} is among the comments in the Markdown. ", short(s));
        match &files.changes {
            Some(c) => out += &format!("What changed since then is in {c}. "),
            None => out += "Its branch was rewritten since then, so review the whole diff. ",
        }
        out += "Start with which of its findings are fixed and which aren't.\n\n";
    }
    out += &format!("{}\n\n{HANDS_OFF} {} {SKIP}", instructions.trim(), last_message(login, goes));
    out
}

/// What a review's session is sent when the PR has new commits since the one it last reviewed.
pub fn again_prompt(pr: &PrItem, head: &str, since: Option<&str>, login: &str, goes: &Goes, instructions: &str, files: &Reading) -> String {
    let mut out = match since {
        Some(s) => format!("#{} “{}” has new commits since you reviewed {}: it's at {} now. ", pr.number, pr.title.trim(), short(s), short(head)),
        None => format!("Review #{} “{}” again; it's at {} now. ", pr.number, pr.title.trim(), short(head)),
    };
    out += &format!("{} has it as it is now, with what's been said on it since, and {} its whole diff. {NUMBERED} ", files.md, files.diff);
    match (since, &files.changes) {
        (Some(s), Some(c)) => out += &format!("What changed since {} is in {c}.\n\n", short(s)),
        (Some(_), None) => out += "Its branch was rewritten since then (rebased or force-pushed), so review the whole diff again.\n\n",
        (None, _) => out += "\n\n",
    }
    out += &format!(
        "Review it again, starting with which of your earlier findings are fixed and which aren't, then anything new, as you were asked to:\n\n{}\n\n{HANDS_OFF} {} {SKIP}",
        instructions.trim(),
        last_message(login, goes)
    );
    out
}

/// The review a session's turn ended on: its last run of replies, once that run came after `at`.
/// None while the turn hasn't written one, or ended on something else (a call, a prompt). A reply
/// its record keeps no time of its own for (none, or the prompt's it answers: Cursor's command
/// line dates what came after a prompt by it, cursor.rs `timed`) is as new as that prompt, the
/// session's last (`prompted`); and as that record keeps a prompt's time only to the minute, a
/// prompt from the minute of `at` on will do.
pub fn reply_after(items: &[Item], at: i64, prompted: i64) -> Option<String> {
    let end = items.iter().rposition(|i| i.kind != "note")?;
    let start = items[..=end].iter().rposition(|i| i.kind != "agent").map_or(0, |i| i + 1);
    let run = &items[start..=end];
    let since = |i: &Item| if i.at > 0 && i.at != prompted { i.at >= at } else { prompted >= at - at.rem_euclid(60_000) };
    if run.is_empty() || run.iter().any(|i| i.kind != "agent" || !since(i)) {
        return None;
    }
    let text = run.iter().map(|i| i.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    (!text.is_empty()).then_some(text)
}

/// What a line of a diff is (`walk`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum DiffLine<'a> {
    /// A file's header, or a hunk's.
    Header,
    /// Removed: it's in the old version only.
    Old,
    /// In the new version, added or around a change: the file and its number there.
    New(&'a str, u64),
}

/// Each line of a diff and what it is. A file is named by its `+++ b/` line, else by the part of
/// its `diff --git` line after ` b/` (GitHub's compare files have only that); a hunk's lines are
/// numbered from its `@@ -a,b +c,d @@` header's `c`.
fn walk(diff: &str) -> Vec<(&str, DiffLine<'_>)> {
    let mut out = Vec::new();
    let mut path = "";
    let mut next: Option<u64> = None;
    for line in diff.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            path = rest.rsplit_once(" b/").map_or(rest, |(_, b)| b);
            next = None;
            out.push((line, DiffLine::Header));
            continue;
        }
        if line.starts_with("@@") {
            next = line.split_whitespace().find_map(|w| w.strip_prefix('+')).and_then(|w| w.split(',').next()).and_then(|n| n.parse().ok());
            out.push((line, DiffLine::Header));
            continue;
        }
        let Some(n) = next else {
            if let Some(p) = line.strip_prefix("+++ ").filter(|p| *p != "/dev/null") {
                path = p.strip_prefix("b/").unwrap_or(p);
            }
            out.push((line, DiffLine::Header));
            continue;
        };
        match line.as_bytes().first() {
            // An empty line in a hunk is a context line whose space was lost.
            Some(b'+') | Some(b' ') | None => {
                out.push((line, DiffLine::New(path, n)));
                next = Some(n + 1);
            }
            _ => out.push((line, DiffLine::Old)),
        }
    }
    out
}

/// A diff for an agent to read, each line with its number in the file's new version in a column
/// on its left, so a comment can name its line without counting from a hunk's header.
pub fn numbered(diff: &str) -> String {
    walk(diff)
        .into_iter()
        .map(|(line, kind)| match kind {
            DiffLine::Header => format!("{line}\n"),
            DiffLine::Old => format!("      {line}\n"),
            DiffLine::New(_, n) => format!("{n:>5} {line}\n"),
        })
        .collect()
}

/// The lines a review can comment on, by file: the ones the PR's diff shows in the new version.
/// GitHub refuses a comment on any other.
pub fn commentable(diff: &str) -> HashMap<String, HashSet<u64>> {
    let mut lines: HashMap<String, HashSet<u64>> = HashMap::new();
    for (_, kind) in walk(diff) {
        if let DiffLine::New(path, n) = kind {
            lines.entry(path.to_string()).or_default().insert(n);
        }
    }
    lines
}

/// The review's text and its comments on particular lines, from its last message: the
/// `review-comments` block taken out of it (`LAYOUT`). A block that doesn't read leaves the
/// message whole, so nothing it says is lost.
pub fn parse_reply(reply: &str) -> (String, Vec<LineComment>) {
    const FENCE: &str = "```review-comments";
    let whole = || (without_verdict(reply), Vec::new());
    let Some(start) = reply.find(FENCE) else { return whole() };
    let after = &reply[start + FENCE.len()..];
    let Some(end) = after.find("\n```") else { return whole() };
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(after[..end].trim()) else { return whole() };
    let mut comments = Vec::new();
    for item in &items {
        let text = |k: &str| item.get(k).and_then(serde_json::Value::as_str).map(str::trim).filter(|t| !t.is_empty());
        let line = item.get("line").and_then(|l| l.as_u64().or_else(|| l.as_str()?.trim().parse().ok()));
        let (Some(path), Some(line), Some(body)) = (text("path"), line, text("body")) else { return whole() };
        comments.push(LineComment { path: path.trim_start_matches("b/").to_string(), line, body: body.to_string() });
    }
    let rest = after[end + 4..].trim_start_matches(|c| c != '\n').trim();
    let summary = [reply[..start].trim(), rest].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    (without_verdict(&summary), comments)
}

/// Why the agent passed on a review, when its reply says `SKIP:`.
pub fn skipped(reply: &str) -> Option<String> {
    let t = reply.trim();
    let rest = t.get(..5).filter(|p| p.eq_ignore_ascii_case("skip:")).map(|_| t[5..].trim())?;
    Some(if rest.is_empty() { "Its agent couldn't review it.".to_string() } else { rest.to_string() })
}

/// A link to a line of a file at a commit, which GitHub shows as the code itself when it's on a
/// line of its own in a comment on the same repo.
fn line_link(pr: &PrItem, head: &str, c: &LineComment) -> String {
    let path: Vec<String> = c.path.split('/').map(|p| urlencoding::encode(p).into_owned()).collect();
    format!("https://github.com/{}/blob/{head}/{}#L{}", pr.repo_slug, path.join("/"), c.line)
}

/// Comments on particular lines written into a review's text, each under a link to its line.
fn written_in(pr: &PrItem, head: &str, comments: &[LineComment]) -> String {
    comments.iter().map(|c| format!("**`{}` line {}**\n{}\n\n{}", c.path, c.line, line_link(pr, head, c), c.body.trim())).collect::<Vec<_>>().join("\n\n")
}

/// A review's text as it's posted: `text`, cut to what GitHub takes, then a line saying which
/// commit was reviewed with which agent and how it went on GitHub, and the unseen mark (`marker`).
/// The line says what was used, as a tool is named, not that no one but an agent had a hand in
/// it (asked 2026-10-26). nudges.rs `signed_by` and prStatus.ts `SIGNED` read it back.
fn signed(text: &str, pr: &PrItem, head: &str, agent: &str, how: &str) -> String {
    signed_with(text, head, agent, how, &marker(&pr.key, head))
}

/// `signed`, with `mark` as its unseen mark.
fn signed_with(text: &str, head: &str, agent: &str, how: &str, mark: &str) -> String {
    let mut text = text.trim().to_string();
    if text.chars().count() > COMMENT_MAX {
        let cut = crate::util::truncate(&text, COMMENT_MAX);
        text = format!("{}\n\n…(cut short: the whole review is longer than GitHub takes)", cut.trim_end());
    }
    format!("{text}\n\n<sub>Reviewed {} with {agent} · {how} via Codealong</sub>\n{mark}", short(head))
}

/// The comment posted for a review: its text, then its comments on particular lines, each under a
/// link to its line.
pub fn comment_body(summary: &str, comments: &[LineComment], pr: &PrItem, head: &str, agent: &str) -> String {
    review_text(summary, comments, pr, head, agent, "posted")
}

/// A review's text with its comments on particular lines written in, signed as `how` it went.
fn review_text(summary: &str, comments: &[LineComment], pr: &PrItem, head: &str, agent: &str, how: &str) -> String {
    let lines = written_in(pr, head, comments);
    let text = [summary.trim(), lines.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    signed(&text, pr, head, agent, how)
}

/// What a draft review does on GitHub: begins one, or adds to the draft you have (`add_to`), with
/// `body` as its text and `threads` on their lines.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftPlan {
    pub add_to: Option<String>,
    pub body: String,
    pub threads: Vec<LineComment>,
}

/// How a review goes into a draft on your account. A comment goes on its line when the PR's diff
/// shows that line (`lines`, `commentable`) and the draft is at the reviewed commit; GitHub takes
/// no other, so the rest are written into its text under links to their lines. A draft you have
/// already keeps what you wrote, the review's text going after it, and one begun on another
/// commit takes every comment in its text, since its lines are numbered by that commit.
pub fn draft_plan(summary: &str, comments: Vec<LineComment>, lines: &HashMap<String, HashSet<u64>>, pending: Option<&PendingReview>, pr: &PrItem, head: &str, agent: &str, round: i64) -> DraftPlan {
    let same = pending.is_none_or(|p| p.commit.as_deref() == Some(head));
    let (threads, rest): (Vec<LineComment>, Vec<LineComment>) = comments.into_iter().partition(|c| same && lines.get(&c.path).is_some_and(|l| l.contains(&c.line)));
    let others = written_in(pr, head, &rest);
    let others = if others.is_empty() { others } else { format!("**On other lines**\n\n{others}") };
    let text = [summary.trim(), others.as_str()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    let ours = signed_with(&text, head, agent, "drafted", &draft_mark(&pr.key, head, round));
    let body = match pending.map(|p| p.body.trim()).filter(|b| !b.is_empty()) {
        Some(mine) => format!("{mine}\n\n---\n\n{ours}"),
        None => ours,
    };
    DraftPlan { add_to: pending.map(|p| p.id.clone()), body, threads }
}

/// The mark a review drafted for round `round` carries: the PR's and commit's (`marker`), which
/// tells another Mac it's reviewed, then the round's, which tells a draft that has this round's
/// review from one that has another of the same commit.
pub fn draft_mark(pr_key_: &str, head: &str, round: i64) -> String {
    format!("{} <!-- round {round} -->", marker(pr_key_, head))
}

/// Where a PR's draft review is seen: its files, beside the lines it comments on.
fn draft_link(pr: &PrItem) -> String {
    format!("{}/files", pr.url)
}

/// Puts a review into a draft on your account (`draft_plan`), reading the PR's diff and your draft
/// as they are now. A draft that has this round's review already (its mark, `draft_mark`) is left
/// as it is: a post tried again after adding part of it doesn't add it twice. Another round's
/// review of the same commit, asked for by hand, goes in after it.
/// A review of a commit your draft review has already.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drafted {
    /// This round's, put there before a restart.
    This,
    /// Another machine's, written while this one wrote its own (`reviewer_of`): this one's isn't
    /// added, and only that one is submitted for you.
    Another,
}

/// Which review of commit `head` your draft review, with text `body`, has already, for round
/// `round`. A round asked for by hand goes beside another's.
fn in_draft(body: &str, pr_key_: &str, head: &str, round: i64, by_hand: bool) -> Option<Drafted> {
    if body.contains(&draft_mark(pr_key_, head, round)) {
        Some(Drafted::This)
    } else {
        (!by_hand && body.contains(&marker(pr_key_, head))).then_some(Drafted::Another)
    }
}

fn draft(pr: &PrItem, head: &str, summary: &str, comments: Vec<LineComment>, agent: &str, round: i64, by_hand: bool) -> Went {
    // A review of a commit the PR has moved on from numbers its lines by that commit, which the
    // PR's diff no longer shows: its comments go into its text, under links to their lines there.
    // A draft begun for it is begun at the commit the PR is at, which a rewritten branch still
    // has, and where the next round's comments can go on their lines (`draft_plan`).
    let moved = moved_to(pr, head);
    let lines = match moved {
        Some(_) => HashMap::new(),
        None => match crate::github::pr_diff(&pr.repo_slug, pr.number) {
            Ok(d) => commentable(&d),
            Err(e) => return Went::PostFailed(format!("its diff couldn't be read: {e:#}")),
        },
    };
    let (id, pending) = match crate::github::pending_review(&pr.repo_slug, pr.number) {
        Ok(p) => p,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    match pending.as_ref().and_then(|p| in_draft(&p.body, &pr.key, head, round, by_hand)) {
        Some(Drafted::This) => return Went::Drafted(draft_link(pr)),
        Some(Drafted::Another) => return Went::Failed(ELSEWHERE.into()),
        None => {}
    }
    let plan = draft_plan(summary, comments, &lines, pending.as_ref(), pr, head, agent, round);
    let done = match &plan.add_to {
        None => crate::github::draft_review(&id, moved.unwrap_or(head), &plan.body, &plan.threads),
        Some(review) => crate::github::add_to_draft(review, &plan.body, &plan.threads),
    };
    match done {
        Ok(()) => Went::Drafted(draft_link(pr)),
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

// ---- Doing the jobs ----

/// Where a review's session may be, as `[reviews] start` says, first choice first, for a harness
/// that has a background service of its own (`service`) or not. A new one starts in the first its
/// account offers (`review_place`), and one that isn't running goes on in the first its account
/// can go on in (`hand`). Only `background` and `terminal` ever open a terminal: `background` for
/// a harness with neither a service nor Codealong's adapter, as the account's Background does (in
/// tmux with no tab, where it can: `launch::out_of_sight_in_tmux`).
pub fn review_places(start: ReviewStart, service: bool) -> &'static [Place] {
    match start {
        ReviewStart::NoTerminal | ReviewStart::Background if service => &[Place::Background, Place::Codealong],
        ReviewStart::NoTerminal | ReviewStart::Codealong => &[Place::Codealong],
        ReviewStart::Background => &[Place::Codealong, Place::Background],
        ReviewStart::Terminal => &[Place::Terminal],
    }
}

/// The first of `review_places` that's among `can`.
fn first_of(start: ReviewStart, service: bool, can: &[Place]) -> Option<Place> {
    review_places(start, service).iter().copied().find(|p| can.contains(p))
}

fn has_service(a: &AccountCfg) -> bool {
    crate::harness::of(a).is_some_and(|h| h.runs_in_background())
}

/// Where a new review on `a` starts, as `[reviews] start` says; none when `a` can't start one
/// there.
pub fn review_place(a: &AccountCfg, start: ReviewStart) -> Option<Place> {
    first_of(start, has_service(a), &crate::start::places_of(a, &crate::util::home()).unwrap_or_default())
}

/// Where `[reviews] start` has reviews start, as "can't start a review …" says it.
fn start_words(start: ReviewStart) -> &'static str {
    match start {
        ReviewStart::NoTerminal => "without a terminal",
        ReviewStart::Codealong => "in Codealong",
        ReviewStart::Background => "in the background",
        ReviewStart::Terminal => "in a terminal",
    }
}

/// The account, model and effort a new review runs on, and where: `seat`'s account (or the one
/// Auto or the routing group it names picks among the accounts that can start one where
/// `[reviews] start` says, of another harness than `avoid` when one of them can, and another
/// account than `seat`'s `instead_of` when one with room can), model and effort, else the effort
/// the group's member names. Auto starts from the group `project`, the review's worktree's, has
/// for it (`config::auto_group`).
fn reviewer_place(cfg: &Config, board: &Board, seat: &Seat, avoid: Option<Harness>, project: Option<&str>) -> Result<(String, Option<String>, Option<String>, Place), String> {
    let start = cfg.reviews.start;
    let can = |a: &AccountCfg| review_place(a, start).is_some();
    let pick = |group: &str| {
        let among = |keep: &dyn Fn(&AccountCfg) -> bool| crate::start::resolve_group(cfg, Some(board), group, project, &[], seat.model.as_deref(), avoid, true, now_ms(), keep).and_then(std::result::Result::ok);
        // Another that can't take it either is no better: the group's own pick, which goes by
        // room, decides then.
        let elsewhere = seat.instead_of.as_deref().and_then(|off| among(&|a| can(a) && a.name != off));
        elsewhere.filter(|p| !account_at_limit(board, &cfg.accounts, &p.account, p.model.as_deref(), now_ms())).or_else(|| among(&can))
    };
    let asked = seat.account.as_deref().map(str::trim).filter(|a| !a.is_empty());
    let (name, model, effort) = match asked {
        None => {
            let picked = pick(AUTO).ok_or_else(|| format!("no account can start a review {}; Settings › Automation says where reviews start", start_words(start)))?;
            (picked.account, seat.model.clone().or(picked.model), seat.effort.clone().or(picked.effort))
        }
        Some(n) if cfg.routing.groups.iter().any(|g| g.name == n) => {
            let picked = pick(n).ok_or_else(|| format!("no account in {n} can start a review {}; Settings › Automation says where reviews start", start_words(start)))?;
            (picked.account, seat.model.clone().or(picked.model), seat.effort.clone().or(picked.effort))
        }
        Some(n) => (n.to_string(), seat.model.clone(), seat.effort.clone()),
    };
    let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| format!("there's no account named {name}"))?;
    if a.disabled {
        return Err(format!("{name} is turned off in Settings › Accounts"));
    }
    let place = review_place(a, start).ok_or_else(|| format!("{name} can't start a review {}; Settings › Automation says where reviews start", start_words(start)))?;
    Ok((name, model, effort, place))
}

/// Links a review's session to its PR, so the PR's card lists it.
fn link(engine: &Handle, pr: &PrItem, session: &str) {
    match crate::prlinks::change(|s| s.set(&pr.key, session, true, now_ms())) {
        Ok(_) => engine.pr_links_changed(),
        Err(e) => eprintln!("codealong: couldn't link the review of {} to its session: {e:#}", pr.key),
    }
}

/// Keeps a reading's files where a start or a send hands them on, and says how text refers to
/// each.
fn keep_files(pr: &PrItem, head: &str, md: &str, diff: &str, changes: Option<&str>) -> Result<Reading, String> {
    let keep = |bytes: &str, name: String| crate::attachments::keep(bytes.as_bytes(), &name).map(|a| a.reference()).map_err(|e| format!("its diff couldn't be kept for it to read: {e:#}"));
    Ok(Reading {
        md: keep(md, format!("pr-{}.md", pr.number))?,
        diff: keep(&numbered(diff), format!("pr-{}.diff", pr.number))?,
        changes: changes.map(|c| keep(&numbered(c), format!("pr-{}-to-{}.diff", pr.number, short(head)))).transpose()?,
    })
}

/// Sends a session that has a turn to take `text`: as a message where it runs, else by going on
/// with it where `[reviews] start` lets its account (`review_places`), on the reviewer's `model`
/// and `effort` (none for the account's own), which a resume would otherwise set back to the
/// account's. The
/// session the turn is in, which a background job's copy changes, or where to look for it
/// (`Pending`) when that isn't said.
#[allow(clippy::too_many_arguments)]
fn hand(engine: &Handle, board: &Board, cfg: &Config, pr: &PrItem, key: &str, model: Option<&str>, effort: Option<&str>, text: String) -> Result<(Option<String>, Option<Pending>), String> {
    let Some((lane, s)) = board.session(key) else { return Err("its session is gone".into()) };
    if s.live {
        crate::send::tell(engine, key, &text).map_err(|e| format!("its session couldn't be sent it: {e:#}"))?;
        // A review you were talking to is the PR's again: what this round says is Codealong's to
        // post. Not before the round goes, as one that fails leaves it yours.
        engine.talking(key, false);
        return Ok((Some(key.to_string()), None));
    }
    let place = goes_on_in(cfg, s)?;
    let how = ResumeIn { place, model: model.map(str::to_string), effort: effort.map(str::to_string) };
    hand_resume(engine, pr, key, &lane.id, &s.account, || crate::start::resume(board, cfg, key, &how, &crate::send::by_codealong(&text), &crate::send::Sender::Codealong).map_err(|e| format!("its session couldn't go on {}: {e:#}", start_words(cfg.reviews.start))), link)
}

/// Resumes a stopped reviewer session through `resume`, links a copy to `pr` with `link_pr`, and
/// hands over to that copy (`actions::hand_over`) so the old stopped session is archived.
fn hand_resume(engine: &Handle, pr: &PrItem, key: &str, lane_id: &str, account: &str, resume: impl FnOnce() -> Result<crate::start::Resumed, String>, link_pr: impl FnOnce(&Handle, &PrItem, &str)) -> Result<(Option<String>, Option<Pending>), String> {
    let at = now_ms();
    let r = resume()?;
    engine.talking(key, false);
    if let Some(k) = r.key.as_deref().filter(|k| *k != key) {
        link_pr(engine, pr, k);
        crate::actions::hand_over(engine, key, k);
    }
    let pending = r.key.is_none().then(|| Pending { lane: lane_id.to_string(), account: account.to_string(), at });
    Ok((r.key, pending))
}

/// Where session `s`, which isn't running, goes on with a round (`hand`): the first place
/// `[reviews] start` lets its account resume it (`review_places`), or why there's none.
fn goes_on_in(cfg: &Config, s: &Session) -> Result<Place, String> {
    let start = cfg.reviews.start;
    let place = cfg.accounts.iter().find(|a| a.name == s.account).and_then(|a| first_of(start, has_service(a), &crate::start::resume_places(a, &crate::util::home())));
    place.ok_or_else(|| format!("its session isn't running, and can't go on {}", start_words(start)))
}

/// The session a round of `seat`'s goes on in rather than a new one (`ask`): the one kept for it,
/// while the board has it and, where the round could go to another account, its own isn't at its
/// usage limit.
fn kept_session<'a>(board: &Board, cfg: &Config, seat: &'a Seat, now: i64) -> Option<&'a str> {
    let can_switch = seat.account.as_deref().is_none_or(|n| cfg.routing.groups.iter().any(|g| g.name == n));
    seat.session.as_deref().filter(|k| board.session(k).is_some() && !(can_switch && session_at_limit(board, &cfg.accounts, k, seat.model.as_deref(), now)))
}

/// Asks the reviewer for its part in a round: its session for the PR is sent the new commits,
/// else a new session starts on the first prompt.
#[allow(clippy::too_many_arguments)]
fn ask(engine: &Handle, board: &Board, cfg: &Config, pr: &PrItem, head: &str, since: Option<&str>, login: &str, files: &Reading, seat: &Seat) -> Part {
    let at = now_ms();
    // A blocked delivery mustn't fall through to a fresh reviewer if its config and the board
    // straddle a settings change. The send uses this same config.
    if let Some((_, s)) = seat.session.as_deref().and_then(|key| board.session(key)) {
        if let Err(e) = crate::send::ensure_not_flagged(cfg, s, &crate::send::Sender::Codealong) {
            return Part::failed(&seat.who, format!("{e:#}"), at);
        }
    }
    if let Some(key) = kept_session(board, cfg, seat, at) {
        let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
        match hand(engine, board, cfg, pr, key, seat.model.as_deref(), seat.effort.as_deref(), again_prompt(pr, head, since, login, &goes(&reviews, &board.lanes, pr), &instructions_for(&reviews, pr), files)) {
            Ok((session, pending)) => return Part::asked(&seat.who, session, pending, at),
            // A session that can't go on is replaced by a new one, and one still running but not
            // at work is closed rather than left beside it: one waiting at what its harness asks
            // before it starts takes nothing typed.
            Err(e) => {
                eprintln!("codealong: {}'s review of {} starts afresh: {e}", seat.who, pr.key);
                if board.session(key).is_some_and(|(_, s)| s.live && s.status != Status::Working) {
                    if let Err(e) = crate::idle::close_one(board, cfg, key) {
                        eprintln!("codealong: {}'s old review session of {} stays open: {e:#}", seat.who, pr.key);
                    }
                }
            }
        }
    }
    let spec = match new_start(board, cfg, pr, head, since, login, files, seat) {
        Ok(s) => s,
        Err(e) => return Part::failed(&seat.who, e, at),
    };
    let params = codealong_peer::api::params::Start { spec: spec.clone() };
    match crate::actions::local(engine, &crate::actions::From::Here, codealong_peer::api::START, &spec.lane_id, params).and_then(crate::actions::typed::<crate::start::Started>) {
        Ok(started) => {
            if let Some(k) = &started.key {
                link(engine, pr, k);
            }
            let pending = started.key.is_none().then(|| Pending { lane: spec.lane_id.clone(), account: spec.account.clone(), at });
            Part::asked(&seat.who, started.key, pending, at)
        }
        Err(e) => Part::failed(&seat.who, e, at),
    }
}

/// Starts a round: reads the PR, then asks the reviewer (`ask`). One asked for `by_hand` starts
/// whatever `[reviews] auto` says, while the PR is open or merged, and reviews a commit reviewed
/// already.
fn review(engine: &Handle, pr: &PrItem, head: &str, since: Option<&str>, seat: &Seat, by_hand: bool) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::NotStarted(format!("{e:#}")),
    };
    let Some(pr) = board.prs.iter().find(|p| p.key == pr.key) else { return Went::Later };
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    let still = if by_hand { own::reviewable_state(pr.state) } else { wanted_here(&reviews, &board, pr, now_ms()) };
    if pr.head_oid.as_deref() != Some(head) || !still {
        return Went::Later;
    }
    let Some(seat) = review_seat(&board, pr, seat.clone(), by_hand) else { return Went::Later };
    let login = board.github_login.clone().unwrap_or_else(|| "you".into());
    let (md, diff, detail) = match crate::github::for_reading(pr) {
        Ok(r) => r,
        Err(e) => {
            let why = crate::util::words(e);
            return if crate::github::unreachable(&why) { Went::Unreachable(why) } else { Went::NotStarted(why) };
        }
    };
    if let Some(link) = posted_already(pr, head, &detail, by_hand) {
        return match reviews.post {
            ReviewPost::Draft => Went::Drafted(draft_link(pr)),
            _ => Went::Posted(link),
        };
    }
    let changes = since.and_then(|s| crate::github::changes_since(&pr.repo_slug, s, head).ok().flatten());
    let files = match keep_files(pr, head, &md, &diff, changes.as_deref()) {
        Ok(f) => f,
        Err(e) => return Went::NotStarted(e),
    };
    let fresh = engine.board();
    let Some(seat) = review_seat(&fresh, pr, seat, by_hand) else { return Went::Later };
    Went::Started(vec![ask(engine, &fresh, &cfg, pr, head, since, &login, &files, &seat)])
}

/// A review of commit `head` already among the PR's comments, by its link: posted from another Mac
/// of yours, or before a restart (`marker`), so a round of it asks no reviewer (`review`). Only for
/// an automatic round of a PR that waits on your review.
fn posted_already(pr: &PrItem, head: &str, detail: &crate::github::PrDetail, by_hand: bool) -> Option<String> {
    let mark = marker(&pr.key, head);
    detail.comments.iter().find(|c| !by_hand && !pr.mine && c.mine && c.body.contains(&mark)).map(|c| c.url.clone().unwrap_or_else(|| pr.url.clone()))
}

/// A new session's start for a review: on the reviewer's account (Auto's for none) and model,
/// where `[reviews] start` says, in the worktree `side::pr_lane` picks, on the first prompt.
#[allow(clippy::too_many_arguments)]
fn new_start(board: &Board, cfg: &Config, pr: &PrItem, head: &str, since: Option<&str>, login: &str, files: &Reading, seat: &Seat) -> Result<StartSpec, String> {
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    let other_harness = if pr.mine { reviews.own.other_harness } else { reviews.other_harness };
    // A PR of yours another machine owns: the harness of the primary session there.
    let avoid = seat.avoid.or_else(|| other_harness.then(|| pr_harness(&board.lanes, pr).or_else(|| own::harness(pr, &board.machines))).flatten());
    let in_lane = crate::side::pr_lane(board, pr);
    let (account, model, effort, place) = reviewer_place(cfg, board, seat, avoid, in_lane.as_ref().map(|(l, _)| l.project.as_str()))?;
    let (lane, holds) = in_lane.ok_or_else(|| format!("there's no checkout of {} on this machine", pr.repo_slug))?;
    let prompt = first_prompt(pr, head, since, holds, login, &goes(&reviews, &board.lanes, pr), &instructions_for(&reviews, pr), files);
    Ok(StartSpec { lane_id: lane.id.clone(), account, place, prompt, model, effort, worktree: false, todos: Vec::new(), from: None, helper: false, report: false })
}

/// Reads the review a turn wrote after `at`: its session's last message once the turn ended.
/// No review there, with nothing running the session, is `NoReview`, which the round judges
/// (`told`).
fn read(engine: &Handle, session: &str, at: i64) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(_) => return Went::NotYet,
    };
    let Some((_, s)) = board.session(session) else { return Went::Failed("Its session is gone.".into()) };
    // A record that doesn't read now is read again in a moment.
    let Ok(page) = crate::transcript::page(&board, &cfg, session, None, 60) else { return Went::NotYet };
    let Some(review) = reply_after(&page.items, at, s.last_prompt_at) else {
        return without_review(s, now_ms());
    };
    if let Some(why) = skipped(&review) {
        return Went::Skipped(why);
    }
    Went::Read { review, agent: agent_of(s) }
}

/// What a turn that ended with no review after it comes to at `now`: one whose session still runs
/// may yet write it, for a while (`WRITES_MS`), after which it stopped without one, as one that
/// nothing runs did at once. Its error, should it show as idle once you've looked at it, is the
/// same.
fn without_review(s: &Session, now: i64) -> Went {
    if s.live && now - s.last_activity < WRITES_MS {
        Went::NotYet
    } else {
        Went::NoReview
    }
}

/// Tells a reviewer whose turn was cut off partway to carry on, as another round's prompt is
/// handed to it (`hand`): where it runs, else where `[reviews] start` lets it go on, on `model`
/// at `effort`.
fn carry_on(engine: &Handle, pr: &PrItem, session: &str, model: Option<&str>, effort: Option<&str>) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::Failed(format!("Its turn was cut off partway, and it couldn't be told to carry on: {e:#}")),
    };
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    // Before it goes: the turn it starts may be cut off again before this is told how it went.
    let at = now_ms();
    match hand(engine, &board, &cfg, pr, session, model, effort, crate::start::CARRY_ON.to_string()) {
        Ok((session, pending)) => Went::CarriedOn { session, pending, at },
        Err(e) => Went::Failed(format!("Its turn was cut off partway, and {e}.")),
    }
}

/// Allows what the reviewer in `session` waits on, where it's what Codealong allows a reviewer
/// itself (`Job::Allow`). A failure leaves it waiting on you, as it was.
fn allow(engine: &Handle, session: &str) -> Went {
    let board = engine.board();
    let Ok(cfg) = crate::config::current() else { return Went::Allowed(None) };
    let Ok((s, account)) = crate::harness::find(&board, &cfg, session) else { return Went::Allowed(None) };
    match crate::harness::adapter(s.harness).allow_for_review(&crate::harness::Ctx { account }, s) {
        Ok(allowed) => Went::Allowed(allowed),
        Err(e) => Went::Failed(format!("{e:#}")),
    }
}

/// The commit a PR is at now, when that's no longer `head`, the one a review of it read: new
/// commits came in while the review was written.
fn moved_to<'a>(pr: &'a PrItem, head: &str) -> Option<&'a str> {
    pr.head_oid.as_deref().filter(|h| *h != head)
}

/// How a review of commit `head` opens when it's posted after its PR moved on to commit `now`
/// (`post`), so nobody takes it for a review of the commits since: its last line names the commit
/// too, in small print. `next`: those commits are reviewed by themselves.
fn overtaken(head: &str, now: &str, next: bool) -> String {
    let next = if next { ", and those commits are reviewed next" } else { "" };
    format!("_This review is of {}. The PR has moved on to {} since{next}._", short(head), short(now))
}

/// Posts a round's review where config.toml says, unless the PR ended before it was done. One
/// whose PR moved on while it was written is posted all the same, saying which commit it's of
/// (`overtaken`): its author hears what was found without waiting for the next round, which then
/// reads only the commits since, and a branch pushed to more often than a review takes still gets
/// reviews. It's never submitted as yours (`submit_due`).
fn post(engine: &Handle, pr: &PrItem, head: &str, review: &str, agent: &str, round: i64, by_hand: bool) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    if let Some(why) = own::closed_note(pr, by_hand) {
        return Went::Kept(Some(why));
    }
    let moved = moved_to(pr, head);
    // Another machine of yours came to have the commit's review since this job was due. What it
    // has of a PR that moved on is the commits since, not this one.
    if !by_hand && moved.is_none() && pr.auto_review.as_ref().is_some_and(|a| a.machine.is_some()) {
        return Went::Failed(ELSEWHERE.into());
    }
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    // A review of a PR of yours stays here, and goes back to its session from there
    // (`Job::Send`), never to GitHub; one the PR moved on from stays here unsent (`to_send`).
    if pr.mine {
        return Went::Kept(own::not_sent_note(review, &reviews.own));
    }
    let (summary, comments) = parse_reply(review);
    let summary = match moved {
        Some(now) => format!("{}\n\n{summary}", overtaken(head, now, wanted(&reviews, &board.lanes, pr))),
        None => summary,
    };
    match reviews.post {
        ReviewPost::None => Went::Kept(None),
        ReviewPost::Draft => draft(pr, head, &summary, comments, agent, round, by_hand),
        // Another machine of yours may have posted its review of the commit while this one wrote
        // its own (`reviewer_of`): only one goes on the PR, and only that one is submitted for you.
        ReviewPost::Comment if !by_hand => match crate::github::detail(&pr.repo_slug, pr.number) {
            Ok(d) if d.comments.iter().any(|c| c.mine && c.body.contains(&marker(&pr.key, head))) => Went::Failed(ELSEWHERE.into()),
            Ok(_) => post_comment(engine, pr, head, &summary, &comments, agent),
            Err(e) => Went::PostFailed(format!("couldn't look for a review of it already there: {e:#}")),
        },
        ReviewPost::Comment => post_comment(engine, pr, head, &summary, &comments, agent),
    }
}

/// Posts a review as a comment on the PR.
fn post_comment(engine: &Handle, pr: &PrItem, head: &str, summary: &str, comments: &[LineComment], agent: &str) -> Went {
    match crate::github::comment(&pr.repo_slug, pr.number, &comment_body(summary, comments, pr, head, agent)) {
        Ok(link) => {
            engine.pr_changed();
            Went::Posted(link)
        }
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

/// What an automatic review of a PR would do now, as `--snapshot --review-plan` prints it, as a
/// round that's due goes about it (`Reviewer::due`, `review`, `ask`): nothing is started, sent
/// or posted. The PR is read from GitHub, and its reading kept, as a review does.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Whether it waits on your review, so a review would start once reviews are on.
    pub wanted: bool,
    /// Reviews are on in config.toml.
    pub on: bool,
    /// Where its reviews stand.
    pub stands: Option<AutoReview>,
    /// The commit its last review that got done was of, whose changes since the round reads
    /// (`since_done`).
    pub since: Option<String>,
    /// A review of the PR's commit already among its comments, by its link (`posted_already`):
    /// the round takes that for its review and asks no reviewer.
    pub posted: Option<String>,
    /// The reviewer's session for the PR, which the round goes on in (`kept_session`): none when
    /// there's none it can, and a new session starts (`start`).
    pub goes_on: Option<PlannedGoOn>,
    /// What the reviewer would start as a new session: where there's no session to go on in, or
    /// it can't go on.
    pub start: PlannedStart,
}

/// The reviewer's session going on with the round in a plan (`hand`). The snapshot runs no agents
/// of its own, so a session Codealong's server runs reads as not running there, and shows where it
/// would go on; the server types the round into it where it still runs.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlannedGoOn {
    pub session: String,
    /// Where it goes on, as it isn't running (`goes_on_in`); none for one that runs, which is
    /// sent the round where it runs.
    pub place: Option<Place>,
    /// Codealong's server runs it (`Session::hosted`): where the server still has it, the round
    /// is sent to it there rather than going on in `place`, which the snapshot can't tell.
    pub hosted: bool,
    /// What it's handed (`again_prompt`).
    pub prompt: String,
    /// Why it can't go on, so that a new session starts instead (`start`).
    pub problem: Option<String>,
}

/// The reviewer's start in a plan.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlannedStart {
    pub who: String,
    pub spec: Option<StartSpec>,
    /// The start the spec comes to (start.rs `plan`).
    pub start: Option<crate::start::Plan>,
    /// Why it couldn't start.
    pub problem: Option<String>,
}

pub fn plan(board: &Board, cfg: &Config, key: &str) -> anyhow::Result<Plan> {
    let pr = board.prs.iter().find(|p| p.key == key).ok_or_else(|| anyhow::anyhow!("Codealong doesn't list {key}."))?;
    let head = pr.head_oid.clone().ok_or_else(|| anyhow::anyhow!("GitHub didn't say which commit {key} is at."))?;
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    let store: Store = crate::store::read(&path(), WHAT)?.unwrap_or_default();
    let t = store.prs.get(&pr_key(key));
    let since = since_done(t, &head);
    let now = now_ms();
    // Paused for a flagged session before the kept reviewer is passed over for an error or its
    // limit, as `due` has it.
    let kept = seat_for(&reviews, t, &board.lanes, pr);
    if review_seat(board, pr, kept.clone(), false).is_none() {
        let on = if pr.mine { reviews.own.auto } else { reviews.auto };
        return Ok(Plan { wanted: false, on, stands: pr.auto_review.clone(), since, posted: None, goes_on: None, start: PlannedStart { who: kept.who, spec: None, start: None, problem: Some(FLAGGED_REVIEW.into()) } });
    }
    let seat = review_seat(board, pr, seat_in(&reviews, t, board, pr, now), false).unwrap_or(kept);
    let (md, diff, detail) = crate::github::for_reading(pr)?;
    let stands = pr.auto_review.clone();
    let (wanted, on) = if pr.mine { (wants_own(&reviews, &board.lanes, pr) || own::reviews_here(pr, &board.lanes, &board.machines, now), reviews.own.auto) } else { (wants(&reviews, pr), reviews.auto) };
    if let Some(link) = posted_already(pr, &head, &detail, false) {
        let start = PlannedStart { who: seat.who, spec: None, start: None, problem: Some("A review of this commit is among the PR's comments already, so the round takes that and asks no reviewer.".into()) };
        return Ok(Plan { wanted, on, stands, since, posted: Some(link), goes_on: None, start });
    }
    let changes = since.as_deref().and_then(|s| crate::github::changes_since(&pr.repo_slug, s, &head).ok().flatten());
    let files = keep_files(pr, &head, &md, &diff, changes.as_deref()).map_err(anyhow::Error::msg)?;
    let login = board.github_login.clone().unwrap_or_else(|| "you".into());
    let goes_on = kept_session(board, cfg, &seat, now).and_then(|k| board.session(k)).map(|(_, s)| {
        let prompt = again_prompt(pr, &head, since.as_deref(), &login, &goes(&reviews, &board.lanes, pr), &instructions_for(&reviews, pr), &files);
        let (place, problem) = if s.live {
            // One waiting at a prompt takes nothing typed (send.rs `ensure_not_waiting`); one
            // Codealong runs takes it after what it waits on, over its adapter (send.rs `deliver`).
            (None, (!s.hosted && crate::send::waits_on_you(s)).then(|| format!("its session couldn't be sent it: {} is waiting on you to answer a prompt", s.title)))
        } else {
            match goes_on_in(cfg, s) {
                Ok(p) => (Some(p), None),
                Err(e) => (None, Some(e)),
            }
        };
        PlannedGoOn { session: s.key.clone(), place, hosted: s.hosted, prompt, problem }
    });
    let start = match new_start(board, cfg, pr, &head, since.as_deref(), &login, &files, &seat) {
        Ok(spec) => {
            let account = cfg.accounts.iter().find(|a| a.name == spec.account);
            let lane = board.lanes.iter().find(|l| l.id == spec.lane_id);
            let start = account.zip(lane).map(|(a, l)| crate::start::plan(a, spec.place, std::path::Path::new(&l.path), &spec.prompt, &crate::start::new_session_id(), spec.model.as_deref(), None, false));
            PlannedStart { who: seat.who.clone(), spec: Some(spec), start, problem: None }
        }
        Err(e) => PlannedStart { who: seat.who.clone(), spec: None, start: None, problem: Some(e) },
    };
    Ok(Plan { wanted, on, stands, since, posted: None, goes_on, start })
}

/// What a review handed back (`back_message`) comes to on its card in the conversation (glance.rs):
/// the PR, and who reviewed it, with how many comments on lines; where its review is and what to
/// do with it are in the whole message.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    let (agent, rest) = text.split_once(" reviewed your pull request #")?;
    let (number, rest) = rest.split_once(' ')?;
    // “title” (address) at the commit, a title holding quotes, parentheses and " at " of its own:
    // the commit is a short hash before a comma, after what reads as the title and its address,
    // or the title alone in one written before the address went in.
    // Each place " at " is followed by a short hash and a comma, with what's before it.
    let at_commit = || {
        rest.match_indices(" at ").filter_map(|(at, m)| {
            let after = &rest[at + m.len()..];
            let sha = after.split(',').next()?;
            (!sha.is_empty() && sha.chars().all(|c| c.is_ascii_hexdigit())).then(|| (rest[..at].strip_prefix('“'), after))
        })
    };
    let (title, url, rest) = at_commit()
        .find_map(|(named, after)| named?.strip_suffix(')')?.rsplit_once("” (").map(|(title, url)| (title, Some(url), after)))
        .or_else(|| at_commit().find_map(|(named, after)| Some((named?.strip_suffix('”')?, None, after))))?;
    // `back_message` says how many comments are on lines after the review's file.
    let lines = rest.split_once("Its review is in ").and_then(|(_, r)| r.split_once(". ")).and_then(|(r, _)| r.split_once(", with ")).map(|(_, n)| format!(", with {n}")).unwrap_or_default();
    Some(crate::glance::Glance {
        pr: Some(crate::glance::Pr { number: number.parse().ok()?, title: title.trim().to_string(), url: url.map(String::from) }),
        ..crate::glance::line(crate::glance::About::Review, &format!("{} reviewed it{lines}", agent.trim()))
    })
}

/// Whether a draft review of yours holds only what Codealong's agents put in it: each part its
/// text was joined from (`draft_plan`) carries Codealong's mark. One with words of yours in it
/// isn't submitted for you.
fn codealongs_only(whole: &str) -> bool {
    whole.split("\n\n---\n\n").all(|part| part.contains(crate::github::REVIEW_MARK))
}

/// Submits a review of a PR as you for a round's review of `head` (`[reviews] submit`), as
/// `verdict`: your draft review, its text and comments, else `text` (`without_draft`). Only while
/// the PR still waits on your review at that commit, and not when your draft holds words of yours.
/// The draft found is the one submitted, so what's checked is what goes.
fn submit(engine: &Handle, pr: &PrItem, head: &str, verdict: Verdict, text: Option<&str>) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    let Some(pr) = board.prs.iter().find(|p| p.key == pr.key) else { return Went::Later };
    // Nor once another machine of yours has its review: only the one whose review shows submits.
    if !wants(&board.repo_settings.reviews(&cfg.reviews, pr), pr) || pr.head_oid.as_deref() != Some(head) || pr.auto_review.as_ref().is_some_and(|a| a.machine.is_some()) {
        return Went::Later;
    }
    let draft = match crate::github::your_review(&pr.repo_slug, pr.number) {
        Ok(y) => y.draft,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    let body = match submission(draft.as_ref(), text, None) {
        Ok(body) => body,
        Err(why) => return Went::NotSubmitted(why),
    };
    match crate::github::review_with(&pr.repo_slug, pr.number, verdict, &body, draft.as_ref()) {
        Ok(done) => {
            engine.approved(&pr.repo_slug, pr.number, verdict, done.commit);
            Went::Submitted
        }
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

/// The text a round's review is submitted with: none of its own where your draft review goes
/// (the draft's, what you wrote going before it: github.rs `review_with`), else `text`
/// (`without_draft`). `by_hand` is what you wrote, where you asked for it from the PR's box
/// (`submit_now`): it goes first, and a draft with words of yours in it goes too, which isn't
/// submitted for you otherwise. Err says why nothing goes.
fn submission(draft: Option<&crate::github::Draft>, text: Option<&str>, by_hand: Option<&str>) -> Result<String, String> {
    let words = by_hand.unwrap_or_default().trim();
    match (draft, text) {
        (Some(d), _) if by_hand.is_none() && !codealongs_only(&d.whole) => Err("your draft review on it has words of yours, so it's yours to submit.".into()),
        (Some(_), _) => Ok(words.to_string()),
        (None, Some(text)) if words.is_empty() => Ok(text.to_string()),
        (None, Some(text)) if text.is_empty() => Ok(words.to_string()),
        (None, Some(text)) => Ok(format!("{words}\n\n{text}")),
        (None, None) => Err("the agent's draft review isn't on GitHub any more: it was submitted or thrown away.".into()),
    }
}

/// Submits a PR's latest agent review as yours now, as `verdict`, with what you wrote before it,
/// as the PR's box does with the verdict its agent suggests (PrBox.tsx): your draft review, the
/// agent's and whatever you added to it, else the review itself or a link to it as posted
/// (`without_draft`). The review must be of the commit the PR's at and not submitted yet. One
/// GitHub refuses is said where it was asked for, and leaves the round as it was.
pub fn submit_now(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str, verdict: Verdict, words: &str) -> Result<crate::github::Reviewed, String> {
    let board = engine.board();
    let pr = board.prs.iter().find(|p| p.key.eq_ignore_ascii_case(key)).ok_or("Codealong doesn't list that PR any more.")?;
    if !pr.state.is_open() {
        return Err("It's closed.".into());
    }
    let head = pr.head_oid.clone().ok_or("GitHub hasn't said which commit it's at yet.")?;
    let k = pr_key(&pr.key);
    let job = {
        let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
        if r.busy.contains(&k) {
            return Err("Its review is being read or sent: try again in a moment.".into());
        }
        let round = r.store.prs.get(&k).and_then(|t| t.rounds.last()).filter(|r| r.head == head && matches!(r.stage, ReviewStage::Drafted | ReviewStage::Posted | ReviewStage::Kept));
        let round = round.ok_or("The agent hasn't reviewed the commit it's at now.")?;
        if round.submitted.as_ref().is_some_and(|s| s.failed.is_none()) {
            return Err("The agent's review of it was submitted already.".into());
        }
        let text = without_draft(round, pr, &head, verdict);
        r.busy.insert(k.clone());
        Job::Submit { pr: pr.clone(), head, verdict, text, by_hand: true }
    };
    let Job::Submit { text, .. } = &job else { unreachable!() };
    let sent = crate::github::your_review(&pr.repo_slug, pr.number).map_err(|e| format!("{e:#}")).and_then(|y| {
        let body = submission(y.draft.as_ref(), text.as_deref(), Some(words))?;
        crate::github::review_with(&pr.repo_slug, pr.number, verdict, &body, y.draft.as_ref()).map_err(|e| format!("{e:#}"))
    });
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    match sent {
        Ok(done) => {
            let said = r.told(&job, Went::Submitted, now_ms());
            drop(r);
            engine.approved(&pr.repo_slug, pr.number, verdict, done.commit.clone());
            engine.reviewed(said);
            Ok(done)
        }
        Err(why) => {
            r.busy.remove(&k);
            Err(why)
        }
    }
}

/// Hands a review of a PR of yours to `session`, as a window's send does, while the session can
/// take it (`can_take`) and, unless asked for by hand (`any_head`), while the PR is open or
/// merged at the commit reviewed. The review goes as a file the message names.
fn send(engine: &Handle, job: &Job, any_head: bool) -> Went {
    let Job::Send { pr, head, session, review, agent } = job else { return Went::Later };
    let board = engine.board();
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    if !any_head && (!own::reviewable_state(pr.state) || pr.head_oid.as_deref() != Some(head)) {
        return Went::Later;
    }
    if !board.session(session).is_some_and(|(_, s)| can_take(s)) {
        return Went::Later;
    }
    let login = board.github_login.clone().unwrap_or_else(|| "you".into());
    let triaged = if any_head { None } else { crate::nudges::triage::triage_own_review(engine, pr, head, session, agent, review) };
    let digest = match triaged {
        Some(crate::nudges::triage::Decision::Ignore(reason)) => return Went::Triaged(reason),
        Some(crate::nudges::triage::Decision::Notify(digest)) => Some(digest),
        None => None,
    };
    let file = match crate::attachments::keep(review_file(pr, head, agent, review).as_bytes(), &format!("review-{}-{}.md", pr.number, short(head))) {
        Ok(a) => a.reference(),
        Err(e) => return Went::PostFailed(format!("its review couldn't be kept for it to read: {e:#}")),
    };
    let base = back_message(pr, head, agent, &login, &file, parse_reply(review).1.len());
    let text = match digest {
        Some(d) => crate::nudges::triage::format_triaged_review(&base, &d),
        None => base,
    };
    let sent = if any_head { crate::send::tell_by_hand(engine, session, &text) } else { crate::send::tell(engine, session, &text) };
    match sent {
        Ok(_) => Went::Sent(session.clone()),
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

/// Starts a review of PR `key` now, as Review with… asks: a round of the same reviews `[reviews]
/// auto` starts (`Job::Review`), the PR written out for it, told what `[reviews] prompt` says, its
/// review posted where `[reviews] post` says and submitted as `[reviews] submit` does, but
/// whatever `[reviews] auto` says, and of a commit reviewed already too. Works on open and merged
/// PRs (never one closed without merging). It runs on `account`, on its own model, else on the
/// reviewer config.toml names (`seat_for`: Auto's account for none). That reviewer's session for
/// the PR is asked again when it has one; else a new one starts out of sight. Not while a round of
/// the PR is under way. One that doesn't start is said where it was asked for, and leaves the PR's
/// reviews as they were.
pub fn review_now(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str, account: Option<&str>) -> Result<(), String> {
    let board = engine.board();
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    let pr = board.prs.iter().find(|p| p.key.eq_ignore_ascii_case(key)).ok_or("Codealong reviews only the pull requests it lists, and it doesn't list this one.")?;
    if !own::reviewable_state(pr.state) {
        return Err("It's closed.".into());
    }
    let head = pr.head_oid.clone().ok_or("GitHub hasn't said which commit it's at yet.")?;
    if board.repo_settings.pending(pr) {
        return Err(format!("Codealong is still reading {}'s team settings ({}): try again in a moment.", pr.repo_slug, crate::teamfile::FILE));
    }
    let k = pr_key(&pr.key);
    let job = {
        let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
        let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
        r.clear_for_hand(&k, on(&reviews), now_ms())?;
        let t = r.store.prs.get(&k);
        let seat = match account.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) => named_seat(a, "", "", t),
            None => past_error(seat_for(&reviews, t, &board.lanes, pr), t, &board),
        };
        let since = since_done(t, &head);
        let job = Job::Review { pr: pr.clone(), head, since, seat, by_hand: true };
        r.busy.insert(k.clone());
        job
    };
    let Job::Review { head, since, seat, .. } = &job else { unreachable!() };
    let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| review(engine, pr, head, since.as_deref(), seat, true))).unwrap_or_else(|_| Went::NotStarted("It stopped partway.".into()));
    let failed = match &went {
        Went::NotStarted(why) | Went::Unreachable(why) => Some(why.clone()),
        Went::Later => Some("It moved on as it was asked: try again.".into()),
        Went::Started(parts) if parts.iter().all(|p| p.state == PartState::Failed) => Some(parts.iter().filter_map(|p| p.note.as_deref()).collect::<Vec<_>>().join(" ")),
        _ => None,
    };
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    match failed {
        Some(why) => {
            r.busy.remove(&k);
            r.save();
            Err(format!("Codealong couldn't start a review of #{}: {why}", pr.number))
        }
        None => {
            let said = r.told(&job, went, now_ms());
            drop(r);
            engine.reviewed(said);
            Ok(())
        }
    }
}

/// Where a PR's latest round stands, as `codealong pr review` says once it has started one: its
/// commit and its reviewers, each with its session to follow (`codealong session wait`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Begun {
    pub stage: ReviewStage,
    pub head: String,
    pub parts: Vec<ReviewPart>,
}

/// PR `key`'s latest round, as reviews.json has it.
pub fn begun(reviewer: &Mutex<Reviewer>, key: &str) -> Option<Begun> {
    let r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    let round = r.store.prs.get(&pr_key(key))?.rounds.last()?;
    Some(Begun { stage: round.stage, head: round.head.clone(), parts: parts_of(round) })
}

/// Tries PR `key`'s review again, as Try again on its card and on its notice asks, and says what
/// it did: a review its agent wrote of the commit the PR is at, which wasn't posted, is posted
/// (`Reviewer::repost`) rather than written again, and so is one written in a session the round
/// gave up on, which went on later (`Reviewer::take_up`); else the PR is reviewed again
/// as Review with… does on the reviewer config.toml names (`review_now`), in that reviewer's
/// session for the PR while it can go on.
pub fn again(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str) -> Result<String, String> {
    let board = engine.board();
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    let pr = board.prs.iter().find(|p| p.key.eq_ignore_ascii_case(key)).ok_or("Codealong reviews only the pull requests it lists, and it doesn't list this one.")?;
    let head = pr.head_oid.clone().ok_or("GitHub hasn't said which commit it's at yet.")?;
    let k = pr_key(&pr.key);
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    r.clear_for_hand(&k, on(&board.repo_settings.reviews(&cfg.reviews, pr)), now_ms())?;
    if r.repost(&k, &head) {
        drop(r);
        engine.reviewed(Ok(()));
        return Ok(format!("Posting the agent's review of #{} again: its card says how it goes.", pr.number));
    }
    if r.take_up(&k, &board, pr) {
        drop(r);
        engine.reviewed(Ok(()));
        return Ok(format!("The session that reviewed #{} went on after all: Codealong takes its review from there, and its card says how it goes.", pr.number));
    }
    drop(r);
    review_now(engine, reviewer, key, None)?;
    Ok(format!("Reviewing #{} again: its card says how it goes.", pr.number))
}

/// Hands a PR of yours' latest review to its primary session now, as its Review tab's Send
/// asks: whether or not sending is on, and one that found nothing to raise too.
pub fn send_now(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str) -> Result<(), String> {
    let board = engine.board();
    let pr = board.prs.iter().find(|p| p.key == key).ok_or("Codealong doesn't list that PR any more.")?;
    let (_, s) = origin(&board.lanes, pr).ok_or("The PR's primary session isn't here any more.")?;
    if !can_take(s) {
        return Err(if s.live { "The PR's primary session waits on you: answer it first." } else { "The PR's primary session isn't running here." }.into());
    }
    let job = {
        let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
        let k = pr_key(key);
        if r.busy.contains(&k) {
            return Err("Its review is being read or sent: try again in a moment.".into());
        }
        let t = r.store.prs.get(&k).ok_or("It has no review to send.")?;
        let round = t.rounds.iter().rev().find(|r| r.parts.iter().any(|p| p.state == PartState::Done)).ok_or("It has no review to send.")?;
        let p = round.parts.iter().find(|p| p.state == PartState::Done).ok_or("It has no review to send.")?;
        let job = Job::Send { pr: pr.clone(), head: round.head.clone(), session: s.key.clone(), review: p.review.clone().unwrap_or_default(), agent: p.label() };
        r.busy.insert(k);
        job
    };
    let went = send(engine, &job, true);
    let failed = match &went {
        Went::Sent(_) => None,
        Went::PostFailed(why) => Some(why.clone()),
        _ => Some("The PR's primary session can't take it now.".to_string()),
    };
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    match failed {
        None => {
            let said = r.told(&job, went, now_ms());
            drop(r);
            engine.reviewed(said);
            Ok(())
        }
        // A send by hand that didn't go is said where it was asked for, and leaves the round as
        // it was.
        Some(why) => {
            r.busy.remove(&pr_key(key));
            Err(why)
        }
    }
}

/// Does a job and tells `reviewer` how it went, and the engine, which says a failure as a notice
/// until a later job goes through.
pub fn run(engine: &Handle, reviewer: &Mutex<Reviewer>, job: Job) {
    let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &job {
        Job::Review { pr, head, since, seat, by_hand } => review(engine, pr, head, since.as_deref(), seat, *by_hand),
        Job::Read { session, at, .. } => read(engine, session, *at),
        Job::CarryOn { pr, session, model, effort, .. } => carry_on(engine, pr, session, model.as_deref(), effort.as_deref()),
        Job::Verify { pr, head, review, .. } => Went::Verified(verify::run_verify(engine, pr, head, review)),
        Job::Post { pr, head, review, agent, round, by_hand } => post(engine, pr, head, review, agent, *round, *by_hand),
        Job::Send { .. } => send(engine, &job, false),
        Job::Submit { pr, head, verdict, text, .. } => submit(engine, pr, head, *verdict, text.as_deref()),
        Job::Allow { session, .. } => allow(engine, session),
    }))
    .unwrap_or_else(|_| Went::Failed("It stopped partway.".into()));
    let said = reviewer.lock().unwrap_or_else(|e| e.into_inner()).told(&job, went, now_ms());
    engine.reviewed(said);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::model::{Checks, Merge};

    const NOW: i64 = 1_800_000_000_000;
    const S: &str = "claude:claude:rev";
    const HEAD: &str = "1111111aaaa";
    const NEXT: &str = "2222222bbbb";

    fn pr(n: u64, head: &str) -> PrItem {
        PrItem {
            key: format!("o/r#{n}"),
            repo_slug: "o/r".into(),
            repo: "r".into(),
            project: "P".into(),
            number: n,
            title: "Add teams".into(),
            url: format!("https://github.com/o/r/pull/{n}"),
            state: PrState::Open,
            author: Some("ana".into()),
            mine: false,
            review_requested: true,
            requested_by: None,
            requested_at: Some(n as i64),
            reviewers_asked: Vec::new(),
            snoozed_until: None, snoozed_wake: None,
            nudge: false,
            nudge_by_default: false,
            watched: false,
            review_first: false,
            waits_to_merge: false,
            taken_over: false,
            primary: None,
            primary_by: None,
            head: "teams".into(),
            base: Some("main".into()),
            checks: Checks::default(),
            merge: Merge::Unknown,
            additions: 1,
            deletions: 0,
            changed_files: 1,
            created_at: 0,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            lanes: Vec::new(),
            sessions: Vec::new(),
            head_oid: Some(head.into()),
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            shared_review: Default::default(),
        }
    }

    fn board(prs: Vec<PrItem>, sessions: Vec<Session>) -> Board {
        Board { prs, lanes: vec![fixtures::lane("/r", sessions)], github_login: Some("gwen".into()), ..Board::default() }
    }

    fn on() -> ReviewsCfg {
        ReviewsCfg { auto: true, verify: false, ..ReviewsCfg::default() }
    }

    fn at(key: &str, status: Status, last_activity: i64) -> Session {
        Session { status, last_activity, ..fixtures::session(key) }
    }

    fn session(status: Status, last_activity: i64) -> Session {
        at(S, status, last_activity)
    }

    fn started(who: &str, key: &str, when: i64) -> Part {
        Part::asked(who, Some(key.into()), None, when)
    }

    fn kinds(jobs: &[Job]) -> Vec<String> {
        jobs.iter()
            .map(|j| match j {
                Job::Review { pr, head, since, seat, by_hand } => {
                    let session = seat.session.as_deref().map(|k| format!(" in {k}")).unwrap_or_default();
                    let instead = seat.instead_of.as_deref().map(|a| format!(" instead of {a}")).unwrap_or_default();
                    let hand = if *by_hand { " by hand" } else { "" };
                    format!("review {} {} since {:?} by {}{session}{instead}{hand}", pr.number, short(head), since.as_deref().map(short), seat.who)
                }
                Job::Read { pr, part, session, .. } => format!("read {} part {part} in {session}", pr.number),
                Job::CarryOn { pr, part, session, model, effort, .. } => format!("carry on {} part {part} in {session} on {model:?} at {effort:?}", pr.number),
                Job::Verify { pr, part, .. } => format!("verify {} part {part}", pr.number),
                Job::Post { pr, review, agent, .. } => format!("post {} {review:?} by {agent}", pr.number),
                Job::Send { pr, head, session, agent, .. } => format!("send {} {} by {agent} to {session}", pr.number, short(head)),
                Job::Submit { pr, head, verdict, text, .. } => format!("{} {} {}{}", verdict.verb(), pr.number, short(head), text.as_deref().map(|t| format!(" saying {t:?}")).unwrap_or_default()),
                Job::Allow { pr, session } => format!("allow {} in {session}", pr.number),
            })
            .collect()
    }

    #[test]
    fn provider_flags_pause_reviews_for_the_opener_and_kept_reviewer() {
        let mut b = board(vec![mine(7, HEAD)], vec![Session { flagged: true, ..fixtures::session(MAKER) }]);
        let mut r = Reviewer::default();
        assert!(r.due(&b, &own(), NOW).is_empty());
        b.sessions.block_flagged_sessions = false;
        let jobs = r.due(&b, &own(), NOW + 1);
        assert_eq!(jobs.len(), 1);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW + 1)]), NOW + 2).unwrap();
        b.sessions.block_flagged_sessions = true;
        b.lanes[0].sessions.push(Session { flagged: true, ..session(Status::Unread, NOW + 60_000) });
        // Reading and keeping a completed reply doesn't send anything to either flagged session.
        read(&mut r, &b, &own(), NOW + 61_000, "A completed review.", "Claude");
        let post = r.due(&b, &own(), NOW + 62_000).pop().unwrap();
        assert!(matches!(post, Job::Post { .. }));
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        assert!(r.due(&b, &own(), NOW + 64_000).is_empty(), "no handback to the flagged opener");
        assert!(r.clear_for_hand("o/r#7", true, NOW + 65_000).is_ok(), "the completed round no longer blocks Review with");
        let seat = seat_for(&own(), r.store.prs.get("o/r#7"), &b.lanes, &b.prs[0]);
        assert_eq!(seat.session.as_deref(), Some(S));
        assert!(review_seat(&b, &b.prs[0], seat.clone(), false).is_none());
        assert!(review_seat(&b, &b.prs[0], seat, true).unwrap().session.is_none(), "a manual review starts afresh");
        b.lanes[0].sessions[0].flagged = false;
        b.prs[0].head_oid = Some(NEXT.into());
        assert!(r.due(&b, &own(), NOW + 66_000).is_empty());
        assert!(r.due(&b, &own(), NOW + 66_000 + QUIET_MS).is_empty(), "no new automatic round in the flagged kept reviewer");
    }

    #[test]
    fn blocked_reviews_are_explained_without_queueing_or_holding_the_pr() {
        let mut b = board(vec![mine(7, HEAD)], vec![Session { flagged: true, ..fixtures::session(MAKER) }]);
        let mut prs = b.prs.clone();
        apply(&mut prs, &Store::default(), &own(), &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW);
        let a = prs[0].auto_review.as_ref().unwrap();
        assert_eq!(a.stage, ReviewStage::Skipped);
        assert!(!a.holds && !a.behind);
        assert_eq!(a.note.as_deref(), Some(FLAGGED_REVIEW));
        b.sessions.block_flagged_sessions = false;
        apply(&mut prs, &Store::default(), &own(), &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW);
        assert_eq!(prs[0].auto_review.as_ref().unwrap().stage, ReviewStage::Queued);

        let mut r = Reviewer::default();
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let job = r.due(&b, &on(), NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        b.lanes[0].sessions.push(Session { flagged: true, ..session(Status::Unread, NOW + 60_000) });
        read(&mut r, &b, &on(), NOW + 61_000, "Done.", "Claude");
        let post = r.due(&b, &on(), NOW + 62_000).pop().unwrap();
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        b.prs[0].head_oid = Some(NEXT.into());
        let mut prs = b.prs.clone();
        apply(&mut prs, &r.store, &on(), &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW + 64_000);
        let a = prs[0].auto_review.as_ref().unwrap();
        assert!(!a.holds && !a.behind, "a paused next round must not hide the PR from its user");
        assert_eq!(a.note.as_deref(), Some(FLAGGED_REVIEW));
        r.store.prs.values_mut().next().unwrap().rounds.last_mut().unwrap().note = Some("It found nothing to raise.".into());
        apply(&mut prs, &r.store, &on(), &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW + 64_000);
        assert_eq!(prs[0].auto_review.as_ref().unwrap().note.as_deref(), Some(format!("It found nothing to raise. {FLAGGED_REVIEW}").as_str()));
        let mut off = on();
        off.auto = false;
        apply(&mut prs, &r.store, &off, &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW + 64_000);
        assert_eq!(prs[0].auto_review.as_ref().unwrap().note.as_deref(), Some("It found nothing to raise."));
    }

    #[test]
    fn a_flagged_cut_off_reviewer_settles_without_a_carry_on() {
        let mut r = Reviewer::default();
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let job = r.due(&b, &on(), NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        b.lanes[0].sessions.push(Session { flagged: true, live: false, cut_off: Some(NOW + 1), ..session(Status::Error, NOW + 1) });
        assert!(r.due(&b, &on(), NOW + 60_000).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        assert!(r.clear_for_hand("o/r#7", true, NOW + 61_000).is_ok());
    }

    /// Each PR goes as its repo's settings say: your table for the repo turns reviews on there
    /// with them off everywhere else, on the account it names; its team's file adds words after
    /// the instructions and keeps a verdict from being submitted for anyone.
    #[test]
    fn a_pr_goes_as_its_repos_settings_say() {
        use crate::config::{repo_key, RepoCfg, ReviewsPatch};
        use crate::teamfile::TeamCfg;
        let off = ReviewsCfg { verify: false, ..ReviewsCfg::default() };
        let elsewhere = PrItem { key: "o/s#8".into(), repo_slug: "o/s".into(), url: "https://github.com/o/s/pull/8".into(), ..pr(8, HEAD) };
        let mut b = board(vec![pr(7, HEAD), elsewhere], vec![]);
        b.repo_settings.mine.insert(repo_key("o/r"), RepoCfg { reviews: ReviewsPatch { auto: Some(true), account: Some("codex".into()), ..ReviewsPatch::default() }, ..RepoCfg::default() });
        assert_eq!(kinds(&Reviewer::default().due(&b, &off, NOW)), ["review 7 1111111 since None by codex"]);

        b.repo_settings.team.insert(("o/r".into(), "main".into()), TeamCfg { review_instructions: "Check migrations.".into(), ..TeamCfg::default() });
        let words = instructions_for(&b.repo_settings.reviews(&off, &b.prs[0]), &b.prs[0]);
        assert_eq!(words, format!("{INSTRUCTIONS}\n\no/r's team asks this of every review there (.codealong/config.toml):\n\nCheck migrations."));
        assert_eq!(instructions_for(&b.repo_settings.reviews(&off, &b.prs[1]), &b.prs[1]), INSTRUCTIONS, "another repo's team says nothing here");
        // A PR into another branch goes as that branch's file says: here, none.
        let release = PrItem { base: Some("release".into()), ..pr(7, HEAD) };
        assert_eq!(instructions_for(&b.repo_settings.reviews(&off, &release), &release), INSTRUCTIONS);

        // The team never has an approval submitted, whatever yours says; a request for changes
        // still goes as yours says.
        let approving = ReviewsCfg { auto: true, submit: ReviewSubmit::ApproveOrComment, verify: false, ..ReviewsCfg::default() };
        let mut done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        done.repo_settings.team.insert(("o/r".into(), "main".into()), TeamCfg { never_submit: vec![Verdict::Approve], ..TeamCfg::default() });
        let reviewed = |review: &str| {
            let mut r = Reviewer::default();
            let job = r.due(&done, &approving, NOW).pop().unwrap();
            r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            read(&mut r, &done, &approving, NOW + 61_000, review, "Codex");
            let post = r.due(&done, &approving, NOW + 62_000).pop().unwrap();
            r.told(&post, Went::Drafted("https://github.com/o/r/pull/7/files".into()), NOW + 63_000).unwrap();
            r
        };
        assert!(reviewed("Fine.\n\nVerdict: approve").due(&done, &approving, NOW + 64_000).is_empty());
        assert_eq!(kinds(&reviewed("Two problems.\n\nVerdict: request changes").due(&done, &approving, NOW + 64_000)), ["comment on 7 1111111"]);

        // While its base branch's team file isn't read, nothing starts or is submitted: what the
        // team sets would be missed.
        let mut unread = done.clone();
        unread.repo_settings.here.insert("o/r".into());
        let mut r = reviewed("Two problems.\n\nVerdict: request changes");
        assert!(r.due(&unread, &approving, NOW + 64_000).is_empty(), "no submit");
        assert!(Reviewer::default().due(&unread, &approving, NOW).is_empty(), "no review");
        unread.repo_settings.read.insert(("o/r".into(), "main".into()));
        assert_eq!(kinds(&Reviewer::default().due(&unread, &approving, NOW)).len(), 1);
    }

    fn read(r: &mut Reviewer, b: &Board, cfg: &ReviewsCfg, when: i64, review: &str, agent: &str) {
        let job = r.due(b, cfg, when).pop().expect("a read");
        assert!(matches!(job, Job::Read { .. }), "{job:?}");
        r.told(&job, Went::Read { review: review.into(), agent: agent.into() }, when).unwrap();
    }

    #[test]
    fn a_pr_that_waits_on_you_is_reviewed_once_per_commit_and_posted_once_its_turn_ends() {
        let mut r = Reviewer::default();
        let b = board(vec![pr(7, HEAD)], vec![]);
        let jobs = r.due(&b, &on(), NOW);
        assert_eq!(kinds(&jobs), ["review 7 1111111 since None by auto"]);
        assert!(r.due(&b, &on(), NOW + 1).is_empty(), "under way");
        assert_eq!(r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW + 2), Ok(()));
        // Working: nothing yet.
        assert!(r.due(&board(vec![pr(7, HEAD)], vec![session(Status::Working, NOW + 5)]), &on(), NOW + 10).is_empty());
        // Its turn ended: read.
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        let jobs = r.due(&done, &on(), NOW + 61_000);
        assert_eq!(kinds(&jobs), [format!("read 7 part 0 in {S}")]);
        // Not written yet: looked at again later.
        r.told(&jobs[0], Went::NotYet, NOW + 61_000).unwrap();
        assert!(r.due(&done, &on(), NOW + 62_000).is_empty());
        read(&mut r, &done, &on(), NOW + 61_000 + RETRY_MS, "Two problems.", "Claude Code, claude-opus-5-5");
        // One review: posted as it is.
        let jobs = r.due(&done, &on(), NOW + 92_000);
        assert_eq!(kinds(&jobs), ["post 7 \"Two problems.\" by Claude Code, claude-opus-5-5"]);
        r.told(&jobs[0], Went::Drafted("https://github.com/o/r/pull/7/files".into()), NOW + 93_000).unwrap();
        // That commit is done.
        assert!(r.due(&done, &on(), NOW + 10 * QUIET_MS).is_empty());
        let mut prs = vec![pr(7, HEAD)];
        apply(&mut prs, &r.store, &on(), &Default::default(), &Default::default(), &[], &Default::default(), NOW);
        let a = prs[0].auto_review.clone().unwrap();
        assert_eq!((a.stage, a.head.as_str(), a.comment.as_deref(), a.rounds, a.behind), (ReviewStage::Drafted, HEAD, Some("https://github.com/o/r/pull/7/files"), 1, false));
        assert_eq!(a.parts, [ReviewPart { who: AUTO.into(), session: Some(S.into()), state: PartState::Done, note: None }]);
    }

    /// The session that opened PR 7 of yours.
    const MAKER: &str = "claude:claude:maker";

    /// PR `n` of yours at `head`, opened by `MAKER`.
    fn mine(n: u64, head: &str) -> PrItem {
        PrItem { mine: true, author: Some("gwen".into()), review_requested: false, primary: Some(MAKER.into()), ..pr(n, head) }
    }

    /// Reviews of your own PRs on, and nothing else.
    fn own() -> ReviewsCfg {
        ReviewsCfg { verify: false, own: crate::config::OwnReviewsCfg { auto: true, max_rounds: 0, ..Default::default() }, ..ReviewsCfg::default() }
    }

    #[test]
    fn a_pr_of_yours_is_reviewed_on_another_harness_and_its_review_handed_back_to_its_session() {
        let mut r = Reviewer::default();
        let maker = |status: Status| Session { status, last_activity: NOW, ..fixtures::session(MAKER) };
        let b = board(vec![mine(7, HEAD)], vec![maker(Status::Working)]);
        let jobs = r.due(&b, &own(), NOW);
        assert_eq!(kinds(&jobs), ["review 7 1111111 since None by auto"]);
        // Auto keeps off the harness of its primary session.
        let Job::Review { seat, .. } = &jobs[0] else { unreachable!() };
        assert_eq!(seat.avoid, Some(Harness::Claude));
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW + 1).unwrap();
        let done = |status: Status| board(vec![mine(7, HEAD)], vec![maker(status), session(Status::Unread, NOW + 60_000)]);
        read(&mut r, &done(Status::Working), &own(), NOW + 61_000, "Two problems.\n\n```review-comments\n[{\"path\":\"src/a.rs\",\"line\":2,\"body\":\"This panics.\"}]\n```", "Codex, gpt-5.5");
        let post = r.due(&done(Status::Working), &own(), NOW + 62_000).pop().unwrap();
        assert!(matches!(post, Job::Post { .. }), "{post:?}");
        // Kept here: nothing goes on GitHub.
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Kept);
        // Handed back to its primary session, while it doesn't wait on you.
        let jobs = r.due(&done(Status::Working), &own(), NOW + 64_000);
        assert_eq!(kinds(&jobs), [format!("send 7 1111111 by Codex, gpt-5.5 to {MAKER}")]);
        r.told(&jobs[0], Went::Later, NOW + 64_500).unwrap();
        let waiting = Session { asks: false, ..maker(Status::Needs) };
        assert!(r.due(&board(vec![mine(7, HEAD)], vec![waiting, session(Status::Unread, NOW + 60_000)]), &own(), NOW + 65_000).is_empty(), "waits on you");
        let stopped = Session { live: false, ..maker(Status::Idle) };
        assert!(r.due(&board(vec![mine(7, HEAD)], vec![stopped, session(Status::Unread, NOW + 60_000)]), &own(), NOW + 65_000).is_empty(), "not running");
        let jobs = r.due(&done(Status::Idle), &own(), NOW + 66_000);
        r.told(&jobs[0], Went::Sent(MAKER.into()), NOW + 67_000).unwrap();
        assert!(r.due(&done(Status::Idle), &own(), NOW + 68_000).is_empty(), "once");
        let mut prs = vec![mine(7, HEAD)];
        apply(&mut prs, &r.store, &own(), &Default::default(), &Default::default(), &done(Status::Idle).lanes, &Default::default(), NOW + 68_000);
        let a = prs[0].auto_review.clone().unwrap();
        assert_eq!((a.stage, a.own, a.holds, a.sent.as_deref(), a.sent_at, a.note.as_deref(), a.sendable.as_deref()), (ReviewStage::Kept, true, false, Some(MAKER), Some(NOW + 67_000), None, Some(MAKER)));
    }

    /// The review of a PR of yours writes to its primary session as that session's helper
    /// does (send.rs `from_its_helper`), closed PR or open, while handing reviews back is on,
    /// whichever round asked it; a session taken for a review by its first prompt alone doesn't,
    /// nor one found for a round that only links to the PR.
    #[test]
    fn a_review_of_your_pr_writes_to_its_session_as_a_helper() {
        let opens = format!("{} “Teams” (https://github.com/o/r/pull/7), by gwen: it merges teams into main.", opening(&mine(7, HEAD)));
        let review = |key: &str, first: &str| Session { helper: Some(crate::model::Helper { pr: Some("o/r#7".into()), ..Default::default() }), first_prompt: Some(first.into()), ..fixtures::session(key) };
        // Its round done, and the next one's start failed: it's still the PR's review. A session of
        // yours about the PR, started just before a review was, was found for it too (`names`).
        let mut round = Round::new(HEAD, ReviewStage::Kept, NOW);
        round.parts = vec![started(AUTO, S, NOW), started(AUTO, "codex:codex:linked", NOW)];
        let mut next = Round::new(NEXT, ReviewStage::Failed, NOW + 1);
        next.parts = vec![Part::failed(AUTO, "no account".into(), NOW + 1)];
        let tracked = |sessions: BTreeMap<String, String>| Tracked { sessions, rounds: vec![round.clone(), next.clone()] };
        let store = Store { prs: [("o/r#7".to_string(), tracked(BTreeMap::new()))].into() };
        let board_with = |pr: PrItem| {
            let reviews = [review(S, &opens), review("codex:codex:kept", &opens), review("codex:codex:guessed", &opens), review("codex:codex:linked", "Investigate (https://github.com/o/r/pull/7)")];
            let mut b = board(vec![pr], [vec![fixtures::session(MAKER), fixtures::session("claude:claude:other")], reviews.to_vec()].concat());
            nest_own(&mut b.lanes, &b.prs);
            b
        };
        let asked = |b: &Board, store: &Store, cfg: &ReviewsCfg, from: &str, to: &str| b.session(from).is_some_and(|(_, s)| asked_to_review(b, store, cfg, s, to));
        let b = board_with(mine(7, HEAD));
        assert!(asked(&b, &store, &own(), S, MAKER));
        assert!(!asked(&b, &store, &own(), S, "claude:claude:other"));
        assert!(!asked(&b, &store, &own(), "codex:codex:guessed", MAKER));
        assert!(!asked(&b, &store, &own(), "codex:codex:linked", MAKER));
        assert!(!asked(&b, &store, &own(), MAKER, MAKER));
        // The session kept for its next round.
        let kept = Store { prs: [("o/r#7".to_string(), tracked([(AUTO.to_string(), "codex:codex:kept".to_string())].into()))].into() };
        assert!(asked(&b, &kept, &own(), "codex:codex:kept", MAKER));
        assert!(asked(&board_with(PrItem { state: PrState::Closed, ..mine(7, HEAD) }), &store, &own(), S, MAKER));
        // Handing reviews back off: held for you, as any agent's message.
        let quiet = ReviewsCfg { own: crate::config::OwnReviewsCfg { send: false, ..own().own }, ..own() };
        assert!(!asked(&b, &store, &quiet, S, MAKER));
        // A PR that waits on your review has no session of yours to write to.
        assert!(!asked(&board_with(pr(7, HEAD)), &store, &own(), S, MAKER));
        // Made your own, it's the PR's review no more, and reviews.json isn't read for it.
        let mut owned = board_with(mine(7, HEAD));
        owned.lanes[0].sessions.iter_mut().filter(|s| s.key == S).for_each(|s| s.helper = None);
        assert!(!reviews_for(&owned, &own(), S, MAKER));
    }

    #[test]
    fn a_review_of_yours_that_found_nothing_or_with_sending_off_stays_here() {
        let maker = Session { status: Status::Idle, ..fixtures::session(MAKER) };
        let b = board(vec![mine(7, HEAD)], vec![maker.clone(), session(Status::Unread, NOW + 60_000)]);
        let reviewed = |cfg: &ReviewsCfg, review: &str| {
            let mut r = Reviewer::default();
            let job = r.due(&b, cfg, NOW).pop().unwrap();
            r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            read(&mut r, &b, cfg, NOW + 61_000, review, "Codex");
            let post = r.due(&b, cfg, NOW + 62_000).pop().unwrap();
            r.told(&post, Went::Kept(clean(review).then(|| "It found nothing to raise, so it isn't sent.".into())), NOW + 63_000).unwrap();
            r
        };
        let mut r = reviewed(&own(), "LGTM: the tests cover it.");
        assert!(r.due(&b, &own(), NOW + 64_000).is_empty());
        let mut prs = vec![mine(7, HEAD)];
        apply(&mut prs, &r.store, &own(), &Default::default(), &Default::default(), &b.lanes, &Default::default(), NOW);
        assert_eq!(prs[0].auto_review.as_ref().unwrap().note.as_deref(), Some("It found nothing to raise, so it isn't sent."));
        let mut quiet = own();
        quiet.own.send = false;
        let mut r = reviewed(&quiet, "Two problems.");
        assert!(r.due(&b, &quiet, NOW + 64_000).is_empty());
        let mut prs = vec![mine(7, HEAD)];
        apply(&mut prs, &r.store, &quiet, &Default::default(), &Default::default(), &b.lanes, &Default::default(), NOW);
        let a = prs[0].auto_review.clone().unwrap();
        // Sent from the Review tab instead, while its session can take it.
        assert_eq!((a.note.as_deref(), a.sendable.as_deref()), (Some("Handing reviews back is off: send it from here."), Some(MAKER)));
        // A send that doesn't go is tried a few times, then given up on, saying why.
        let mut r = reviewed(&own(), "Two problems.");
        for i in 0..POST_TRIES {
            let at = NOW + 64_000 + i64::from(i) * 10 * RETRY_MS;
            let job = r.due(&b, &own(), at).pop().expect("a send");
            let said = r.told(&job, Went::PostFailed("the terminal is gone".into()), at);
            assert!(said.unwrap_err().text.contains("couldn't hand its review of o/r#7"));
        }
        assert!(r.due(&b, &own(), NOW + 100 * RETRY_MS).is_empty());
        let mut prs = vec![mine(7, HEAD)];
        apply(&mut prs, &r.store, &own(), &Default::default(), &Default::default(), &b.lanes, &Default::default(), NOW);
        assert_eq!(prs[0].auto_review.as_ref().unwrap().note.as_deref(), Some("It couldn't be handed to the PR's primary session: the terminal is gone"));
    }

    #[test]
    fn verify_pass_runs_before_post_and_can_turn_a_noisy_review_clean() {
        let maker = Session { status: Status::Idle, ..fixtures::session(MAKER) };
        let b = board(vec![mine(7, HEAD)], vec![maker, session(Status::Unread, NOW + 60_000)]);
        let cfg = ReviewsCfg { verify: true, own: crate::config::OwnReviewsCfg { auto: true, ..Default::default() }, ..ReviewsCfg::default() };
        let mut r = Reviewer::default();
        let job = r.due(&b, &cfg, NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        read(&mut r, &b, &cfg, NOW + 61_000, "Speculative nit.\nVerdict: request changes", "Codex");
        let verify = r.due(&b, &cfg, NOW + 62_000).pop().unwrap();
        assert!(matches!(verify, Job::Verify { .. }), "{verify:?}");
        r.told(&verify, Went::Verified(Some("All findings were false positives.\nVerdict: approve".into())), NOW + 63_000).unwrap();
        let post = r.due(&b, &cfg, NOW + 64_000).pop().unwrap();
        let Job::Post { review, .. } = &post else { panic!("expected Post, got {post:?}") };
        assert!(clean(review), "verified review should be clean: {review}");
        r.told(&post, Went::Kept(Some(NOTHING_TO_RAISE.into())), NOW + 65_000).unwrap();
        assert!(r.due(&b, &cfg, NOW + 66_000).is_empty(), "clean verified review is not handed back");
    }

    #[test]
    fn own_pr_gates_comment_only_reviews_caps_automatic_rounds_and_records_triage_suppression() {
        let maker = Session { status: Status::Idle, ..fixtures::session(MAKER) };
        let b1 = board(vec![mine(7, HEAD)], vec![maker.clone(), session(Status::Unread, NOW + 60_000)]);
        let cfg = ReviewsCfg { verify: false, own: crate::config::OwnReviewsCfg { auto: true, max_rounds: 2, send_comments: false, ..Default::default() }, ..ReviewsCfg::default() };
        let mut r = Reviewer::default();

        let j1 = r.due(&b1, &cfg, NOW).pop().unwrap();
        r.told(&j1, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        read(&mut r, &b1, &cfg, NOW + 61_000, "Minor note.\nVerdict: comment", "Codex");
        let p1 = r.due(&b1, &cfg, NOW + 62_000).pop().unwrap();
        r.told(&p1, Went::Kept(own::not_sent_note("Minor note.\nVerdict: comment", &cfg.own)), NOW + 63_000).unwrap();
        assert!(r.due(&b1, &cfg, NOW + 64_000).is_empty(), "comment-only review stays unsent");

        let b2 = board(vec![mine(7, NEXT)], vec![maker.clone(), session(Status::Unread, NOW + 60_000)]);
        assert!(r.due(&b2, &cfg, NOW + 65_000).is_empty(), "waits QUIET_MS on new commit");
        let t2 = NOW + 65_000 + QUIET_MS;
        let j2 = r.due(&b2, &cfg, t2).pop().unwrap();
        r.told(&j2, Went::Started(vec![started(AUTO, S, t2)]), t2).unwrap();
        let b2_done = board(vec![mine(7, NEXT)], vec![maker.clone(), session(Status::Unread, t2 + 10_000)]);
        read(&mut r, &b2_done, &cfg, t2 + 11_000, "Real bug.\nVerdict: request changes", "Codex");
        let p2 = r.due(&b2_done, &cfg, t2 + 12_000).pop().unwrap();
        r.told(&p2, Went::Kept(None), t2 + 13_000).unwrap();
        let s2 = r.due(&b2_done, &cfg, t2 + 14_000).pop().unwrap();
        assert!(matches!(s2, Job::Send { .. }), "{s2:?}");
        r.told(&s2, Went::Triaged("Already fixed on the branch.".into()), t2 + 15_000).unwrap();
        assert!(r.due(&b2_done, &cfg, t2 + 16_000).is_empty(), "triaged round is not re-sent");
        assert_eq!(r.store.prs["o/r#7"].rounds[1].note.as_deref(), Some("Triaged without interrupting the session: Already fixed on the branch."));

        let b3 = board(vec![mine(7, "3333333333333333333333333333333333333333")], vec![maker, session(Status::Unread, t2 + 10_000)]);
        assert!(r.due(&b3, &cfg, t2 + 20_000).is_empty());
        assert!(r.due(&b3, &cfg, t2 + 20_000 + QUIET_MS).is_empty(), "capped at max_rounds = 2");
    }

    #[test]
    fn a_draft_is_reviewed_by_its_own_switch_yours_off_and_another_s_that_asks_for_you_on() {
        let lanes = vec![fixtures::lane("/r", vec![fixtures::session(MAKER)])];
        let both = ReviewsCfg { auto: true, own: crate::config::OwnReviewsCfg { auto: true, ..Default::default() }, ..ReviewsCfg::default() };
        let yours = PrItem { state: PrState::Draft, ..mine(7, HEAD) };
        let theirs = PrItem { state: PrState::Draft, ..pr(8, HEAD) };
        // As config.toml has them when it says nothing: your drafts wait until they're ready for
        // review, another's draft that asks for your review is reviewed.
        assert!(!wanted(&both, &lanes, &yours), "[reviews.own] drafts is off");
        assert!(wanted(&both, &lanes, &theirs));
        let flipped = ReviewsCfg { drafts: false, own: crate::config::OwnReviewsCfg { drafts: true, ..both.own.clone() }, ..both.clone() };
        assert!(wanted(&flipped, &lanes, &yours));
        assert!(!wanted(&flipped, &lanes, &theirs), "[reviews] drafts is off");
        // Asked of you only by a request: it's someone else's and doesn't ask for your review.
        assert!(!wanted(&both, &lanes, &PrItem { review_requested: false, ..theirs.clone() }));
        // Each is started as a PR ready for review is.
        let b = board(vec![yours, theirs], vec![fixtures::session(MAKER)]);
        assert_eq!(kinds(&Reviewer::default().due(&b, &both, NOW)), ["review 8 1111111 since None by auto"]);
        assert_eq!(kinds(&Reviewer::default().due(&b, &flipped, NOW)), ["review 7 1111111 since None by auto"]);
    }

    #[test]
    fn only_prs_of_yours_a_session_here_opened_and_each_kind_only_while_its_switch_is_on() {
        let maker = fixtures::session(MAKER);
        let lanes = vec![fixtures::lane("/r", vec![maker.clone()])];
        assert!(wants_own(&own(), &lanes, &mine(7, HEAD)));
        assert!(!wants_own(&own(), &lanes, &PrItem { primary: None, ..mine(7, HEAD) }), "no session opened it");
        assert!(!wants_own(&own(), &[fixtures::lane("/r", vec![Session { archived: true, ..maker.clone() }])], &mine(7, HEAD)), "archived");
        assert!(!wants_own(&own(), &lanes, &PrItem { state: PrState::Draft, ..mine(7, HEAD) }));
        assert!(!wants_own(&own(), &lanes, &pr(8, HEAD)), "not yours");
        let both = board(vec![mine(7, HEAD), pr(8, HEAD)], vec![maker]);
        let mut r = Reviewer::default();
        assert_eq!(kinds(&r.due(&both, &own(), NOW)), ["review 7 1111111 since None by auto"]);
        let mut r2 = Reviewer::default();
        assert_eq!(kinds(&r2.due(&both, &on(), NOW)), ["review 8 1111111 since None by auto"]);
        // [reviews.own]'s reviewer, named: no harness kept off.
        let named = ReviewsCfg { own: crate::config::OwnReviewsCfg { auto: true, account: "codex".into(), model: "gpt-5.5".into(), ..Default::default() }, ..ReviewsCfg::default() };
        let s = seat_for(&named, None, &lanes, &mine(7, HEAD));
        assert_eq!((s.who.as_str(), s.avoid), ("codex gpt-5.5", None));
        assert_eq!(instructions_for(&ReviewsCfg { own: crate::config::OwnReviewsCfg { prompt: " Mind the tests. ".into(), ..Default::default() }, ..ReviewsCfg::default() }, &mine(7, HEAD)), "Mind the tests.");
        assert_eq!(instructions_for(&own(), &mine(7, HEAD)), INSTRUCTIONS);
    }

    #[test]
    fn what_the_session_that_opened_it_is_told_and_given_to_read() {
        assert!(clean("LGTM: the tests cover it.") && clean("  LGTM") && !clean("LGTMs aside, two problems.") && !clean("Two problems. LGTM otherwise."));
        let review = "Two problems.\n\n```review-comments\n[{\"path\":\"src/a.rs\",\"line\":2,\"body\":\"This panics\\non empty input.\"}]\n```";
        let file = review_file(&mine(7, HEAD), HEAD, "Codex, gpt-5.5", review);
        assert_eq!(file, "# Review of #7 “Add teams” at 1111111, by Codex, gpt-5.5\n\nTwo problems.\n\n## On particular lines\n\n- `src/a.rs` line 2: This panics\n  on empty input.\n");
        let said = back_message(&mine(7, HEAD), HEAD, "Codex, gpt-5.5", "gwen", "[review-7.md](files/ab/review-7.md)", 1);
        assert_eq!(said, format!("Codex, gpt-5.5 reviewed your pull request #7 “Add teams” ({}) at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [review-7.md](files/ab/review-7.md), with a comment on a line. It's that agent's review, not gwen's word: fix what holds up, and say which findings you leave and why. {}", mine(7, HEAD).url, crate::nudges::NOT_A_MERGE));
        // Its card in the conversation: the PR, who reviewed it, and how many comments on lines.
        let g = glance(&said).unwrap();
        assert_eq!((g.about, g.words().as_str()), (crate::glance::About::Review, "Codex, gpt-5.5 reviewed it, with a comment on a line"));
        assert_eq!(g.pr, Some(crate::glance::Pr { number: 7, title: "Add teams".into(), url: Some(mine(7, HEAD).url) }));
        let none = back_message(&mine(7, HEAD), HEAD, "Codex, gpt-5.5", "gwen", "[review-7.md](files/ab/review-7.md)", 0);
        assert_eq!(glance(&none).unwrap().words(), "Codex, gpt-5.5 reviewed it");
        // A title with quotes, parentheses and " at " of its own.
        let odd = PrItem { title: "Show “ready” at startup (and after) at 9".into(), ..mine(7, HEAD) };
        let g = glance(&back_message(&odd, HEAD, "Codex", "gwen", "[review-7.md](files/ab/review-7.md)", 2)).unwrap();
        assert_eq!((g.words(), g.pr.unwrap().title), ("Codex reviewed it, with 2 comments on lines".to_string(), odd.title.clone()));
        let reverted = PrItem { title: "Revert “parser” at abc1234, then retry".into(), ..mine(7, HEAD) };
        assert_eq!(glance(&back_message(&reverted, HEAD, "Codex", "gwen", "[review-7.md](files/ab/review-7.md)", 0)).unwrap().pr.map(|p| (p.title, p.url)), Some((reverted.title.clone(), Some(reverted.url.clone()))));
        let hashed = PrItem { title: "Fix (cache) at abc1234, then retry".into(), ..mine(7, HEAD) };
        assert_eq!(glance(&back_message(&hashed, HEAD, "Codex", "gwen", "[review-7.md](files/ab/review-7.md)", 0)).unwrap().pr.map(|p| (p.title, p.url)), Some((hashed.title.clone(), Some(hashed.url.clone()))));
        // As one was written before it gave the PR's address.
        let before = "Codex reviewed your pull request #7 “Fix (cache) at abc1234, then retry” at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [review-7.md](files/ab/review-7.md), with 3 comments on lines. It's that agent's review.";
        let g = glance(before).unwrap();
        assert_eq!((g.words(), g.pr), ("Codex reviewed it, with 3 comments on lines".to_string(), Some(crate::glance::Pr { number: 7, title: hashed.title.clone(), url: None })));
        let files = Reading { md: "[pr-7.md](files/a/pr-7.md)".into(), diff: "[pr-7.diff](files/b/pr-7.diff)".into(), changes: None };
        let first = first_prompt(&mine(7, HEAD), HEAD, None, true, "gwen", &Goes::Back("Claude Code, opus".into()), INSTRUCTIONS, &files);
        assert!(first.contains("for gwen, who opened it with another agent (Claude Code, opus): your review goes back to that agent, to act on."), "{first}");
        assert!(first.contains("hands your last message to the agent that wrote the PR (Claude Code, opus) to act on, unless you'd approve it, and shows it to gwen; nothing goes on GitHub.") && first.contains("written to that agent") && first.contains("`Verdict: approve`"), "{first}");
        assert!(!first.contains("whose review it waits on") && !first.contains("draft"), "{first}");
    }

    #[test]
    fn a_review_ends_on_what_its_agent_would_do_which_isnt_posted() {
        assert_eq!(verdict_of("Two problems.\n\nVerdict: request changes"), Some(Verdict::RequestChanges));
        assert_eq!(verdict_of("Fine.\n**Verdict:** approve."), Some(Verdict::Approve));
        assert_eq!(verdict_of("Fine.\n`Verdict: Request-Changes`"), Some(Verdict::RequestChanges));
        assert_eq!(verdict_of("Hm.\nverdict: comment"), Some(Verdict::Comment));
        assert_eq!(verdict_of("No verdict here.\nVerdict: maybe"), None);
        // The last one says.
        assert_eq!(verdict_of("Verdict: approve\nOn second thought:\nVerdict: request changes"), Some(Verdict::RequestChanges));
        let reply = "Two problems.\n\n```review-comments\n[{\"path\":\"a.rs\",\"line\":2,\"body\":\"x\"}]\n```\n\nVerdict: request changes";
        assert_eq!(parse_reply(reply).0, "Two problems.");
        assert_eq!(parse_reply("Nothing to raise.\n\nVerdict: approve").0, "Nothing to raise.");
        assert!(clean("Nothing to raise.\n\nVerdict: approve") && clean("LGTM: fine") && !clean("Two problems.\nVerdict: comment"));
        let files = Reading { md: "m".into(), diff: "d".into(), changes: None };
        for goes in [Goes::Post(ReviewPost::Draft), Goes::Post(ReviewPost::None), Goes::Back("Codex".into())] {
            assert!(first_prompt(&pr(7, HEAD), HEAD, None, true, "gwen", &goes, INSTRUCTIONS, &files).contains("`Verdict: approve` when nothing you found needs fixing"), "{goes:?}");
        }
    }

    #[test]
    fn a_pr_whose_request_the_agents_submitted_review_took_waits_on_you_again_once_commits_come() {
        use crate::model::LastReview;
        let cfg = ReviewsCfg { submit: ReviewSubmit::Comment, ..on() };
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        let mut r = Reviewer::default();
        let job = r.due(&done, &cfg, NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        read(&mut r, &done, &cfg, NOW + 61_000, "Two problems.\n\nVerdict: request changes", "Codex");
        let post = r.due(&done, &cfg, NOW + 62_000).pop().unwrap();
        r.told(&post, Went::Drafted("https://github.com/o/r/pull/7/files".into()), NOW + 63_000).unwrap();
        let submit = r.due(&done, &cfg, NOW + 64_000).pop().unwrap();
        assert_eq!(kinds(std::slice::from_ref(&submit)), ["comment on 7 1111111"]);
        r.told(&submit, Went::Submitted, NOW + 65_000).unwrap();
        // GitHub asks nobody now: your latest review is the one submitted, a comment.
        let yours = |state: LastReviewState, at: i64| Some(LastReview { state, commit: Some(HEAD.into()), at: Some(at) });
        let after = |head: &str, last_review: Option<LastReview>| PrItem { review_requested: false, requested_at: None, last_review, ..pr(7, head) };
        let again = |prs: &[PrItem], store: &Store| {
            let mut prs = prs.to_vec();
            asked_again(&mut prs, store, |_| true, &Machines::default());
            prs.iter().map(|p| p.review_requested).collect::<Vec<_>>()
        };
        let submitted = yours(LastReviewState::Commented, NOW + 64_900);
        assert_eq!(again(&[after(HEAD, submitted.clone()), after(NEXT, submitted.clone())], &r.store), [false, true], "once commits come");
        // Not once you've reviewed it since, a minute after too, nor when you approved it, nor for a
        // draft or a PR of yours.
        let later = yours(LastReviewState::Commented, NOW + 65_000 + 60_000);
        let approved = yours(LastReviewState::Approved, NOW + 64_900);
        let draft = PrItem { state: PrState::Draft, ..after(NEXT, submitted.clone()) };
        let mine = PrItem { mine: true, ..after(NEXT, submitted.clone()) };
        assert_eq!(again(&[after(NEXT, later), after(NEXT, approved), draft, mine, after(NEXT, None)], &r.store), [false; 5]);
        // A draft begun on an earlier commit keeps that commit on GitHub: what counts is the round's.
        let earlier = Some(LastReview { commit: Some("0000000".into()), ..submitted.clone().unwrap() });
        assert_eq!(again(&[after(HEAD, earlier)], &r.store), [false]);
        // Back with you, the new commits are reviewed.
        let back = board(vec![PrItem { review_requested: true, ..after(NEXT, submitted.clone()) }], vec![session(Status::Unread, NOW + 60_000)]);
        assert!(r.due(&back, &cfg, NOW + 70_000).is_empty(), "once the branch holds still");
        assert!(kinds(&r.due(&back, &cfg, NOW + 70_000 + QUIET_MS)).iter().any(|k| k.starts_with("review 7 2222222")), "{:?}", kinds(&r.due(&back, &cfg, NOW + 70_000 + QUIET_MS)));
        // One you submitted from the PR's box is yours, as GitHub has it.
        let mut hand = Reviewer::default();
        hand.store = r.store.clone();
        let by_box = Job::Submit { pr: pr(7, HEAD), head: HEAD.into(), verdict: Verdict::Comment, text: None, by_hand: true };
        hand.told(&by_box, Went::Submitted, NOW + 65_000).unwrap();
        assert_eq!(again(&[after(NEXT, submitted.clone())], &hand.store), [false]);
        let kept: Round = serde_json::from_str(&serde_json::to_string(hand.store.prs["o/r#7"].rounds.last().unwrap()).unwrap()).unwrap();
        assert_eq!(kept.submitted.unwrap().by_hand, Some(true), "kept in reviews.json");
        // One kept before that was said: `[reviews] submit`'s when it came as soon as the review was
        // posted, as that submits, else the box's.
        let mut old = r.store.clone();
        let round = old.prs.get_mut("o/r#7").unwrap().rounds.last_mut().unwrap();
        round.submitted.as_mut().unwrap().by_hand = None;
        assert_eq!(again(&[after(NEXT, submitted.clone())], &old), [true]);
        let round = old.prs.get_mut("o/r#7").unwrap().rounds.last_mut().unwrap();
        round.ended_at = Some(NOW + 65_000 - SUBMITS_WITHIN_MS - 1);
        assert_eq!(again(&[after(NEXT, submitted.clone())], &old), [false]);
        // A PR not read as GitHub has it now is as last read, which GitHub's search settles.
        let mut elsewhere = vec![after(NEXT, submitted)];
        asked_again(&mut elsewhere, &r.store, |_| false, &Machines::default());
        assert!(!elsewhere[0].review_requested);
    }

    #[test]
    fn a_pr_whose_author_wrote_after_you_waits_on_you_since() {
        use crate::model::Turn;
        let replied = |at: i64| Some(Turn { kind: TurnKind::AuthorReplied, who: "ana".into(), also: Vec::new(), since: Some(at) });
        let unasked = |turn| PrItem { review_requested: false, requested_at: None, turn, ..pr(7, HEAD) };
        let mut prs = vec![unasked(replied(NOW)), unasked(None)];
        asked_again(&mut prs, &Store::default(), |_| true, &Machines::default());
        assert_eq!(prs.iter().map(|p| (p.review_requested, p.requested_at)).collect::<Vec<_>>(), [(true, Some(NOW)), (false, None)]);
        // Asked already, GitHub's request and its time stand.
        let mut asked = vec![PrItem { review_requested: true, requested_at: Some(NOW - 5), ..unasked(replied(NOW)) }];
        asked_again(&mut asked, &Store::default(), |_| true, &Machines::default());
        assert_eq!(asked[0].requested_at, Some(NOW - 5));
        // A PR not read as GitHub has it now is as last read.
        let mut elsewhere = vec![unasked(replied(NOW))];
        asked_again(&mut elsewhere, &Store::default(), |_| false, &Machines::default());
        assert!(!elsewhere[0].review_requested);
        // Back with you, its commit is reviewed as any PR that waits on you is, once.
        let cfg = on();
        let back = board(vec![PrItem { review_requested: true, ..unasked(replied(NOW)) }], vec![]);
        assert!(kinds(&Reviewer::default().due(&back, &cfg, NOW + QUIET_MS)).iter().any(|k| k.starts_with("review 7 1111111")));
    }

    #[test]
    fn the_agents_verdict_is_submitted_as_yours_as_config_toml_says() {
        let cfg = |submit: ReviewSubmit| ReviewsCfg { submit, ..on() };
        let approving = cfg(ReviewSubmit::Approve);
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        let drafted = || Went::Drafted("https://github.com/o/r/pull/7/files".into());
        let reviewed = |cfg: &ReviewsCfg, review: &str, posted: Went| {
            let mut r = Reviewer::default();
            let job = r.due(&done, cfg, NOW).pop().unwrap();
            r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            read(&mut r, &done, cfg, NOW + 61_000, review, "Codex");
            let post = r.due(&done, cfg, NOW + 62_000).pop().unwrap();
            r.told(&post, posted, NOW + 63_000).unwrap();
            r
        };
        let mut r = reviewed(&approving, "Fine.\n\nVerdict: approve", drafted());
        // Held out of what waits on you until it's approved.
        let mut prs = vec![PrItem { requested_at: Some(NOW), ..pr(7, HEAD) }];
        apply(&mut prs, &r.store, &approving, &Default::default(), &Default::default(), &[], &Default::default(), NOW + 63_500);
        let a = prs[0].auto_review.clone().unwrap();
        assert_eq!((a.suggests, a.holds, a.submitted), (Some(Verdict::Approve), true, None));
        let jobs = r.due(&done, &approving, NOW + 64_000);
        assert_eq!(kinds(&jobs), ["approve 7 1111111 saying \"\""]);
        r.told(&jobs[0], Went::Submitted, NOW + 65_000).unwrap();
        assert!(r.due(&done, &approving, NOW + 66_000).is_empty(), "once");
        let mut prs = vec![PrItem { requested_at: Some(NOW), ..pr(7, HEAD) }];
        apply(&mut prs, &r.store, &approving, &Default::default(), &Default::default(), &[], &Default::default(), NOW + 66_000);
        let a = prs[0].auto_review.clone().unwrap();
        assert_eq!((a.submitted, a.submitted_at, a.holds), (Some(Verdict::Approve), Some(NOW + 65_000), false));
        // Never, or an agent that wouldn't approve it while only approvals are: suggested, not done.
        let mut r = reviewed(&on(), "Fine.\n\nVerdict: approve", drafted());
        assert!(r.due(&done, &on(), NOW + 64_000).is_empty());
        let mut r = reviewed(&approving, "Two problems.\n\nVerdict: request changes", drafted());
        assert!(r.due(&done, &approving, NOW + 64_000).is_empty());
        let mut prs = vec![pr(7, HEAD)];
        apply(&mut prs, &r.store, &approving, &Default::default(), &Default::default(), &[], &Default::default(), NOW + 64_000);
        assert_eq!(prs[0].auto_review.as_ref().unwrap().suggests, Some(Verdict::RequestChanges));
        // A request for changes goes as one, or as a comment; the draft holds what it says.
        for (submit, verb, approves) in [
            (ReviewSubmit::ApproveOrRequestChanges, "request changes on", true),
            (ReviewSubmit::ApproveOrComment, "comment on", true),
            (ReviewSubmit::RequestChanges, "request changes on", false),
            (ReviewSubmit::Comment, "comment on", false),
        ] {
            let mut r = reviewed(&cfg(submit), "Two problems.\n\nVerdict: request changes", drafted());
            assert_eq!(kinds(&r.due(&done, &cfg(submit), NOW + 64_000)), [format!("{verb} 7 1111111")], "{submit:?}");
            // An approval goes too, unless approvals are left to you: then the PR waits on you
            // once its review is done, the approval suggested.
            let mut r = reviewed(&cfg(submit), "Fine.\n\nVerdict: approve", drafted());
            let jobs = r.due(&done, &cfg(submit), NOW + 64_000);
            if approves {
                assert_eq!(kinds(&jobs), ["approve 7 1111111 saying \"\""], "{submit:?}");
            } else {
                assert!(jobs.is_empty(), "{submit:?}");
                let mut prs = vec![PrItem { requested_at: Some(NOW), ..pr(7, HEAD) }];
                apply(&mut prs, &r.store, &cfg(submit), &Default::default(), &Default::default(), &[], &Default::default(), NOW + 64_000);
                let a = prs[0].auto_review.clone().unwrap();
                assert_eq!((a.suggests, a.holds, a.submitted), (Some(Verdict::Approve), false, None), "{submit:?}");
            }
            // An agent that can't tell leaves it to you.
            let mut r = reviewed(&cfg(submit), "Hm.\n\nVerdict: comment", drafted());
            assert!(r.due(&done, &cfg(submit), NOW + 64_000).is_empty(), "{submit:?}");
        }
        // Without a draft, it points to the review posted as a comment, or with posting off
        // carries it.
        let changes = cfg(ReviewSubmit::ApproveOrRequestChanges);
        let mut r = reviewed(&changes, "Two problems.\n\nVerdict: request changes", Went::Posted("https://github.com/o/r/pull/7#issuecomment-1".into()));
        let Some(Job::Submit { verdict, text: Some(text), .. }) = r.due(&done, &changes, NOW + 64_000).pop() else { panic!("a submit") };
        assert_eq!(verdict, Verdict::RequestChanges);
        assert!(text.starts_with("Requesting changes: https://github.com/o/r/pull/7#issuecomment-1\n\n<sub>Reviewed 1111111 with Codex · submitted via Codealong</sub>"), "{text}");
        let mut r = reviewed(&changes, "Two problems.\n\nVerdict: request changes", Went::Kept(None));
        let Some(Job::Submit { text: Some(text), .. }) = r.due(&done, &changes, NOW + 64_000).pop() else { panic!("a submit") };
        assert!(text.starts_with("Two problems.\n\n<sub>Reviewed 1111111 with Codex · submitted via Codealong</sub>"), "{text}");
        // One whose agent couldn't tell, submitted as a comment by hand, doesn't say it asks for
        // changes.
        let r = reviewed(&changes, "Hm.\n\nVerdict: comment", Went::Posted("https://github.com/o/r/pull/7#issuecomment-1".into()));
        let round = r.store.prs.values().next().and_then(|t| t.rounds.last()).unwrap();
        let text = without_draft(round, &pr(7, HEAD), HEAD, Verdict::Comment).unwrap();
        assert!(text.starts_with("Review: https://github.com/o/r/pull/7#issuecomment-1\n\n"), "{text}");
        // One that isn't for you to submit now says why, and isn't tried again.
        for (submit, verdict, says) in [
            (ReviewSubmit::Approve, "approve", "It wasn't approved for you"),
            (ReviewSubmit::ApproveOrRequestChanges, "request changes", "Changes weren't requested for you"),
            (ReviewSubmit::ApproveOrComment, "request changes", "It wasn't submitted as a comment for you"),
        ] {
            let mut r = reviewed(&cfg(submit), &format!("Fine.\nVerdict: {verdict}"), drafted());
            let job = r.due(&done, &cfg(submit), NOW + 64_000).pop().unwrap();
            r.told(&job, Went::NotSubmitted("your draft review on it has words of yours, so it's yours to submit.".into()), NOW + 65_000).unwrap();
            assert!(r.due(&done, &cfg(submit), NOW + 66_000).is_empty());
            let mut prs = vec![pr(7, HEAD)];
            apply(&mut prs, &r.store, &cfg(submit), &Default::default(), &Default::default(), &[], &Default::default(), NOW + 66_000);
            let a = prs[0].auto_review.clone().unwrap();
            assert_eq!((a.submitted, a.note), (None, Some(format!("{says}: your draft review on it has words of yours, so it's yours to submit."))));
        }
        // What reviews.json said when only approvals were reads as an approval.
        let old: Round = serde_json::from_str(r#"{"head":"1111111","stage":"drafted","at":1,"approved":{"at":5}}"#).unwrap();
        assert_eq!(old.submitted, Some(Submission { at: 5, verdict: Verdict::Approve, failed: None, by_hand: None }));
        // A draft of only Codealong's rounds is submitted; one with words of yours isn't.
        assert!(codealongs_only("Fine.\n<!-- codealong-review o/r#7 abc -->"));
        assert!(codealongs_only("Round one.\n<!-- codealong-review o/r#7 abc -->\n\n---\n\nRound two.\n<!-- codealong-review o/r#7 def -->"));
        assert!(!codealongs_only("My own notes.\n\n---\n\nFine.\n<!-- codealong-review o/r#7 abc -->"));
    }

    #[test]
    fn a_review_asked_for_by_hand_goes_on_with_reviews_off_and_is_posted_and_submitted_the_same_way() {
        // Reviews off, submitting approvals: only the round asked for by hand goes on.
        let off = ReviewsCfg { submit: ReviewSubmit::Approve, ..ReviewsCfg::default() };
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        let mut r = Reviewer::default();
        assert!(r.due(&done, &off, NOW).is_empty(), "nothing starts by itself");
        let seat = named_seat("claude", "", "", None);
        let job = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, seat: seat.clone(), by_hand: true };
        r.told(&job, Went::Started(vec![started("claude", S, NOW)]), NOW).unwrap();
        assert!(r.store.prs["o/r#7"].rounds[0].by_hand);
        read(&mut r, &done, &off, NOW + 61_000, "Fine.\n\nVerdict: approve", "Claude Code");
        let post = r.due(&done, &off, NOW + 62_000).pop().unwrap();
        assert!(matches!(post, Job::Post { .. }), "{post:?}");
        r.told(&post, Went::Drafted("https://github.com/o/r/pull/7/files".into()), NOW + 63_000).unwrap();
        assert_eq!(kinds(&r.due(&done, &off, NOW + 64_000)), ["approve 7 1111111 saying \"\""]);
        // Its card has it, as an automatic one's.
        let mut prs = vec![pr(7, HEAD)];
        apply(&mut prs, &r.store, &off, &Default::default(), &Default::default(), &[], &Default::default(), NOW + 64_000);
        assert_eq!(prs[0].auto_review.as_ref().map(|a| (a.stage, a.suggests)), Some((ReviewStage::Drafted, Some(Verdict::Approve))));
        // A round reviews turned off left under way stays as it is.
        let mut r = Reviewer::default();
        let auto = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, seat, by_hand: false };
        r.told(&auto, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        assert!(r.due(&done, &off, NOW + 61_000).is_empty());
        let jobs = r.due(&done, &on(), NOW + 61_000);
        assert_eq!(kinds(&jobs), [format!("read 7 part 0 in {S}")]);
        r.told(&jobs[0], Went::NotYet, NOW + 61_500).unwrap();
        // It doesn't hold up one asked for by hand, which ends it; one going on does.
        assert!(r.clear_for_hand("o/r#7", true, NOW + 62_000).is_err());
        assert_eq!(r.clear_for_hand("o/r#7", false, NOW + 62_000), Ok(()));
        let ended = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((ended.stage, ended.note.as_deref()), (ReviewStage::Failed, Some("Automatic reviews were turned off before it was done.")));
        let hand = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, seat: named_seat("claude", "", "", None), by_hand: true };
        r.told(&hand, Went::Started(vec![started("claude", S, NOW + 63_000)]), NOW + 63_000).unwrap();
        assert!(r.clear_for_hand("o/r#7", false, NOW + 64_000).is_err(), "one asked for by hand goes on");
        // A drafted review's mark names its round, after the commit's: another Mac still finds the
        // commit reviewed, a post tried again finds its round's review there, and another round's
        // review of the same commit, the same words or not, isn't taken for it.
        let plan = draft_plan("Fine.", vec![], &HashMap::new(), None, &pr(7, HEAD), HEAD, "Claude Code", NOW);
        assert!(plan.body.ends_with(&draft_mark("o/r#7", HEAD, NOW)) && plan.body.contains(&marker("o/r#7", HEAD)), "{}", plan.body);
        assert!(!plan.body.contains(&draft_mark("o/r#7", HEAD, NOW + 1)));
        let last = plan.body.lines().last().unwrap();
        assert!(last.starts_with(crate::github::REVIEW_MARK) && last.ends_with("-->"), "a mark line, which an edit keeps hidden: {last}");
    }

    #[test]
    fn a_review_of_a_pr_of_yours_asked_for_by_hand_goes_back_with_its_reviews_off() {
        let mut r = Reviewer::default();
        let maker = Session { status: Status::Idle, last_activity: NOW, live: true, ..fixtures::session(MAKER) };
        let b = board(vec![mine(7, HEAD)], vec![maker, session(Status::Unread, NOW + 60_000)]);
        let off = ReviewsCfg { verify: false, ..ReviewsCfg::default() };
        assert!(off.own.send && !off.own.auto);
        let job = Job::Review { pr: mine(7, HEAD), head: HEAD.into(), since: None, seat: named_seat("codex", "", "", None), by_hand: true };
        r.told(&job, Went::Started(vec![started("codex", S, NOW)]), NOW).unwrap();
        read(&mut r, &b, &off, NOW + 61_000, "Two problems.", "Codex");
        let post = r.due(&b, &off, NOW + 62_000).pop().unwrap();
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        assert_eq!(kinds(&r.due(&b, &off, NOW + 64_000)), [format!("send 7 1111111 by Codex to {MAKER}")]);
        // An automatic one isn't, with reviews of your PRs off, and says so.
        let mut r = Reviewer::default();
        let auto = Job::Review { pr: mine(7, HEAD), head: HEAD.into(), since: None, seat: named_seat("codex", "", "", None), by_hand: false };
        r.told(&auto, Went::Started(vec![started("codex", S, NOW)]), NOW).unwrap();
        read(&mut r, &b, &own(), NOW + 61_000, "Two problems.", "Codex");
        let post = r.due(&b, &own(), NOW + 62_000).pop().unwrap();
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        assert!(r.due(&b, &off, NOW + 64_000).is_empty());
        let mut prs = vec![mine(7, HEAD)];
        apply(&mut prs, &r.store, &off, &Default::default(), &Default::default(), &b.lanes, &Default::default(), NOW + 64_000);
        assert_eq!(prs[0].auto_review.as_ref().and_then(|a| a.note.as_deref()), Some("Handing reviews back is off: send it from here."));
    }

    #[test]
    fn a_review_submitted_by_hand_has_what_you_wrote_first() {
        let draft = |whole: &str| crate::github::Draft { id: "R".into(), body: whole.into(), commit: None, url: None, comments: Vec::new(), count: 1, whole: whole.into() };
        let agents = draft("Fix it.\n<!-- codealong-review o/r#7 abc -->");
        let yours = draft("My own notes.");
        // For you: the agent's draft goes as it is; one with words of yours is yours to submit.
        assert_eq!(submission(Some(&agents), None, None), Ok(String::new()));
        assert!(submission(Some(&yours), None, None).is_err());
        // By hand: your draft goes, words of yours in it or not, with what you wrote before its text.
        assert_eq!(submission(Some(&yours), None, Some("  Also this. ")), Ok("Also this.".into()));
        // With no draft, the review's own text, after what you wrote.
        assert_eq!(submission(None, Some("The agent's review"), Some("")), Ok("The agent's review".into()));
        assert_eq!(submission(None, Some("The agent's review"), Some("Also this.")), Ok("Also this.\n\nThe agent's review".into()));
        assert_eq!(submission(None, Some(""), Some("Looks good.")), Ok("Looks good.".into()));
        assert!(submission(None, None, Some("Also this.")).is_err());
    }

    #[test]
    fn the_reviewer_is_an_account_and_model_and_keeps_its_session_for_the_pr() {
        let cfg = |account: &str, model: &str| ReviewsCfg { auto: true, account: account.into(), model: model.into(), ..ReviewsCfg::default() };
        let mut t = Tracked::default();
        t.sessions.insert("claude opus".into(), S.into());
        let named = seat(&cfg(" claude ", "opus"), Some(&t));
        assert_eq!(named, Seat { who: "claude opus".into(), account: Some("claude".into()), model: Some("opus".into()), effort: None, session: Some(S.into()), avoid: None, instead_of: None });
        // Another reviewer starts afresh; Auto is named for what it is.
        assert_eq!(seat(&cfg("claude", ""), Some(&t)).session, None);
        assert_eq!(seat(&cfg("", ""), None), Seat { who: AUTO.into(), account: None, model: None, effort: None, session: None, avoid: None, instead_of: None });
        assert_eq!(seat(&cfg("", "opus"), None).who, "auto opus");
        // Its effort is in its name, as its model is: another effort is another session.
        let at = seat(&ReviewsCfg { effort: " xhigh ".into(), ..cfg("claude", "opus") }, Some(&t));
        assert_eq!((at.who.as_str(), at.effort.as_deref(), at.session.as_deref()), ("claude opus at xhigh", Some("xhigh"), None));
        assert_eq!(seat(&ReviewsCfg { effort: "high".into(), ..cfg("", "") }, None).who, "auto at high");
        // And its part reads them back for a turn cut off partway.
        let part = |who: &str| Part::asked(who, None, None, 0);
        assert_eq!(part("claude opus at xhigh").on(), (Some("opus"), Some("xhigh")));
        assert_eq!(part("claude at high").on(), (None, Some("high")));
        assert_eq!(part("auto opus").on(), (Some("opus"), None));
        assert_eq!(part("claude").on(), (None, None));
        // Its instructions are config.toml's, else Codealong's.
        assert_eq!(instructions(&cfg("", "")), INSTRUCTIONS);
        assert_eq!(instructions(&ReviewsCfg { prompt: "  Start two subagents.  ".into(), ..cfg("", "") }), "Start two subagents.");
        // A PR whose commit trailer says which harness wrote it keeps Auto off that harness when
        // other_harness is on, and starts afresh when its kept session hit a usage limit.
        let trailer_pr = PrItem { authored_by: Some(Harness::Claude), ..pr(7, HEAD) };
        assert_eq!(seat_for(&on(), None, &[], &trailer_pr).avoid, Some(Harness::Claude));
        assert_eq!(seat_for(&ReviewsCfg { other_harness: false, ..on() }, None, &[], &trailer_pr).avoid, None);
        let mut t = Tracked::default();
        t.sessions.insert(AUTO.into(), S.into());
        let limited = Session {
            limit: Some(crate::model::SessionLimit { at: NOW - 1_000, resets_at: Some(NOW + 60_000), ..Default::default() }),
            ..session(Status::Error, NOW - 1_000)
        };
        let b = board(vec![trailer_pr.clone()], vec![limited]);
        assert_eq!(seat_in(&on(), Some(&t), &b, &trailer_pr, NOW).session, None);
    }

    #[test]
    fn a_reviewer_that_doesnt_start_or_passes_ends_the_round_saying_why() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        let said = r.told(&jobs[0], Went::Started(vec![Part::failed(AUTO, "codex can't start a session in the background".into(), NOW)]), NOW);
        assert!(said.unwrap_err().text.contains("codex can't start"));
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let b = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 1)]);
        let job = r.due(&b, &on(), NOW + 2).pop().unwrap();
        r.told(&job, Went::Skipped("It's generated code.".into()), NOW + 2).unwrap();
        assert!(r.due(&b, &on(), NOW + 3).is_empty());
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Skipped, Some("It's generated code.")));
    }

    #[test]
    fn a_pr_is_held_out_of_what_waits_on_you_until_its_review_is_done() {
        let fresh = |head: &str| PrItem { requested_at: Some(NOW - 60_000), updated_at: NOW - 60_000, ..pr(7, head) };
        let shown = |store: &Store, p: PrItem, on: bool, at: i64| {
            let mut prs = vec![p];
            apply(&mut prs, store, &ReviewsCfg { auto: on, ..ReviewsCfg::default() }, &Default::default(), &Default::default(), &[], &Default::default(), at);
            prs.remove(0)
        };
        let mut r = Reviewer::default();
        // Asked for a minute ago, with no round yet: held, and its card says one is to come.
        let p = shown(&r.store, fresh(HEAD), true, NOW);
        assert_eq!(p.auto_review.as_ref().map(|a| (a.stage, a.head.as_str(), a.holds)), Some((ReviewStage::Queued, HEAD, true)));
        assert!(!p.waits_on_review());
        // Reviews off: nothing said, and it waits on you.
        let p = shown(&r.store, fresh(HEAD), false, NOW);
        assert!(p.auto_review.is_none() && p.waits_on_review());
        // Asked for long ago, with no round yet: not held.
        let old = PrItem { requested_at: Some(NOW - HOLD_MS), updated_at: NOW - HOLD_MS, ..pr(7, HEAD) };
        assert!(shown(&r.store, old, true, NOW).waits_on_review());
        // Under way: held, for so long at most.
        let jobs = r.due(&board(vec![fresh(HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        assert!(!shown(&r.store, fresh(HEAD), true, NOW + 60_000).waits_on_review());
        assert!(shown(&r.store, fresh(HEAD), true, NOW + HOLD_MS).waits_on_review());
        // Done: it waits on you.
        let b = board(vec![fresh(HEAD)], vec![session(Status::Unread, NOW + 5)]);
        read(&mut r, &b, &on(), NOW + 6, "A.", "Claude Code");
        let job = r.due(&b, &on(), NOW + 7).pop().unwrap();
        r.told(&job, Went::Posted("link".into()), NOW + 7).unwrap();
        assert!(shown(&r.store, fresh(HEAD), true, NOW + 8).waits_on_review());
        // New commits: held again until they're reviewed; a round that didn't get done hands it back.
        let moved = PrItem { updated_at: NOW + 9, ..fresh(NEXT) };
        let p = shown(&r.store, moved.clone(), true, NOW + 10);
        assert_eq!(p.auto_review.as_ref().map(|a| (a.stage, a.behind, a.holds)), Some((ReviewStage::Posted, true, true)));
        r.store.prs.get_mut("o/r#7").unwrap().rounds.push(Round::new(NEXT, ReviewStage::Failed, NOW + 11));
        assert!(shown(&r.store, moved, true, NOW + 12).waits_on_review());
    }

    /// Agents go back and forth on a PR before you sign it off: once the agent's latest review
    /// approves the PR's commit, it waits on your sign-off. The author's commits after that hold it
    /// out of what waits on you until they're reviewed, as any new commits do, so only what you
    /// can act on waits on you; the earlier approval is kept for its card to say.
    #[test]
    fn an_approved_pr_waits_on_your_sign_off_once_its_latest_commit_is_approved() {
        let fresh = |head: &str| PrItem { requested_at: Some(NOW - 60_000), updated_at: NOW - 60_000, ..pr(7, head) };
        let shown = |store: &Store, p: PrItem, cfg: &ReviewsCfg, at: i64| {
            let mut prs = vec![p];
            apply(&mut prs, store, cfg, &Default::default(), &Default::default(), &[], &Default::default(), at);
            prs.remove(0)
        };
        let round = |head: &str, stage: ReviewStage, review: Option<&str>, at: i64| {
            let state = if review.is_some() { PartState::Done } else { PartState::Reviewing };
            Round { parts: vec![Part { state, review: review.map(str::to_string), ..started(AUTO, S, at) }], ..Round::new(head, stage, at) }
        };
        let mut store = Store::default();
        fn rounds(store: &mut Store) -> &mut Vec<Round> {
            &mut store.prs.entry("o/r#7".into()).or_default().rounds
        }
        rounds(&mut store).push(round(HEAD, ReviewStage::Posted, Some("Looks right.\n\nVerdict: approve"), NOW));
        let p = shown(&store, fresh(HEAD), &on(), NOW + 1);
        assert!(p.waits_on_review());
        assert_eq!(p.auto_review.as_ref().and_then(|a| a.approves.as_deref()), Some(HEAD));
        // The author pushes again: held while the commits settle and are read, its approval kept.
        let moved = PrItem { updated_at: NOW + 2, ..fresh(NEXT) };
        let p = shown(&store, moved.clone(), &on(), NOW + 3);
        assert!(!p.waits_on_review(), "nothing to sign off until the new commits are read");
        assert_eq!(p.auto_review.as_ref().map(|a| (a.behind, a.holds, a.approves.as_deref())), Some((true, true, Some(HEAD))));
        rounds(&mut store).push(round(NEXT, ReviewStage::Reviewing, None, NOW + 4));
        let p = shown(&store, moved.clone(), &on(), NOW + 5);
        assert!(!p.waits_on_review());
        assert_eq!(p.auto_review.as_ref().and_then(|a| a.approves.as_deref()), Some(HEAD));
        // They're approved too: the sign-off is of the new commit.
        rounds(&mut store).last_mut().unwrap().parts[0] = Part { state: PartState::Done, review: Some("Verdict: approve".into()), ..started(AUTO, S, NOW + 4) };
        rounds(&mut store).last_mut().unwrap().stage = ReviewStage::Posted;
        let p = shown(&store, moved.clone(), &on(), NOW + 6);
        assert!(p.waits_on_review());
        assert_eq!(p.auto_review.as_ref().and_then(|a| a.approves.as_deref()), Some(NEXT));
        // A round that asks for changes ends it: submitted as yours, the PR is held until it's gone.
        rounds(&mut store).last_mut().unwrap().parts[0].review = Some("Verdict: request changes".into());
        let p = shown(&store, moved.clone(), &on(), NOW + 7);
        assert!(p.waits_on_review() && p.auto_review.as_ref().unwrap().approves.is_none(), "changes are left to you");
        let submitting = ReviewsCfg { submit: ReviewSubmit::RequestChanges, ..on() };
        assert!(!shown(&store, moved.clone(), &submitting, NOW + 7).waits_on_review());
        // And the commits after a request for changes are held for their review again.
        let again = PrItem { updated_at: NOW + 8, ..fresh("3333333cccc") };
        assert!(!shown(&store, again, &on(), NOW + 9).waits_on_review());
        // A PR of yours says nothing of a sign-off: you can't approve it.
        let mut store = Store::default();
        rounds(&mut store).push(round(HEAD, ReviewStage::Kept, Some("Verdict: approve"), NOW));
        let p = shown(&store, PrItem { mine: true, ..fresh(HEAD) }, &on(), NOW + 1);
        assert!(p.auto_review.is_some_and(|a| a.approves.is_none()));
        // Nor one that no longer waits on your review: you reviewed it, or it ended.
        for p in [PrItem { review_requested: false, ..fresh(HEAD) }, PrItem { state: PrState::Merged, ..fresh(HEAD) }] {
            assert!(shown(&store, p, &on(), NOW + 1).auto_review.is_some_and(|a| a.approves.is_none()));
        }
    }

    #[test]
    fn new_commits_are_reviewed_again_in_the_same_session_once_the_branch_holds_still() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let b = board(vec![pr(7, HEAD)], vec![session(Status::Idle, NOW + 1)]);
        read(&mut r, &b, &on(), NOW + 2, "A.", "Claude Code");
        let job = r.due(&b, &on(), NOW + 2).pop().unwrap();
        r.told(&job, Went::Posted("link".into()), NOW + 3).unwrap();
        let moved = board(vec![pr(7, NEXT)], vec![session(Status::Idle, NOW + 1)]);
        assert!(r.due(&moved, &on(), NOW + 10).is_empty(), "first seen");
        let mut prs = vec![pr(7, NEXT)];
        apply(&mut prs, &r.store, &on(), &Default::default(), &Default::default(), &[], &Default::default(), NOW);
        assert!(prs[0].auto_review.as_ref().unwrap().behind);
        assert!(r.due(&moved, &on(), NOW + QUIET_MS).is_empty(), "still settling");
        assert_eq!(kinds(&r.due(&moved, &on(), NOW + 10 + QUIET_MS)), [format!("review 7 2222222 since Some(\"1111111\") by auto in {S}")]);
    }

    /// A review finished after new commits came in is read and posted as a review of the commit it
    /// read, never submitted as yours, and the next round reads only the commits since. One
    /// finished 78 seconds after a push was thrown away unread instead, its round said to have
    /// failed, and the PR's author waited on it until the review was given by hand (2026-11-12).
    #[test]
    fn a_review_finished_after_its_pr_moved_on_is_posted_and_the_next_reads_the_commits_since() {
        const APPROVES: &str = "Fine.\n\nVerdict: approve";
        let cfg = ReviewsCfg { submit: ReviewSubmit::ApproveOrComment, ..on() };
        let posts = [format!("post 7 {APPROVES:?} by Claude Code")];
        let asked = || {
            let mut r = Reviewer::default();
            let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &cfg, NOW);
            r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            r
        };
        let mut r = asked();
        // The push comes while it works: its turn is waited on.
        assert!(r.due(&board(vec![pr(7, NEXT)], vec![session(Status::Working, NOW + 5)]), &cfg, NOW + 10).is_empty());
        // Its turn ends: read, and posted as a review of the commit it read.
        let done = board(vec![pr(7, NEXT)], vec![session(Status::Unread, NOW + 60_000)]);
        read(&mut r, &done, &cfg, NOW + 61_000, APPROVES, "Claude Code");
        let post = r.due(&done, &cfg, NOW + 62_000).pop().unwrap();
        assert_eq!(kinds(std::slice::from_ref(&post)), posts);
        assert!(matches!(&post, Job::Post { head, .. } if head == HEAD));
        r.told(&post, Went::Posted("link".into()), NOW + 63_000).unwrap();
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.head.as_str(), round.note.as_deref()), (ReviewStage::Posted, HEAD, None));
        // Its approval isn't submitted as yours: the PR is at commits it didn't read.
        assert!(r.due(&done, &cfg, NOW + 64_000).is_empty());
        // The PR's card says it was reviewed, with the commits since to come, and holds it for them.
        let mut prs = vec![PrItem { updated_at: NOW + 10, ..pr(7, NEXT) }];
        apply(&mut prs, &r.store, &cfg, &Default::default(), &Default::default(), &[], &Default::default(), NOW + 64_000);
        let a = prs[0].auto_review.as_ref().unwrap();
        assert_eq!((a.stage, a.head.as_str(), a.behind, a.holds, a.approves.as_deref()), (ReviewStage::Posted, HEAD, true, true, Some(HEAD)));
        // The next round, once the branch has held still, reads what changed since that commit.
        assert!(r.due(&done, &cfg, NOW + 9 + QUIET_MS).is_empty(), "still settling");
        assert_eq!(kinds(&r.due(&done, &cfg, NOW + 10 + QUIET_MS)), [format!("review 7 2222222 since Some(\"1111111\") by auto in {S}")]);

        // One read just before the push is posted too.
        let mut r = asked();
        read(&mut r, &board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]), &cfg, NOW + 61_000, APPROVES, "Claude Code");
        assert_eq!(kinds(&r.due(&done, &cfg, NOW + 62_000)), posts);

        // A reviewer that passed on the commit it read says so, whatever came in since.
        let mut r = asked();
        let job = r.due(&done, &cfg, NOW + 61_000).pop().unwrap();
        r.told(&job, Went::Skipped("It's all generated files.".into()), NOW + 61_000).unwrap();
        assert!(r.due(&done, &cfg, NOW + 62_000).is_empty());
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Skipped, Some("It's all generated files.")));
    }

    /// What's posted of a review whose PR moved on opens by saying which commit it's of, and in a
    /// draft its comments go into its text, under links to their lines at that commit: the PR's
    /// diff no longer numbers its lines as the review did.
    #[test]
    fn a_review_posted_after_its_pr_moved_on_says_which_commit_its_of() {
        assert_eq!(moved_to(&pr(7, HEAD), HEAD), None);
        assert_eq!(moved_to(&pr(7, NEXT), HEAD), Some(NEXT));
        assert_eq!(moved_to(&PrItem { head_oid: None, ..pr(7, HEAD) }, HEAD), None);
        assert_eq!(overtaken(HEAD, NEXT, true), "_This review is of 1111111. The PR has moved on to 2222222 since, and those commits are reviewed next._");
        assert_eq!(overtaken(HEAD, NEXT, false), "_This review is of 1111111. The PR has moved on to 2222222 since._");
        let comments = vec![LineComment { path: "src/a.rs".into(), line: 3, body: "Off by one.".into() }];
        let plan = draft_plan("Two problems.", comments, &HashMap::new(), None, &pr(7, NEXT), HEAD, "Codex", NOW);
        assert!(plan.threads.is_empty());
        assert!(plan.body.contains("https://github.com/o/r/blob/1111111aaaa/src/a.rs#L3\n\nOff by one."), "{}", plan.body);
        assert!(plan.body.contains("<sub>Reviewed 1111111 with Codex · drafted via Codealong</sub>"), "{}", plan.body);
    }

    #[test]
    fn only_open_prs_that_wait_on_your_review_and_only_while_reviews_are_on() {
        let mut r = Reviewer::default();
        let mine = PrItem { mine: true, ..pr(1, HEAD) };
        let draft = PrItem { state: PrState::Draft, ..pr(2, HEAD) };
        let not_asked = PrItem { review_requested: false, ..pr(3, HEAD) };
        let merged = PrItem { state: PrState::Merged, ..pr(4, HEAD) };
        let no_head = PrItem { head_oid: None, ..pr(5, HEAD) };
        assert!(r.due(&board(vec![mine, not_asked, merged, no_head], vec![]), &on(), NOW).is_empty());
        // A draft that asks for your review is, unless [reviews] drafts is off.
        assert!(r.due(&board(vec![draft], vec![]), &ReviewsCfg { drafts: false, ..on() }, NOW).is_empty());
        assert!(r.due(&board(vec![pr(6, HEAD)], vec![]), &ReviewsCfg::default(), NOW).is_empty(), "off");
        let unread = Board { github_login: None, ..board(vec![pr(6, HEAD)], vec![]) };
        assert!(r.due(&unread, &on(), NOW).is_empty(), "GitHub not read yet");
        assert_eq!(kinds(&r.due(&board(vec![pr(6, HEAD)], vec![]), &on(), NOW)), ["review 6 1111111 since None by auto"]);
    }

    #[test]
    fn a_few_rounds_run_at_once_and_one_waiting_on_you_holds_no_place() {
        let mut r = Reviewer::default();
        let prs = vec![pr(3, HEAD), pr(1, HEAD), pr(2, HEAD)];
        let jobs = r.due(&board(prs.clone(), vec![]), &on(), NOW);
        // The longest waiting first.
        assert_eq!(kinds(&jobs), ["review 1 1111111 since None by auto", "review 2 1111111 since None by auto"]);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        r.told(&jobs[1], Went::Started(vec![started(AUTO, "claude:claude:two", NOW)]), NOW).unwrap();
        let two = at("claude:claude:two", Status::Working, NOW);
        assert!(r.due(&board(prs.clone(), vec![session(Status::Working, NOW), two.clone()]), &on(), NOW + 1).is_empty());
        // One waits on you to allow something: the third starts, and what it waits on is offered
        // to its harness to allow (`Job::Allow`).
        let waits = Session { asks: false, ..session(Status::Needs, NOW + 5) };
        assert_eq!(kinds(&r.due(&board(prs, vec![waits, two]), &on(), NOW + 6)), [format!("allow 1 in {S}"), "review 3 1111111 since None by auto".into()]);
    }

    /// What a reviewer waits on is offered to its harness to allow (a web search, which Cursor's
    /// command line asks about every time), then left to you a while, allowed or not.
    #[test]
    fn a_reviewer_waiting_on_you_is_offered_to_its_harness_then_left_a_while() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let waits = board(vec![pr(7, HEAD)], vec![Session { asks: false, ..session(Status::Needs, NOW + 5) }]);
        let job = r.due(&waits, &on(), NOW + 6).pop().unwrap();
        assert_eq!(kinds(std::slice::from_ref(&job)), [format!("allow 7 in {S}")]);
        assert!(r.due(&waits, &on(), NOW + 7).is_empty(), "one at a time");
        r.told(&job, Went::Allowed(None), NOW + 8).unwrap();
        assert!(r.due(&waits, &on(), NOW + 9).is_empty(), "left to you a while");
        assert_eq!(kinds(&r.due(&waits, &on(), NOW + 9 + RETRY_MS)), [format!("allow 7 in {S}")]);
        // A reply that asks you something is its turn's end, not something to allow.
        let asks = board(vec![pr(7, HEAD)], vec![Session { asks: true, ..session(Status::Needs, NOW + 5) }]);
        let mut r2 = Reviewer::default();
        let jobs = r2.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r2.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        assert!(kinds(&r2.due(&asks, &on(), NOW + 6)).iter().all(|k| !k.starts_with("allow")));
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing);
    }

    /// New commits came in while the reviewer sat at what its harness allows a review (Cursor's
    /// web search prompt): it's allowed that before the round makes way, so its turn goes on and
    /// the next round is typed into it. Four reviews in a day had their round end at the prompt
    /// instead, and the next round close their terminal with it up and start afresh (2026-11-09).
    /// What its harness leaves to you is offered once, and the round then makes way as it did.
    #[test]
    fn a_reviewer_waiting_to_be_allowed_is_offered_that_before_its_round_makes_way() {
        const MOVED_ON: &str = "New commits came in before it was done, so it's left for the next round.";
        let allow = format!("allow 7 in {S}");
        let stands = |r: &Reviewer| (r.store.prs["o/r#7"].rounds[0].stage, r.store.prs["o/r#7"].rounds[0].note.clone());
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let waits = board(vec![pr(7, NEXT)], vec![Session { asks: false, ..session(Status::Needs, NOW + 5) }]);
        let job = r.due(&waits, &on(), NOW + 6).pop().unwrap();
        assert_eq!(kinds(std::slice::from_ref(&job)), [allow.clone()]);
        assert_eq!(stands(&r), (ReviewStage::Reviewing, None));
        // Allowed: it works on, and its round waits for the turn as any whose PR moved on does.
        r.told(&job, Went::Allowed(Some("Allowed Web search · rust enums.".into())), NOW + 7).unwrap();
        let works = board(vec![pr(7, NEXT)], vec![session(Status::Working, NOW + 8)]);
        let mut now = NOW + 8 + RETRY_MS;
        assert!(r.due(&works, &on(), now).is_empty());
        assert_eq!(stands(&r), (ReviewStage::Reviewing, None));
        // Its next search is allowed too.
        let job = r.due(&waits, &on(), now + 1).pop().unwrap();
        assert_eq!(kinds(std::slice::from_ref(&job)), [allow.clone()]);
        r.told(&job, Went::Allowed(Some("Allowed Web search · rust traits.".into())), now + 2).unwrap();
        // Then a command's prompt, which its harness leaves to you: offered once, and the round
        // makes way on the look after.
        now += 3 + RETRY_MS;
        assert!(r.due(&works, &on(), now).is_empty());
        let job = r.due(&waits, &on(), now + 1).pop().unwrap();
        assert_eq!(kinds(std::slice::from_ref(&job)), [allow]);
        r.told(&job, Went::Allowed(None), now + 2).unwrap();
        assert_eq!(stands(&r), (ReviewStage::Reviewing, None));
        now += 3 + RETRY_MS;
        assert!(r.due(&waits, &on(), now).is_empty());
        assert_eq!(stands(&r), (ReviewStage::Failed, Some(MOVED_ON.into())));
        assert_eq!(kinds(&r.due(&waits, &on(), now + QUIET_MS)), [format!("review 7 2222222 since None by auto in {S}")]);

        // One whose turn ended on a question to you isn't offered: its turn is over, and what it
        // wrote is read as any ended turn's is.
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let asks = board(vec![pr(7, NEXT)], vec![Session { asks: true, ..session(Status::Needs, NOW + 5) }]);
        assert_eq!(kinds(&r.due(&asks, &on(), NOW + 6)), [format!("read 7 part 0 in {S}")]);
        assert_eq!(stands(&r), (ReviewStage::Reviewing, None));
    }

    /// What was left to you is offered again once its session has gone on from it: a reviewer
    /// whose command you allowed in its terminal, at a web search when new commits come in.
    #[test]
    fn what_a_reviewer_waits_on_is_offered_again_once_it_has_gone_on() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let waits = |head: &str| board(vec![pr(7, head)], vec![Session { asks: false, ..session(Status::Needs, NOW + 5) }]);
        let job = r.due(&waits(HEAD), &on(), NOW + 6).pop().unwrap();
        r.told(&job, Went::Allowed(None), NOW + 7).unwrap();
        assert!(r.store.prs["o/r#7"].rounds[0].parts[0].left);
        // You answered it there, and it works on, seen before the round is next looked at: by
        // then it's at a web search, with new commits in.
        let works = board(vec![pr(7, HEAD)], vec![session(Status::Working, NOW + 8)]);
        assert!(r.due(&works, &on(), NOW + 8).is_empty());
        assert!(!r.store.prs["o/r#7"].rounds[0].parts[0].left);
        assert!(r.due(&waits(NEXT), &on(), NOW + 9).is_empty(), "left a while after the offer");
        assert_eq!(kinds(&r.due(&waits(NEXT), &on(), NOW + 9 + RETRY_MS)), [format!("allow 7 in {S}")]);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing);

        // Still at the prompt left to you when the commits come: its round makes way.
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let job = r.due(&waits(HEAD), &on(), NOW + 6).pop().unwrap();
        r.told(&job, Went::Allowed(None), NOW + 7).unwrap();
        assert!(r.due(&waits(NEXT), &on(), NOW + 8).is_empty());
        assert!(r.due(&waits(NEXT), &on(), NOW + 8 + RETRY_MS).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
    }

    /// A session another took the reviewer's place of is one no round goes to again, which the
    /// PR's card has for it to be marked done (reviewdone.rs): the next round started afresh where
    /// it couldn't be sent to it. Not the one the place is kept for, another reviewer's beside it,
    /// nor the latest round's, which a round taken up again goes back to.
    #[test]
    fn a_session_another_took_the_reviewers_place_of_is_replaced() {
        const AFRESH: &str = "cursor:cursor:afresh";
        let asked_in = |head: &str, who: &str, key: &str, stage: ReviewStage, at: i64| Round { parts: vec![started(who, key, at)], ..Round::new(head, stage, at) };
        let mut t = Tracked::default();
        t.rounds.push(asked_in(HEAD, AUTO, S, ReviewStage::Kept, NOW));
        t.sessions.insert(AUTO.into(), S.into());
        assert!(t.replaced().is_empty());
        // Asked by hand of another reviewer, in a session of its own: both keep their places.
        t.rounds.push(asked_in(HEAD, "codex", "codex:codex:hand", ReviewStage::Kept, NOW + 1));
        t.sessions.insert("codex".into(), "codex:codex:hand".into());
        assert!(t.replaced().is_empty());
        // The next round started afresh.
        t.rounds.push(asked_in(NEXT, AUTO, AFRESH, ReviewStage::Reviewing, NOW + 2));
        t.sessions.insert(AUTO.into(), AFRESH.into());
        assert_eq!(t.replaced(), [S]);
        let mut r = Reviewer::default();
        r.store.prs.insert("o/r#7".into(), t.clone());
        let b = board(vec![pr(7, NEXT)], vec![]);
        let mut prs = b.prs.clone();
        apply(&mut prs, &r.store, &on(), &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW + 3);
        assert_eq!(prs[0].auto_review.as_ref().unwrap().replaced, [S]);
        // Another machine of yours has the PR's review since, at a commit this one had no round
        // of: what this one's rounds replaced is still this one's to finish.
        const THIRD: &str = "3333333cccc";
        let them = studio(Rank::First, vec![(pr(7, THIRD), true, round("reviewing", THIRD, NOW + 5))]);
        let lanes = vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![]) }];
        let mut prs = vec![pr(7, THIRD)];
        apply(&mut prs, &r.store, &on(), &Default::default(), &Default::default(), &lanes, &machines(Rank::Backup, vec![them]), NOW + 6);
        let theirs = prs[0].auto_review.as_ref().unwrap();
        assert_eq!((theirs.machine.as_deref(), theirs.replaced.as_slice()), (Some("Studio"), [S.to_string()].as_slice()));
        // A start that named no session yet has no one's place: the one kept for it still has it.
        let mut starting = t.clone();
        starting.rounds.push(Round { parts: vec![Part::asked(AUTO, None, None, NOW + 4)], ..Round::new(NEXT, ReviewStage::Reviewing, NOW + 4) });
        assert_eq!(starting.replaced(), [S]);
        // Its latest round's session isn't replaced while the round is its own.
        let mut latest = Tracked::default();
        latest.rounds.push(asked_in(HEAD, AUTO, S, ReviewStage::Failed, NOW));
        latest.sessions.insert(AUTO.into(), AFRESH.into());
        assert!(latest.replaced().is_empty());
    }

    /// Cursor's command line at its permission prompt writes nothing and reads as working: two
    /// reviews sat so for an hour and a half, holding both places (2026-11-09).
    #[test]
    fn a_working_reviewer_that_writes_nothing_for_a_while_holds_no_place() {
        let mut r = Reviewer::default();
        let prs = vec![pr(3, HEAD), pr(1, HEAD), pr(2, HEAD)];
        let jobs = r.due(&board(prs.clone(), vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        r.told(&jobs[1], Went::Started(vec![started(AUTO, "claude:claude:two", NOW)]), NOW).unwrap();
        let two = |activity: i64| at("claude:claude:two", Status::Working, activity);
        let late = NOW + SILENT_MS + 1_000;
        // Both wrote something lately: both hold their places.
        assert!(r.due(&board(prs.clone(), vec![session(Status::Working, late - 1_000), two(late - 1_000)]), &on(), late).is_empty());
        // One has been silent since it was asked: the third starts, and the silent one's round
        // goes on.
        assert_eq!(kinds(&r.due(&board(prs.clone(), vec![session(Status::Working, NOW + 5), two(late - 1_000)]), &on(), late)), ["review 3 1111111 since None by auto"]);
        assert_eq!(r.store.prs["o/r#1"].rounds[0].stage, ReviewStage::Reviewing);
    }

    #[test]
    fn a_start_that_named_no_session_finds_it_by_its_prompt() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        let pending = Pending { lane: "/r".into(), account: "codex".into(), at: NOW };
        r.told(&jobs[0], Went::Started(vec![Part::asked(AUTO, None, Some(pending.clone()), NOW)]), NOW).unwrap();
        let other = Session { account: "codex".into(), started_at: Some(NOW + 1), first_prompt: Some("something else".into()), ..fixtures::session("codex:codex:x") };
        let mine = Session { account: "codex".into(), started_at: Some(NOW + 2), first_prompt: Some("Review pull request #7 in o/r, “Add teams” (https://github.com/o/r/pull/7)".into()), status: Status::Working, ..fixtures::session("codex:codex:y") };
        r.due(&board(vec![pr(7, HEAD)], vec![other.clone()]), &on(), NOW + 3);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].parts[0].session, None);
        r.due(&board(vec![pr(7, HEAD)], vec![other, mine]), &on(), NOW + 4);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].parts[0].session.as_deref(), Some("codex:codex:y"));
        assert_eq!(r.store.prs["o/r#7"].sessions[AUTO], "codex:codex:y");
        // Found at work: its turn has begun, should it end before the next board.
        assert_eq!(r.store.prs["o/r#7"].rounds[0].parts[0].began, Some(NOW + 4));
        // One that never shows fails its part, and so the round.
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![Part::asked(AUTO, None, Some(pending), NOW)]), NOW).unwrap();
        r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS + 1);
        r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS + 2);
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Failed, Some("Its session never showed up.")));
    }

    /// A reader keeps a prompt's first words only, which a long title cuts before the PR's link
    /// (an Antigravity review of a real PR, 2026-10-18): the session is known by how a review's
    /// prompt opens. One that shows only after its round gave up on it is still read and
    /// posted, and a round from before where to look was kept is taken up by Try again.
    #[test]
    fn a_review_session_is_found_by_its_opening_however_late_it_shows() {
        let long = PrItem { title: "Replace CMMC Level 2 and CUI marketing with the Level 1 status line, on every page".into(), ..pr(7, HEAD) };
        let files = Reading { md: "m".into(), diff: "d".into(), changes: None };
        let asked = crate::util::one_line(&first_prompt(&long, HEAD, None, false, "gwen", &Goes::Post(ReviewPost::Draft), INSTRUCTIONS, &files), 140);
        assert!(!asked.contains(&long.url), "the link is cut: {asked}");
        // A repo name long enough takes the opening itself past what's kept: what's left of it
        // still names the PR, once it's past the number, and no other.
        let far = PrItem { repo_slug: format!("{}/{}", "o".repeat(39), "r".repeat(100)), ..long.clone() };
        let kept = crate::util::one_line(&first_prompt(&far, HEAD, None, false, "gwen", &Goes::Post(ReviewPost::Draft), INSTRUCTIONS, &files), 140);
        assert!(!kept.starts_with(&opening(&far)) && names(&kept, &far), "{kept}");
        assert!(!names(&kept, &PrItem { number: 70, ..far.clone() }));
        assert!(!names("Review pull request #7 in…", &far) && !names("…", &far));
        let agy = |key: &str, first: &str, activity: i64| Session { account: "antigravity".into(), status: Status::Unread, last_activity: activity, first_prompt: Some(first.into()), ..fixtures::session(key) };
        let mine = agy("antigravity:antigravity:late", &asked, NOW + SHOW_MS + 60_000);
        // Another PR's review, whose number starts the same, isn't it.
        let other = agy("antigravity:antigravity:other", "Review pull request #70 in o/r, “Something else” (https://github.com/o/r/pull/70)", NOW + 5);
        let pending = Pending { lane: "/r".into(), account: "antigravity".into(), at: NOW };
        let start = |r: &mut Reviewer| {
            let jobs = r.due(&board(vec![long.clone()], vec![]), &on(), NOW);
            r.told(&jobs[0], Went::Started(vec![Part::asked(AUTO, None, Some(pending.clone()), NOW)]), NOW).unwrap();
        };

        let mut r = Reviewer::default();
        start(&mut r);
        r.due(&board(vec![long.clone()], vec![other.clone(), Session { status: Status::Working, ..mine.clone() }]), &on(), NOW + 3);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].parts[0].session.as_deref(), Some("antigravity:antigravity:late"));

        // It doesn't show in time: the round fails, keeping where to look.
        let mut r = Reviewer::default();
        start(&mut r);
        let none = board(vec![long.clone()], vec![other.clone()]);
        r.due(&none, &on(), NOW + SHOW_MS + 1);
        r.due(&none, &on(), NOW + SHOW_MS + 2);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        // It shows, its review written: the round is under way again, and its review is read and
        // posted.
        let shown = board(vec![long.clone()], vec![other.clone(), mine.clone()]);
        let jobs = r.due(&shown, &on(), NOW + SHOW_MS + 70_000);
        assert_eq!(kinds(&jobs), ["read 7 part 0 in antigravity:antigravity:late"]);
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.parts[0].state, round.ended_at, round.note.as_deref()), (ReviewStage::Reviewing, PartState::Reviewing, None, None));
        assert_eq!(r.store.prs["o/r#7"].sessions[AUTO], "antigravity:antigravity:late");
        r.told(&jobs[0], Went::Read { review: "Two problems.".into(), agent: "Antigravity".into() }, NOW + SHOW_MS + 80_000).unwrap();
        assert_eq!(kinds(&r.due(&shown, &on(), NOW + SHOW_MS + 90_000)), ["post 7 \"Two problems.\" by Antigravity"]);

        // Not once the PR has moved on, or with reviews off.
        for (pr, cfg) in [(PrItem { head_oid: Some(NEXT.into()), ..long.clone() }, on()), (long.clone(), ReviewsCfg::default())] {
            let mut r = Reviewer::default();
            start(&mut r);
            r.due(&none, &on(), NOW + SHOW_MS + 1);
            r.due(&board(vec![pr.clone()], vec![mine.clone()]), &cfg, NOW + SHOW_MS + 70_000);
            assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed, "{pr:?}");
        }

        // A round failed before where to look was kept goes on only by hand, found anywhere here.
        let mut r = Reviewer::default();
        start(&mut r);
        r.due(&none, &on(), NOW + SHOW_MS + 1);
        r.store.prs.get_mut("o/r#7").unwrap().rounds[0].parts[0].pending = None;
        r.due(&shown, &on(), NOW + SHOW_MS + 70_000);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        let elsewhere = Board { lanes: vec![fixtures::lane("/r", vec![other]), fixtures::lane("/r-wt", vec![mine])], ..shown };
        assert!(r.take_up("o/r#7", &elsewhere, &long));
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.by_hand, round.parts[0].session.as_deref()), (ReviewStage::Reviewing, true, Some("antigravity:antigravity:late")));
        // Nothing else is taken up: a round under way, or one that failed for another reason.
        assert!(!r.take_up("o/r#7", &elsewhere, &long));
    }

    /// A session can read as ended, with nothing running it, before its harness shows the turn
    /// it was asked for: an Antigravity review's row was read before the `agy` running it was
    /// listed, and its round failed ten seconds in while it went on to write its review
    /// (2026-10-18). Its turn isn't over until it's been seen at work, or ten minutes pass; it
    /// holds its place meanwhile.
    #[test]
    fn a_review_session_isnt_taken_for_stopped_before_its_turn_shows() {
        let asked = || {
            let mut r = Reviewer::default();
            let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
            r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            r
        };
        let seen_idle = board(vec![pr(7, HEAD)], vec![Session { live: false, ..session(Status::Idle, NOW + 3_000) }]);
        let mut r = asked();
        let jobs = r.due(&seen_idle, &on(), NOW + 10_000);
        assert_eq!(kinds(&jobs), [format!("read 7 part 0 in {S}")]);
        r.told(&jobs[0], Went::NoReview, NOW + 10_500).unwrap();
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.parts[0].state), (ReviewStage::Reviewing, PartState::Reviewing));
        let more = board(vec![pr(7, HEAD), pr(8, HEAD), pr(9, HEAD)], seen_idle.lanes[0].sessions.clone());
        assert_eq!(kinds(&r.due(&more, &on(), NOW + 11_000)), ["review 8 1111111 since None by auto"], "its place is kept while it starts");
        // Its turn shows, and ends with its review: read and posted.
        assert!(r.due(&board(vec![pr(7, HEAD)], vec![session(Status::Working, NOW + 40_000)]), &on(), NOW + 41_000).is_empty());
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 400_000)]);
        read(&mut r, &done, &on(), NOW + 401_000, "Two problems.", "Antigravity");
        assert_eq!(kinds(&r.due(&done, &on(), NOW + 402_000)), ["post 7 \"Two problems.\" by Antigravity"]);

        // Seen at work, then ended without a review: it stopped.
        let mut r = asked();
        r.due(&board(vec![pr(7, HEAD)], vec![session(Status::Working, NOW + 5_000)]), &on(), NOW + 6_000);
        let job = r.due(&seen_idle, &on(), NOW + 10_000).pop().unwrap();
        r.told(&job, Went::NoReview, NOW + 10_500).unwrap();
        r.due(&seen_idle, &on(), NOW + 11_000);
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Failed, Some(STOPPED)));
        // Never seen at work in ten minutes: so did this one.
        let mut r = asked();
        let job = r.due(&seen_idle, &on(), NOW + SHOW_MS + 1).pop().unwrap();
        r.told(&job, Went::NoReview, NOW + SHOW_MS + 2).unwrap();
        r.due(&seen_idle, &on(), NOW + SHOW_MS + 3);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        // Told to carry on, it's starting again until it's seen at work on that.
        let mut r = asked();
        r.due(&board(vec![pr(7, HEAD)], vec![session(Status::Working, NOW + 5_000)]), &on(), NOW + 6_000);
        r.store.prs.get_mut("o/r#7").unwrap().rounds[0].parts[0].carried_on.push(NOW + 60_000);
        assert!(r.store.prs["o/r#7"].rounds[0].parts[0].starting(NOW + 61_000));
    }

    /// A round that took its session for stopped, of the commit the PR is still at, is taken up
    /// again as that session goes on: by itself once it's at work again, if it was never seen at
    /// work before (as it wasn't, read too early); by Try again once it did anything since. Not
    /// once someone else has prompted it.
    #[test]
    fn a_review_session_taken_for_stopped_is_taken_up_as_it_goes_on() {
        let gave_up = NOW + 10_000;
        let failed = |began: Option<i64>| {
            let mut round = Round::new(HEAD, ReviewStage::Failed, NOW);
            round.ended_at = Some(gave_up);
            round.note = Some(STOPPED.into());
            round.parts = vec![Part { state: PartState::Failed, note: Some(STOPPED.into()), began, ..started(AUTO, S, NOW) }];
            let mut r = Reviewer::default();
            r.store.prs.insert("o/r#7".into(), Tracked { rounds: vec![round], ..Tracked::default() });
            r
        };
        let stage = |r: &Reviewer| r.store.prs["o/r#7"].rounds[0].stage;
        let prompted = |at: i64| Session { last_prompt_at: at, ..session(Status::Working, NOW + 30_000) };
        let working = board(vec![pr(7, HEAD)], vec![prompted(NOW + 2_000)]);
        let mut r = failed(None);
        assert!(r.due(&working, &on(), NOW + 31_000).is_empty());
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.parts[0].state, round.ended_at, round.note.as_deref(), round.by_hand), (ReviewStage::Reviewing, PartState::Reviewing, None, None, false));
        let done = board(vec![pr(7, HEAD)], vec![Session { last_prompt_at: NOW + 2_000, ..session(Status::Unread, NOW + 400_000) }]);
        read(&mut r, &done, &on(), NOW + 401_000, "Two problems.", "Antigravity");
        assert_eq!(kinds(&r.due(&done, &on(), NOW + 402_000)), ["post 7 \"Two problems.\" by Antigravity"]);

        // Ended already, its review written: only Try again takes it up.
        let mut r = failed(None);
        r.due(&done, &on(), NOW + 401_000);
        assert_eq!(stage(&r), ReviewStage::Failed);
        assert!(r.take_up("o/r#7", &done, &pr(7, HEAD)));
        assert_eq!((stage(&r), r.store.prs["o/r#7"].rounds[0].by_hand), (ReviewStage::Reviewing, true));
        assert_eq!(kinds(&r.due(&done, &on(), NOW + 402_000)), [format!("read 7 part 0 in {S}")]);
        // Nothing since it was given up on.
        let still = board(vec![pr(7, HEAD)], vec![Session { last_prompt_at: NOW + 2_000, ..session(Status::Idle, NOW + 5_000) }]);
        assert!(!failed(None).take_up("o/r#7", &still, &pr(7, HEAD)));
        // Seen at work before it stopped: you stopped it, say, so it goes on only by Try again.
        let mut r = failed(Some(NOW + 5_000));
        r.due(&working, &on(), NOW + 31_000);
        assert_eq!(stage(&r), ReviewStage::Failed);
        assert!(r.take_up("o/r#7", &working, &pr(7, HEAD)));
        // Prompted since: what it's at isn't the review.
        let other = board(vec![pr(7, HEAD)], vec![prompted(gave_up + 1)]);
        let mut r = failed(None);
        r.due(&other, &on(), NOW + 31_000);
        assert_eq!(stage(&r), ReviewStage::Failed);
        assert!(!r.take_up("o/r#7", &other, &pr(7, HEAD)));
        // Nor once the PR has moved on.
        let moved = board(vec![pr(7, NEXT)], vec![prompted(NOW + 2_000)]);
        assert!(!failed(None).take_up("o/r#7", &moved, &pr(7, NEXT)));
    }

    #[test]
    fn a_failed_start_or_post_is_said_and_not_tried_again_for_that_commit() {
        let mut r = Reviewer::default();
        let b = board(vec![pr(7, HEAD)], vec![]);
        let jobs = r.due(&b, &on(), NOW);
        let said = r.told(&jobs[0], Went::NotStarted("GitHub: Not Found".into()), NOW).unwrap_err();
        assert!(said.text.contains("Not Found"));
        // Its notice offers to start it again: nothing else would.
        assert_eq!(said.again.as_deref(), Some("o/r#7"));
        assert!(r.due(&b, &on(), NOW + 10 * QUIET_MS).is_empty());
        let jobs = r.due(&board(vec![pr(8, HEAD)], vec![]), &on(), NOW);
        let said = r.told(&jobs[0], Went::Started(vec![Part::failed(AUTO, "claude can't start a session in the background".into(), NOW)]), NOW).unwrap_err();
        assert!(said.text.contains("in the background"));
        assert_eq!(said.again.as_deref(), Some("o/r#8"));
        assert_eq!(r.store.prs["o/r#8"].rounds[0].stage, ReviewStage::Failed);
        // Posting is tried a few times, waiting longer each time.
        let mut r = Reviewer::default();
        let jobs = r.due(&b, &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 1)]);
        read(&mut r, &done, &on(), NOW + 2, "A.", "Claude Code");
        let mut when = NOW + 2;
        let mut waits = Vec::new();
        for _ in 1..POST_TRIES {
            let job = r.due(&done, &on(), when).pop().unwrap();
            assert!(r.told(&job, Went::PostFailed("gh: Not Found".into()), when).is_err());
            let next = (when..).step_by(1000).find(|&t| !r.due(&done, &on(), t).is_empty()).unwrap();
            waits.push((next - when) / 1000);
            // That due started a job: say it's still failing.
            r.busy.clear();
            when = next;
        }
        assert_eq!(waits, [30, 60, 120]);
        let job = r.due(&done, &on(), when).pop().unwrap();
        let said = r.told(&job, Went::PostFailed("gh: Not Found".into()), when).unwrap_err();
        assert!(said.text.contains("Not Found"));
        // Its Try again posts the review there is (`again`): nothing else would.
        assert_eq!(said.again.as_deref(), Some("o/r#7"));
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        assert!(r.due(&done, &on(), when + 10 * QUIET_MS).is_empty());
    }

    /// A start that couldn't reach GitHub to read the PR (the network coming back after a wake,
    /// GitHub struggling) isn't a round yet: it's started again, waiting longer each time, its
    /// notice saying so and offering Try again, and only after a quarter of an hour is it a round
    /// that didn't start. That round is started once more once GitHub has answered since it
    /// ended, as it does when a Mac that slept with its lid closed, spending its tries in moments
    /// awake without a network, wakes. One that gets through counts its tries afresh.
    #[test]
    fn a_start_that_couldnt_reach_github_is_tried_again_a_few_times() {
        let b = board(vec![pr(7, HEAD)], vec![]);
        let offline = || Went::Unreachable("GitHub: gh error connecting to api.github.com".into());
        let mut r = Reviewer::default();
        let mut when = NOW;
        let mut waits = Vec::new();
        for _ in 1..START_TRIES {
            let job = r.due(&b, &on(), when).pop().expect("a start");
            let said = r.told(&job, offline(), when).unwrap_err();
            assert!(said.text.ends_with("It tries again in a few minutes."), "{}", said.text);
            assert_eq!(said.again.as_deref(), Some("o/r#7"));
            assert!(r.store.prs.get("o/r#7").is_none_or(|t| t.rounds.is_empty()), "no round yet");
            let next = (when..).step_by(1000).find(|&t| !r.due(&b, &on(), t).is_empty()).unwrap();
            waits.push((next - when) / 1000);
            // That due started a job: say it's still failing.
            r.busy.clear();
            when = next;
        }
        assert_eq!(waits, [30, 60, 120, 240, 480]);
        let job = r.due(&b, &on(), when).pop().unwrap();
        let said = r.told(&job, offline(), when).unwrap_err();
        assert!(!said.text.contains("tries again"), "{}", said.text);
        assert_eq!(said.again.as_deref(), Some("o/r#7"));
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.parts.len(), round.note.as_deref()), (ReviewStage::Failed, 0, Some("GitHub: gh error connecting to api.github.com")));
        const MIN: i64 = 60_000;
        let gave_up = when;
        when += 10 * QUIET_MS;
        assert!(r.due(&b, &on(), when).is_empty(), "not until GitHub answers");
        // GitHub last answering before it gave up isn't GitHub answering again.
        let answered = |at: i64| Board { github_at: Some(at), ..b.clone() };
        assert!(r.due(&answered(gave_up - 1), &on(), when).is_empty());
        // Once it does, whatever it answered (a repo no longer read keeps its own time from
        // before), the commit is started once more, on the same reviewer.
        let back = Board { github_current: [("o/r".to_string(), Some(gave_up - MIN))].into(), ..answered(gave_up + MIN) };
        let mut jobs = r.due(&back, &on(), when);
        assert!(matches!(jobs.as_slice(), [Job::Review { head, seat, .. }] if head == HEAD && seat.who == AUTO && seat.instead_of.is_none()), "{jobs:?}");
        // Only once: a second round that never started is left for the next push, or Try again.
        for _ in 0..START_TRIES {
            let job = jobs.pop().expect("a start");
            r.told(&job, offline(), when).unwrap_err();
            r.busy.clear();
            when += 10 * QUIET_MS;
            jobs = r.due(&back, &on(), when);
        }
        assert!(jobs.is_empty(), "{jobs:?}");
        assert_eq!(r.store.prs["o/r#7"].rounds.len(), 2);
        assert!(r.due(&answered(when + MIN), &on(), when + 2 * MIN).is_empty());
        // A round that didn't start for another reason isn't started again when GitHub answers.
        let mut other = Reviewer::default();
        let job = other.due(&b, &on(), NOW).pop().unwrap();
        other.told(&job, Went::NotStarted("Codex isn't signed in.".into()), NOW).unwrap_err();
        assert!(other.due(&answered(NOW + MIN), &on(), NOW + 10 * QUIET_MS).is_empty());

        let mut r = Reviewer::default();
        let job = r.due(&b, &on(), NOW).pop().unwrap();
        r.told(&job, offline(), NOW).unwrap_err();
        let job = r.due(&b, &on(), NOW + RETRY_MS).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW + RETRY_MS)]), NOW + RETRY_MS).unwrap();
        assert!(r.post_failures.is_empty());
    }

    /// Try again on a round whose agent wrote its review but couldn't post it posts that review,
    /// reviews off or on, rather than have it written again; a round with no review, or of a
    /// commit the PR has moved on from, is left for a review instead.
    #[test]
    fn try_again_posts_a_review_that_wasnt_posted() {
        let mut failed = Round::new(HEAD, ReviewStage::Failed, NOW);
        failed.note = Some("It couldn't be posted: gh: HTTP 422".into());
        failed.parts = vec![Part { state: PartState::Done, review: Some("A.".into()), agent: Some("Claude Code".into()), ..started(AUTO, S, NOW) }];
        let with = |round: Round| {
            let mut r = Reviewer::default();
            r.store.prs.insert("o/r#7".into(), Tracked { rounds: vec![round], ..Tracked::default() });
            r
        };
        let mut r = with(failed.clone());
        assert!(!r.repost("o/r#7", NEXT), "the PR moved on");
        assert!(r.repost("o/r#7", HEAD));
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref(), round.ended_at, round.by_hand), (ReviewStage::Reviewing, None, None, true));
        assert_eq!(kinds(&r.due(&board(vec![pr(7, HEAD)], vec![]), &ReviewsCfg::default(), NOW + 1)), ["post 7 \"A.\" by Claude Code"]);
        assert!(!with(Round { parts: Vec::new(), ..failed.clone() }).repost("o/r#7", HEAD), "nothing to post");
        assert!(!with(Round { stage: ReviewStage::Drafted, ..failed }).repost("o/r#7", HEAD), "posted already");
    }

    #[test]
    fn a_review_cut_off_partway_isnt_done_even_once_seen() {
        assert!(turn_ended(&session(Status::Stopped, NOW + 1), NOW));
        let cut = Session { cut_off: Some(NOW + 1), ..session(Status::Stopped, NOW + 1) };
        assert!(!turn_ended(&cut, NOW));
    }

    /// A reviewer whose turn was cut off partway (Codealong restarting ends the sessions it runs)
    /// is told to carry on, on its model, and read once that turn ends. The board it was cut off
    /// on, seen again, doesn't have it told twice; cut off again, even before the carry-on said
    /// how it went, it's told again, a few times at most, and then the round is given up on. It
    /// holds its place among the reviews that run at once meanwhile. A copy that goes on in its
    /// place is kept for the PR's next round.
    #[test]
    fn a_reviewer_cut_off_partway_is_told_to_carry_on() {
        let cfg = ReviewsCfg { model: "opus".into(), effort: "high".into(), ..on() };
        let cut = |at: i64| Session { live: false, cut_off: Some(at), ..session(Status::Error, at) };
        let asked = || {
            let mut r = Reviewer::default();
            let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &cfg, NOW);
            r.told(&jobs[0], Went::Started(vec![started("auto opus at high", S, NOW)]), NOW).unwrap();
            r
        };
        // Told to carry on from a moment after it was cut off at `when`, and heard back from later.
        let carried = |r: &mut Reviewer, when: i64, to: &str| {
            let job = r.due(&board(vec![pr(7, HEAD)], vec![cut(when)]), &cfg, when + 1).pop().expect("a carry-on");
            assert_eq!(kinds(std::slice::from_ref(&job)), [format!("carry on 7 part 0 in {S} on Some(\"opus\") at Some(\"high\")")]);
            r.told(&job, Went::CarriedOn { session: Some(to.into()), pending: None, at: when + 1 }, when + 30_000).unwrap();
        };
        let mut r = asked();
        carried(&mut r, NOW + 60_000, S);
        assert!(r.due(&board(vec![pr(7, HEAD)], vec![cut(NOW + 60_000)]), &cfg, NOW + 90_001).is_empty(), "told already");
        let more = board(vec![pr(7, HEAD), pr(8, HEAD), pr(9, HEAD)], vec![cut(NOW + 60_000)]);
        assert_eq!(kinds(&r.due(&more, &cfg, NOW + 90_002)), ["review 8 1111111 since None by auto opus at high"], "its place is kept while it starts");
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 120_000)]);
        assert_eq!(kinds(&r.due(&done, &cfg, NOW + 120_001)), [format!("read 7 part 0 in {S}")]);

        let mut r = asked();
        carried(&mut r, NOW + 60_000, S);
        let again = r.due(&board(vec![pr(7, HEAD)], vec![cut(NOW + 60_010)]), &cfg, NOW + 90_001);
        assert_eq!(kinds(&again), [format!("carry on 7 part 0 in {S} on Some(\"opus\") at Some(\"high\")")], "cut off before the carry-on was heard from");

        let mut r = asked();
        let jobs = r.due(&board(vec![pr(7, HEAD), pr(8, HEAD), pr(9, HEAD)], vec![cut(NOW + 60_000)]), &cfg, NOW + 60_001);
        assert_eq!(kinds(&jobs), [format!("carry on 7 part 0 in {S} on Some(\"opus\") at Some(\"high\")"), "review 8 1111111 since None by auto opus at high".into()]);

        let mut r = asked();
        let mut when = NOW;
        for _ in 0..CARRY_ONS {
            when += 60_000;
            carried(&mut r, when, S);
        }
        assert_eq!(r.store.prs["o/r#7"].rounds[0].parts[0].carried_on.len(), CARRY_ONS);
        r.due(&board(vec![pr(7, HEAD)], vec![cut(when + 60_000)]), &cfg, when + 60_001);
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Failed, Some("Its turn was cut off partway again after it was told to carry on 4 times.")));

        let mut r = asked();
        carried(&mut r, NOW + 60_000, "claude:claude:copy");
        let t = &r.store.prs["o/r#7"];
        assert_eq!((t.sessions["auto opus at high"].as_str(), t.rounds[0].parts[0].session.as_deref()), ("claude:claude:copy", Some("claude:claude:copy")));

        // One that can't go on ends the round, saying why.
        let mut r = asked();
        let job = r.due(&board(vec![pr(7, HEAD)], vec![cut(NOW + 60_000)]), &cfg, NOW + 60_001).pop().unwrap();
        r.told(&job, Went::Failed("Its turn was cut off partway, and its session isn't running, and can't go on without a terminal.".into()), NOW + 60_002).unwrap();
        r.due(&board(vec![pr(7, HEAD)], vec![cut(NOW + 60_000)]), &cfg, NOW + 60_003);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
    }

    /// A reviewer cut off partway once new commits had come in (a relaunch of Codealong's server
    /// as the author pushed, 2026-11-19) isn't told to carry on with a commit the PR has moved on
    /// from: its round makes way, and its session is the review whose next round is to come in it
    /// (`to_come`), which the board keeps out of what waits on you, until that round is handed to
    /// it once the branch holds still.
    #[test]
    fn a_reviewer_cut_off_after_new_commits_came_waits_for_the_next_round() {
        let cut = Session { live: false, cut_off: Some(NOW + 60_000), ..session(Status::Error, NOW + 60_000) };
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        assert!(to_come(&r.store, |_| Some(NEXT.into())).is_empty(), "under way");
        let moved = board(vec![pr(7, NEXT)], vec![cut]);
        assert!(r.due(&moved, &on(), NOW + 60_001).is_empty(), "not told to carry on");
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Failed, Some(MADE_WAY)));
        assert_eq!(to_come(&r.store, |pr| (pr == "o/r#7").then(|| NEXT.into())), HashSet::from([S]));
        // Only while a round of newer commits is to come: not once the PR's reviews are turned
        // off (`AutoReview::behind`), nor at a commit a round was had of, which none starts again.
        assert!(to_come(&r.store, |_| None).is_empty(), "no round to come");
        assert!(to_come(&r.store, |_| Some(HEAD.into())).is_empty(), "back at a commit it had a round of");
        let jobs = r.due(&moved, &on(), NOW + 60_001 + QUIET_MS);
        assert_eq!(kinds(&jobs), [format!("review 7 2222222 since None by auto in {S}")]);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW + 60_002 + QUIET_MS)]), NOW + 60_002 + QUIET_MS).unwrap();
        assert!(to_come(&r.store, |_| Some(NEXT.into())).is_empty(), "its round came");

        // A round that made way for another machine's, or ended any other way, has nothing to come
        // here; nor has a reviewer another session took the place of for the next round.
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        r.due(&moved, &on(), NOW + 60_001);
        let t = r.store.prs.get_mut("o/r#7").unwrap();
        t.rounds[0].note = Some(ELSEWHERE.into());
        assert!(to_come(&r.store, |_| Some(NEXT.into())).is_empty(), "another machine's");
        let t = r.store.prs.get_mut("o/r#7").unwrap();
        t.rounds[0].note = Some(MADE_WAY.into());
        t.sessions.insert(AUTO.into(), "claude:claude:other".into());
        assert!(to_come(&r.store, |_| Some(NEXT.into())).is_empty(), "another session's");
    }

    /// The commits a round reads what changed since are the last a review of got done, never a
    /// round's that ended without one: its prompt would point at an earlier review that isn't
    /// among the PR's comments (`--review-plan` said so, 2026-11-19).
    #[test]
    fn a_round_reads_the_changes_since_the_last_review_that_got_done() {
        let round = |stage: ReviewStage, head: &str| Round::new(head, stage, NOW);
        let t = |rounds: Vec<Round>| Tracked { sessions: BTreeMap::new(), rounds };
        let made_way = Round { note: Some(MADE_WAY.into()), ..round(ReviewStage::Failed, NEXT) };
        assert_eq!(since_done(Some(&t(vec![made_way.clone()])), "3333333"), None);
        assert_eq!(since_done(Some(&t(vec![round(ReviewStage::Posted, HEAD), made_way.clone()])), "3333333").as_deref(), Some(HEAD));
        assert_eq!(since_done(Some(&t(vec![round(ReviewStage::Kept, HEAD), made_way])), HEAD), None, "of the commit itself");
        assert_eq!(since_done(None, HEAD), None);
    }

    #[test]
    fn a_round_stuck_while_the_pr_moved_on_makes_way_and_a_gone_session_ends_it() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        // Its session never took the turn: idle since before it was asked.
        let stuck = board(vec![pr(7, NEXT)], vec![session(Status::Idle, NOW - 1)]);
        r.due(&stuck, &on(), NOW + 2);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].note.as_deref(), Some("New commits came in before it was done, so it's left for the next round."));
        assert_eq!(kinds(&r.due(&stuck, &on(), NOW + 3 + QUIET_MS)), [format!("review 7 2222222 since None by auto in {S}")]);
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + 1);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing, "not showing yet");
        r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS + 1);
        r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS + 2);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
    }

    /// A reviewer whose turn stopped on an error its harness recorded (here Cursor's agent giving up
    /// on a connection that kept dropping) fails its part saying why, rather than leaving the round
    /// under way for good. The commit is then reviewed once more by itself, in a new session on
    /// another account where one can start it, the PR's card saying why meanwhile; a second error
    /// ends it there.
    #[test]
    fn a_reviewer_whose_turn_stops_on_an_error_is_tried_once_more_elsewhere() {
        const GAVE_UP: &str = "The turn stopped with an error: Agent turn stopped after repeated resume attempts made no progress";
        let errored = |key: &str, account: &str, when: i64| Session { account: account.into(), excerpt: Some(GAVE_UP.into()), ..at(key, Status::Error, when) };
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let failed = board(vec![pr(7, HEAD)], vec![errored(S, "cursor", NOW + QUIET_MS)]);
        assert!(r.due(&failed, &on(), NOW + QUIET_MS + 1).is_empty());
        let round = &r.store.prs["o/r#7"].rounds[0];
        let said = "Its turn stopped with an error: Agent turn stopped after repeated resume attempts made no progress.";
        assert_eq!((round.stage, round.note.as_deref(), round.parts[0].state), (ReviewStage::Failed, Some(said), PartState::Failed));
        assert!(round.errored());

        // Not in the session that stopped: a new one, on another account than cursor where one can.
        let jobs = r.due(&failed, &on(), NOW + QUIET_MS + 2);
        assert_eq!(kinds(&jobs), ["review 7 1111111 since None by auto instead of cursor"]);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, "codex:codex:again", NOW + QUIET_MS + 3)]), NOW + QUIET_MS + 3).unwrap();
        let t = &r.store.prs["o/r#7"];
        let again = "Reviewed again after cursor's turn stopped with an error: Agent turn stopped after repeated resume attempts made no progress.";
        assert_eq!((t.rounds.len(), t.rounds[1].stage, t.rounds[1].note.as_deref(), t.sessions[AUTO].as_str()), (2, ReviewStage::Reviewing, Some(again), "codex:codex:again"));
        let mut prs = vec![pr(7, HEAD)];
        apply(&mut prs, &r.store, &on(), &failed.sessions, &Default::default(), &failed.lanes, &Default::default(), NOW + QUIET_MS + 4);
        assert_eq!(prs[0].auto_review.as_ref().and_then(|a| a.note.as_deref()), Some(again), "its card says why");

        // Once is all: an error again ends the commit's reviews there.
        let both = board(vec![pr(7, HEAD)], vec![errored(S, "cursor", NOW + QUIET_MS), errored("codex:codex:again", "codex", NOW + QUIET_MS + 60_000)]);
        r.due(&both, &on(), NOW + QUIET_MS + 60_001);
        assert_eq!(r.store.prs["o/r#7"].rounds[1].stage, ReviewStage::Failed);
        assert!(r.due(&both, &on(), NOW + QUIET_MS + 60_002).is_empty());
    }

    /// Only an error of the turn it was asked for, its harness's own, fails a part: one from before
    /// it was asked, a usage limit and a lost connection go their own ways. A round asked for by
    /// hand that an error ended isn't tried again by itself, and Try again starts it afresh.
    #[test]
    fn only_a_turns_own_error_fails_its_review() {
        let asked = || {
            let mut r = Reviewer::default();
            let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
            r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            r
        };
        let stage = |r: &Reviewer| r.store.prs["o/r#7"].rounds[0].stage;
        let mut r = asked();
        r.due(&board(vec![pr(7, HEAD)], vec![session(Status::Error, NOW - 1)]), &on(), NOW + 1);
        assert_eq!(stage(&r), ReviewStage::Reviewing, "an error from before it was asked");
        let limited = Session { limit: Some(crate::model::SessionLimit { at: NOW + 1, resets_at: Some(NOW + 60_000), ..Default::default() }), ..session(Status::Error, NOW + 1) };
        r.due(&board(vec![pr(7, HEAD)], vec![limited]), &on(), NOW + 2);
        assert_eq!(stage(&r), ReviewStage::Reviewing, "a usage limit");
        let lost = Session { connection_lost: Some(crate::model::ConnectionLost { at: NOW + 1, continues: true }), ..session(Status::Error, NOW + 1) };
        r.due(&board(vec![pr(7, HEAD)], vec![lost]), &on(), NOW + 3);
        assert_eq!(stage(&r), ReviewStage::Reviewing, "a lost connection");
        r.due(&board(vec![pr(7, HEAD)], vec![session(Status::Error, NOW + 1)]), &on(), NOW + 4);
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Failed, Some("Its turn stopped with an error.")), "one that says nothing more");

        let mut r = asked();
        r.store.prs.get_mut("o/r#7").unwrap().rounds[0].by_hand = true;
        let failed = board(vec![pr(7, HEAD)], vec![session(Status::Error, NOW + QUIET_MS)]);
        r.due(&failed, &on(), NOW + QUIET_MS + 1);
        assert_eq!(stage(&r), ReviewStage::Failed);
        assert!(r.due(&failed, &on(), NOW + QUIET_MS + 2).is_empty(), "asked for by hand: Try again's to do");
        let t = r.store.prs.get("o/r#7");
        let seat = past_error(seat_for(&on(), t, &failed.lanes, &failed.prs[0]), t, &failed);
        assert_eq!((seat.session, seat.instead_of.as_deref()), (None, Some("claude")), "Try again starts afresh");
    }

    /// A reviewer whose turn stopped with an error after new commits came in (a Cursor review's,
    /// hours into its turn) says so as its round makes way, and the next commit's round starts
    /// afresh on another account rather than being typed into the session that stopped, which
    /// took nothing in. Nor is a round handed to a kept session that shows such an error, however
    /// its own round ended.
    #[test]
    fn a_round_after_an_error_isnt_handed_to_the_session_that_stopped() {
        const GAVE_UP: &str = "The turn stopped with an error: Agent turn stopped after repeated resume attempts made no progress";
        let cursor = |status: Status, when: i64| Session { account: "cursor".into(), excerpt: Some(GAVE_UP.into()), ..at(S, status, when) };
        let asked = || {
            let mut r = Reviewer::default();
            let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
            r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            r
        };
        let mut r = asked();
        assert!(r.due(&board(vec![pr(7, NEXT)], vec![cursor(Status::Working, NOW + 1)]), &on(), NOW + 2).is_empty(), "waited on while it works");
        let late = NOW + 5 * 60 * 60_000;
        let failed = board(vec![pr(7, NEXT)], vec![cursor(Status::Error, late)]);
        assert!(r.due(&failed, &on(), late + 1).is_empty());
        let round = &r.store.prs["o/r#7"].rounds[0];
        let said = "Its turn stopped with an error: Agent turn stopped after repeated resume attempts made no progress.";
        assert_eq!((round.stage, round.parts[0].state, round.parts[0].note.as_deref()), (ReviewStage::Failed, PartState::Failed, Some(said)));
        assert!(round.errored());
        assert_eq!(kinds(&r.due(&failed, &on(), late + 2)), ["review 7 2222222 since None by auto instead of cursor"]);

        // Its round made way while it waited on nothing, its turn never taken, and its turn
        // stopped so after.
        let mut r = asked();
        r.due(&board(vec![pr(7, NEXT)], vec![cursor(Status::Idle, NOW - 1)]), &on(), NOW + 2);
        assert!(!r.store.prs["o/r#7"].rounds[0].errored());
        let now = NOW + 3 + QUIET_MS;
        assert_eq!(kinds(&r.due(&board(vec![pr(7, NEXT)], vec![cursor(Status::Error, NOW + 3)]), &on(), now)), ["review 7 2222222 since None by auto instead of cursor"]);
        let mut r = asked();
        r.due(&board(vec![pr(7, NEXT)], vec![cursor(Status::Idle, NOW - 1)]), &on(), NOW + 2);
        let limited = Session { limit: Some(crate::model::SessionLimit { at: NOW + 3, resets_at: None, ..Default::default() }), ..cursor(Status::Error, NOW + 3) };
        assert_eq!(kinds(&r.due(&board(vec![pr(7, NEXT)], vec![limited]), &on(), now)), ["review 7 2222222 since None by auto"], "a usage limit goes its own way");
    }

    #[test]
    fn an_errors_words_are_said_once() {
        let said = |excerpt: Option<&str>| errored_note(&Session { excerpt: excerpt.map(String::from), ..session(Status::Error, NOW) });
        assert_eq!(said(Some("The turn stopped with an error: [resource_exhausted] Error")), "Its turn stopped with an error: [resource_exhausted] Error.");
        assert_eq!(said(Some("The turn stopped with an error")), "Its turn stopped with an error.");
        assert_eq!(said(Some("NOT_FOUND (code 404): models/kestrel-b is not found")), "Its turn stopped with an error: NOT_FOUND (code 404): models/kestrel-b is not found.");
        assert_eq!(said(Some("Connection failed.\nRetry later")), "Its turn stopped with an error: Connection failed.");
        assert_eq!(said(None), "Its turn stopped with an error.");
    }

    /// A round with nothing at work on it for hours is given up on, a PR's that's no longer listed
    /// too, which `next` never looks at: it held a place among the reviews that run at once for as
    /// long as the PR was remembered. One whose session is at work, or that Codealong carries on
    /// once its connection is back, waits on.
    #[test]
    fn a_round_with_nothing_at_work_on_it_for_hours_is_given_up_on() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD), pr(8, HEAD)], vec![]), &on(), NOW);
        assert_eq!(jobs.len(), 2);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, "claude:claude:seven", NOW)]), NOW).unwrap();
        r.told(&jobs[1], Went::Started(vec![started(AUTO, "claude:claude:eight", NOW)]), NOW).unwrap();
        // Both left the board, their sessions gone: they hold the two places until they're given up on.
        let later = board(vec![pr(9, HEAD)], vec![]);
        assert!(r.due(&later, &on(), NOW + STUCK_MS).is_empty());
        assert_eq!(kinds(&r.due(&later, &on(), NOW + STUCK_MS + 1)), ["review 9 1111111 since None by auto"]);
        for key in ["o/r#7", "o/r#8"] {
            let round = &r.store.prs[key].rounds[0];
            assert_eq!((round.stage, round.note.as_deref(), round.parts[0].state), (ReviewStage::Failed, Some(STUCK), PartState::Failed));
        }

        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let working = board(vec![], vec![session(Status::Working, NOW + 1)]);
        r.due(&working, &on(), NOW + 2 * STUCK_MS);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing, "at work");
        let lost = Session { connection_lost: Some(crate::model::ConnectionLost { at: NOW + 1, continues: true }), ..session(Status::Unread, NOW + 1) };
        r.due(&board(vec![], vec![lost]), &on(), NOW + 2 * STUCK_MS);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing, "to be carried on");
        let ended = board(vec![], vec![session(Status::Idle, NOW + STUCK_MS)]);
        r.due(&ended, &on(), NOW + 2 * STUCK_MS);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing, "it did something lately");
        r.due(&ended, &on(), NOW + 2 * STUCK_MS + 1);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);

        // A listed PR's round is `next`'s: hours after, with Codealong closed meanwhile, a turn
        // that ended is still read and one cut off told to carry on. One that never took the turn
        // it was asked is given up on.
        let asked = || {
            let mut r = Reviewer::default();
            let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
            r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            r
        };
        let late = NOW + 2 * STUCK_MS;
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        assert_eq!(kinds(&asked().due(&done, &on(), late)), [format!("read 7 part 0 in {S}")]);
        let cut = board(vec![pr(7, HEAD)], vec![Session { live: false, cut_off: Some(NOW + 60_000), ..session(Status::Error, NOW + 60_000) }]);
        assert_eq!(kinds(&asked().due(&cut, &on(), late)), [format!("carry on 7 part 0 in {S} on None at None")]);
        let mut r = asked();
        let never = board(vec![pr(7, HEAD)], vec![session(Status::Idle, NOW - 60_000)]);
        assert!(r.due(&never, &on(), NOW + STUCK_MS).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing);
        r.due(&never, &on(), NOW + STUCK_MS + 1);
        let round = &r.store.prs["o/r#7"].rounds[0];
        assert_eq!((round.stage, round.note.as_deref()), (ReviewStage::Failed, Some(STUCK)));
    }

    /// A turn that ended with no review after it is waited on while its session runs, a while: its
    /// record can come after the status that says the turn ended. Then, or at once where nothing
    /// runs it, it stopped without one. An error you looked at, which reads as idle after, too.
    #[test]
    fn a_running_session_without_a_review_is_waited_on_a_while() {
        assert_eq!(without_review(&session(Status::Idle, NOW), NOW + WRITES_MS - 1), Went::NotYet);
        assert_eq!(without_review(&session(Status::Idle, NOW), NOW + WRITES_MS), Went::NoReview);
        assert_eq!(without_review(&Session { live: false, ..session(Status::Idle, NOW) }, NOW + 1), Went::NoReview);
    }

    /// A review started afresh after an error, on the same account, whose start named no session
    /// (Antigravity in a terminal), is the new session that shows, not one that stopped a moment
    /// before, which reads as started since where its harness keeps no start time: on the retry,
    /// and on Try again after that one stopped too.
    #[test]
    fn a_review_started_afresh_isnt_found_in_the_session_that_stopped() {
        let review = |key: &str, status: Status, when: i64| Session { first_prompt: Some(format!("{} at 1111111", opening(&pr(7, HEAD)))), started_at: None, ..at(key, status, when) };
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let stopped = review(S, Status::Error, NOW + QUIET_MS);
        r.due(&board(vec![pr(7, HEAD)], vec![stopped.clone()]), &on(), NOW + QUIET_MS + 1);
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![stopped.clone()]), &on(), NOW + QUIET_MS + 2);
        assert_eq!(kinds(&jobs), ["review 7 1111111 since None by auto instead of claude"]);
        let asked = NOW + QUIET_MS + 3;
        let pending = Pending { lane: "/r".into(), account: "claude".into(), at: asked };
        r.told(&jobs[0], Went::Started(vec![Part::asked(AUTO, None, Some(pending), asked)]), asked).unwrap();
        let shown = board(vec![pr(7, HEAD)], vec![stopped.clone(), review("claude:claude:afresh", Status::Working, asked + 20_000)]);
        r.due(&shown, &on(), asked + 20_001);
        let t = &r.store.prs["o/r#7"];
        assert_eq!((t.rounds[1].parts[0].session.as_deref(), t.sessions[AUTO].as_str()), (Some("claude:claude:afresh"), "claude:claude:afresh"));

        let second = review("claude:claude:afresh", Status::Error, asked + 25_000);
        r.due(&board(vec![pr(7, HEAD)], vec![stopped.clone(), second.clone()]), &on(), asked + 25_001);
        assert_eq!(r.store.prs["o/r#7"].rounds[1].stage, ReviewStage::Failed);
        let third = asked + 30_000;
        let again = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, seat: seat(&on(), None), by_hand: true };
        let pending = Pending { lane: "/r".into(), account: "claude".into(), at: third };
        r.told(&again, Went::Started(vec![Part::asked(AUTO, None, Some(pending), third)]), third).unwrap();
        let shown = board(vec![pr(7, HEAD)], vec![stopped, second, review("claude:claude:third", Status::Working, third + 20_000)]);
        r.due(&shown, &on(), third + 20_001);
        assert_eq!(r.store.prs["o/r#7"].rounds[2].parts[0].session.as_deref(), Some("claude:claude:third"));
    }

    /// Another model's limit doesn't keep a review off an account whose own model has room: a
    /// group's pick names no model where the account's own will do.
    #[test]
    fn another_models_limit_doesnt_keep_a_review_off_an_account() {
        use crate::config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        use crate::model::{Meter, Severity, Usage};
        let home = fixtures::scratch("review-own-model");
        std::fs::write(home.join("settings.json"), r#"{"model": "opus"}"#).unwrap();
        let account = |name: &str, harness: &str, home: String| AccountCfg { name: name.into(), harness: harness.into(), home, command: Some(harness.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None };
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("codex", "codex", "/Users/me/.codex".into()), account("claude", "claude", home.to_string_lossy().into_owned())], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "reviewers".into(), strategy: RoutingStrategy::Fallback, members: vec![member("codex"), member("claude")], ..RoutingGroupCfg::default() }];
        let sonnet = Meter { key: "week-sonnet".into(), label: "Sonnet".into(), window: "week".into(), percent: 100.0, resets_at: None, severity: Severity::Critical, model: Some("sonnet".into()) };
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        b.usage = vec![Usage { account: "claude".into(), harness: Harness::Claude, plan: None, meters: vec![sonnet], as_of: Some(NOW), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None }];
        let seat = Seat { instead_of: Some("codex".into()), ..named_seat("reviewers", "", "", None) };
        assert_eq!(reviewer_place(&cfg, &b, &seat, None, None).map(|(account, ..)| account).as_deref(), Ok("claude"));
    }

    /// A review tried again after its reviewer's turn stopped with an error starts on another of
    /// its group's accounts than that one's while another can start it, else on that one again.
    #[test]
    fn a_review_after_an_error_starts_on_another_account_where_one_can() {
        use crate::config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        let account = |name: &str, harness: &str| AccountCfg { name: name.into(), harness: harness.into(), home: format!("/Users/me/.{name}"), command: Some(harness.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None };
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("claude", "claude"), account("codex", "codex")], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "reviewers".into(), strategy: RoutingStrategy::Fallback, members: vec![member("claude"), member("codex")], ..RoutingGroupCfg::default() }];
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let picks = |cfg: &Config, b: &Board, instead_of: Option<&str>| {
            let seat = Seat { instead_of: instead_of.map(String::from), ..named_seat("reviewers", "", "", None) };
            reviewer_place(cfg, b, &seat, None, None).map(|(account, ..)| account)
        };
        assert_eq!(picks(&cfg, &b, None).as_deref(), Ok("claude"));
        assert_eq!(picks(&cfg, &b, Some("claude")).as_deref(), Ok("codex"));
        let signed_out = crate::model::Usage { account: "codex".into(), harness: Harness::Codex, plan: None, meters: Vec::new(), as_of: Some(NOW), error: None, needs_sign_in: true, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None };
        b.usage = vec![signed_out];
        assert_eq!(picks(&cfg, &b, Some("claude")).as_deref(), Ok("claude"), "the other can't take it either");
        b.usage.clear();
        cfg.routing.groups[0].members.pop();
        assert_eq!(picks(&cfg, &b, Some("claude")).as_deref(), Ok("claude"), "the only one there is");
    }

    #[test]
    fn reviews_are_kept_across_launches_and_forgotten_long_after() {
        let dir = fixtures::scratch("autoreview");
        let path = dir.join("reviews.json");
        let mut r = Reviewer { path: Some(path.clone()), ..Reviewer::default() };
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let mut again = Reviewer { store: crate::store::load_whole(&path, WHAT), path: Some(path), ..Reviewer::default() };
        assert_eq!(again.store, r.store);
        // Under way, it's followed: nothing new starts for that commit.
        assert!(again.due(&board(vec![pr(7, HEAD)], vec![session(Status::Working, NOW + 1)]), &on(), NOW + 2).is_empty());
        // Ended, and the PR no longer waits on you: forgotten a month on.
        let b = board(vec![pr(7, HEAD)], vec![session(Status::Idle, NOW + 3)]);
        read(&mut again, &b, &on(), NOW + 4, "A.", "Claude Code");
        let job = again.due(&b, &on(), NOW + 4).pop().unwrap();
        again.told(&job, Went::Kept(None), NOW + 5).unwrap();
        again.due(&board(vec![], vec![]), &on(), NOW + 6);
        assert!(again.store.prs.contains_key("o/r#7"));
        again.due(&board(vec![], vec![]), &on(), NOW + 6 + KEEP_MS);
        assert!(again.store.prs.is_empty());
    }

    fn item(kind: &'static str, at: i64, text: &str) -> Item {
        crate::transcript::item(at, kind, text)
    }

    #[test]
    fn a_prs_written_reviews_are_listed_latest_first_with_their_comments() {
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        assert!(written(&r.store, "o/r#7").is_empty(), "under way: nothing written yet");
        let b = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 1)]);
        let review = "Two problems.\n\n```review-comments\n[{\"path\": \"src/a.rs\", \"line\": 2, \"body\": \"This panics.\"}]\n```";
        read(&mut r, &b, &on(), NOW + 2, review, "Claude Code, claude-opus-5-5");
        let job = r.due(&b, &on(), NOW + 3).pop().unwrap();
        r.told(&job, Went::Drafted("https://github.com/o/r/pull/7/files".into()), NOW + 4).unwrap();
        let got = written(&r.store, "O/R#7");
        assert_eq!(got.len(), 1);
        let w = &got[0];
        assert_eq!((w.head.as_str(), w.stage, w.at, w.session.as_deref(), w.agent.as_deref(), w.link.as_deref()), (HEAD, ReviewStage::Drafted, NOW + 4, Some(S), Some("Claude Code, claude-opus-5-5"), Some("https://github.com/o/r/pull/7/files")));
        assert_eq!((w.summary.as_str(), w.comments.clone()), ("Two problems.", vec![LineComment { path: "src/a.rs".into(), line: 2, body: "This panics.".into() }]));
        // A later round comes first; one that wrote nothing isn't listed.
        r.store.prs.get_mut("o/r#7").unwrap().rounds.push(Round::new(NEXT, ReviewStage::Failed, NOW + 5));
        let mut later = Round::new("3333333cccc", ReviewStage::Posted, NOW + 6);
        later.parts = vec![Part { state: PartState::Done, review: Some("All fixed.".into()), ..started(AUTO, S, NOW + 5) }];
        r.store.prs.get_mut("o/r#7").unwrap().rounds.push(later);
        let heads: Vec<String> = written(&r.store, "o/r#7").into_iter().map(|w| w.head).collect();
        assert_eq!(heads, ["3333333cccc", HEAD]);
        assert!(written(&r.store, "o/r#8").is_empty());
    }

    #[test]
    fn the_review_is_the_last_run_of_replies_after_it_was_asked_for() {
        let items = vec![item("you", NOW, "Review it"), item("agent", NOW + 1, "Let me read the diff."), item("tool", NOW + 2, "Read · pr.diff"), item("agent", NOW + 3, "Two problems."), item("agent", NOW + 4, "1. `a.rs:3` panics."), item("note", NOW + 5, "compacted")];
        assert_eq!(reply_after(&items, NOW, NOW).as_deref(), Some("Two problems.\n\n1. `a.rs:3` panics."));
        // Not after it was asked for: an earlier turn's.
        assert_eq!(reply_after(&items, NOW + 3_500, NOW), None);
        // Ended on a call, or a prompt.
        assert_eq!(reply_after(&items[..3], NOW, NOW), None);
        assert_eq!(reply_after(&[item("agent", NOW, "x"), item("you", NOW + 1, "again")], NOW, NOW + 1), None);
        assert_eq!(reply_after(&[], NOW, NOW), None);
    }

    #[test]
    fn a_review_its_record_keeps_no_time_for_is_as_new_as_its_prompt() {
        // As Cursor's command line records a turn: a time for the prompt alone, the minute it was
        // written in, so one asked for at 13:11:36 says 13:11.
        let at = 1_792_527_096_166;
        let minute = 1_792_527_060_000;
        let items = vec![item("you", minute, "Review it"), item("agent", 0, "Let me read the diff."), item("tool", 0, "Read · pr.diff"), item("agent", 0, "Two problems.")];
        assert_eq!(reply_after(&items, at, minute).as_deref(), Some("Two problems."));
        assert_eq!(reply_after(&items, at, minute + 60_000).as_deref(), Some("Two problems."));
        // The turn before's, while the prompt that asked for this one hasn't reached the record:
        // its prompt is from a minute before.
        assert_eq!(reply_after(&items, at, minute - 1), None);
        assert_eq!(reply_after(&items, at, at - 10 * 60_000), None);
    }

    #[test]
    fn what_the_session_is_told() {
        let files = Reading { md: "[pr-7.md](files/aa/pr-7.md)".into(), diff: "[pr-7.diff](files/bb/pr-7.diff)".into(), changes: Some("[pr-7-to-2222222.diff](files/cc/pr-7-to-2222222.diff)".into()) };
        let first = first_prompt(&pr(7, HEAD), HEAD, None, false, "gwen", &Goes::Post(ReviewPost::Draft), INSTRUCTIONS, &files);
        assert!(first.starts_with("Review pull request #7 in o/r, “Add teams” (https://github.com/o/r/pull/7), by ana: it merges teams into main, and is at commit 1111111."), "{first}");
        for part in ["[pr-7.md](files/aa/pr-7.md)", NUMBERED, "without its branch", INSTRUCTIONS, "Don't change any files, commit, push, or post on GitHub.", "left as a draft that only gwen sees", "`review-comments`", "`SKIP: `"] {
            assert!(first.contains(part), "{part}: {first}");
        }
        assert!(!first.contains("earlier review"));
        // Instructions of your own take the place of Codealong's; the rest is said either way.
        let mine = "Start two subagents, one on Opus and one on Sonnet, and combine what they find.";
        let later = first_prompt(&pr(7, NEXT), NEXT, Some(HEAD), true, "gwen", &Goes::Post(ReviewPost::None), mine, &files);
        assert!(later.contains(mine) && !later.contains(INSTRUCTIONS), "{later}");
        for part in ["has its branch checked out", "An earlier review of commit 1111111", "[pr-7-to-2222222.diff]", "for gwen to read here; nothing is posted", "Don't change any files"] {
            assert!(later.contains(part), "{part}: {later}");
        }
        assert!(!later.contains("review-comments"), "nothing posted, nothing to lay out: {later}");
        let again = again_prompt(&pr(7, NEXT), NEXT, Some(HEAD), "gwen", &Goes::Post(ReviewPost::Comment), mine, &files);
        assert!(again.starts_with("#7 “Add teams” has new commits since you reviewed 1111111: it's at 2222222 now."), "{again}");
        assert!(again.contains("What changed since 1111111 is in [pr-7-to-2222222.diff]") && again.contains("as a comment from gwen's GitHub account") && again.contains(mine), "{again}");
        let rewritten = again_prompt(&pr(7, NEXT), NEXT, Some(HEAD), "gwen", &Goes::Post(ReviewPost::Draft), INSTRUCTIONS, &Reading { changes: None, ..files });
        assert!(rewritten.contains("rewritten since then (rebased or force-pushed)"), "{rewritten}");
    }

    /// Two files: one changed in two places, one new.
    const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs\nindex 1..2 100644\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,3 +1,4 @@\n fn a() {\n-    old();\n+    new();\n+    more();\n }\n\n@@ -10,2 +11,2 @@ fn b() {\n-    x\n+    y\n }\ndiff --git a/docs/new file.md b/docs/new file.md\nnew file mode 100644\n--- /dev/null\n+++ b/docs/new file.md\n@@ -0,0 +1,2 @@\n+# New\n++++ not a header\n";

    #[test]
    fn a_diff_is_numbered_by_each_lines_place_in_the_new_version() {
        let n = numbered(DIFF);
        let lines: Vec<&str> = n.lines().collect();
        assert_eq!(lines[4], "@@ -1,3 +1,4 @@");
        assert_eq!(&lines[5..10], ["    1  fn a() {", "      -    old();", "    2 +    new();", "    3 +    more();", "    4  }"]);
        // An empty context line keeps its number.
        assert_eq!(lines[10], "    5 ");
        assert_eq!(&lines[12..15], ["      -    x", "   11 +    y", "   12  }"]);
        assert_eq!(lines.last(), Some(&"    2 ++++ not a header"));
        let can = commentable(DIFF);
        let mut a: Vec<u64> = can["src/a.rs"].iter().copied().collect();
        a.sort();
        assert_eq!(a, [1, 2, 3, 4, 5, 11, 12]);
        assert_eq!(can["docs/new file.md"].len(), 2);
        // GitHub's compare files have no +++ line: the name comes from the diff line.
        let compare = "diff --git a/b.rs b/b.rs\n@@ -5,1 +5,2 @@\n x\n+y\n";
        assert_eq!(commentable(compare)["b.rs"], [5, 6].into_iter().collect());
    }

    #[test]
    fn the_last_message_is_a_summary_and_comments_on_lines() {
        let reply = "Two problems, one serious.\n\n```review-comments\n[{\"path\": \"src/a.rs\", \"line\": 2, \"body\": \"This panics on empty input.\"}, {\"path\": \"b/src/a.rs\", \"line\": \"11\", \"body\": \"Off by one.\"}]\n```\n\nOtherwise fine.";
        let (summary, comments) = parse_reply(reply);
        assert_eq!(summary, "Two problems, one serious.\n\nOtherwise fine.");
        assert_eq!(comments, [c("src/a.rs", 2, "This panics on empty input."), c("src/a.rs", 11, "Off by one.")]);
        // No block, or one that doesn't read: the message whole.
        assert_eq!(parse_reply("Looks right."), ("Looks right.".to_string(), vec![]));
        let broken = "Two problems.\n```review-comments\n[{\"path\": \"a.rs\"}]\n```";
        assert_eq!(parse_reply(broken), (broken.to_string(), vec![]));
        assert_eq!(skipped("SKIP: the diff is a vendored library"), Some("the diff is a vendored library".into()));
        assert_eq!(skipped("skip:"), Some("Its agent couldn't review it.".into()));
        assert_eq!(skipped("Skipping the tests, the rest is fine."), None);
    }

    fn c(path: &str, line: u64, body: &str) -> LineComment {
        LineComment { path: path.into(), line, body: body.into() }
    }

    #[test]
    fn a_draft_review_puts_each_comment_on_its_line_where_github_takes_it() {
        let lines = commentable(DIFF);
        let comments = vec![c("src/a.rs", 2, "This panics."), c("src/a.rs", 7, "Not in the diff."), c("docs/new file.md", 1, "Typo.")];
        let plan = draft_plan("Two problems.", comments.clone(), &lines, None, &pr(7, HEAD), HEAD, "Claude Code", NOW);
        assert_eq!(plan.add_to, None);
        assert_eq!(plan.threads, [c("src/a.rs", 2, "This panics."), c("docs/new file.md", 1, "Typo.")]);
        assert!(plan.body.starts_with("Two problems.\n\n**On other lines**\n\n**`src/a.rs` line 7**\nhttps://github.com/o/r/blob/1111111aaaa/src/a.rs#L7\n\nNot in the diff.\n\n<sub>Reviewed 1111111 with Claude Code · drafted via Codealong</sub>"), "{}", plan.body);
        assert!(plan.body.ends_with(&draft_mark("o/r#7", HEAD, NOW)));
        // Your draft at the same commit: added to, after what you wrote.
        let mine = PendingReview { id: "R_1".into(), body: "My notes.".into(), commit: Some(HEAD.into()) };
        let plan = draft_plan("Two problems.", comments.clone(), &lines, Some(&mine), &pr(7, HEAD), HEAD, "Claude Code", NOW);
        assert_eq!((plan.add_to.as_deref(), plan.threads.len()), (Some("R_1"), 2));
        assert!(plan.body.starts_with("My notes.\n\n---\n\nTwo problems."), "{}", plan.body);
        // Begun on another commit: every comment in its text, linked at the reviewed commit.
        let older = PendingReview { commit: Some(NEXT.into()), body: String::new(), ..mine };
        let plan = draft_plan("Two problems.", comments, &lines, Some(&older), &pr(7, HEAD), HEAD, "Claude Code", NOW);
        assert!(plan.threads.is_empty());
        assert!(plan.body.starts_with("Two problems.\n\n**On other lines**") && plan.body.contains("docs/new%20file.md#L1"), "{}", plan.body);
    }

    #[test]
    fn a_comment_has_its_line_comments_written_in_under_links() {
        let body = comment_body("  Looks right.\n", &[], &pr(7, HEAD), HEAD, "Claude Code, claude-opus-5-5");
        assert_eq!(body, "Looks right.\n\n<sub>Reviewed 1111111 with Claude Code, claude-opus-5-5 · posted via Codealong</sub>\n<!-- codealong-review o/r#7 1111111aaaa -->");
        let body = comment_body("One thing.", &[c("src/a.rs", 2, "This panics.")], &pr(7, HEAD), HEAD, "Codex");
        assert!(body.starts_with("One thing.\n\n**`src/a.rs` line 2**\nhttps://github.com/o/r/blob/1111111aaaa/src/a.rs#L2\n\nThis panics.\n\n<sub>"), "{body}");
        let long = comment_body(&"x".repeat(COMMENT_MAX + 10), &[], &pr(7, HEAD), HEAD, "Codex");
        assert!(long.len() < 65_536 && long.contains("cut short"));
    }

    #[test]
    fn a_review_of_your_pr_goes_under_the_session_it_goes_back_to() {
        let review = |key: &str, pr: &str| Session { helper: Some(crate::model::Helper { pr: Some(pr.into()), ..Default::default() }), ..fixtures::session(key) };
        let lanes_with = |opener: Session| vec![fixtures::lane("/r", vec![opener, review("codex:codex:own", "o/r#7"), review("codex:codex:theirs", "o/r#8")])];
        let prs = [PrItem { mine: true, primary: Some("claude:claude:opener".into()), ..pr(7, HEAD) }, pr(8, HEAD)];
        let parent = |lanes: &[Lane], k: &str| lanes[0].sessions.iter().find(|s| s.key == k).and_then(|s| s.helper.as_ref()?.parent.clone());
        let mut lanes = lanes_with(fixtures::session("claude:claude:opener"));
        nest_own(&mut lanes, &prs);
        assert_eq!(parent(&lanes, "codex:codex:own").as_deref(), Some("claude:claude:opener"));
        // A PR that waits on your review has no session of yours to go under.
        assert_eq!(parent(&lanes, "codex:codex:theirs"), None);
        // Nor one whose session is done with.
        let mut lanes = lanes_with(Session { archived: true, ..fixtures::session("claude:claude:opener") });
        nest_own(&mut lanes, &prs);
        assert_eq!(parent(&lanes, "codex:codex:own"), None);

        // A worker helper's PR nests its review under the helper's top-level session so it stays
        // visible rather than two levels down; when that parent is archived, under the helper.
        let lead = fixtures::session("claude:claude:lead");
        let worker = Session { helper: Some(crate::model::Helper { parent: Some("claude:claude:lead".into()), ..Default::default() }), ..fixtures::session("claude:claude:worker") };
        let helper_prs = [PrItem { mine: true, primary: Some("claude:claude:worker".into()), ..pr(7, HEAD) }];
        let mut lanes = vec![fixtures::lane("/r", vec![lead.clone(), worker.clone(), review("codex:codex:own", "o/r#7")])];
        nest_own(&mut lanes, &helper_prs);
        assert_eq!(parent(&lanes, "codex:codex:own").as_deref(), Some("claude:claude:lead"));
        let mut lanes = vec![fixtures::lane("/r", vec![Session { archived: true, ..lead }, worker, review("codex:codex:own", "o/r#7")])];
        nest_own(&mut lanes, &helper_prs);
        assert_eq!(parent(&lanes, "codex:codex:own").as_deref(), Some("claude:claude:worker"));
    }

    #[test]
    fn a_worker_helpers_own_pr_is_reviewed_while_review_helpers_and_taken_over_parents_are_not() {
        let lead = fixtures::session("claude:claude:lead");
        let worker = Session {
            status: Status::Idle,
            helper: Some(crate::model::Helper { parent: Some("claude:claude:lead".into()), ..Default::default() }),
            ..fixtures::session("claude:claude:worker")
        };
        let reviewer = Session {
            status: Status::Unread,
            last_activity: NOW + 60_000,
            helper: Some(crate::model::Helper { pr: Some("o/r#7".into()), ..Default::default() }),
            ..fixtures::session(S)
        };
        let lanes = vec![fixtures::lane("/r", vec![lead.clone(), worker.clone(), reviewer.clone()])];
        let worker_pr = PrItem { primary: Some(worker.key.clone()), ..mine(7, HEAD) };
        let review_pr = PrItem { primary: Some(reviewer.key.clone()), ..mine(7, HEAD) };
        let taken_over = PrItem { primary: Some(lead.key.clone()), taken_over: true, ..mine(7, HEAD) };

        assert!(wants_own(&own(), &lanes, &worker_pr), "worker helper's PR gets own-PR review");
        assert!(!wants_own(&own(), &lanes, &review_pr), "a review session is never a PR's origin");
        assert!(!wants_own(&own(), &lanes, &taken_over), "parent that took over a done helper is not origin");

        let b = board(vec![worker_pr], vec![lead, worker.clone(), reviewer]);
        let mut r = Reviewer::default();
        let job = r.due(&b, &own(), NOW).pop().unwrap();
        assert_eq!(kinds(std::slice::from_ref(&job)), ["review 7 1111111 since None by auto"]);
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        read(&mut r, &b, &own(), NOW + 61_000, "Fix this bug.\n\nVerdict: request changes", "Codex");
        let post = r.due(&b, &own(), NOW + 62_000).pop().unwrap();
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        let send = r.due(&b, &own(), NOW + 64_000).pop().unwrap();
        assert!(matches!(send, Job::Send { ref session, .. } if session == &worker.key), "sent to worker helper: {send:?}");
    }

    #[test]
    fn an_own_pr_review_started_while_open_finishes_and_sends_after_merge_but_not_after_close() {
        let maker = Session { status: Status::Idle, ..fixtures::session(MAKER) };
        let open_pr = mine(7, HEAD);
        let merged_pr = PrItem { state: PrState::Merged, ..open_pr.clone() };
        let closed_pr = PrItem { state: PrState::Closed, ..open_pr.clone() };
        let lanes = vec![fixtures::lane("/r", vec![maker.clone()])];

        // Nothing new starts automatically for a PR that has already merged.
        assert!(!wants_own(&own(), &lanes, &merged_pr));
        assert!(Reviewer::default().due(&board(vec![merged_pr.clone()], vec![maker.clone()]), &own(), NOW).is_empty());

        // Started while open, the PR merges before the review finishes: the round still reads,
        // keeps without a closed note, and sends the findings to its session.
        let mut r = Reviewer::default();
        let job = r.due(&board(vec![open_pr], vec![maker.clone()]), &own(), NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let merged_board = board(vec![merged_pr.clone()], vec![maker.clone(), session(Status::Unread, NOW + 60_000)]);
        read(&mut r, &merged_board, &own(), NOW + 61_000, "Bug here.\n\nVerdict: request changes", "Codex");
        let post = r.due(&merged_board, &own(), NOW + 62_000).pop().unwrap();
        assert_eq!(own::closed_note(&merged_pr, false), None);
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();

        // Closed without merging: never sent even while the kept round is unsent and not busy.
        let closed_board = board(vec![closed_pr.clone()], vec![maker.clone()]);
        assert!(r.due(&closed_board, &own(), NOW + 64_000).is_empty());
        assert!(own::closed_note(&closed_pr, false).is_some());

        // Merged: the same unsent round produces Job::Send to its primary session.
        let send = r.due(&merged_board, &own(), NOW + 65_000).pop().unwrap();
        assert!(matches!(send, Job::Send { ref session, .. } if session == MAKER), "sent after merge: {send:?}");

        // A manual review of someone else's merged PR tells its reviewer the review stays local.
        let their_merged = PrItem { state: PrState::Merged, ..pr(8, HEAD) };
        assert_eq!(goes(&ReviewsCfg { post: ReviewPost::Draft, ..on() }, &lanes, &their_merged), Goes::Post(ReviewPost::None));
        assert_eq!(goes(&ReviewsCfg { post: ReviewPost::Comment, ..on() }, &lanes, &their_merged), Goes::Post(ReviewPost::None));
    }

    #[test]
    fn an_own_pr_review_whose_session_shows_after_merge_is_recovered_and_sent() {
        let maker = Session { status: Status::Idle, ..fixtures::session(MAKER) };
        let open_pr = mine(7, HEAD);
        let merged_pr = PrItem { state: PrState::Merged, ..open_pr.clone() };
        let mut r = Reviewer::default();
        let job = r.due(&board(vec![open_pr.clone()], vec![maker.clone()]), &own(), NOW).pop().unwrap();
        // Start didn't name its session; it times out (`NEVER_SHOWED`) while open.
        let pending = Pending { account: "codex".into(), lane: "/r".into(), at: NOW };
        r.told(&job, Went::Started(vec![Part { pending: Some(pending), ..Part::asked(AUTO, None, None, NOW) }]), NOW).unwrap();
        assert!(r.due(&board(vec![open_pr], vec![maker.clone()]), &own(), NOW + SHOW_MS + 1).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);

        // PR merges, then the late reviewer session appears at work on the same PR: `due` takes
        // the round up, reads it once done, and sends it to the opener.
        let late = Session {
            account: "codex".into(),
            status: Status::Working,
            started_at: Some(NOW + 500),
            last_activity: NOW + SHOW_MS + 2_000,
            first_prompt: Some("Review pull request #7 in o/r (https://github.com/o/r/pull/7)".into()),
            ..fixtures::session(S)
        };
        let merged_working = board(vec![merged_pr.clone()], vec![maker.clone(), late.clone()]);
        assert!(r.due(&merged_working, &own(), NOW + SHOW_MS + 2_000).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing);

        let merged_done = board(vec![merged_pr], vec![maker, Session { status: Status::Unread, last_activity: NOW + SHOW_MS + 10_000, ..late }]);
        read(&mut r, &merged_done, &own(), NOW + SHOW_MS + 11_000, "Real bug.\n\nVerdict: request changes", "Codex");
        let post = r.due(&merged_done, &own(), NOW + SHOW_MS + 12_000).pop().unwrap();
        r.told(&post, Went::Kept(None), NOW + SHOW_MS + 13_000).unwrap();
        let send = r.due(&merged_done, &own(), NOW + SHOW_MS + 14_000).pop().unwrap();
        assert!(matches!(send, Job::Send { ref session, .. } if session == MAKER));
    }

    #[test]
    fn turning_reviews_off_before_merge_ends_an_in_flight_automatic_round_for_cleanup() {
        let maker = Session { status: Status::Idle, ..fixtures::session(MAKER) };
        let open_pr = mine(7, HEAD);
        let merged_pr = PrItem { state: PrState::Merged, ..open_pr.clone() };
        let mut r = Reviewer::default();
        let job = r.due(&board(vec![open_pr], vec![maker.clone()]), &own(), NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();

        // User turns all automatic reviews off, then the PR merges: `due` ends the stalled round
        // immediately so `apply` no longer reports `Reviewing` and `reviewdone` can archive it.
        let off = ReviewsCfg::default();
        let mut merged_board = board(vec![merged_pr], vec![maker, session(Status::Idle, NOW + 60_000)]);
        assert!(r.due(&merged_board, &off, NOW + 61_000).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        apply(&mut merged_board.prs, &r.store, &off, &Default::default(), &Default::default(), &merged_board.lanes, &Default::default(), NOW + 61_000);
        assert_eq!(merged_board.prs[0].auto_review.as_ref().map(|a| a.stage), Some(ReviewStage::Failed));
    }

    #[test]
    fn every_session_a_review_asked_is_a_helper_of_its_pr() {
        let mut round = Round::new(HEAD, ReviewStage::Posted, NOW);
        // The first round's session, gone on in a copy the next round asked.
        round.parts = vec![started(AUTO, "claude:claude:first", NOW)];
        let mut next = Round::new(NEXT, ReviewStage::Reviewing, NOW + 1);
        next.parts = vec![started(AUTO, S, NOW + 1), Part::failed(AUTO, "no account".into(), NOW + 1)];
        let tracked = Tracked { sessions: [(AUTO.to_string(), S.to_string())].into(), rounds: vec![round, next] };
        let store = Store { prs: [("o/r#7".to_string(), tracked), ("o/r#8".to_string(), Tracked::default())].into() };
        let got = reviewers(&store, &[]);
        assert_eq!(got.len(), 2);
        assert_eq!((got.get("claude:claude:first"), got.get(S)), (Some(&"o/r#7"), Some(&"o/r#7")));

        // A session no round holds whose first prompt is a review of a PR here, started since its
        // first round: one that showed after its round gave up on it, before a later round.
        let files = Reading { md: "m".into(), diff: "d".into(), changes: None };
        let asked = |pr: &PrItem| crate::util::one_line(&first_prompt(pr, HEAD, None, false, "gwen", &Goes::Post(ReviewPost::Draft), INSTRUCTIONS, &files), 140);
        let stray = |key: &str, first: &str, at: i64| Session { started_at: Some(at), first_prompt: Some(first.into()), ..fixtures::session(key) };
        let sessions = [
            stray("antigravity:antigravity:late", &asked(&pr(7, HEAD)), NOW + 5),
            // Case aside, as reviews.json keeps a PR's key.
            stray("codex:codex:cased", &asked(&PrItem { key: "O/R#7".into(), repo_slug: "O/R".into(), ..pr(7, HEAD) }), NOW + 5),
            // Not one from before its reviews began, nor one of a PR with no round here or none
            // here at all, nor another lane's copy of one shown as a visitor.
            stray("codex:codex:before", &asked(&pr(7, HEAD)), NOW - 2 * 60_000),
            stray("codex:codex:eight", &asked(&pr(8, HEAD)), NOW + 5),
            stray("codex:codex:seventy", &asked(&pr(70, HEAD)), NOW + 5),
            Session { visitor: Some("worked here".into()), ..stray("codex:codex:far", &asked(&pr(7, HEAD)), NOW + 5) },
            // Nor a session of yours about the PR, its link in brackets as a review's is.
            stray("claude:claude:mine", "Fix what the review of #7 (https://github.com/o/r/pull/7) raised", NOW + 5),
            // Nor what a round asked, which stays where the round has it.
            stray(S, &asked(&pr(8, HEAD)), NOW + 5),
        ];
        let got = reviewers(&store, &sessions);
        let of = |k: &str| got.get(k).copied();
        assert_eq!((of("antigravity:antigravity:late"), of("codex:codex:cased"), of(S)), (Some("o/r#7"), Some("o/r#7"), Some("o/r#7")));
        assert_eq!([of("codex:codex:before"), of("codex:codex:eight"), of("codex:codex:seventy"), of("codex:codex:far"), of("claude:claude:mine")], [None; 5]);

        // An opening cut short in a long repo name is the one PR here it fits, and none when two
        // repos here begin alike past what's kept.
        let long = |end: &str| format!("{}/{}{end}", "o".repeat(39), "r".repeat(100));
        let cut = asked(&PrItem { repo_slug: long("a"), ..pr(7, HEAD) });
        assert!(cut.ends_with('…'), "{cut}");
        let tracked = || Tracked { sessions: BTreeMap::new(), rounds: vec![Round::new(HEAD, ReviewStage::Failed, NOW)] };
        let store_of = |ends: &[&str]| Store { prs: ends.iter().map(|end| (format!("{}#7", long(end)), tracked())).collect() };
        let late = [stray("codex:codex:cut", &cut, NOW + 5)];
        assert_eq!(reviewers(&store_of(&["a"]), &late).get("codex:codex:cut").copied(), Some(format!("{}#7", long("a")).as_str()));
        assert!(reviewers(&store_of(&["a", "b"]), &late).is_empty());
    }

    #[test]
    fn reviews_open_no_terminal_unless_settings_say_so() {
        use Place::{Background as Bg, CodexApp, Codealong as Ca, Terminal as T};
        // Claude Code (a background service of its own), Codex, and Cursor (neither a service nor
        // Codealong's adapter), each with the places it offers.
        let (claude, codex, cursor) = ((true, vec![T, Bg, Ca]), (false, vec![CodexApp, T, Bg, Ca]), (false, vec![T, Bg]));
        let at = |start: ReviewStart| [&claude, &codex, &cursor].map(|(service, can)| first_of(start, *service, can));
        assert_eq!(ReviewStart::default(), ReviewStart::NoTerminal);
        // Background for Codex and Cursor is a terminal behind your windows: kept out.
        assert_eq!(at(ReviewStart::NoTerminal), [Some(Bg), Some(Ca), None]);
        assert_eq!(at(ReviewStart::Codealong), [Some(Ca), Some(Ca), None]);
        assert_eq!(at(ReviewStart::Background), [Some(Bg), Some(Ca), Some(Bg)]);
        assert_eq!(at(ReviewStart::Terminal), [Some(T), Some(T), Some(T)]);
        // A session that isn't running goes on only where it may: Codex in Codealong, never in a
        // terminal behind your windows, which is where it went on before.
        assert_eq!(first_of(ReviewStart::NoTerminal, false, &[T, Bg, CodexApp, Ca]), Some(Ca));
        assert_eq!(first_of(ReviewStart::NoTerminal, false, &[T, Bg]), None);
    }

    // ---- Your machines share reviews ----

    const STUDIO: &str = "aa11";
    const LAPTOP: &str = "bb22";

    /// This machine, `LAPTOP`, standing at `rank`, and the other machines it knows.
    fn machines(rank: Rank, others: Vec<Machine>) -> Machines {
        Machines { me: Some(shared::Me { key: LAPTOP.into(), rank }), others }
    }

    /// `reviewer_of` for this machine with reviews `t`, weighed as `apply` weighs them.
    fn reviewer<'a>(p: &PrItem, t: Option<&Tracked>, would: bool, m: &'a Machines, now: i64) -> Option<(&'a Machine, Option<&'a codealong_peer::pr::AutoReview>)> {
        reviewer_of(p, &shared_review(t, p.head_oid.as_deref().unwrap_or_default(), would), m, now)
    }

    /// Another machine, connected, listing each PR with whether it would review it and its latest
    /// round, which is also what it says of its reviews (`shared_review`).
    fn studio(rank: Rank, cards: Vec<(PrItem, bool, Option<AutoReview>)>) -> Machine {
        let said = |would: bool, r: Option<&AutoReview>| SharedReview {
            would,
            round: r.map(|r| Claim { head: r.head.clone(), state: claim_state(r.stage, false), at: r.at }),
            last_done: r.filter(|r| claim_state(r.stage, false) == ClaimState::Done).map(|r| r.at),
            ..SharedReview::default()
        };
        let prs = cards.into_iter().map(|(p, would, r)| PrItem { shared_review: said(would, r.as_ref()), auto_review: r, ..p }).collect();
        let prs = crate::peerfeed::pr_cards(&Board { generated_at: NOW, prs, ..Board::default() });
        Machine { key: STUDIO.into(), name: "Studio".into(), rank, online: true, last_seen: Some(NOW), fed_at: Some(NOW), prs, schedules: Default::default() }
    }

    /// A machine's round of commit `head` at `stage`, from `at`.
    fn round(stage: &str, head: &str, at: i64) -> Option<AutoReview> {
        Some(serde_json::from_value(serde_json::json!({ "stage": stage, "head": head, "at": at, "rounds": 1 })).expect("a round"))
    }

    /// Whose a review is, by the machine's name and the commit of its round there.
    fn named(r: Option<(&Machine, Option<&codealong_peer::pr::AutoReview>)>) -> Option<(String, Option<String>)> {
        r.map(|(m, r)| (m.name.clone(), r.map(|r| r.head.clone())))
    }

    #[test]
    fn the_first_in_line_of_your_machines_that_would_review_a_pr_reviews_it() {
        let p = pr(7, HEAD);
        let of = |me: Rank, them: Machine, would: bool| named(reviewer(&p, None, would, &machines(me, vec![them]), NOW));
        let theirs = Some(("Studio".to_string(), None));
        // A first choice comes before a backup, whichever this is.
        assert_eq!(of(Rank::Backup, studio(Rank::First, vec![(p.clone(), true, None)]), true), theirs);
        assert_eq!(of(Rank::First, studio(Rank::Backup, vec![(p.clone(), true, None)]), true), None);
        // Two first choices go by their keys, the same on both.
        assert_eq!(of(Rank::First, studio(Rank::First, vec![(p.clone(), true, None)]), true), theirs);
        // One that wouldn't review it (its reviews are off, it has no checkout) isn't in line.
        assert_eq!(of(Rank::Backup, studio(Rank::First, vec![(p.clone(), false, None)]), true), None);
        // This one wouldn't: the PR shows as the other's to review.
        assert_eq!(of(Rank::First, studio(Rank::Backup, vec![(p.clone(), true, None)]), false), theirs);
        // Away for a while: passed over; gone a moment, it's still the first.
        let away = |seen: i64| Machine { online: false, last_seen: Some(seen), ..studio(Rank::First, vec![(p.clone(), true, None)]) };
        assert_eq!(of(Rank::Backup, away(NOW - shared::AWAY_AFTER_MS), true), None);
        assert_eq!(of(Rank::Backup, away(NOW - 60_000), true), theirs);
        // One ahead that doesn't list the PR yet is waited for a while from when your review was
        // asked for; one behind isn't.
        let asked = |at: i64| PrItem { requested_at: Some(at), ..pr(7, HEAD) };
        let blind = studio(Rank::First, vec![]);
        assert_eq!(named(reviewer(&asked(NOW - 60_000), None, true, &machines(Rank::Backup, vec![blind.clone()]), NOW)), theirs);
        assert_eq!(named(reviewer(&asked(NOW - LISTS_WITHIN_MS), None, true, &machines(Rank::Backup, vec![blind.clone()]), NOW)), None);
        assert_eq!(named(reviewer(&asked(NOW - 60_000), None, true, &machines(Rank::First, vec![Machine { rank: Rank::Backup, ..blind }]), NOW)), None);
        // With devices off, it's this machine's. (A PR of yours goes by its owner: own.rs, and
        // `your_machines_review_your_prs_for_the_one_with_their_session`.)
        let them = studio(Rank::First, vec![(p.clone(), true, None)]);
        assert_eq!(named(reviewer(&p, None, true, &Machines { me: None, others: vec![them] }, NOW)), None);
    }

    /// A PR of yours belongs to the machine with its primary session (own.rs), and is reviewed by
    /// whichever of your machines comes first in line for it: that one, or another that would
    /// review it for that one. A review written elsewhere goes on that machine's card, and the
    /// owner keeps it once, as a round that isn't one of its own as your machines weigh them, and
    /// hands it to the session.
    #[test]
    fn your_machines_review_your_prs_for_the_one_with_their_session() {
        use codealong_peer::pr::HandedReview;
        let p = mine(7, HEAD);
        // The Studio's card for the PR: whether it owns it, its round of it, and a review it wrote
        // for this machine.
        let studio_card = |rank: Rank, owner: bool, round: Option<AutoReview>, handed: Option<HandedReview>| {
            let mut m = studio(rank, vec![(p.clone(), true, round)]);
            let said = m.prs[0].shared_review.as_mut().expect("its reviews");
            (said.owner, said.handed) = (owner, handed);
            m
        };
        // This machine, at `rank`, with a checkout of the PR's repo and these sessions, as `apply`
        // leaves its board.
        let laptop = |sessions: Vec<Session>, studio: Machine, rank: Rank, store: &Store| {
            let mut b = board(vec![p.clone()], sessions);
            b.lanes[0].repo_slug = Some("o/r".into());
            b.machines = std::sync::Arc::new(machines(rank, vec![studio]));
            apply(&mut b.prs, store, &own(), &Default::default(), &Default::default(), &b.lanes, &b.machines, NOW);
            b
        };

        // Its session is on the Studio, which owns it, and this machine is first in line: it
        // reviews it for the Studio.
        let b = laptop(vec![], studio_card(Rank::Backup, true, None, None), Rank::First, &Store::default());
        assert!(b.prs[0].shared_review.would && !b.prs[0].shared_review.owner);
        assert_eq!(kinds(&Reviewer::default().due(&b, &own(), NOW)), ["review 7 1111111 since None by auto"]);
        // No machine owns it (the Studio's own reviews are off, or its build is from before):
        // nobody reviews it.
        assert!(Reviewer::default().due(&laptop(vec![], studio_card(Rank::Backup, false, None, None), Rank::First, &Store::default()), &own(), NOW).is_empty());
        // The Studio first in line: its to review, and shown here as its.
        let ahead = laptop(vec![], studio_card(Rank::First, true, None, None), Rank::Backup, &Store::default());
        assert!(Reviewer::default().due(&ahead, &own(), NOW).is_empty());
        let a = ahead.prs[0].auto_review.clone().expect("the Studio's round");
        assert_eq!((a.machine.as_deref(), a.own, a.holds), (Some("Studio"), true, false));

        // This machine's review, kept, goes on its card for the Studio.
        let written = |agent: &str, at: i64| Part { state: PartState::Done, review: Some("Two problems.".into()), agent: Some(agent.into()), ..started(AUTO, S, at) };
        let kept = Store { prs: [("o/r#7".to_string(), Tracked { rounds: vec![Round { parts: vec![written("Codex, gpt-5.5", NOW)], ..Round::new(HEAD, ReviewStage::Kept, NOW + 60_000) }], ..Tracked::default() })].into() };
        let done = laptop(vec![], studio_card(Rank::Backup, true, None, None), Rank::First, &kept);
        let handed = HandedReview { head: HEAD.into(), agent: "Codex, gpt-5.5".into(), review: "Two problems.".into(), at: NOW + 60_000 };
        assert_eq!(done.prs[0].shared_review.handed.as_ref(), Some(&handed));
        assert_eq!(done.prs[0].auto_review.as_ref().and_then(|a| a.note.as_deref()), Some("It goes back to Studio, where the PR's primary session is."));

        // The other way round: its session is here, and the Studio reviewed it for this machine.
        // Shown as the Studio's until it's kept here, then handed to the session.
        let maker = Session { status: Status::Idle, last_activity: NOW, ..fixtures::session(MAKER) };
        let theirs = studio_card(Rank::First, false, round("kept", HEAD, NOW + 60_000), Some(handed.clone()));
        let b = laptop(vec![maker.clone()], theirs.clone(), Rank::Backup, &Store::default());
        assert!(b.prs[0].shared_review.owner && b.prs[0].shared_review.handed.is_none());
        assert_eq!(b.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Studio"));
        let mut r = Reviewer::default();
        let jobs = r.due(&b, &own(), NOW + 61_000);
        assert_eq!(kinds(&jobs), [format!("send 7 1111111 by Codex, gpt-5.5 on Studio to {MAKER}")]);
        let t = &r.store.prs["o/r#7"];
        assert_eq!((t.rounds.len(), t.rounds[0].from.as_deref(), t.rounds[0].stage), (1, Some("Studio"), ReviewStage::Kept));
        // Not this machine's round as your machines weigh them, so the PR stays with the Studio.
        assert_eq!(shared_review(Some(t), HEAD, true).round, None);
        r.told(&jobs[0], Went::Sent(MAKER.into()), NOW + 62_000).unwrap();
        let b = laptop(vec![maker], theirs.clone(), Rank::Backup, &r.store);
        let a = b.prs[0].auto_review.clone().expect("its round here");
        assert_eq!((a.machine, a.stage, a.sent.as_deref()), (None, ReviewStage::Kept, Some(MAKER)));
        // Kept once.
        let their_machines = machines(Rank::Backup, vec![theirs]);
        let own_cfg = crate::config::OwnReviewsCfg::default();
        assert!(!own::import(&mut r.store, "o/r#7", &p, &their_machines, &own_cfg));
        assert_eq!(r.store.prs["o/r#7"].rounds.len(), 1);
        // Not over a round under way here, which gives way to it first; a review of an earlier
        // commit than the PR's in its place among the rounds by when it was done; and not over a
        // review of its commit done here.
        let with = |rounds: Vec<Round>| Store { prs: [("o/r#7".to_string(), Tracked { rounds, ..Tracked::default() })].into() };
        assert!(!own::import(&mut with(vec![Round { parts: vec![started(AUTO, S, NOW)], ..Round::new(HEAD, ReviewStage::Reviewing, NOW) }]), "o/r#7", &p, &their_machines, &own_cfg));
        let mut later = with(vec![Round::new(NEXT, ReviewStage::Kept, NOW + 90_000)]);
        assert!(own::import(&mut later, "o/r#7", &mine(7, NEXT), &their_machines, &own_cfg));
        assert_eq!(later.prs["o/r#7"].rounds.iter().map(|r| r.head.as_str()).collect::<Vec<_>>(), [HEAD, NEXT]);
        assert!(!own::import(&mut with(vec![Round::new(HEAD, ReviewStage::Kept, NOW)]), "o/r#7", &p, &their_machines, &own_cfg));
    }

    #[test]
    fn two_machines_finish_recover_and_hand_back_own_pr_review_after_merge() {
        use codealong_peer::pr::HandedReview;
        let p = mine(7, HEAD);
        let merged_p = PrItem { state: PrState::Merged, merged_at: Some(NOW), ..p.clone() };
        let maker = Session { status: Status::Idle, last_activity: NOW, ..fixtures::session(MAKER) };
        let handed = HandedReview { head: HEAD.into(), agent: "Codex, gpt-5.5".into(), review: "Two problems.".into(), at: NOW + 60_000 };

        // 1. Reviewer machine is still Reviewing when it observes PrState::Merged BEFORE the owner
        //    does (so the owner's stale peer card still has `owner: true, would: true` and no round):
        //    the reviewer must NOT abort as `ELSEWHERE`, and must finish and publish `handed`.
        let mut stale_owner = studio(Rank::Backup, vec![(p.clone(), true, None)]);
        stale_owner.prs[0].shared_review.as_mut().unwrap().owner = true;
        let mut r_peer = Reviewer::default();
        let mut open_reviewer = board(vec![p.clone()], vec![]);
        open_reviewer.lanes[0].repo_slug = Some("o/r".into());
        open_reviewer.machines = std::sync::Arc::new(machines(Rank::First, vec![stale_owner.clone()]));
        apply(&mut open_reviewer.prs, &r_peer.store, &own(), &Default::default(), &Default::default(), &open_reviewer.lanes, &open_reviewer.machines, NOW);
        let start_job = r_peer.due(&open_reviewer, &own(), NOW).pop().unwrap();
        r_peer.told(&start_job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();

        let mut merged_reviewer = board(vec![merged_p.clone()], vec![session(Status::Working, NOW + 10_000)]);
        merged_reviewer.lanes[0].repo_slug = Some("o/r".into());
        merged_reviewer.machines = std::sync::Arc::new(machines(Rank::First, vec![stale_owner.clone()]));
        apply(&mut merged_reviewer.prs, &r_peer.store, &own(), &Default::default(), &Default::default(), &merged_reviewer.lanes, &merged_reviewer.machines, NOW + 10_000);
        assert_eq!(merged_reviewer.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), None, "stale owner must not preempt in-flight review");
        assert!(r_peer.due(&merged_reviewer, &own(), NOW + 10_000).is_empty());
        assert_eq!(r_peer.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing, "not aborted as ELSEWHERE");

        let mut done_reviewer = board(vec![merged_p.clone()], vec![session(Status::Unread, NOW + 60_000)]);
        done_reviewer.lanes[0].repo_slug = Some("o/r".into());
        done_reviewer.machines = std::sync::Arc::new(machines(Rank::First, vec![stale_owner]));
        apply(&mut done_reviewer.prs, &r_peer.store, &own(), &Default::default(), &Default::default(), &done_reviewer.lanes, &done_reviewer.machines, NOW + 61_000);
        read(&mut r_peer, &done_reviewer, &own(), NOW + 61_000, "Two problems.", "Codex, gpt-5.5");
        let post = r_peer.due(&done_reviewer, &own(), NOW + 62_000).pop().unwrap();
        r_peer.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        apply(&mut done_reviewer.prs, &r_peer.store, &own(), &Default::default(), &Default::default(), &done_reviewer.lanes, &done_reviewer.machines, NOW + 63_000);
        assert_eq!(done_reviewer.prs[0].shared_review.handed.as_ref().map(|h| h.review.as_str()), Some("Two problems."));
        assert!(!done_reviewer.prs[0].shared_review.would, "reviewer starts nothing new after merge");

        // 2. Owner observes PrState::Merged while the peer is reviewing, keeps `owner: true` and
        //    shows the peer's round (`keeps_owner` -> `own::elsewhere`), then imports and sends once.
        let mut peer_reviewing = studio(Rank::First, vec![(merged_p.clone(), false, round("reviewing", HEAD, NOW))]);
        let mut owner_merged = board(vec![merged_p.clone()], vec![maker.clone()]);
        owner_merged.lanes[0].repo_slug = Some("o/r".into());
        owner_merged.machines = std::sync::Arc::new(machines(Rank::Backup, vec![peer_reviewing.clone()]));
        apply(&mut owner_merged.prs, &Store::default(), &own(), &Default::default(), &Default::default(), &owner_merged.lanes, &owner_merged.machines, NOW + 30_000);
        assert!(owner_merged.prs[0].shared_review.owner && !owner_merged.prs[0].shared_review.would);
        assert_eq!(owner_merged.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Studio"), "owner keeps showing peer's in-flight round after merge");

        peer_reviewing = studio(Rank::First, vec![(merged_p.clone(), false, round("kept", HEAD, NOW + 60_000))]);
        peer_reviewing.prs[0].shared_review.as_mut().unwrap().handed = Some(handed.clone());
        owner_merged.machines = std::sync::Arc::new(machines(Rank::Backup, vec![peer_reviewing]));
        apply(&mut owner_merged.prs, &Store::default(), &own(), &Default::default(), &Default::default(), &owner_merged.lanes, &owner_merged.machines, NOW + 63_000);
        let mut owner_r = Reviewer::default();
        let owner_jobs = owner_r.due(&owner_merged, &own(), NOW + 63_000);
        assert_eq!(kinds(&owner_jobs), [format!("send 7 1111111 by Codex, gpt-5.5 on Studio to {MAKER}")]);
        owner_r.told(&owner_jobs[0], Went::Sent(MAKER.into()), NOW + 64_000).unwrap();
        assert!(owner_r.due(&owner_merged, &own(), NOW + 65_000).is_empty(), "sent exactly once");

        // 3. Peer post-merge `take_up` recovery when a late reviewer session shows up after merge.
        let mut merged_owner_card = studio(Rank::Backup, vec![(merged_p.clone(), false, None)]);
        merged_owner_card.prs[0].shared_review.as_mut().unwrap().owner = true;
        let mut peer_recover = Reviewer::default();
        let pending = Pending { account: "codex".into(), lane: "/r".into(), at: NOW };
        peer_recover.told(&start_job, Went::Started(vec![Part { pending: Some(pending), ..Part::asked(AUTO, None, None, NOW) }]), NOW).unwrap();
        assert!(peer_recover.due(&open_reviewer, &own(), NOW + SHOW_MS + 1).is_empty());
        assert_eq!(peer_recover.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Failed);
        let late = Session {
            account: "codex".into(),
            status: Status::Working,
            started_at: Some(NOW + 500),
            last_activity: NOW + SHOW_MS + 2_000,
            first_prompt: Some("Review pull request #7 in o/r (https://github.com/o/r/pull/7)".into()),
            ..fixtures::session(S)
        };
        let mut peer_late_board = board(vec![merged_p.clone()], vec![late]);
        peer_late_board.lanes[0].repo_slug = Some("o/r".into());
        peer_late_board.machines = std::sync::Arc::new(machines(Rank::First, vec![merged_owner_card]));
        assert!(peer_recover.due(&peer_late_board, &own(), NOW + SHOW_MS + 2_000).is_empty());
        assert_eq!(peer_recover.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing, "peer recovered late session after merge");

        // 4. Mixed-state races between owner and peer:
        // (a) Reviewer saw merge first (`merged`, `would: false`, `UnderWay`), owner still sees
        //     `open`: owner respects the peer's merged `UnderWay` claim and starts no duplicate.
        let peer_merged_underway = studio(Rank::First, vec![(merged_p.clone(), false, round("reviewing", HEAD, NOW))]);
        let mut owner_still_open = board(vec![p.clone()], vec![maker.clone()]);
        owner_still_open.lanes[0].repo_slug = Some("o/r".into());
        owner_still_open.machines = std::sync::Arc::new(machines(Rank::Backup, vec![peer_merged_underway]));
        apply(&mut owner_still_open.prs, &Store::default(), &own(), &Default::default(), &Default::default(), &owner_still_open.lanes, &owner_still_open.machines, NOW + 10_000);
        assert_eq!(owner_still_open.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Studio"));
        assert!(Reviewer::default().due(&owner_still_open, &own(), NOW + 10_000).is_empty(), "owner does not start duplicate review");

        // (b) Merged observer ignores an older `UnderWay` claim from a peer whose card still says
        //     `open` with `would: false` (its reviews were turned off), so the active round stays.
        let peer_open_off = studio(Rank::First, vec![(p.clone(), false, round("reviewing", HEAD, NOW - 10_000))]);
        let mut owner_active = Reviewer::default();
        let mut owner_open = board(vec![p.clone()], vec![maker.clone()]);
        owner_open.lanes[0].repo_slug = Some("o/r".into());
        let own_job = owner_active.due(&owner_open, &own(), NOW).pop().unwrap();
        owner_active.told(&own_job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let mut owner_merged_active = board(vec![merged_p.clone()], vec![maker, session(Status::Working, NOW + 10_000)]);
        owner_merged_active.lanes[0].repo_slug = Some("o/r".into());
        owner_merged_active.machines = std::sync::Arc::new(machines(Rank::Backup, vec![peer_open_off]));
        apply(&mut owner_merged_active.prs, &owner_active.store, &own(), &Default::default(), &Default::default(), &owner_merged_active.lanes, &owner_merged_active.machines, NOW + 10_000);
        assert_eq!(owner_merged_active.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), None, "open peer with reviews off cannot preempt merged active round");

        // (c) Owner saw merge first (`merged`, `owner: true`), peer still sees `open` with empty
        //     review store: peer does NOT start a new review after merge.
        let mut merged_owner = studio(Rank::Backup, vec![(merged_p, false, None)]);
        merged_owner.prs[0].shared_review.as_mut().unwrap().owner = true;
        let mut peer_still_open = board(vec![p], vec![]);
        peer_still_open.lanes[0].repo_slug = Some("o/r".into());
        peer_still_open.machines = std::sync::Arc::new(machines(Rank::First, vec![merged_owner]));
        apply(&mut peer_still_open.prs, &Store::default(), &own(), &Default::default(), &Default::default(), &peer_still_open.lanes, &peer_still_open.machines, NOW + 10_000);
        assert!(Reviewer::default().due(&peer_still_open, &own(), NOW + 10_000).is_empty(), "peer must not start a new review once owner's card says merged");
    }

    /// What sharing your PRs' reviews must keep track of (from PR #33's review, 2026-11-21): a
    /// review kept after a round here gave way is still the latest, and goes; one that found
    /// nothing to raise says so; a review done here isn't hidden under another machine's; a
    /// machine reviewing for another shows its round to come and when it's behind; an owner with
    /// no checkout doesn't claim the commits; a review goes on a card only for a machine that
    /// owns the PR; a review elsewhere keeps off the harness of the primary session; and the PRs
    /// another machine owns are read here where this one has a checkout of their repo.
    #[test]
    fn your_machines_keep_track_of_the_reviews_of_your_prs_they_share() {
        use codealong_peer::pr::HandedReview;
        let p = mine(7, HEAD);
        let card = |rank: Rank, owner: bool, round: Option<AutoReview>, handed: Option<HandedReview>| {
            let mut m = studio(rank, vec![(PrItem { primary: Some("codex:codex:theirs".into()), ..p.clone() }, true, round)]);
            let said = m.prs[0].shared_review.as_mut().expect("its reviews");
            (said.owner, said.handed) = (owner, handed);
            m
        };
        let laptop = |sessions: Vec<Session>, studio: Machine, rank: Rank, store: &Store, checkout: bool| {
            let mut b = board(vec![p.clone()], sessions);
            b.lanes[0].repo_slug = checkout.then(|| "o/r".into());
            b.machines = std::sync::Arc::new(machines(rank, vec![studio]));
            apply(&mut b.prs, store, &own(), &Default::default(), &Default::default(), &b.lanes, &b.machines, NOW);
            b
        };
        let with = |rounds: Vec<Round>| Store { prs: [("o/r#7".to_string(), Tracked { rounds, ..Tracked::default() })].into() };
        let maker = Session { status: Status::Idle, last_activity: NOW, ..fixtures::session(MAKER) };
        let handed = |review: &str| HandedReview { head: HEAD.into(), agent: "Codex, gpt-5.5".into(), review: review.into(), at: NOW + 60_000 };

        // A round here gave way after the Studio's review was done (their clocks differ, or it was
        // seen late): the review is kept as the latest round, and handed to the session.
        let gave_way = Round { note: Some(ELSEWHERE.into()), ..Round::new(HEAD, ReviewStage::Failed, NOW + 90_000) };
        let theirs = card(Rank::First, false, round("kept", HEAD, NOW + 60_000), Some(handed("Two problems.")));
        let mut r = Reviewer { store: with(vec![gave_way]), ..Reviewer::default() };
        let jobs = r.due(&laptop(vec![maker.clone()], theirs, Rank::Backup, &r.store.clone(), true), &own(), NOW + 91_000);
        assert_eq!(kinds(&jobs), [format!("send 7 1111111 by Codex, gpt-5.5 on Studio to {MAKER}")]);
        assert_eq!(r.store.prs["o/r#7"].rounds.iter().map(|r| r.stage).collect::<Vec<_>>(), [ReviewStage::Failed, ReviewStage::Kept]);
        // One that found nothing to raise says so, and isn't sent.
        let clean = card(Rank::First, false, round("kept", HEAD, NOW + 60_000), Some(handed("Fine.\n\nVerdict: approve")));
        let mut r = Reviewer::default();
        assert!(r.due(&laptop(vec![maker.clone()], clean.clone(), Rank::Backup, &Store::default(), true), &own(), NOW + 61_000).is_empty());
        let b = laptop(vec![maker.clone()], clean, Rank::Backup, &r.store, true);
        assert_eq!(b.prs[0].auto_review.as_ref().and_then(|a| a.note.as_deref()), Some(NOTHING_TO_RAISE));
        // A review of the commit done here isn't hidden under the Studio's, done first.
        let done_here = with(vec![Round { parts: vec![Part { state: PartState::Done, review: Some("One problem.".into()), ..started(AUTO, S, NOW) }], ..Round::new(HEAD, ReviewStage::Kept, NOW + 90_000) }]);
        let b = laptop(vec![maker.clone()], card(Rank::First, false, round("kept", HEAD, NOW + 60_000), None), Rank::Backup, &done_here, true);
        assert_eq!(b.prs[0].auto_review.as_ref().map(|a| (a.machine.clone(), a.head.clone())), Some((None, HEAD.to_string())));

        // Reviewing for the Studio: its round shows as to come, and behind once the PR moves on.
        let b = laptop(vec![], card(Rank::Backup, true, None, None), Rank::First, &Store::default(), true);
        assert_eq!(b.prs[0].auto_review.as_ref().map(|a| (a.stage, a.own)), Some((ReviewStage::Queued, true)));
        let b = laptop(vec![], card(Rank::Backup, true, None, None), Rank::First, &with(vec![Round::new(NEXT, ReviewStage::Kept, NOW - 1)]), true);
        assert!(b.prs[0].auto_review.as_ref().is_some_and(|a| a.behind));
        // A review here goes on the card only for a machine that owns the PR.
        let kept = with(vec![Round { parts: vec![Part { state: PartState::Done, review: Some("Two problems.".into()), ..started(AUTO, S, NOW) }], ..Round::new(HEAD, ReviewStage::Kept, NOW) }]);
        assert!(laptop(vec![], card(Rank::Backup, true, None, None), Rank::First, &kept, true).prs[0].shared_review.handed.is_some());
        assert!(laptop(vec![], card(Rank::Backup, false, None, None), Rank::First, &kept, true).prs[0].shared_review.handed.is_none());
        // An owner with no checkout of the PR's repo still owns it, but doesn't claim its commits.
        let b = laptop(vec![maker], card(Rank::Backup, false, None, None), Rank::First, &Store::default(), false);
        assert_eq!((b.prs[0].shared_review.owner, b.prs[0].shared_review.would), (true, false));

        // The harness the Studio's primary session runs on, which a review here keeps off.
        let owning = machines(Rank::First, vec![card(Rank::Backup, true, None, None)]);
        assert_eq!(own::harness(&p, &owning), Some(Harness::Codex));
        assert_eq!(own::harness(&p, &machines(Rank::First, vec![card(Rank::Backup, false, None, None)])), None);
        // Read here by its number where this machine has a checkout of its repo (board/prs.rs
        // `owned_elsewhere`, whose tests are beside it).
        let lanes = vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![]) }];
        assert_eq!(crate::board::owned_elsewhere(&owning, &lanes), ["o/r#7"]);
    }

    #[test]
    fn a_machine_that_had_a_round_of_a_pr_keeps_it() {
        let p = pr(7, HEAD);
        let mine_of = |head: &str, at: i64| Tracked { rounds: vec![Round::new(head, ReviewStage::Drafted, at)], ..Tracked::default() };
        // A round of the PR's commit here: it's this machine's, whoever comes first.
        let first = studio(Rank::First, vec![(p.clone(), true, None)]);
        assert_eq!(named(reviewer(&p, Some(&mine_of(HEAD, NOW - 5)), true, &machines(Rank::Backup, vec![first]), NOW)), None);
        // One done there, even away: the other's, and none starts here.
        let done = Machine { online: false, last_seen: Some(NOW - 10 * shared::AWAY_AFTER_MS), ..studio(Rank::Backup, vec![(p.clone(), true, round("drafted", HEAD, NOW - 9))]) };
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::First, vec![done]), NOW)), Some(("Studio".into(), Some(HEAD.into()))));
        // One under way there: the other's while it's around; one that went away partway is taken up here.
        let under_way = |online: bool| Machine { online, last_seen: Some(NOW - shared::AWAY_AFTER_MS), ..studio(Rank::Backup, vec![(p.clone(), true, round("reviewing", HEAD, NOW - 9))]) };
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::First, vec![under_way(true)]), NOW)), Some(("Studio".into(), Some(HEAD.into()))));
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::First, vec![under_way(false)]), NOW)), None);
        // An earlier commit's: the PR stays with the machine that reviewed it last, a backup too.
        let before = |at: i64| studio(Rank::Backup, vec![(p.clone(), true, round("posted", NEXT, at))]);
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::First, vec![before(NOW - 9)]), NOW)), Some(("Studio".into(), Some(NEXT.into()))));
        assert_eq!(named(reviewer(&p, Some(&mine_of(NEXT, NOW - 5)), true, &machines(Rank::First, vec![before(NOW - 9)]), NOW)), None);
        assert_eq!(named(reviewer(&p, Some(&mine_of(NEXT, NOW - 10)), true, &machines(Rank::First, vec![before(NOW - 9)]), NOW)), Some(("Studio".into(), Some(NEXT.into()))));
        // Not while it's away, nor once it wouldn't review it.
        let gone = Machine { online: false, last_seen: None, ..before(NOW - 9) };
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::First, vec![gone]), NOW)), None);
        let off = studio(Rank::Backup, vec![(p.clone(), false, round("posted", NEXT, NOW - 9))]);
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::First, vec![off]), NOW)), None);
    }

    #[test]
    fn a_review_another_machine_has_shows_here_and_none_starts() {
        let lanes = || vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![]) }];
        let fresh = PrItem { requested_at: Some(NOW - 60_000), updated_at: NOW - 60_000, ..pr(7, HEAD) };
        let shown = |them: Vec<Machine>, at: i64| {
            let mut prs = vec![fresh.clone()];
            apply(&mut prs, &Store::default(), &on(), &Default::default(), &Default::default(), &lanes(), &machines(Rank::Backup, them), at);
            prs.remove(0)
        };
        // To come there: held, as one to come here would be, and nothing starts here.
        let p = shown(vec![studio(Rank::First, vec![(fresh.clone(), true, None)])], NOW);
        let a = p.auto_review.clone().unwrap();
        assert_eq!((a.stage, a.head.as_str(), a.machine.as_deref(), a.holds), (ReviewStage::Queued, HEAD, Some("Studio"), true));
        assert!(p.shared_review.would && !p.waits_on_review());
        let b = Board { prs: vec![p], lanes: lanes(), github_login: Some("gwen".into()), ..Board::default() };
        assert!(Reviewer::default().due(&b, &on(), NOW).is_empty());
        // Under way there: held. Its review done: it waits on you here too, as the agent there suggests.
        let p = shown(vec![studio(Rank::First, vec![(fresh.clone(), true, round("reviewing", HEAD, NOW))])], NOW + 60_000);
        assert_eq!(p.auto_review.as_ref().map(|a| (a.stage, a.holds)), Some((ReviewStage::Reviewing, true)));
        let mut drafted = round("drafted", HEAD, NOW + 70_000).unwrap();
        drafted.suggests = Some(Verdict::RequestChanges);
        let p = shown(vec![studio(Rank::First, vec![(fresh.clone(), true, Some(drafted))])], NOW + 80_000);
        let a = p.auto_review.clone().unwrap();
        assert_eq!((a.stage, a.suggests, a.machine.as_deref(), a.holds), (ReviewStage::Drafted, Some(Verdict::RequestChanges), Some("Studio"), false));
        assert!(p.waits_on_review());
        // Alone, it reviews the PR itself, as before.
        let p = shown(vec![], NOW);
        assert_eq!(p.auto_review.as_ref().map(|a| (a.stage, a.machine.clone())), Some((ReviewStage::Queued, None)));
        let b = Board { prs: vec![p], lanes: lanes(), github_login: Some("gwen".into()), ..Board::default() };
        assert_eq!(kinds(&Reviewer::default().due(&b, &on(), NOW)), ["review 7 1111111 since None by auto"]);
    }

    #[test]
    fn of_two_rounds_of_one_commit_the_one_done_or_begun_first_stands_and_the_other_gives_way() {
        let p = pr(7, HEAD);
        let under_way = |at: i64| Tracked { rounds: vec![Round { parts: vec![started(AUTO, S, at)], ..Round::new(HEAD, ReviewStage::Reviewing, at) }], ..Tracked::default() };
        let them = |stage: &str, at: i64| studio(Rank::Backup, vec![(p.clone(), true, round(stage, HEAD, at))]);
        let of = |mine: &Tracked, them: Machine| named(reviewer(&p, Some(mine), true, &machines(Rank::First, vec![them]), NOW));
        // This machine went away partway, the other took the commit up, and this one came back:
        // both are under way, and the first begun stands on both machines.
        assert_eq!(of(&under_way(NOW - 600_000), them("reviewing", NOW - 300_000)), None);
        let theirs_first = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::Backup }), others: vec![Machine { key: LAPTOP.into(), name: "Laptop".into(), ..studio(Rank::First, vec![(p.clone(), true, round("reviewing", HEAD, NOW - 600_000))]) }] };
        assert_eq!(named(reviewer(&p, Some(&under_way(NOW - 300_000)), true, &theirs_first, NOW)), Some(("Laptop".into(), Some(HEAD.into()))));
        assert_eq!(of(&under_way(NOW - 300_000), them("reviewing", NOW - 600_000)), Some(("Studio".into(), Some(HEAD.into()))));
        // One done there stands over one under way here, begun first or not.
        assert_eq!(of(&under_way(NOW - 600_000), them("drafted", NOW - 60_000)), Some(("Studio".into(), Some(HEAD.into()))));
        // One under way on a machine that no longer would review it (its reviews were turned off)
        // claims nothing, nor does one that didn't get done, even of a machine that's away.
        let off = studio(Rank::First, vec![(p.clone(), false, round("reviewing", HEAD, NOW - 600_000))]);
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![off]), NOW)), None);
        let failed = Machine { online: false, last_seen: None, ..studio(Rank::First, vec![(p.clone(), true, round("failed", HEAD, NOW - 600_000))]) };
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![failed]), NOW)), None);
        // Nor does one here that didn't get done, though it keeps the commit here, as it would alone.
        let mine_failed = Tracked { rounds: vec![Round::new(HEAD, ReviewStage::Failed, NOW - 600_000)], ..Tracked::default() };
        assert_eq!(of(&mine_failed, them("reviewing", NOW - 300_000)), Some(("Studio".into(), Some(HEAD.into()))));
        assert_eq!(named(reviewer(&p, Some(&mine_failed), true, &machines(Rank::Backup, vec![studio(Rank::First, vec![(p.clone(), true, None)])]), NOW)), None);
        // A round that didn't get done doesn't make a machine the one that reviewed the PR last.
        let before = Tracked { rounds: vec![Round::new(NEXT, ReviewStage::Drafted, NOW - 900_000), Round::new(NEXT, ReviewStage::Failed, NOW - 60_000)], ..Tracked::default() };
        let theirs = studio(Rank::Backup, vec![(p.clone(), true, round("posted", NEXT, NOW - 300_000))]);
        assert_eq!(named(reviewer(&p, Some(&before), true, &machines(Rank::First, vec![theirs]), NOW)), Some(("Studio".into(), Some(NEXT.into()))));
    }

    #[test]
    fn a_round_here_gives_way_to_another_machines_and_only_the_machine_whose_review_shows_submits() {
        let lanes = || vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![session(Status::Working, NOW)]) }];
        let fresh = PrItem { requested_at: Some(NOW - 900_000), updated_at: NOW - 900_000, ..pr(7, HEAD) };
        let cfg = ReviewsCfg { submit: ReviewSubmit::Comment, ..on() };
        let shown = |r: &Reviewer, them: Vec<Machine>| {
            let mut prs = vec![fresh.clone()];
            apply(&mut prs, &r.store, &cfg, &Default::default(), &Default::default(), &lanes(), &machines(Rank::First, them), NOW);
            Board { prs, lanes: lanes(), github_login: Some("gwen".into()), ..Board::default() }
        };
        // Under way here, begun after the other machine's: it ends, its review never read or posted.
        let mut r = Reviewer::default();
        let job = r.due(&shown(&r, vec![]), &cfg, NOW - 300_000).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW - 300_000)]), NOW - 300_000).unwrap();
        let first = studio(Rank::Backup, vec![(fresh.clone(), true, round("reviewing", HEAD, NOW - 600_000))]);
        let b = shown(&r, vec![first.clone()]);
        assert_eq!(b.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Studio"));
        assert!(r.due(&b, &cfg, NOW).is_empty());
        let last = r.store.prs["o/r#7"].rounds.last().unwrap();
        assert_eq!((last.stage, last.note.as_deref()), (ReviewStage::Failed, Some(ELSEWHERE)));
        // Its card shows the other machine's, which nothing here starts again.
        assert_eq!(shown(&r, vec![first]).prs[0].auto_review.as_ref().map(|a| (a.stage, a.machine.clone())), Some((ReviewStage::Reviewing, Some("Studio".into()))));
        // Done here and there, the one done first shows: this one's verdict isn't submitted.
        let mut done = Reviewer::default();
        let mut t = Tracked { rounds: vec![Round::new(HEAD, ReviewStage::Drafted, NOW - 60_000)], ..Tracked::default() };
        t.rounds[0].parts = vec![Part { state: PartState::Done, review: Some("Two problems.\n\nVerdict: request changes".into()), ..started(AUTO, S, NOW - 300_000) }];
        done.store.prs.insert("o/r#7".into(), t);
        let b = shown(&done, vec![studio(Rank::Backup, vec![(fresh.clone(), true, round("drafted", HEAD, NOW - 120_000))])]);
        assert!(done.due(&b, &cfg, NOW).is_empty(), "{:?}", kinds(&done.due(&b, &cfg, NOW)));
        // Alone, it's submitted as config.toml says.
        assert_eq!(kinds(&done.due(&shown(&done, vec![]), &cfg, NOW + 1)), ["comment on 7 1111111"]);
    }

    #[test]
    fn a_pr_another_machine_brought_back_to_wait_on_you_waits_here_too() {
        use codealong_peer::pr::{Submitted, Verdict as V};
        // The other machine submitted its agent's review of HEAD for you as a comment, and the
        // author pushed NEXT since: GitHub asks nobody.
        let yours = |at: i64| Some(crate::model::LastReview { state: LastReviewState::Commented, commit: Some(HEAD.into()), at: Some(at) });
        let after = |last_review: Option<crate::model::LastReview>| PrItem { review_requested: false, requested_at: None, last_review, ..pr(7, NEXT) };
        let sent = Submitted { head: HEAD.into(), verdict: V::Comment, at: NOW - 600_000 };
        let them = |submitted: Option<Submitted>, online: bool, r: Option<AutoReview>| {
            let mut m = Machine { online, last_seen: online.then_some(NOW), ..studio(Rank::First, vec![(after(None), true, r)]) };
            m.prs[0].shared_review.as_mut().unwrap().submitted = submitted;
            m
        };
        let again = |p: PrItem, m: Machine| {
            let mut prs = vec![p];
            asked_again(&mut prs, &Store::default(), |_| true, &machines(Rank::Backup, vec![m]));
            prs.remove(0)
        };
        // It waits on you here too: the other machine around, or asleep since, its latest round
        // the one submitted or its review of the new commits begun before it went.
        assert!(again(after(yours(NOW - 600_000)), them(Some(sent.clone()), true, None)).review_requested);
        let begun = round("reviewing", NEXT, NOW - 60_000);
        let p = again(after(yours(NOW - 600_000)), them(Some(sent.clone()), false, begun.clone()));
        assert!(p.review_requested);
        // That machine away, the review of the new commits is this one's to take up.
        let mut prs = vec![p];
        apply(&mut prs, &Store::default(), &on(), &Default::default(), &Default::default(), &[], &machines(Rank::Backup, vec![them(Some(sent.clone()), false, begun)]), NOW);
        assert_eq!(prs[0].auto_review.as_ref().map(|a| (a.stage, a.machine.clone())), Some((ReviewStage::Queued, None)));
        // Not once you've reviewed it since, nor for an approval, nor when the latest went from the
        // PR's box (none is sent), nor for a PR not read as GitHub has it now.
        assert!(!again(after(yours(NOW - 600_000 + SUBMITTED_SLACK_MS + 1)), them(Some(sent.clone()), true, None)).review_requested);
        assert!(!again(after(yours(NOW - 600_000)), them(Some(Submitted { verdict: V::Approve, ..sent.clone() }), true, None)).review_requested);
        assert!(!again(after(yours(NOW - 600_000)), them(None, true, None)).review_requested);
        let mut elsewhere = vec![after(yours(NOW - 600_000))];
        asked_again(&mut elsewhere, &Store::default(), |_| false, &machines(Rank::Backup, vec![them(Some(sent), true, None)]));
        assert!(!elsewhere[0].review_requested);
        // What this machine sends of its own: the latest it submitted for you, not one by hand.
        let at = |by_hand: bool| {
            let mut r = Round::new(HEAD, ReviewStage::Drafted, NOW - 700_000);
            r.submitted = Some(Submission { at: NOW - 600_000, verdict: Verdict::Comment, failed: None, by_hand: Some(by_hand) });
            let store = Store { prs: BTreeMap::from([("o/r#7".to_string(), Tracked { rounds: vec![r], ..Tracked::default() })]) };
            let mut prs = vec![after(None)];
            apply(&mut prs, &store, &on(), &Default::default(), &Default::default(), &[], &Default::default(), NOW);
            prs.remove(0).shared_review.submitted
        };
        assert_eq!(at(false), Some(Submitted { head: HEAD.into(), verdict: V::Comment, at: NOW - 600_000 }));
        assert_eq!(at(true), None);
    }

    #[test]
    fn done_rounds_go_by_when_they_ended_a_failed_machine_isnt_in_line_and_one_that_gave_way_takes_it_up_again() {
        let p = pr(7, HEAD);
        // Both done: this one began first and ended last, so the other's, done first, stands on both
        // machines, each comparing when they ended, as the cards say.
        let ended = |at: i64, end: i64| Tracked { rounds: vec![Round { ended_at: Some(end), ..Round::new(HEAD, ReviewStage::Drafted, at) }], ..Tracked::default() };
        let them = studio(Rank::Backup, vec![(p.clone(), true, round("drafted", HEAD, NOW - 200))]);
        assert_eq!(named(reviewer(&p, Some(&ended(NOW - 400, NOW - 100)), true, &machines(Rank::First, vec![them]), NOW)), Some(("Studio".into(), Some(HEAD.into()))));
        let laptop = Machine { key: LAPTOP.into(), name: "Laptop".into(), ..studio(Rank::First, vec![(p.clone(), true, round("drafted", HEAD, NOW - 100))]) };
        let from_studio = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::Backup }), others: vec![laptop] };
        assert_eq!(named(reviewer(&p, Some(&ended(NOW - 300, NOW - 200)), true, &from_studio, NOW)), None);
        // A first choice whose round of the commit didn't get done (its account couldn't start)
        // isn't in line for it: the backup reviews it.
        let tried = studio(Rank::First, vec![(p.clone(), true, round("failed", HEAD, NOW - 60_000))]);
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![tried]), NOW)), None);
        // A round that gave way to another machine's holds nothing: when that machine goes away
        // before it's done, the commit is reviewed here again.
        let lanes = || vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![]) }];
        let gave = Tracked { rounds: vec![Round { note: Some(ELSEWHERE.into()), ..Round::new(HEAD, ReviewStage::Failed, NOW - 300_000) }], ..Tracked::default() };
        let away = Machine { online: false, last_seen: Some(NOW - 2 * shared::AWAY_AFTER_MS), ..studio(Rank::First, vec![(p.clone(), true, round("reviewing", HEAD, NOW - 600_000))]) };
        assert_eq!(named(reviewer(&p, Some(&gave), true, &machines(Rank::Backup, vec![away.clone()]), NOW)), None);
        let mut r = Reviewer::default();
        r.store.prs.insert("o/r#7".into(), gave);
        let mut prs = vec![p];
        apply(&mut prs, &r.store, &on(), &Default::default(), &Default::default(), &lanes(), &machines(Rank::Backup, vec![away]), NOW);
        let b = Board { prs, lanes: lanes(), github_login: Some("gwen".into()), ..Board::default() };
        // Once the branch has held still, as for any PR that had a round before.
        assert!(r.due(&b, &on(), NOW).is_empty());
        assert_eq!(kinds(&r.due(&b, &on(), NOW + QUIET_MS)), ["review 7 1111111 since None by auto"]);
    }

    /// A machine as the others see it: `p` on its board with reviews `store`, cut into a card as its
    /// feed cuts it.
    fn seen(key: &str, name: &str, rank: Rank, store: &Store, p: &PrItem) -> Machine {
        let mut prs = vec![p.clone()];
        apply(&mut prs, store, &on(), &Default::default(), &Default::default(), &checkout(), &Machines::default(), NOW);
        Machine { key: key.into(), name: name.into(), rank, online: true, last_seen: Some(NOW), fed_at: Some(NOW), prs: crate::peerfeed::pr_cards(&Board { generated_at: NOW, prs, ..Board::default() }), schedules: Default::default() }
    }

    fn checkout() -> Vec<Lane> {
        vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![]) }]
    }

    /// Which machine reviews `p` as machine `key`, standing at `rank` with reviews `store`, works it
    /// out among `others`: that machine's name, or none for itself.
    fn whose(key: &str, rank: Rank, store: &Store, others: Vec<Machine>, p: &PrItem) -> Option<String> {
        let mut prs = vec![p.clone()];
        apply(&mut prs, store, &on(), &Default::default(), &Default::default(), &checkout(), &Machines { me: Some(shared::Me { key: key.into(), rank }), others }, NOW);
        prs[0].auto_review.as_ref().and_then(|a| a.machine.clone())
    }

    fn reviews(rounds: Vec<Round>) -> Store {
        Store { prs: BTreeMap::from([("o/r#7".to_string(), Tracked { rounds, ..Tracked::default() })]) }
    }

    #[test]
    fn every_machine_weighs_its_own_reviews_as_the_others_see_them() {
        const AFTER: &str = "3333333cccc";
        let p = pr(7, AFTER);
        // Each reviewed HEAD before; the laptop's review of NEXT didn't get done. The laptop's
        // review of HEAD ended last, so the PR stays with it, on both machines.
        let laptop = reviews(vec![Round::new(HEAD, ReviewStage::Drafted, NOW - 900_000), Round::new(NEXT, ReviewStage::Failed, NOW - 60_000)]);
        let studio = reviews(vec![Round::new(HEAD, ReviewStage::Drafted, NOW - 950_000)]);
        assert_eq!(whose(LAPTOP, Rank::Backup, &laptop, vec![seen(STUDIO, "Studio", Rank::First, &studio, &p)], &p), None);
        assert_eq!(whose(STUDIO, Rank::First, &studio, vec![seen(LAPTOP, "Laptop", Rank::Backup, &laptop, &p)], &p), Some("Laptop".into()));

        // Three machines: the studio gave its round of HEAD way to the laptop's, which went away
        // before it was done. The studio comes before the den, so it reviews HEAD again, and the
        // den, seeing that it gave way rather than failed, leaves it to the studio.
        const DEN: &str = "cc33";
        let p = pr(7, HEAD);
        let mut laptop = Round::new(HEAD, ReviewStage::Reviewing, NOW - 600_000);
        laptop.parts = vec![started(AUTO, S, NOW - 600_000)];
        let away = Machine { online: false, last_seen: Some(NOW - 2 * shared::AWAY_AFTER_MS), ..seen(LAPTOP, "Laptop", Rank::First, &reviews(vec![laptop]), &p) };
        let studio = reviews(vec![Round { note: Some(ELSEWHERE.into()), ..Round::new(HEAD, ReviewStage::Failed, NOW - 300_000) }]);
        let den = Store::default();
        assert_eq!(whose(STUDIO, Rank::First, &studio, vec![away.clone(), seen(DEN, "Den", Rank::Backup, &den, &p)], &p), None);
        assert_eq!(whose(DEN, Rank::Backup, &den, vec![away, seen(STUDIO, "Studio", Rank::First, &studio, &p)], &p), Some("Studio".into()));

        // The laptop reviewed the PR last, then its review of the PR's commit didn't get done: it
        // won't try that commit again, so the studio reviews it rather than wait on the laptop.
        let p = pr(7, NEXT);
        let laptop = reviews(vec![Round::new(HEAD, ReviewStage::Drafted, NOW - 900_000), Round::new(NEXT, ReviewStage::Failed, NOW - 60_000)]);
        assert_eq!(whose(STUDIO, Rank::Backup, &Store::default(), vec![seen(LAPTOP, "Laptop", Rank::First, &laptop, &p)], &p), None);
        assert_eq!(whose(LAPTOP, Rank::First, &laptop, vec![seen(STUDIO, "Studio", Rank::Backup, &Store::default(), &p)], &p), None, "its own, which it shows, and doesn't start again");
    }

    /// What a machine's reviews of a PR come to isn't in its windows, but has to reach your other
    /// machines: a board where only that changed is a change to publish (engine/publish.rs `board_hash`).
    #[test]
    fn a_change_in_what_a_machines_reviews_come_to_is_a_change_to_publish() {
        let board = |state: ClaimState| {
            let said = SharedReview { would: true, round: Some(Claim { head: HEAD.into(), state, at: NOW }), ..SharedReview::default() };
            Board { prs: vec![PrItem { shared_review: said, ..pr(7, HEAD) }], ..Board::default() }
        };
        let (mut under_way, mut gave_way) = (board(ClaimState::UnderWay), board(ClaimState::GaveWay));
        assert_ne!(crate::engine::board_hash(&mut under_way), crate::engine::board_hash(&mut gave_way));
    }

    #[test]
    fn a_review_already_in_your_draft_isnt_drafted_again() {
        let body = format!("Two problems.\n\n{}", draft_mark("o/r#7", HEAD, NOW));
        assert_eq!(in_draft(&body, "o/r#7", HEAD, NOW, false), Some(Drafted::This), "this round's, before a restart");
        assert_eq!(in_draft(&body, "o/r#7", HEAD, NOW + 5, false), Some(Drafted::Another), "another machine's, of the same commit");
        assert_eq!(in_draft(&body, "o/r#7", HEAD, NOW + 5, true), None, "one asked for by hand goes beside it");
        assert_eq!(in_draft(&body, "o/r#7", NEXT, NOW + 5, false), None, "another commit's");
    }

    /// Resuming a stopped reviewer session as a copy links the copy to the PR and then archives
    /// the old session (`actions::hand_over`). Resuming in place (`r.key == Some(key)`) or without
    /// a key (`None`) links and archives nothing.
    #[test]
    fn resuming_a_reviewer_as_a_copy_links_the_copy_then_archives_the_old_session() {
        use crate::start::Resumed;
        const OLD: &str = "claude:northwind:kestrel-old";
        const COPY: &str = "claude:northwind:kestrel-copy";
        let stopped = Session { key: OLD.into(), account: "northwind".into(), live: false, status: Status::Stopped, ..session(Status::Stopped, NOW) };
        let board = Board { lanes: vec![fixtures::lane("/northwind/kestrel", vec![stopped])], ..Board::default() };
        let p = pr(7, HEAD);

        // Copy key: link runs before hand_over archives OLD.
        let (engine, archived) = Handle::for_tests_archiving(board.clone());
        let mut linked = Vec::new();
        let (key, pending) = hand_resume(
            &engine,
            &p,
            OLD,
            "/northwind/kestrel",
            "northwind",
            || Ok(Resumed { key: Some(COPY.into()), sent: crate::send::sent("Resumed.".into()) }),
            |_, pr, copy| {
                assert!(archived.lock().unwrap().is_empty(), "hand_over archived before link ran");
                linked.push((pr.key.clone(), copy.to_string()));
            },
        )
        .unwrap();
        assert_eq!((key.as_deref(), pending), (Some(COPY), None));
        assert_eq!(linked, vec![(p.key.clone(), COPY.to_string())]);
        assert_eq!(*archived.lock().unwrap(), vec![(OLD.to_string(), true)]);
        assert!(engine.read(|b| b.session(OLD).is_some_and(|(_, s)| s.archived)));

        // Same key: neither link nor archive runs.
        let (engine, archived) = Handle::for_tests_archiving(board.clone());
        let mut linked = false;
        let (key, pending) = hand_resume(
            &engine,
            &p,
            OLD,
            "/northwind/kestrel",
            "northwind",
            || Ok(Resumed { key: Some(OLD.into()), sent: crate::send::sent("Resumed.".into()) }),
            |_, _, _| linked = true,
        )
        .unwrap();
        assert_eq!((key.as_deref(), pending), (Some(OLD), None));
        assert!(!linked && archived.lock().unwrap().is_empty());

        // No key: returns Pending, neither link nor archive runs.
        let (engine, archived) = Handle::for_tests_archiving(board);
        let mut linked = false;
        let (key, pending) = hand_resume(
            &engine,
            &p,
            OLD,
            "/northwind/kestrel",
            "northwind",
            || Ok(Resumed { key: None, sent: crate::send::sent("Resumed.".into()) }),
            |_, _, _| linked = true,
        )
        .unwrap();
        assert_eq!(key, None);
        assert!(pending.is_some_and(|pend| pend.lane == "/northwind/kestrel" && pend.account == "northwind"));
        assert!(!linked && archived.lock().unwrap().is_empty());
    }

    #[test]
    fn merged_own_pr_review_is_read_and_pending_start_matched_after_sibling_worktree_removed() {
        // 1. A merged own-PR whose review session finished in a sibling worktree that was then
        //    removed: once board::compose places the session on the surviving main checkout,
        //    due() schedules Job::Read rather than failing as "Its session is gone."
        let mut store = Store::default();
        let rev_key = "cursor:cursor:rev-gone-wt";
        store.prs.insert(
            "o/r#7".into(),
            Tracked {
                sessions: BTreeMap::from([("cursor".into(), rev_key.into())]),
                rounds: vec![Round {
                    head: HEAD.into(),
                    stage: ReviewStage::Reviewing,
                    at: NOW,
                    ended_at: None,
                    comment: None,
                    note: None,
                    parts: vec![Part::asked("cursor", Some(rev_key.into()), None, NOW)],
                    sent: None,
                    submitted: None,
                    by_hand: false,
                    from: None,
                }],
            },
        );
        let main = crate::board::LaneSeed {
            path: PathBuf::from("/Users/me/projects/northwind-app"),
            project: "Northwind".into(),
            repo: "app".into(),
            repo_slug: Some("o/r".into()),
            head_owners: vec!["o".into()],
            callsign: "main".into(),
            origin: crate::model::Origin::Main,
            branch: Some("main".into()),
            head: Some(HEAD.into()),
            default_branch: Some("main".into()),
            elsewhere: false,
            chats: false,
            starts_chats: false,
            exact: false,
        };
        let rev_session = Session {
            key: rev_key.into(),
            account: "cursor".into(),
            cwd: "/Users/me/projects/northwind-fix".into(),
            live: false,
            status: Status::Unread,
            last_activity: NOW + 8 * 60_000,
            last_prompt_at: NOW + 1_000,
            started_at: Some(NOW + 1_000),
            helper: Some(crate::model::Helper { pr: Some("o/r#7".into()), ..Default::default() }),
            ..session(Status::Unread, NOW + 8 * 60_000)
        };
        let own_cfg = ReviewsCfg { own: crate::config::OwnReviewsCfg { auto: true, ..Default::default() }, ..Default::default() };
        let empty_names = HashMap::new();
        let compose_board = |seeds: &[crate::board::LaneSeed], sessions: Vec<Session>, s: &Store| {
            crate::board::compose(crate::board::Inputs {
                now: NOW + SHOW_MS + 5_000,
                apps: &Default::default(),
                seeds,
                sessions,
                visitors: &HashMap::new(),
                git: &HashMap::new(),
                prs: &HashMap::new(),
                requested: &HashMap::new(),
                made: &HashMap::new(),
                project_order: &["Northwind".into()],
                notices: vec![],
                loading: false,
                github_at: None,
                pinned: &[],
                github_login: Some("gwen"),
                pr_links: &Default::default(),
                previews: &Default::default(),
                reusable: &HashMap::new(),
                review_snoozes: &[],
                auto_reviews: (s, &own_cfg, &Default::default()),
                session_settings: &Default::default(),
                machines: &Default::default(),
                at_merged: &HashSet::new(),
                working_elsewhere: &BTreeSet::new(),
                repo_names: &empty_names,
            })
        };
        let mut b = compose_board(std::slice::from_ref(&main), vec![rev_session], &store);
        let merged_own = PrItem { mine: true, review_requested: false, state: PrState::Merged, ..pr(7, HEAD) };
        b.prs = vec![merged_own];
        let mut rev = Reviewer { store, ..Reviewer::default() };
        let jobs = rev.due(&b, &own_cfg, NOW + SHOW_MS + 5_000);
        assert!(matches!(jobs.as_slice(), [Job::Read { session, .. }] if session == rev_key), "expected Job::Read, got {jobs:?}");

        // 2. A pending start (session key unknown at start) whose sibling worktree was removed
        //    before the session was linked: board::compose rescues it onto the surviving main
        //    checkout, and found() matches it there.
        let p = Pending { lane: "/Users/me/projects/northwind-fix".into(), account: "codex".into(), at: NOW };
        let mut pending_store = Store::default();
        pending_store.prs.insert(
            "o/r#7".into(),
            Tracked {
                sessions: BTreeMap::new(),
                rounds: vec![Round {
                    head: HEAD.into(),
                    stage: ReviewStage::Reviewing,
                    at: NOW,
                    ended_at: None,
                    comment: None,
                    note: None,
                    parts: vec![Part::asked("codex", None, Some(p.clone()), NOW)],
                    sent: None,
                    submitted: None,
                    by_hand: false,
                    from: None,
                }],
            },
        );
        let pending_s = Session {
            key: "codex:codex:late-match".into(),
            account: "codex".into(),
            cwd: "/Users/me/projects/northwind-fix".into(),
            started_at: Some(NOW + 2_000),
            last_activity: NOW + 2_000,
            first_prompt: Some("Review pull request #7 in o/r, “Fix queue”.".into()),
            ..session(Status::Working, NOW + 2_000)
        };
        let upper_main = crate::board::LaneSeed { repo_slug: Some("O/R".into()), ..main };
        let b2 = compose_board(&[upper_main], vec![pending_s], &pending_store);
        assert_eq!(found(&b2, &p, &pr(7, HEAD), &HashSet::new()).as_deref(), Some("codex:codex:late-match"));
    }
}
