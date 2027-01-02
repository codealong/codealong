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
//! An author's reply after the discussion a round was given starts another round too, even at
//! the same commit (`Tracked::reply_due`). Replies settle for the same quiet period as commits,
//! and each round records which reply it read, so a reply during a review is not lost and an
//! unchanged discussion cannot start a loop. These rounds use the normal posting and submission
//! settings, with a reply-specific mark to distinguish them from earlier reviews of that commit.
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
//! (`Tracked::take_up`), so a review it wrote is still read and posted. A start that named its
//! session (Claude Code, Cursor) whose session hasn't shown in ten minutes fails its round too, and
//! nothing looks for it again. Its harness can wait there for good at a screen of its own: Cursor's
//! command line waiting to be signed in left one tab a round, 71 of them in a day (2026-12-01). So
//! a part whose start named its session ends, however it ends (that, new commits its round makes
//! way for, another machine taking the commit, its PR no longer listed, a review asked for by hand
//! taking its place), with what was started for it ended and its tab closed while its session
//! isn't on the board (`Reviewer::closes`).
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
//!
//! What a PR asks you, a decision or a rating its description or its discussion wants of you, is
//! no reviewer's to answer. It suggests answers to it instead, for you alone (questions.rs).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::config::{support_dir, AccountCfg, AutomationsRank as Rank, Config, ReviewPost, ReviewStart, ReviewSubmit, ReviewsCfg, RoutingGroupCfg};
use crate::engine::Handle;
use crate::github::{LineComment, PendingReview, Verdict};
use crate::model::{AutoReview, Board, Harness, Lane, LastReviewState, LoadLevel, Notice, PartState, PrItem, PrState, ReviewPart, ReviewStage, Session, Status, TurnKind};
use crate::prlinks::pr_key;
use crate::shared::{self, Machine, Machines};
use codealong_peer::pr::{Claim, ClaimState, SharedReview};
use crate::start::{Place, ResumeIn, StartSpec};
use crate::transcript::Item;
use crate::util::{now_ms, DAY_MS};

mod execute;
mod flags;
mod format;
mod over;
mod own;
mod project;
mod questions;
mod scheduling;
mod verify;
use codealong_core::news::reviews::short;
/// What the session that has a PR is told of its review, and reading it back.
pub use codealong_core::news::reviews::{back_message, glance, held_message};
#[cfg(test)]
use execute::*;
use format::*;
use project::*;
pub use execute::{again, begun, plan, review_now, reviewers_now, run, send_now, submit_now, Begun};
pub use format::{again_prompt, comment_body, commentable, draft_plan, first_prompt, numbered, parse_reply, reply_after, skipped, Reading};
pub use over::OverBoard;
pub use own::{nest_own, review_file};
pub use questions::{asks, question_of};
pub use project::{apply, asked_again, done_elsewhere, failure_streak_notices, submissions, reviewers, reviews_for, to_come, written, WrittenReview};

pub fn path() -> PathBuf {
    support_dir().join("reviews.json")
}

/// What the file holds, for the error when it doesn't read as that.
const WHAT: &str = "a list of reviews";

/// How many rounds run at once, at most.
const AT_ONCE: usize = 4;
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

/// Why a round was skipped because its normalized patch content matched the last reviewed commit.
const UNCHANGED_DIFF: &str = "Skipped: the diff didn't change since the last reviewed commit (rebase only).";

/// Why a round ended when automatic reviews were turned off mid-flight: benign, not a reviewer
/// failure (`failure_streak_notices`).
const TURNED_OFF: &str = "Automatic reviews were turned off before it was done.";

/// The round ended for the commits that came in meanwhile (`MADE_WAY`): the next round, of the
/// commits since, goes to the session kept for it (`Tracked::sessions`).
fn made_way(r: &Round) -> bool {
    r.stage == ReviewStage::Failed && r.note.as_deref() == Some(MADE_WAY)
}
/// How long after your review of a PR was asked for (or after a draft PR became ready) a machine
/// ahead of this one in line that doesn't list the PR yet, or still lists it as draft or without
/// your review requested, is waited for to review it (`reviewer_of`): each machine reads GitHub
/// at its own times, and one may not have read the change yet.
const LISTS_WITHIN_MS: i64 = 5 * 60_000;
/// How long a machine that holds a PR by rule 2 or 3 has to start a round of its commit before
/// the next machine in line takes over (`reviewer_of`): covers GitHub polling (`ghpoll.rs`), the
/// settle wait on new commits (`QUIET_MS`), and starting the reviewer, with margin so a healthy
/// first choice isn't preempted (as `schedules::machines::TAKE_OVER_MS` does for schedules).
const TAKE_OVER_MS: i64 = 15 * 60_000;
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
pub const INSTRUCTIONS: &str = "Focus on concrete, merge-blocking defects: real bugs, security or data-loss risks, broken requirements, missing tests for changed behavior, and clear violations of written repo rules (CLAUDE.md, AGENTS.md, contributing guides) or architectural boundaries (wrong module, duplicate mechanism, unlocked/non-atomic shared-file writes, blocking UI-thread I/O, or limit-dodging tiny files). Cap blocking findings at the 5 highest-impact issues. Apply proportionality by surface and complexity: do not request changes on non-production surfaces (eval harnesses, dev/clone scripts, or internal docs) unless there is a security, credential, data-leak, or data-loss/corruption risk or the primary path is broken, and do not request extra locks, persistent state, prose-encoded metadata, per-event polling, or heavy mock scaffolding for speculative races or multi-step corner cases whose complexity cost outweighs the risk — raise advisory or architectural trade-offs under `Verdict: comment` instead. Security holes and data-loss or data-corruption defects stay merge blockers regardless of fix cost. Leave out differences of taste, praise, and a summary of the PR; if nothing blocks merge, say so in a sentence.";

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
    /// The resolved account name when a routed/auto start failed before making a session or
    /// pending record (`failure_streak_notices`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// When it was asked: what its session writes after this is its review.
    pub at: i64,
    pub state: PartState,
    /// Its review once read: its session's last message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// What the PR asks you, with the answers its reviewer suggests: taken out of `review`, which
    /// is posted (questions.rs `take`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<codealong_peer::pr::PrQuestion>,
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
        Part { who: who.to_string(), session, pending, account: None, at, state: PartState::Reviewing, review: None, asks: Vec::new(), agent: None, note: None, carried_on: Vec::new(), began: None, left: false, verified: false }
    }

    pub fn failed(who: &str, why: String, at: i64) -> Part {
        Part { state: PartState::Failed, note: Some(why), ..Part::asked(who, None, None, at) }
    }

    pub fn failed_on(who: &str, account: String, why: String, at: i64) -> Part {
        Part { account: Some(account), ..Part::failed(who, why, at) }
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

    /// Its hosted session was cut off partway with carry-on attempts remaining, and its account is
    /// waiting on an ACP adapter cleanup before `Job::CarryOn` can restart it.
    fn cleanup_waiting_in(&self, s: &Session) -> bool {
        self.cut_off_in(s) && self.carried_on.len() < CARRY_ONS && s.hosted && !s.account.is_empty() && crate::procs::is_cleanup_blocked(&s.account)
    }

    /// Its session `s`'s turn stopped on an error its harness recorded (`stopped_on_error`), since
    /// it was asked or last told to carry on. The error shows until you look at the session, which
    /// the next look here comes before.
    fn errored_in(&self, s: &Session) -> bool {
        stopped_on_error(s) && s.last_activity >= self.last_asked()
    }

    /// Nothing has been at work on it for `STUCK_MS`: its session is gone, or hasn't been at work
    /// or done anything since it was last asked that long ago, and isn't waiting on a lost
    /// connection, a sign-in (`ConnectionLost::continues`, `SignedOut::continues`), or an ACP
    /// adapter cleanup (`cleanup_waiting_in`).
    fn stuck(&self, board: &Board, now: i64) -> bool {
        let quiet_since = |at: i64| now - at > STUCK_MS;
        match self.session.as_deref().and_then(|k| board.session(k)) {
            Some((_, s)) => {
                !at_work(s)
                    && !s.connection_lost.as_ref().is_some_and(|c| c.continues)
                    && !s.signed_out.as_ref().is_some_and(|o| o.continues)
                    && !self.cleanup_waiting_in(s)
                    && quiet_since(self.last_asked().max(s.last_activity))
            }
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
    /// The earlier review's commit supplied to its prompt, possibly from another Mac. Keep it
    /// with the round so verification uses that same context after a restart or peer removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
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
    /// Normalized SHA-256 fingerprint of the PR diff this round reviewed (`diff_fingerprint`), so
    /// pure rebases onto a newer base commit skip redundant re-reviews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_hash: Option<String>,
    /// Latest author reply supplied to this round. Zero means none; None is a round saved before
    /// replies were tracked, whose start time is the best available boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_at: Option<i64>,
    /// Set when automatic handback paused at the session-wide backstop (`own::Held`), tracking
    /// one-time delivery of the held notice to the primary session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<own::Held>,
}

impl Round {
    fn new(head: &str, stage: ReviewStage, at: i64) -> Round {
        let ended_at = (stage != ReviewStage::Reviewing).then_some(at);
        Round { head: head.to_string(), since: None, stage, at, ended_at, comment: None, note: None, parts: Vec::new(), sent: None, submitted: None, by_hand: false, from: None, diff_hash: None, held: None, reply_at: None }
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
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
    /// Primary session key on this machine for an own PR (`own::note_origin`), so clean approvals
    /// reset consecutive-handback streaks (`own::session_send_capped`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The providers' flags on conversations that reviewed the PR, which keep them out of its
    /// automatic reviews (flags.rs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<flags::Flag>,
    /// No account of another provider than those can take its reviews, as of the last board: they
    /// pause (`flags::paused`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_other: bool,
}

impl Tracked {
    /// An author reply the latest round was not given, or whose failed attempt gets its retry.
    /// The recorded reply, rather than the round's end time, catches one that arrived while the
    /// reviewer was still working. Retrying keeps that discussion in the prompt and bypasses
    /// the unchanged-diff shortcut, just as the first attempt did.
    fn reply_due(&self, pr: &PrItem, answered: Option<i64>) -> Option<i64> {
        let reply = author_reply(pr)?;
        let r = self.rounds.last()?;
        let head = pr.head_oid.as_deref()?;
        // A push after a failed attempt still owes the reply, even at a head not tried yet.
        let retry = self.retries(head, answered) || r.stage == ReviewStage::Failed && r.head != head;
        (reply > r.reply_at.unwrap_or(r.at) || r.reply_at == Some(reply) && retry).then_some(reply)
    }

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
    /// machine's (`gave_way`). Another automatic round needs an unread author reply (`reply_due`)
    /// or its one retry after an error (`retries`).
    fn had_round_of(&self, head: &str) -> bool {
        self.rounds.iter().any(|r| r.head == head && !gave_way(r))
    }

    /// Its last round that came to a review.
    fn last_done(&self) -> Option<&Round> {
        self.rounds.iter().rev().find(|r| matches!(r.stage, ReviewStage::Posted | ReviewStage::Drafted | ReviewStage::Kept))
    }

    /// The commit its last review that got done was of, for what changed since: a round that
    /// didn't get done read nothing to start from.
    fn done_head(&self) -> Option<&str> {
        self.last_done().map(|r| r.head.as_str())
    }

    /// Normalized diff fingerprint of the latest completed review round (`diff_fingerprint`).
    fn last_done_diff_hash(&self) -> Option<&str> {
        self.last_done().and_then(|r| r.diff_hash.as_deref())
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

    /// Commit `head` and its author reply are reviewed once more by themselves: their only round
    /// (one that gave way to another machine's aside), the latest, an automatic one, ended because
    /// its reviewer's turn stopped with an error (`Round::errored`), and the next goes to another account where one can take it
    /// (`past_error`); or it never started for want of GitHub (`Round::unreached`), and GitHub has
    /// answered since, at `answered` (`Board::github_at`). Any answer will do: what failed was
    /// the network, and a repo's own time (`github_current`) stays as it was once the repo is no
    /// longer read, while the search for the reviews asked of you still answers for its PRs. One a
    /// provider's flag ended (`flagged_out`) isn't counted, and is followed by a round on another
    /// provider each time: every flag leaves one provider fewer.
    fn retries(&self, head: &str, answered: Option<i64>) -> bool {
        let reply = self.rounds.last().and_then(|r| r.reply_at).unwrap_or(0);
        let mut of = self.rounds.iter().filter(|r| r.head == head && r.reply_at.unwrap_or(0) == reply && !gave_way(r) && !self.flagged_out(r));
        if self.rounds.last().is_some_and(|r| r.head == head && !r.by_hand && self.flagged_out(r)) {
            return true;
        }
        let again = |r: &Round| r.errored() || (r.unreached() && answered.is_some_and(|t| t > r.ended_at.unwrap_or(r.at)));
        self.rounds.last().is_some_and(|r| r.head == head && !r.by_hand && again(r)) && of.next().is_some() && of.next().is_none()
    }
}

/// PR keys whose latest automatic review round couldn't reach GitHub and now has a newer GitHub
/// answer to retry on: used by the engine to publish when an otherwise unchanged poll unlocks a
/// waiting retry (`Tracked::retries`).
pub(crate) fn unreached_ready(store: &Store, answered: Option<i64>) -> Vec<String> {
    let Some(at) = answered else { return Vec::new() };
    store
        .prs
        .iter()
        .filter(|(_, t)| t.rounds.last().is_some_and(|r| r.unreached() && at > r.ended_at.unwrap_or(r.at)))
        .map(|(k, _)| k.clone())
        .collect()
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
    /// The providers that flagged a review of the PR (`flags::keep_off`): it starts on another's
    /// account, or not at all.
    pub without: Vec<String>,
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
    Seat { session: t.and_then(|t| t.sessions.get(&who).cloned()), who, account, model, effort, avoid: None, instead_of: None, without: Vec::new() }
}

/// The harness that wrote `pr`: its primary session's here, else what its commit trailer or
/// description says (`PrItem::authored_by`).
pub fn pr_harness(lanes: &[Lane], pr: &PrItem) -> Option<Harness> {
    origin(lanes, pr).map(|(_, o)| o.harness).or(pr.authored_by)
}

/// The reviewer of `pr`: `[reviews.own]`'s for a PR of yours, else `seat`, keeping off the harness
/// that wrote the PR when `other_harness` is on.
fn seat_for(cfg: &ReviewsCfg, t: Option<&Tracked>, lanes: &[Lane], pr: &PrItem) -> Seat {
    seat_for_with(cfg, t, pr, || pr_harness(lanes, pr))
}

fn seat_for_with(cfg: &ReviewsCfg, t: Option<&Tracked>, pr: &PrItem, harness: impl FnOnce() -> Option<Harness>) -> Seat {
    let (mut s, other_harness) = if pr.mine {
        (named_seat(&cfg.own.account, &cfg.own.model, &cfg.own.effort, t), cfg.own.other_harness)
    } else {
        (seat(cfg, t), cfg.other_harness)
    };
    if s.account.is_none() && other_harness {
        s.avoid = harness();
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
    at_limit(board, accounts, &crate::start::refused_accounts(&crate::start::all_sessions(&board.lanes), now), account, model)
}

/// `account_at_limit`, with the accounts whose sessions were `refused` known.
fn at_limit(board: &Board, accounts: &[AccountCfg], refused: &HashSet<String>, account: &str, model: Option<&str>) -> bool {
    if refused.contains(account) {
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

/// Automatic rounds leave flagged conversations alone: none starts for a PR whose primary session
/// is flagged, nor goes to a reviewer flagged since the round was due, whose provider the next
/// look rules out (`flags::judge`). A review asked for by hand can start afresh without
/// continuing the flagged reviewer or messaging the PR's flagged primary session.
fn review_seat(board: &Board, pr: &PrItem, mut seat: Seat, by_hand: bool) -> Option<Seat> {
    let reviewer_blocked = seat.session.as_deref().is_some_and(|k| board.automation_blocked(k));
    if !by_hand && (reviewer_blocked || origin(&board.lanes, pr).is_some_and(|(_, s)| board.sessions.blocks(s))) {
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
    /// `[reviews] auto` and reviews a commit again. `prev_diff_hash`: normalized diff fingerprint
    /// of the latest completed round, to skip pure rebases.
    Review { pr: PrItem, head: String, since: Option<String>, prev_diff_hash: Option<String>, seat: Seat, by_hand: bool },
    /// The round's part `part` ended its turn in `session`: read the review it wrote after `at`.
    Read { pr: PrItem, head: String, part: usize, session: String, at: i64 },
    /// The round's part `part` was cut off partway in `session`: tell it to carry on, on `model`
    /// at `effort`.
    CarryOn { pr: PrItem, head: String, part: usize, session: String, model: Option<String>, effort: Option<String> },
    /// Verify the round's draft review (`autoreview/verify.rs`); `is_rereview` marks follow-up rounds.
    Verify { pr: PrItem, head: String, part: usize, review: String, is_rereview: bool },
    /// Post the round's review, written by `agent`. `round`: when the round began, which tells its
    /// review from another of the same commit in your draft (`draft_mark`). `by_hand`: the round
    /// was asked for with Review with…, which posts beside a review of the commit already there.
    Post { pr: PrItem, head: String, review: String, agent: String, round: i64, by_hand: bool, reply: Option<i64> },
    /// Hand a PR of yours' review of commit `head`, written by `agent`, to `session`, its
    /// primary session.
    Send { pr: PrItem, head: String, session: String, review: String, agent: String, by_hand: bool },
    /// Tell a PR of yours' primary session (`session`) once that the review of commit `head` is
    /// held for its user after `handbacks` consecutive automatic review handbacks.
    SendHeld { pr: PrItem, head: String, session: String, handbacks: usize },
    /// Submit a review of a PR that waits on your review as you, as `verdict`, for its round's
    /// review of `head` (`to_submit`): your draft review, else `text` (`without_draft`; none
    /// when only the draft would do).
    /// `by_hand` when it's the PR's box that submits it (`submit_now`), not `[reviews] submit`.
    Submit { pr: PrItem, head: String, verdict: Verdict, text: Option<String>, by_hand: bool },
    /// The round's reviewer in `session` waits on you to allow something: allow it, where it's
    /// what Codealong allows a reviewer itself (`Adapter::allow_for_review`, a web search). What
    /// else it waits on stays yours (`Part::left`), and isn't looked at again for `RETRY_MS`.
    Allow { pr: PrItem, session: String },
    /// A part of a round of the PR `key` (`pr_key`), asked at `at` in `session`, has ended with
    /// its session not on the board (`Reviewer::closes`): end what was started for it and close
    /// its tab (`close_unseen`). Its PR may no longer be listed. It holds no place among the PR's
    /// jobs, and nothing waits on how it went.
    Close { key: String, session: String, at: i64 },
    /// An automatic round of the PR `key` (`pr_key`) gave way to another machine (`ELSEWHERE`):
    /// stop the turn of its reviewer in `session` if it is still running this review turn and has
    /// not been taken up or written in by the user (`cancel_review`). Holds no place among the
    /// PR's jobs, and nothing waits on how it went.
    Cancel { key: String, session: String, asked_at: i64, max_since: i64 },
}

impl Job {
    /// The PR it's for; none for a close or cancel, which are never told how they went (`told`).
    fn pr(&self) -> Option<&PrItem> {
        match self {
            Job::Review { pr, .. } | Job::Read { pr, .. } | Job::CarryOn { pr, .. } | Job::Verify { pr, .. } | Job::Post { pr, .. } | Job::Send { pr, .. } | Job::SendHeld { pr, .. } | Job::Submit { pr, .. } | Job::Allow { pr, .. } => Some(pr),
            Job::Close { .. } | Job::Cancel { .. } => None,
        }
    }
}

/// How a job went.
#[derive(Debug, Clone, PartialEq)]
pub enum Went {
    /// A round is under way: the reviewer's part, asked or not.
    Started(Vec<Part>),
    /// Like `Started`, with the normalized diff fingerprint of the commit being reviewed.
    StartedDiff { parts: Vec<Part>, diff_hash: String },
    /// Skipped before starting a reviewer: the normalized diff matched the last reviewed commit.
    UnchangedDiff(String),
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
    /// PRs (`pr_key`) with an in-flight `Job::Send`, mapped to `(repo_slug_lower, session_key)`
    /// so `check_send_cap` honors `max_rounds` across ticks while a send (and its triage) runs.
    sending_to: HashMap<String, (String, String)>,
    /// Where the store is saved; none in tests.
    path: Option<PathBuf>,
    /// PRs with a job under way, by key.
    busy: HashSet<String>,
    /// PRs with an in-flight `send_now` (manual send), kept out of stale-review eviction until
    /// `told` records `Sent::by_hand`.
    sending_by_hand: HashSet<String>,
    /// Each PR's head as first seen, and when, by key: new commits wait for it to hold still.
    heads: HashMap<String, (String, i64)>,
    /// A PR isn't looked at again before this (ms), by key.
    next_at: HashMap<String, i64>,
    /// Tries that failed in a row, by key: posts, sends and submits, and starts that couldn't
    /// reach GitHub (`Went::Unreachable`). A PR has one job at a time, so one count serves them.
    post_failures: HashMap<String, u32>,
    /// Parts a round ended outside `due` had under way (`clear_for_hand`), as `parts_under_way`
    /// has them, for the next `due` to close (`closes`). Not kept.
    ended: Vec<(String, i64, usize)>,
    /// Earliest deadline for timed waits (`quiet_ms` after a push/reply, `next_at` retries,
    /// `SHOW_MS` timeouts) so `AutoreviewAutomation` wakes on time without empty board publishes.
    wake: crate::automate::WakeTimer,
}

/// Whether Codealong reviews a PR: it's open, it asks for your review, it isn't yours, and it's
/// ready for review, or a draft while `[reviews] drafts` says to review those too. A draft asks
/// for your review only by a request for it: being assigned to one doesn't (github.rs
/// `assigned_review`), nor do its author's replies (board.rs `turn_of`) or its commits after a
/// review submitted for you (`brought_back`).
pub fn wants(cfg: &ReviewsCfg, pr: &PrItem) -> bool {
    pr.review_requested && pr.state.is_open() && (pr.state != PrState::Draft || cfg.drafts) && !pr.mine && pr.head_oid.is_some()
}

/// The author's latest unanswered reply, as GitHub's timeline and the board's turn rule have it.
fn author_reply(pr: &PrItem) -> Option<i64> {
    pr.turn.as_ref().filter(|t| !pr.mine && t.kind == TurnKind::AuthorReplied).and_then(|t| t.since)
}

/// Whether `s` is a live (non-visitor, unarchived) session in a local lane, eligible to be a
/// PR's origin or a nesting parent.
pub(super) fn is_local_active(s: &Session) -> bool {
    s.visitor.is_none() && !s.archived
}

/// Single rule for which session a PR of yours goes back to (`origin`, `LocalSessions::origin`,
/// `LaneIndex::origin`, and `own::nest_own`): its primary session (`PrItem::primary`), when it's
/// on this Mac and isn't a visitor's, an automatic review (`Helper::pr`) or archived; nor one
/// that took the PR over from a helper it started (`PrItem::taken_over`), whose work it isn't,
/// and which is told of a review through its nudge if at all. A worker helper that opened the PR
/// (`Helper::pr` none) is still its origin while it isn't archived, matching `board::pr_primary`.
/// The PR's harness is then the one its records say wrote it.
fn origin_with<'a>(pr: &PrItem, find: impl FnOnce(&str) -> Option<(&'a Lane, &'a Session)>) -> Option<(&'a Lane, &'a Session)> {
    let key = pr.primary.as_deref().filter(|_| !pr.taken_over)?;
    find(key).filter(|(_, s)| !s.helper.as_ref().is_some_and(|h| h.pr.is_some()))
}

fn origin<'a>(lanes: &'a [Lane], pr: &PrItem) -> Option<(&'a Lane, &'a Session)> {
    origin_with(pr, |key| {
        lanes.iter().filter(|l| l.device.is_none()).find_map(|l| l.sessions.iter().find(|s| s.key == key && is_local_active(s)).map(|s| (l, s)))
    })
}

/// Pre-indexed local, non-visitor, unarchived sessions by key, sharing the single `origin_with`
/// rule across `LaneIndex` (`apply`) and `own::nest_own` without making `nest_own` build
/// `local_repos`.
#[derive(Default)]
pub(super) struct LocalSessions<'a>(HashMap<&'a str, (&'a Lane, &'a Session)>);

impl<'a> LocalSessions<'a> {
    pub(super) fn new(lanes: &'a [Lane]) -> Self {
        let mut idx = Self::default();
        for l in lanes.iter().filter(|l| l.device.is_none()) {
            idx.insert_lane(l);
        }
        idx
    }

    pub(super) fn insert_lane(&mut self, lane: &'a Lane) {
        for s in &lane.sessions {
            if is_local_active(s) {
                self.0.entry(s.key.as_str()).or_insert((lane, s));
            }
        }
    }

    pub(super) fn session(&self, key: &str) -> Option<&'a Session> {
        self.0.get(key).map(|(_, s)| *s)
    }

    pub(super) fn origin(&self, pr: &PrItem) -> Option<(&'a Lane, &'a Session)> {
        origin_with(pr, |key| self.0.get(key).copied())
    }
}

/// Whether Codealong reviews a PR of yours (`[reviews.own]`): it's open, not a draft unless
/// `[reviews.own] drafts` says to review those too, and its primary session is here to hand
/// the review to.
pub fn wants_own(cfg: &ReviewsCfg, lanes: &[Lane], pr: &PrItem) -> bool {
    wants_own_with(cfg, pr, || origin(lanes, pr).is_some())
}

fn wants_own_with(cfg: &ReviewsCfg, pr: &PrItem, has_origin: impl FnOnce() -> bool) -> bool {
    pr.mine && pr.state.is_open() && (pr.state != PrState::Draft || cfg.own.drafts) && pr.head_oid.is_some() && has_origin()
}

/// Whether reviews of any kind are on in `cfg`: a round under way goes on only while they are,
/// or was asked for by hand.
fn on(cfg: &ReviewsCfg) -> bool {
    cfg.auto || cfg.own.auto
}

/// Whether `cfg` has Codealong review a PR: one that waits on your review while `[reviews] auto`
/// is on, one of yours while `[reviews.own] auto` is.
fn wanted(cfg: &ReviewsCfg, lanes: &[Lane], pr: &PrItem) -> bool {
    wanted_with(cfg, pr, || origin(lanes, pr).is_some())
}

fn wanted_with(cfg: &ReviewsCfg, pr: &PrItem, has_origin: impl FnOnce() -> bool) -> bool {
    if pr.mine {
        cfg.own.auto && wants_own_with(cfg, pr, has_origin)
    } else {
        cfg.auto && wants(cfg, pr)
    }
}

/// Whether this machine reviews a PR now, by `board`: one `cfg` has it review (`wanted`), or one
/// of yours that it reviews for the machine that owns it (`own::reviews_here`), while this machine
/// isn't set to never run shared automations locally (`[devices] automations = "never"`).
fn wanted_here(cfg: &ReviewsCfg, board: &Board, pr: &PrItem, now: i64) -> bool {
    board.machines.runs_locally() && (wanted(cfg, &board.lanes, pr) || own::reviews_here(pr, &board.lanes, &board.machines, now))
}

/// This machine has a checkout of a PR's repo, where a review of it starts (side.rs `pr_lane`).
#[cfg(test)]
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
/// 1. The PR's commit goes to a machine with a round of it: one that got done and considered
///    the latest author reply, wherever it is,
///    else the first begun of those under way on machines around that would still review it, a
///    machine's key settling a tie. So a machine that went away partway is passed over, and one
///    that comes back to find another took the commit up drops its own (`due`), and takes it up
///    again should that one go away in turn. A round that didn't get done claims nothing: another
///    machine may try it, while this one tries again by itself only once, after its reviewer's
///    turn stopped with an error (`Tracked::retries`).
/// 2. The PR stays with the machine whose review of it got done last, while that machine is around
///    and would review it, and hasn't tried its commit: its session knows the PR, and reviews the
///    commits since as such — unless it is strained while another candidate isn't, when it yields
///    the next commit to the non-strained machines.
/// 3. Else the first in line (`shared::place`: non-strained before strained, first choices before
///    backups, calm before busy, then device key) of the machines around that would review it and
///    haven't tried its commit. A machine around that comes before this one and hasn't caught up
///    yet — doesn't list the PR (within `LISTS_WITHIN_MS` of when review was asked for, or while
///    its first GitHub poll after startup is still running) or still lists it as `Draft` or
///    without `review_requested` (within `LISTS_WITHIN_MS` of when it became ready/requested) —
///    is waited for: each machine reads GitHub at its own times.
///
/// If the machine holding the PR by rule 2 or 3 hasn't started a round of the commit within
/// `TAKE_OVER_MS` of when it became due (the PR's latest update, review request, author reply, or
/// the sticky reviewer's last completed round), the turn rotates down the line by one machine per
/// `TAKE_OVER_MS` (wrapping back to earlier candidates if the last also didn't claim it), until
/// one starts a round and claims it by rule 1.
pub fn reviewer_of<'a>(pr: &PrItem, mine: &SharedReview, machines: &'a Machines, now: i64) -> Option<(&'a Machine, Option<&'a codealong_peer::pr::AutoReview>)> {
    let me = machines.me.as_ref()?;
    let head = pr.head_oid.as_deref()?;
    // Each machine as the rules weigh it, this one too: by what it says of its reviews of the PR.
    struct Seat<'a, 's> {
        machine: Option<&'a Machine>,
        key: &'a str,
        rank: Rank,
        load: Option<LoadLevel>,
        around: bool,
        merged: bool,
        said: &'s SharedReview,
    }
    let mut seats = vec![Seat { machine: None, key: me.key.as_str(), rank: me.rank, load: me.load, around: true, merged: pr.state == PrState::Merged, said: mine }];
    for m in &machines.others {
        if let Some((c, said)) = m.pr(&pr.key).and_then(|c| Some((c, c.shared_review.as_ref()?))) {
            seats.push(Seat { machine: Some(m), key: m.key.as_str(), rank: m.rank, load: m.load, around: m.around(now), merged: c.state == PrState::Merged, said });
        }
    }
    // Keep an active round with its reviewer; a completed round only owns the discussion it
    // received. An offline machine's older review must not prevent an awake one taking a reply.
    let reply = author_reply(pr);
    let at_head = |s: &SharedReview| s.round.as_ref().filter(|c| c.head == head && (c.state == ClaimState::UnderWay || reply.is_none_or(|at| at <= c.reply_at.unwrap_or(c.at)))).map(|c| (c.state, c.at));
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
    // 2 & 3. Order the eligible machines around that would review it and haven't tried its commit:
    // the machine whose review got done last goes first (unless it is strained while another
    // candidate isn't), then the rest by `shared::place` (waiting a while for one ahead that
    // doesn't list the PR yet). If the holder doesn't start a round of the commit within
    // `TAKE_OVER_MS`, the turn advances down the line (as `schedules::machines::turn` does).
    let tried = |s: &SharedReview| at_head(s).is_some_and(|(state, _)| state == ClaimState::Failed);
    let eligible = |x: &&Seat<'_, '_>| x.around && x.said.would && !tried(x.said);
    let any_unstrained = seats.iter().any(|x| eligible(&x) && !shared::strained(x.load));
    let sticky = seats
        .iter()
        .filter(|x| eligible(x) && (!any_unstrained || !shared::strained(x.load)))
        .filter_map(|x| Some(((x.said.last_done?, std::cmp::Reverse(x.key)), x.key)))
        .max_by(|a, b| a.0.cmp(&b.0));
    let sticky_key = sticky.map(|(_, k)| k);
    let sticky_done = sticky.map(|((at, _), _)| at);
    let mut line: Vec<((bool, (bool, Rank, LoadLevel, &str)), Option<&'a Machine>)> = seats
        .iter()
        .filter(eligible)
        .map(|x| ((sticky_key != Some(x.key), shared::place(x.rank, x.load, x.key)), x.machine))
        .collect();
    let mine_place = shared::place(me.rank, me.load, &me.key);
    line.extend(
        machines
            .others
            .iter()
            .filter(|m| m.around(now) && m.rank.runs_locally() && shared::place(m.rank, m.load, &m.key) < mine_place && waits_for_peer(pr, m, tried, now))
            .map(|m| ((true, shared::place(m.rank, m.load, &m.key)), Some(m))),
    );
    line.sort_by(|a, b| a.0.cmp(&b.0));
    if line.is_empty() {
        return None;
    }
    let since = pr.updated_at.max(pr.requested_at.unwrap_or(0)).max(reply.unwrap_or(0)).max(sticky_done.unwrap_or(0));
    let k = if since > 0 { ((now - since).max(0) / TAKE_OVER_MS) as usize } else { 0 };
    line[k % line.len()].1.map(shown)
}

/// Whether a higher-ranked machine `m` that isn't already eligible for `pr` should still be waited
/// for: it hasn't listed `pr` yet (within `LISTS_WITHIN_MS`, or while its first GitHub poll is
/// still running), or its card still reflects `pr` before it became reviewable (still `Draft`
/// while `pr` is ready, or `!review_requested` while `pr` now requests your review) and it hasn't
/// tried this commit.
fn waits_for_peer(pr: &PrItem, m: &Machine, tried: impl Fn(&SharedReview) -> bool, now: i64) -> bool {
    let Some(c) = m.pr(&pr.key) else {
        let asked = pr.requested_at.unwrap_or(pr.updated_at);
        return m.prs_loading || now - asked < LISTS_WITHIN_MS;
    };
    let Some(said) = c.shared_review.as_ref() else { return false };
    if said.would || tried(said) {
        return false;
    }
    if pr.state != PrState::Draft && c.state == PrState::Draft {
        let ready_at = pr.updated_at.max(pr.requested_at.unwrap_or(0));
        return now - ready_at < LISTS_WITHIN_MS;
    }
    if !pr.mine && pr.review_requested && !c.review_requested && c.state.is_open() {
        let asked = pr.requested_at.unwrap_or(pr.updated_at);
        return now - asked < LISTS_WITHIN_MS;
    }
    false
}

/// What this machine's reviews of a PR come to, for which of your machines reviews it
/// (`reviewer_of`): worked out the same way here from its own reviews and there from its card
/// (peerfeed.rs). `head` is the commit the PR is at, `would` whether this machine reviews it by
/// itself.
fn shared_review(t: Option<&Tracked>, head: &str, would: bool) -> SharedReview {
    // A review another machine wrote, kept here for a PR of yours (`Round::from`), is that one's.
    let rounds: Vec<&Round> = t.map(|t| t.rounds.iter().filter(|r| r.from.is_none()).collect()).unwrap_or_default();
    // A round recorded only because `posted_already` found another machine's comment on GitHub
    // (`parts.is_empty() && comment.is_some()`) ran no reviewer session here, so it still marks
    // its commit done but must not claim stickiness (`last_done`) for future commits.
    let found_posted = |r: &&Round| r.parts.is_empty() && r.comment.is_some();
    SharedReview {
        would,
        round: rounds.iter().rev().find(|r| r.head == head).map(|r| Claim {
            head: r.head.clone(),
            state: claim_state(r.stage, gave_way(r)),
            at: r.ended_at.unwrap_or(r.at),
            reply_at: Some(r.reply_at.unwrap_or(r.at)),
            written: Some(matches!(r.stage, ReviewStage::Posted | ReviewStage::Drafted | ReviewStage::Kept)),
        }),
        last_done: rounds.iter().rev().find(|r| claim_state(r.stage, false) == ClaimState::Done && !found_posted(r)).map(|r| r.ended_at.unwrap_or(r.at)),
        submitted: t.and_then(submitted_for_you),
        asks: t.and_then(questions::latest),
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
    // Submitting the earlier review would answer the author on GitHub before their new reply
    // was considered, removing the turn that asks for its re-review.
    if author_reply(pr).is_some_and(|at| at > r.reply_at.unwrap_or(r.at)) { return None; }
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

/// Round `r` of PR `key`'s parts under way, each as its PR's key, when its round began and where
/// it is in it (`Reviewer::parts_under_way`).
fn reviewing_in(key: &str, r: &Round) -> Vec<(String, i64, usize)> {
    r.parts.iter().enumerate().filter(|(_, p)| p.reviewing()).map(|(i, _)| (key.to_string(), r.at, i)).collect()
}

/// Whether a reviewer's session waits on you to allow something, which is offered to its harness
/// first (`Job::Allow`), rather than having ended its turn on a question (`Session::asks`) or gone
/// quiet partway through it (`Session::stalled_since`), with nothing up to allow.
fn waits_to_be_allowed(s: &Session) -> bool {
    s.status == Status::Needs && !s.asks && s.stalled_since.is_none()
}

impl Reviewer {
    /// The reviews reviews.json holds, saved back there as they change.
    pub fn load() -> Reviewer {
        let path = path();
        Reviewer { store: crate::store::load_whole(&path, WHAT), path: Some(path), ..Reviewer::default() }
    }

    fn retry_at(&mut self, key: String, at: i64) {
        self.next_at.insert(key, at);
        self.wake.schedule_at(at);
    }

    /// Timestamp when `AutoreviewAutomation` next needs a wake-up look, if none is scheduled at or
    /// before it.
    pub fn wake(&mut self) -> Option<i64> {
        self.wake.take_wake()
    }

    /// Runs `due_with` when the wake scheduled for `at` fires on `board` at `now` (unless a newer
    /// board already superseded it), returning due jobs and any next wake timestamp.
    pub fn woke_with(&mut self, at: i64, board: &Board, cfg: &ReviewsCfg, all: &Config, home: &Path, now: i64) -> (Vec<Job>, Option<i64>) {
        let due = if self.wake.on_woke(at, board.rev) { self.due_with(board, cfg, all, home, now) } else { Vec::new() };
        (due, self.wake())
    }

    #[cfg(test)]
    pub fn woke(&mut self, at: i64, board: &Board, cfg: &ReviewsCfg, now: i64) -> (Vec<Job>, Option<i64>) {
        self.woke_with(at, board, cfg, &Config::default(), &crate::util::home(), now)
    }

    fn save(&self) {
        if let Some(path) = &self.path {
            // A failure is noted, and said as a notice (store::problems).
            let _ = crate::store::save_whole(path, &self.store);
        }
    }

    /// Which queued own-PR reviews (`(pr_url, short_head)`) are stale against `board` and `self.store`.
    pub fn stale_queued_reviews(&self, board: &Board, queued: &[(String, String)]) -> HashSet<(String, String)> {
        own::stale_queued_reviews(board, &self.store, &self.sending_by_hand, queued)
    }

    /// The parts under way, each as its PR's key, when its round began and where it is in it.
    fn parts_under_way(&self) -> Vec<(String, i64, usize)> {
        let under_way = |(key, t): (&String, &Tracked)| t.rounds.last().filter(|r| r.stage == ReviewStage::Reviewing).map(|r| reviewing_in(key, r));
        self.store.prs.iter().filter_map(under_way).flatten().collect()
    }

    /// What to close of the parts that were `under_way` (`parts_under_way`) and have ended since,
    /// their round with them or not: each whose start named its session, which isn't on the board.
    /// However it ended (its session not showing in time, new commits its round made way for,
    /// another machine taking the commit, its PR no longer listed), nothing hands that session a
    /// round again, as only one on the board can be (`kept_session`), and its harness can wait at
    /// a screen of its own for good.
    fn closes(&self, board: &Board, under_way: &[(String, i64, usize)]) -> Vec<Job> {
        let ended = |(key, at, i): &(String, i64, usize)| {
            let r = self.store.prs.get(key)?.rounds.iter().rev().find(|r| r.at == *at)?;
            let p = r.parts.get(*i).filter(|p| r.stage != ReviewStage::Reviewing || !p.reviewing())?;
            let session = p.session.clone().filter(|s| board.session(s).is_none())?;
            Some(Job::Close { key: key.clone(), session, at: p.at })
        };
        under_way.iter().filter_map(ended).collect()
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
            // What was started for them is closed as it would be had `due` ended it.
            self.ended.extend(reviewing_in(key, x));
            end(x, ReviewStage::Failed, Some(TURNED_OFF.into()), now);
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

    /// How a job went, at `now` (ms): kept, and saved. What should be said as a notice, for a
    /// review that couldn't be started or posted; one that didn't get done for its own reasons is
    /// said on its PR's card. A review that didn't start, or wasn't posted, can be tried again from
    /// the notice (`again`): nothing else would review that commit, or post its review.
    pub fn told(&mut self, job: &Job, went: Went, now: i64) -> Result<(), Said> {
        // A close held no place among the PR's jobs (`due`), and its part is over already: `run`
        // tells nothing of it.
        let Some(pr) = job.pr() else { return Ok(()) };
        let key = pr_key(&pr.key);
        self.busy.remove(&key);
        if matches!(job, Job::Send { .. }) {
            self.sending_to.remove(&key);
        }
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
            (Job::Review { head, since, by_hand, seat, .. }, Went::Started(parts)) => {
                said = record_started(t, pr, head, since.as_deref(), *by_hand, seat, parts, None, now);
            }
            (Job::Review { head, since, by_hand, seat, .. }, Went::StartedDiff { parts, diff_hash }) => {
                said = record_started(t, pr, head, since.as_deref(), *by_hand, seat, parts, Some(diff_hash), now);
            }
            (Job::Review { head, .. }, Went::UnchangedDiff(diff_hash)) => {
                let mut r = Round::new(head, ReviewStage::Skipped, now);
                r.reply_at = Some(author_reply(pr).unwrap_or(0));
                r.note = Some(UNCHANGED_DIFF.into());
                r.diff_hash = Some(diff_hash);
                t.rounds.push(r);
            }
            (Job::Review { head, .. }, Went::NotStarted(why) | Went::Unreachable(why)) => {
                if unreachable {
                    let failures = self.post_failures.entry(key.clone()).or_default();
                    *failures += 1;
                    if *failures < START_TRIES {
                        // No round yet: `due` starts it again once the wait is over.
                        let at = now + (RETRY_MS << (*failures - 1));
                        self.retry_at(key, at);
                        return Err(again(format!("Codealong couldn't start a review of {}: {why} It tries again in a few minutes.", pr.key)));
                    }
                    self.post_failures.remove(&key);
                }
                let mut r = Round::new(head, ReviewStage::Failed, now);
                r.reply_at = Some(author_reply(pr).unwrap_or(0));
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
                r.reply_at = Some(author_reply(pr).unwrap_or(0));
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
                        let (review, asks) = questions::take(&review);
                        (p.review, p.asks) = (Some(review), asks);
                        p.agent = Some(agent);
                    }
                    Went::Skipped(why) => {
                        p.state = PartState::Skipped;
                        p.note = Some(why);
                    }
                    Went::NotYet => {
                        self.retry_at(key, now + RETRY_MS);
                        return Ok(());
                    }
                    // Its turn may not show yet: read again later.
                    Went::NoReview if p.starting(now) => {
                        self.retry_at(key, now + RETRY_MS);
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
            (Job::Send { head, by_hand, .. }, Went::Sent(session)) => {
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.sent = Some(Sent { session, at: now, failed: None, by_hand: *by_hand });
                }
            }
            (Job::Send { head, .. }, Went::Triaged(reason)) => {
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.note = Some(format!("Triaged without interrupting the session: {reason}"));
                }
            }
            (Job::Send { head, session, by_hand, .. }, Went::PostFailed(why)) => {
                let failures = self.post_failures.entry(key.clone()).or_default();
                *failures += 1;
                if *failures < POST_TRIES {
                    let at = now + (RETRY_MS << (*failures - 1));
                    self.retry_at(key, at);
                    return Err(Said::from(format!("Codealong couldn't hand its review of {} to its primary session: {why} It tries again in a minute or two.", pr.key)));
                }
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.sent = Some(Sent { session: session.clone(), at: now, failed: Some(why.clone()), by_hand: *by_hand });
                }
                said = Err(Said::from(format!("Codealong couldn't hand its review of {} to its primary session: {why}", pr.key)));
            }
            (Job::Send { .. }, _) => {}
            (Job::SendHeld { head, .. }, Went::Sent(session)) => {
                self.post_failures.remove(&key);
                if let Some(h) = t.rounds.iter_mut().rev().find(|r| r.head == *head).and_then(|r| r.held.as_mut()) {
                    h.notified = Some(Sent { session, at: now, failed: None, by_hand: false });
                }
            }
            (Job::SendHeld { head, session, .. }, Went::PostFailed(why)) => {
                let failures = self.post_failures.entry(key.clone()).or_default();
                *failures += 1;
                if *failures < POST_TRIES {
                    let at = now + (RETRY_MS << (*failures - 1));
                    self.retry_at(key, at);
                    return Err(Said::from(format!("Codealong couldn't tell its primary session the review of {} is held: {why} It tries again in a minute or two.", pr.key)));
                }
                self.post_failures.remove(&key);
                if let Some(h) = t.rounds.iter_mut().rev().find(|r| r.head == *head).and_then(|r| r.held.as_mut()) {
                    h.notified = Some(Sent { session: session.clone(), at: now, failed: Some(why.clone()), by_hand: false });
                }
                said = Err(Said::from(format!("Codealong couldn't tell its primary session the review of {} is held: {why}", pr.key)));
            }
            (Job::SendHeld { .. }, _) => {}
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
                    let at = now + (RETRY_MS << (*failures - 1));
                    self.retry_at(key, at);
                    return Err(Said::from(format!("Codealong couldn't {} {} for you: {why} It tries again in a minute or two.", verdict.verb(), pr.key)));
                }
                self.post_failures.remove(&key);
                if let Some(r) = t.rounds.iter_mut().rev().find(|r| r.head == *head) {
                    r.submitted = Some(Submission { at: now, verdict: *verdict, failed: Some(why.clone()), by_hand: Some(*by_hand) });
                }
                said = Err(Said::from(format!("Codealong couldn't {} {} for you: {why}", verdict.verb(), pr.key)));
            }
            (Job::Submit { .. }, _) => {}
            // Never told (above).
            (Job::Close { .. } | Job::Cancel { .. }, _) => {}
            // Allowed or not, what it waits on is looked at again only after a while: what's
            // left to you stays until you answer it, and is noted as left, so a round that makes
            // way for new commits does so rather than offer it again (`next`).
            (Job::Allow { session, .. }, went) => {
                if !matches!(went, Went::Allowed(Some(_))) {
                    for p in t.rounds.last_mut().into_iter().flat_map(|r| r.parts.iter_mut()).filter(|p| p.session.as_deref() == Some(session.as_str())) {
                        p.left = true;
                    }
                }
                self.retry_at(key, now + RETRY_MS);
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
                self.retry_at(key, now + RETRY_MS);
                return Ok(());
            }
            (Job::Post { .. }, Went::PostFailed(why)) => {
                let failures = self.post_failures.entry(key.clone()).or_default();
                *failures += 1;
                if *failures < POST_TRIES {
                    let at = now + (RETRY_MS << (*failures - 1));
                    self.retry_at(key, at);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::model::{Checks, Merge};

    pub(super) const NOW: i64 = 1_800_000_000_000;
    pub(super) const S: &str = "claude:claude:rev";
    pub(super) const HEAD: &str = "1111111aaaa";
    pub(super) const NEXT: &str = "2222222bbbb";

    thread_local! {
        static AFTER_SLOT_COUNT_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn run_after_slot_count_hook() {
        let hook = AFTER_SLOT_COUNT_HOOK.with(|slot| slot.borrow_mut().take());
        if let Some(f) = hook {
            f();
        }
    }

    pub(super) fn pr(n: u64, head: &str) -> PrItem {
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
            requested_at: Some(NOW - 60_000 + n as i64),
            reviewers_asked: Vec::new(),
            team_asks: Vec::new(),
            asked: None,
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
            updated_at: NOW - 60_000,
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
            deploy: None,
            shared_review: Default::default(),
        }
    }

    pub(super) fn board(prs: Vec<PrItem>, sessions: Vec<Session>) -> Board {
        Board { prs, lanes: vec![fixtures::lane("/r", sessions)], github_login: Some("gwen".into()), ..Board::default() }
    }

    pub(super) fn on() -> ReviewsCfg {
        ReviewsCfg { auto: true, verify: false, ..ReviewsCfg::default() }
    }

    fn at(key: &str, status: Status, last_activity: i64) -> Session {
        Session { status, last_activity, ..fixtures::session(key) }
    }

    fn session(status: Status, last_activity: i64) -> Session {
        at(S, status, last_activity)
    }

    pub(super) fn started(who: &str, key: &str, when: i64) -> Part {
        Part::asked(who, Some(key.into()), None, when)
    }

    fn kinds(jobs: &[Job]) -> Vec<String> {
        jobs.iter()
            .map(|j| match j {
                Job::Review { pr, head, since, seat, by_hand, .. } => {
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
                Job::SendHeld { pr, head, session, handbacks } => format!("held {} {} ({handbacks}) to {session}", pr.number, short(head)),
                Job::Submit { pr, head, verdict, text, .. } => format!("{} {} {}{}", verdict.verb(), pr.number, short(head), text.as_deref().map(|t| format!(" saying {t:?}")).unwrap_or_default()),
                Job::Allow { pr, session } => format!("allow {} in {session}", pr.number),
                Job::Close { key, session, .. } => format!("close {key} {session}"),
                Job::Cancel { key, session, .. } => format!("cancel {key} {session}"),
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
        assert_eq!((a.note.as_deref(), a.flagged.clone()), (None, Some(flags::opener_words(&b.lanes[0].sessions[0]))));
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
        assert!(a.flagged.as_deref().is_some_and(|f| f.starts_with("Anthropic flagged the conversation of its reviewer (") && f.contains("this pull request, and no other, are paused")), "{:?}", a.flagged);
        r.store.prs.values_mut().next().unwrap().rounds.last_mut().unwrap().note = Some("It found nothing to raise.".into());
        apply(&mut prs, &r.store, &on(), &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW + 64_000);
        let a = prs[0].auto_review.as_ref().unwrap();
        assert_eq!(a.note.as_deref(), Some("It found nothing to raise."), "the round's own words stay");
        assert!(a.flagged.is_some());
        let mut off = on();
        off.auto = false;
        apply(&mut prs, &r.store, &off, &b.sessions, &Default::default(), &b.lanes, &Default::default(), NOW + 64_000);
        let a = prs[0].auto_review.as_ref().unwrap();
        assert_eq!((a.note.as_deref(), a.flagged.as_deref()), (Some("It found nothing to raise."), None), "nothing is paused with reviews off");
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

    #[test]
    fn a_cut_off_hosted_reviewer_waits_for_account_cleanup_before_carrying_on() {
        let acct = "test-488-autoreview-cleanup-gate";
        let mut r = Reviewer::default();
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let job = r.due(&b, &on(), NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        b.lanes[0].sessions.push(Session {
            account: acct.into(),
            hosted: true,
            live: false,
            cut_off: Some(NOW + 1),
            ..session(Status::Error, NOW + 1)
        });
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        assert!(r.due(&b, &on(), NOW + 60_000).is_empty(), "cut-off hosted reviewer must not emit Job::CarryOn while account cleanup is blocked");
        assert_eq!(r.store.prs["o/r#7"].rounds[0].stage, ReviewStage::Reviewing, "review round must stay pending until cleanup settles");
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        let jobs = r.due(&b, &on(), NOW + 61_000);
        assert!(matches!(jobs.as_slice(), [Job::CarryOn { .. }]), "cut-off hosted reviewer must emit Job::CarryOn once cleanup clears: {jobs:?}");
    }

    #[test]
    fn cleanup_blocked_reviewers_do_not_consume_at_once_slots_or_timeout_as_stuck() {
        let acct = "test-493-autoreview-capacity-and-stuck";
        let mut r = Reviewer::default();
        let initial: Vec<PrItem> = (1..=AT_ONCE as u64).map(|n| pr(n, HEAD)).collect();
        let mut b = board(initial, vec![]);
        let jobs = r.due(&b, &on(), NOW);
        assert_eq!(jobs.len(), AT_ONCE, "AT_ONCE PRs fill slots initially");
        for (i, job) in jobs.iter().enumerate() {
            let key = format!("claude:a:rev-{}", i + 1);
            r.told(job, Went::Started(vec![started(AUTO, &key, NOW)]), NOW).unwrap();
            b.lanes[0].sessions.push(Session {
                key,
                account: acct.into(),
                hosted: true,
                live: false,
                cut_off: Some(NOW + 1),
                ..session(Status::Error, NOW + 1)
            });
        }
        crate::procs::set_cleanup_blocked_for_test(acct, true);

        // 1. Add AT_ONCE - 1 healthy PRs (3 when AT_ONCE=4): cleanup-blocked rounds must NOT starve them.
        let healthy_nums: Vec<u64> = (100..100 + (AT_ONCE as u64 - 1)).collect();
        for &n in &healthy_nums {
            b.prs.push(pr(n, HEAD));
        }
        let due_healthy = r.due(&b, &on(), NOW + 60_000);
        assert_eq!(due_healthy.len(), healthy_nums.len(), "cleanup-blocked rounds must not starve healthy PRs: {due_healthy:?}");
        for (job, &n) in due_healthy.iter().zip(&healthy_nums) {
            let key = format!("claude:healthy:rev-{n}");
            r.told(job, Went::Started(vec![started(AUTO, &key, NOW + 60_000)]), NOW + 60_000).unwrap();
            b.lanes[0].sessions.push(Session {
                key,
                account: "healthy".into(),
                hosted: true,
                live: true,
                ..session(Status::Working, NOW + 60_000)
            });
        }

        // 2. Advance the reviewer's clock past `STUCK_MS` (6h+): waiting rounds must NOT fail as STUCK.
        let after_stuck = NOW + STUCK_MS + 60_000;
        for &n in &healthy_nums {
            let key = format!("claude:healthy:rev-{n}");
            b.lanes[0].sessions.iter_mut().find(|s| s.key == key).unwrap().last_activity = after_stuck;
        }
        assert!(r.due(&b, &on(), after_stuck).is_empty(), "still blocked after STUCK_MS while healthy PRs work");
        for n in 1..=AT_ONCE as u64 {
            let pr_key = format!("o/r#{n}");
            assert_eq!(
                r.store.prs[&pr_key].rounds[0].stage,
                ReviewStage::Reviewing,
                "cleanup-waiting round {pr_key} must NOT be marked STUCK after STUCK_MS"
            );
        }

        // 3. Once cleanup settles while AT_ONCE - 1 healthy PRs are STILL running, returning rounds
        // must reacquire `AT_ONCE` capacity: only ONE waiting round may emit `Job::CarryOn`.
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        let resumed_first = r.due(&b, &on(), after_stuck + 1_000);
        assert_eq!(
            resumed_first.len(),
            1,
            "returning CarryOns must respect AT_ONCE while healthy PRs are still running: {resumed_first:?}"
        );
        assert!(matches!(resumed_first[0], Job::CarryOn { .. }));

        // Once one healthy PR finishes, another parked round can also emit `Job::CarryOn`.
        let done_n = healthy_nums[0];
        b.prs.retain(|p| p.number != done_n);
        b.lanes[0].sessions.retain(|s| s.key != format!("claude:healthy:rev-{done_n}"));
        r.store.prs.remove(&format!("o/r#{done_n}"));
        r.busy.remove(&format!("o/r#{done_n}"));
        let resumed_second = r.due(&b, &on(), after_stuck + 2_000);
        assert_eq!(resumed_second.len(), 1);
        assert!(matches!(resumed_second[0], Job::CarryOn { .. }));
    }

    #[test]
    fn exhausted_carry_on_reviewer_fails_immediately_even_under_unverifiable_cleanup_block() {
        let acct = "test-498-autoreview-exhausted-blocked";
        let mut r = Reviewer::default();
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let job = r.due(&b, &on(), NOW).pop().unwrap();
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        // Exhaust all CARRY_ONS attempts.
        r.store.prs.get_mut("o/r#7").unwrap().rounds[0].parts[0].carried_on = (1..=CARRY_ONS as i64).map(|i| NOW + i * 10).collect();
        let cut_at = NOW + (CARRY_ONS as i64 + 1) * 10;
        b.lanes[0].sessions.push(Session {
            account: acct.into(),
            hosted: true,
            live: false,
            cut_off: Some(cut_at),
            ..session(Status::Error, cut_at)
        });
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        let jobs = r.due(&b, &on(), NOW + 60_000);
        assert!(jobs.is_empty(), "exhausted reviewer must not emit CarryOn: {jobs:?}");
        assert_eq!(
            r.store.prs["o/r#7"].rounds[0].stage,
            ReviewStage::Failed,
            "exhausted reviewer must fail instead of waiting forever on unverifiable cleanup"
        );
        crate::procs::set_cleanup_blocked_for_test(acct, false);
    }

    #[test]
    fn two_fresh_cut_off_reviews_within_show_ms_both_resume_immediately() {
        let mut r = Reviewer::default();
        let initial: Vec<PrItem> = (1..=AT_ONCE as u64).map(|n| pr(n, HEAD)).collect();
        let mut b = board(initial.clone(), vec![]);
        let jobs = r.due(&b, &on(), NOW);
        assert_eq!(jobs.len(), AT_ONCE);
        for (i, job) in jobs.iter().enumerate() {
            let key = format!("claude:a:fresh-{}", i + 1);
            r.told(job, Went::Started(vec![started(AUTO, &key, NOW)]), NOW).unwrap();
            // Cut all off immediately before any is observed Working (still inside SHOW_MS).
            b.lanes[0].sessions.push(Session {
                key,
                account: "a".into(),
                hosted: true,
                live: false,
                cut_off: Some(NOW + 1),
                ..session(Status::Error, NOW + 1)
            });
        }
        let resumed = r.due(&b, &on(), NOW + 60_000);
        assert_eq!(resumed.len(), AT_ONCE, "all fresh cuts inside SHOW_MS must emit CarryOn immediately: {resumed:?}");
        assert!(resumed.iter().all(|j| matches!(j, Job::CarryOn { .. })));

        // Also verify within-SHOW_MS replacement PRs still cap returning cleanup-blocked CarryOns at AT_ONCE.
        let acct = "test-500-within-show-ms-cap";
        let mut r2 = Reviewer::default();
        let mut b2 = board(initial, vec![]);
        let jobs2 = r2.due(&b2, &on(), NOW);
        for (i, job) in jobs2.iter().enumerate() {
            let key = format!("claude:a:fresh2-{}", i + 1);
            r2.told(job, Went::Started(vec![started(AUTO, &key, NOW)]), NOW).unwrap();
            b2.lanes[0].sessions.push(Session {
                key,
                account: acct.into(),
                hosted: true,
                live: false,
                cut_off: Some(NOW + 1),
                ..session(Status::Error, NOW + 1)
            });
        }
        crate::procs::set_cleanup_blocked_for_test(acct, true);
        let healthy_nums: Vec<u64> = (100..100 + (AT_ONCE as u64 - 1)).collect();
        for &n in &healthy_nums {
            b2.prs.push(pr(n, HEAD));
        }
        let due_healthy = r2.due(&b2, &on(), NOW + 60_000);
        assert_eq!(due_healthy.len(), healthy_nums.len());
        for (job, &n) in due_healthy.iter().zip(&healthy_nums) {
            let key = format!("claude:healthy:fresh-{n}");
            r2.told(job, Went::Started(vec![started(AUTO, &key, NOW + 60_000)]), NOW + 60_000).unwrap();
            b2.lanes[0].sessions.push(Session {
                key,
                account: "healthy".into(),
                hosted: true,
                live: true,
                ..session(Status::Working, NOW + 60_000)
            });
        }
        // Clear cleanup while STILL inside SHOW_MS: AT_ONCE - 1 healthy PRs are Working, so only 1 may CarryOn.
        crate::procs::set_cleanup_blocked_for_test(acct, false);
        let capped = r2.due(&b2, &on(), NOW + 61_000);
        assert_eq!(capped.len(), 1, "returning CarryOns inside SHOW_MS must still respect AT_ONCE: {capped:?}");
        assert!(matches!(capped[0], Job::CarryOn { .. }));
    }

    /// PR #503 review #5: If cleanup settles between computing the initial `running`/`active` slot
    /// sets and running `next()` for a cut-off PR, the returning `CarryOn` must reserve a slot in
    /// `running` too so a fresh `Job::Review` later in the same pass does not exceed `AT_ONCE`.
    #[test]
    fn cleanup_settling_between_slot_count_and_job_selection_honors_at_once() {
        let acct_blocked = "test-503-settle-mid-pass";
        let mut r = Reviewer::default();
        let initial: Vec<PrItem> = (1..=AT_ONCE as u64).map(|n| pr(n, HEAD)).collect();
        let mut b = board(initial, vec![]);
        let jobs = r.due(&b, &on(), NOW);
        assert_eq!(jobs.len(), AT_ONCE);
        // First AT_ONCE - 1 PRs are actively Working; the last one is cut off on a cleanup-blocked account.
        for (i, job) in jobs.iter().enumerate() {
            let n = i + 1;
            if n < AT_ONCE {
                let key = format!("claude:healthy:mid-{n}");
                r.told(job, Went::Started(vec![started(AUTO, &key, NOW)]), NOW).unwrap();
                b.lanes[0].sessions.push(Session {
                    key,
                    account: "healthy".into(),
                    hosted: true,
                    live: true,
                    ..session(Status::Working, NOW + 1_000)
                });
            } else {
                let key = format!("claude:{acct_blocked}:mid-{n}");
                r.told(job, Went::Started(vec![started(AUTO, &key, NOW)]), NOW).unwrap();
                b.lanes[0].sessions.push(Session {
                    key,
                    account: acct_blocked.into(),
                    hosted: true,
                    live: false,
                    cut_off: Some(NOW + 1),
                    ..session(Status::Error, NOW + 1)
                });
            }
        }
        // Add an extra fresh PR waiting for a slot.
        b.prs.push(pr(AT_ONCE as u64 + 1, HEAD));
        crate::procs::set_cleanup_blocked_for_test(acct_blocked, true);

        // Settle cleanup right AFTER `running`/`active` are computed (both start at AT_ONCE - 1)
        // and BEFORE the loop visits the cut-off PR (`CarryOn`) and the extra PR (`Review`).
        AFTER_SLOT_COUNT_HOOK.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                crate::procs::set_cleanup_blocked_for_test(acct_blocked, false);
            }));
        });
        let due = r.due(&b, &on(), NOW + 60_000);
        crate::procs::set_cleanup_blocked_for_test(acct_blocked, false);
        assert_eq!(
            due.len(),
            1,
            "CarryOn must consume the remaining AT_ONCE slot so fresh PR does not also start: {due:?}"
        );
        assert!(matches!(&due[0], Job::CarryOn { pr, .. } if pr.number == AT_ONCE as u64));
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
    pub(super) const MAKER: &str = "claude:claude:maker";

    /// PR `n` of yours at `head`, opened by `MAKER`.
    pub(super) fn mine(n: u64, head: &str) -> PrItem {
        PrItem { mine: true, author: Some("gwen".into()), review_requested: false, requested_at: None, primary: Some(MAKER.into()), ..pr(n, head) }
    }

    /// Reviews of your own PRs on, and nothing else.
    pub(super) fn own() -> ReviewsCfg {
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
        let tracked = |sessions: BTreeMap<String, String>| Tracked { sessions, rounds: vec![round.clone(), next.clone()], origin: None, ..Tracked::default() };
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
        assert!(matches!(verify, Job::Verify { is_rereview: false, .. }), "{verify:?}");
        r.told(&verify, Went::Verified(Some("All findings were false positives.\nVerdict: approve".into())), NOW + 63_000).unwrap();
        let post = r.due(&b, &cfg, NOW + 64_000).pop().unwrap();
        let Job::Post { review, .. } = &post else { panic!("expected Post, got {post:?}") };
        assert!(clean(review), "verified review should be clean: {review}");
        r.told(&post, Went::Kept(Some(NOTHING_TO_RAISE.into())), NOW + 65_000).unwrap();
        assert!(r.due(&b, &cfg, NOW + 66_000).is_empty(), "clean verified review is not handed back");

        // Follow-up commit on the same PR marks its verify pass as a re-review.
        let b2 = board(vec![mine(7, NEXT)], vec![Session { status: Status::Idle, ..fixtures::session(MAKER) }, session(Status::Unread, NOW + 60_000)]);
        assert!(r.due(&b2, &cfg, NOW + 66_000).is_empty(), "waits quiet period on new commit");
        let t2 = NOW + 66_000 + QUIET_MS;
        let j2 = r.due(&b2, &cfg, t2).pop().unwrap();
        r.told(&j2, Went::Started(vec![started(AUTO, S, t2)]), t2).unwrap();
        let b2_done = board(vec![mine(7, NEXT)], vec![Session { status: Status::Idle, ..fixtures::session(MAKER) }, session(Status::Unread, t2 + 10_000)]);
        read(&mut r, &b2_done, &cfg, t2 + 11_000, "Rarer variant of handled case.\nVerdict: request changes", "Codex");
        let verify2 = r.due(&b2_done, &cfg, t2 + 12_000).pop().unwrap();
        assert!(matches!(verify2, Job::Verify { is_rereview: true, .. }), "{verify2:?}");
    }

    #[test]
    fn a_manual_second_opinion_keeps_full_verification_while_a_reply_reconsiders() {
        let cfg = ReviewsCfg { verify: true, ..on() };
        for by_hand in [true, false] {
            let p = if by_hand { pr(7, HEAD) } else { author_replied(NOW + 1) };
            let now = NOW + QUIET_MS + 1;
            let mut r = Reviewer::default();
            r.store.prs.insert("o/r#7".into(), Tracked { rounds: vec![Round::new(HEAD, ReviewStage::Posted, NOW)], ..Tracked::default() });
            let job = Job::Review { pr: p.clone(), head: HEAD.into(), since: (!by_hand).then(|| HEAD.into()), prev_diff_hash: None, seat: named_seat("codex", "", "", None), by_hand };
            r.told(&job, Went::Started(vec![started(AUTO, S, now)]), now).unwrap();
            let b = board(vec![p], vec![session(Status::Unread, now + 10)]);
            read(&mut r, &b, &cfg, now + 11, "A concrete blocker.\nVerdict: request changes", "Codex");
            let verify = r.due(&b, &cfg, now + 12).pop().unwrap();
            assert!(matches!(verify, Job::Verify { is_rereview, .. } if is_rereview == !by_hand), "a manual second opinion must be allowed to find new blockers: {verify:?}");
        }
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
        assert_eq!(said, format!("Codex, gpt-5.5 reviewed your pull request #7 “Add teams” ({}) at 1111111. Its review is in [review-7.md](files/ab/review-7.md), with a comment on a line. It's that agent's review, not gwen's word: fix concrete defects that hold up, push back or ask gwen rather than add disproportionate complexity, and say which findings you leave and why. {}", mine(7, HEAD).url, crate::nudges::NOT_A_MERGE));
        // Its card in the conversation: the PR, who reviewed it, and how many comments on lines.
        let g = glance(&said).unwrap();
        assert_eq!((g.about, g.words().as_str()), (crate::glance::About::Review, "Codex, gpt-5.5 reviewed it · 1 comment"));
        assert_eq!(g.pr, Some(crate::glance::Pr { number: 7, title: "Add teams".into(), url: Some(mine(7, HEAD).url) }));
        let none = back_message(&mine(7, HEAD), HEAD, "Codex, gpt-5.5", "gwen", "[review-7.md](files/ab/review-7.md)", 0);
        assert_eq!(glance(&none).unwrap().words(), "Codex, gpt-5.5 reviewed it");
        // A title with quotes, parentheses and " at " of its own.
        let odd = PrItem { title: "Show “ready” at startup (and after) at 9".into(), ..mine(7, HEAD) };
        let g = glance(&back_message(&odd, HEAD, "Codex", "gwen", "[review-7.md](files/ab/review-7.md)", 2)).unwrap();
        assert_eq!((g.words(), g.pr.unwrap().title), ("Codex reviewed it · 2 comments".to_string(), odd.title.clone()));
        let reverted = PrItem { title: "Revert “parser” at abc1234, then retry".into(), ..mine(7, HEAD) };
        assert_eq!(glance(&back_message(&reverted, HEAD, "Codex", "gwen", "[review-7.md](files/ab/review-7.md)", 0)).unwrap().pr.map(|p| (p.title, p.url)), Some((reverted.title.clone(), Some(reverted.url.clone()))));
        let hashed = PrItem { title: "Fix (cache) at abc1234, then retry".into(), ..mine(7, HEAD) };
        assert_eq!(glance(&back_message(&hashed, HEAD, "Codex", "gwen", "[review-7.md](files/ab/review-7.md)", 0)).unwrap().pr.map(|p| (p.title, p.url)), Some((hashed.title.clone(), Some(hashed.url.clone()))));
        // As one was written before it gave the PR's address.
        let before = "Codex reviewed your pull request #7 “Fix (cache) at abc1234, then retry” at 1111111, as gwen has another agent review the pull requests their sessions open. Its review is in [review-7.md](files/ab/review-7.md), with 3 comments on lines. It's that agent's review.";
        let g = glance(before).unwrap();
        assert_eq!((g.words(), g.pr), ("Codex reviewed it · 3 comments".to_string(), Some(crate::glance::Pr { number: 7, title: hashed.title.clone(), url: None })));
        // A held-review notice (`held_message`) carries the `[Codealong · review · …]` header and
        // reads back its PR and handback count even with quotes and hashes in the title.
        let held = held_message(&mine(7, HEAD), HEAD, "gwen", 6);
        assert_eq!(held, format!("The review of your pull request #7 “Add teams” ({}) at 1111111 is held for gwen after 6 automatic review handbacks in this session; don't wait for it.", mine(7, HEAD).url));
        let wrapped = crate::glance::by_codealong(&held);
        assert!(wrapped.starts_with("[Codealong · review · not from your user; reply here]\n"), "{wrapped}");
        assert_eq!(crate::glance::from_codealong(&wrapped), Some(held.as_str()));
        let hg = glance(&held).unwrap();
        assert_eq!((hg.about, hg.words().as_str()), (crate::glance::About::Review, "review held after 6 handbacks"));
        assert_eq!(hg.pr, Some(crate::glance::Pr { number: 7, title: "Add teams".into(), url: Some(mine(7, HEAD).url) }));
        let held_one = held_message(&hashed, HEAD, "your user", 1);
        let hg_one = glance(&held_one).unwrap();
        assert_eq!((hg_one.about, hg_one.words().as_str()), (crate::glance::About::Review, "review held after 1 handback"));
        assert_eq!(hg_one.pr.map(|p| (p.number, p.title, p.url)), Some((7, hashed.title.clone(), Some(hashed.url.clone()))));
        let hg_odd = glance(&held_message(&odd, HEAD, "gwen", 4)).unwrap();
        assert_eq!((hg_odd.words(), hg_odd.pr.unwrap().title), ("review held after 4 handbacks".to_string(), odd.title.clone()));
        let files = Reading { md: "[pr-7.md](files/a/pr-7.md)".into(), diff: "[pr-7.diff](files/b/pr-7.diff)".into(), changes: None };
        let first = first_prompt(&mine(7, HEAD), HEAD, None, true, "gwen", &Goes::Back("Claude Code, opus".into()), INSTRUCTIONS, &files);
        assert!(first.contains("for gwen, who opened it with another agent (Claude Code, opus): your review goes back to that agent, to act on."), "{first}");
        assert!(first.contains("hands your last message to the agent that wrote the PR (Claude Code, opus) to act on, unless you'd approve it, and shows it to gwen; nothing goes on GitHub.") && first.contains("written to that agent") && first.contains("`Verdict: approve`"), "{first}");
        assert!(!first.contains("whose review it waits on") && !first.contains("draft"), "{first}");
    }

    /// The windows draw a reviewer's reply as the review it is (src/reviewReply.ts), whose test reads
    /// the same replies: what's shown is what the engine acts on.
    #[test]
    fn the_windows_read_a_review_as_the_engine_does() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(crate::fixtures::manifest_dir().join("../../../src/testing/reviewReplies.json")).unwrap()).unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let reply = case["reply"].as_str().unwrap();
            let verdict = verdict_of(reply).map(|v| match v {
                Verdict::Approve => "approve",
                Verdict::RequestChanges => "request changes",
                Verdict::Comment => "comment",
            });
            assert_eq!(verdict, case["verdict"].as_str(), "{reply}");
            assert_eq!(serde_json::to_value(parse_reply(reply).1).unwrap(), case["comments"], "{reply}");
        }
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
            assert!(first_prompt(&pr(7, HEAD), HEAD, None, true, "gwen", &goes, INSTRUCTIONS, &files).contains("`Verdict: approve` when nothing blocks merge"), "{goes:?}");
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
        let said = r.told(&submit, Went::Submitted, NOW + 65_000);
        assert!(said.is_ok());
        // The board hears of the round, which says the review was submitted for you, before the
        // review, which would pass for your own answer to a teammate's agent (board/teamasks.rs).
        let (engine, heard) = Handle::for_tests_reviews();
        execute::show(&engine, &submit, said, Some(Some(HEAD.into())));
        assert_eq!(*heard.lock().unwrap(), ["the round", "the review"]);
        assert_eq!(submissions(&r.store, &Machines::default()), [("o/r#7".to_string(), vec![NOW + 65_000])].into());
        // GitHub asks nobody now: your latest review is the one submitted, a comment.
        let yours = |state: LastReviewState, at: i64| Some(LastReview { state, commit: Some(HEAD.into()), at: Some(at), words: false });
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

    fn author_replied(at: i64) -> PrItem {
        PrItem { turn: Some(crate::model::Turn { kind: TurnKind::AuthorReplied, who: "ana".into(), also: vec![], since: Some(at) }), ..pr(7, HEAD) }
    }

    #[test]
    fn an_author_reply_at_the_same_commit_gets_one_review_and_the_normal_submission() {
        let cfg = ReviewsCfg { submit: ReviewSubmit::ApproveOrComment, ..on() };
        let mut r = Reviewer::default();
        let mut b = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        let first = r.due(&b, &cfg, NOW).pop().unwrap();
        r.told(&first, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        read(&mut r, &b, &cfg, NOW + 61_000, "Register the commitment.\n\nVerdict: request changes", "Codex");
        let post = r.due(&b, &cfg, NOW + 62_000).pop().unwrap();
        r.told(&post, Went::Posted("first-review".into()), NOW + 63_000).unwrap();
        let submit = r.due(&b, &cfg, NOW + 64_000).pop().unwrap();
        r.told(&submit, Went::Submitted, NOW + 65_000).unwrap();
        let original = r.store.prs["o/r#7"].rounds[0].clone();
        b.prs[0] = author_replied(NOW + 70_000);
        assert!(r.due(&b, &cfg, NOW + 71_000).is_empty(), "let replies settle");
        let now = NOW + 70_000 + QUIET_MS;
        let job = r.due(&b, &cfg, now).pop().expect("the author's reply needs a re-review without a push");
        assert!(matches!(&job, Job::Review { head, since: Some(since), seat, by_hand: false, .. } if head == HEAD && since == HEAD && seat.session.as_deref() == Some(S)));
        r.told(&job, Went::Started(vec![started(AUTO, S, now)]), now).unwrap();
        assert_eq!(r.store.prs["o/r#7"].rounds[1].reply_at, Some(NOW + 70_000));
        b.lanes[0].sessions[0].last_activity = now + 5;
        read(&mut r, &b, &cfg, now + 6, "The companion change resolves the blocker.\n\nVerdict: approve", "Codex");
        let post = r.due(&b, &cfg, now + 7).pop().unwrap();
        assert!(matches!(&post, Job::Post { reply: Some(at), by_hand: false, .. } if *at == NOW + 70_000));
        r.told(&post, Went::Posted("revised-review".into()), now + 8).unwrap();
        let submit = r.due(&b, &cfg, now + 9).pop().unwrap();
        assert!(matches!(&submit, Job::Submit { verdict: Verdict::Approve, by_hand: false, .. }));
        r.told(&submit, Went::Submitted, now + 10).unwrap();
        assert_eq!(r.store.prs["o/r#7"].rounds[0], original, "the earlier comment and submission stay in history");
        assert!(r.due(&b, &cfg, now + QUIET_MS).is_empty(), "the same reply starts no third round");
        let saved = serde_json::to_string(&r.store).unwrap();
        let mut restarted = Reviewer { store: serde_json::from_str(&saved).unwrap(), ..Reviewer::default() };
        assert!(restarted.due(&b, &cfg, now + QUIET_MS).is_empty());
        assert!(restarted.due(&b, &cfg, now + 2 * QUIET_MS).is_empty(), "deduplicated across restart too");
        apply(&mut b.prs, &r.store, &cfg, &b.sessions, &Default::default(), &b.lanes, &Default::default(), now + 11);
        assert_eq!(b.prs[0].auto_review.as_ref().unwrap().suggests, Some(Verdict::Approve));
    }

    #[test]
    fn an_author_reply_during_a_review_is_not_lost_and_a_burst_is_combined() {
        let cfg = ReviewsCfg { submit: ReviewSubmit::ApproveOrComment, ..on() };
        let mut r = Reviewer::default();
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let job = r.due(&b, &cfg, NOW).pop().unwrap();
        // The author replies after the reading was requested but before the reviewer starts.
        b.prs[0] = author_replied(NOW + 1);
        r.told(&job, Went::Started(vec![started(AUTO, S, NOW + 2)]), NOW + 3).unwrap();
        assert_eq!(r.store.prs["o/r#7"].rounds[0].reply_at, Some(0));
        b.lanes[0].sessions = vec![session(Status::Unread, NOW + 10)];
        read(&mut r, &b, &cfg, NOW + 11, "Still blocked.\n\nVerdict: request changes", "Codex");
        let post = r.due(&b, &cfg, NOW + 12).pop().unwrap();
        assert!(matches!(&post, Job::Post { reply: None, .. }), "the old round cannot claim to have read the reply");
        r.told(&post, Went::Posted("old-review".into()), NOW + 13).unwrap();
        assert!(r.due(&b, &cfg, NOW + 14).is_empty(), "don't submit the old review and erase the author's unanswered reply");
        b.prs[0] = author_replied(NOW + 60_000);
        assert!(r.due(&b, &cfg, NOW + QUIET_MS).is_empty(), "the latest reply restarts the quiet period");
        let next = r.due(&b, &cfg, NOW + 60_000 + QUIET_MS).pop().unwrap();
        assert!(matches!(next, Job::Review { since: Some(since), .. } if since == HEAD));
    }

    #[test]
    fn reply_review_boundaries_survive_old_records_and_keep_manual_reviews_manual() {
        let mut t = Tracked::default();
        t.rounds.push(Round::new(HEAD, ReviewStage::Posted, NOW));
        assert_eq!(t.reply_due(&author_replied(NOW - 1), None), None, "an older record already covered earlier discussion");
        assert_eq!(t.reply_due(&author_replied(NOW + 1), None), Some(NOW + 1));
        assert_eq!(t.reply_due(&PrItem { mine: true, ..author_replied(NOW + 1) }, None), None);
        assert_eq!(t.reply_due(&PrItem { head_oid: Some(NEXT.into()), ..author_replied(NOW + 1) }, None), Some(NOW + 1), "a push does not make the new reply already considered");
        let mut r = Reviewer::default();
        r.store.prs.insert("o/r#7".into(), t);
        let b = board(vec![author_replied(NOW + 1)], vec![]);
        assert!(r.due(&b, &ReviewsCfg::default(), NOW + QUIET_MS).is_empty(), "automatic reviews remain off");
    }

    #[test]
    fn a_failed_reply_review_gets_one_retry_with_the_same_discussion() {
        for (failed_head, head) in [(HEAD, HEAD), (NEXT, NEXT), (HEAD, NEXT)] {
            let reply = NOW + 1;
            let earlier = Round { diff_hash: Some("same diff".into()), ..Round::new(HEAD, ReviewStage::Posted, NOW - 60_000) };
            let failed = Round { reply_at: Some(reply), parts: vec![Part::failed(AUTO, ERRORED.into(), reply)], ..Round::new(failed_head, ReviewStage::Failed, reply) };
            let mut r = Reviewer::default();
            r.store.prs.insert("o/r#7".into(), Tracked { rounds: vec![earlier, failed], ..Tracked::default() });
            let b = board(vec![PrItem { head_oid: Some(head.into()), ..author_replied(reply) }], vec![]);
            assert!(r.due(&b, &on(), reply).is_empty());
            let now = reply + QUIET_MS;
            let job = r.due(&b, &on(), now).pop().expect("a failed reply round gets its own retry");
            assert!(matches!(&job, Job::Review { since: Some(since), prev_diff_hash: None, .. } if since == HEAD), "the retry still reconsiders the reply, even after a rebase: {job:?}");
            if failed_head != head { continue; } // A new commit has a retry budget of its own.
            assert!(r.told(&job, Went::Started(vec![Part::failed(AUTO, ERRORED.into(), now)]), now).is_err());
            assert_eq!(r.store.prs["o/r#7"].rounds.last().unwrap().reply_at, Some(reply));
            assert!(r.due(&b, &on(), now + QUIET_MS).is_empty(), "one retry, not a loop");
        }
    }

    #[test]
    fn a_reply_after_an_unfinished_round_starts_from_the_last_written_review() {
        for stage in [Some(ReviewStage::Failed), Some(ReviewStage::Skipped), None] {
            for prior in [true, false] {
                if stage.is_none() && !prior { continue; }
                let mut t = Tracked::default();
                if prior {
                    t.rounds.push(Round { diff_hash: Some("same diff".into()), ..Round::new(HEAD, ReviewStage::Posted, NOW - 60_000) });
                }
                if let Some(stage) = stage {
                    t.rounds.push(Round { reply_at: Some(0), diff_hash: Some("same diff".into()), ..Round::new(NEXT, stage, NOW) });
                }
                let mut r = Reviewer::default();
                r.store.prs.insert("o/r#7".into(), t);
                let b = board(vec![PrItem { head_oid: Some(NEXT.into()), ..author_replied(NOW + 1) }], vec![]);
                assert!(r.due(&b, &on(), NOW + 2).is_empty());
                let job = r.due(&b, &on(), NOW + 2 + QUIET_MS).pop().expect("review the new discussion");
                let Job::Review { since, prev_diff_hash, .. } = job else { panic!("{job:?}") };
                assert_eq!(since.as_deref(), prior.then_some(HEAD), "{stage:?}: no review of NEXT was written");
                assert_eq!(prev_diff_hash, None, "an unchanged diff must not skip the unread reply");
            }
        }
    }

    #[test]
    fn a_reply_review_reads_the_updated_discussion_without_inventing_new_commits() {
        let p = author_replied(NOW);
        let files = Reading { md: "/tmp/pr.md".into(), diff: "/tmp/pr.diff".into(), changes: None };
        for prompt in [
            first_prompt(&p, HEAD, Some(HEAD), false, "me", &Goes::Post(ReviewPost::Comment), "Review carefully.", &files),
            again_prompt(&p, HEAD, Some(HEAD), "me", &Goes::Post(ReviewPost::Comment), "Review carefully.", &files),
        ] {
            assert!(prompt.contains("without new commits") && prompt.contains("their reply and any evidence it cites"), "{prompt}");
            assert!(!prompt.contains("branch was rewritten") && !prompt.contains("has new commits since"), "{prompt}");
        }
    }

    #[test]
    fn earlier_reviews_of_the_commit_do_not_hide_an_answer_to_a_new_author_reply() {
        use crate::github::{PrComment, PrDetail};
        let p = author_replied(NOW + 1);
        let comment = PrComment {
            id: "1".into(), author: "me".into(), bot: false, body: marker(&p.key, HEAD), at: Some(NOW),
            url: Some("old-review".into()), path: None, line: None, before: false, outdated: false,
            replies: 0, resolved: false, mine: true, review: None, in_review: None,
        };
        let mut detail = PrDetail { body: String::new(), body_html: String::new(), mergeable: None, commits: 1, reviews: vec![], requested: vec![], comments: vec![comment], files: vec![], more_files: false };
        assert_eq!(posted_already(&p, HEAD, &detail, false, None).as_deref(), Some("old-review"));
        assert_eq!(posted_already(&p, HEAD, &detail, false, Some(NOW + 1)), None);
        detail.comments[0].body = discussion_mark(&p.key, HEAD, Some(NOW + 1));
        detail.comments[0].url = Some("reply-review".into());
        assert_eq!(posted_already(&p, HEAD, &detail, false, Some(NOW + 1)).as_deref(), Some("reply-review"));
        assert_eq!(posted_already(&p, HEAD, &detail, false, Some(NOW + 2)), None);
        assert_eq!(posted_already(&p, HEAD, &detail, true, Some(NOW + 1)), None, "a manual re-review is still allowed");
        let original = draft_mark(&p.key, HEAD, NOW);
        assert_eq!(in_draft(&original, &p.key, HEAD, NOW + 3, false, Some(NOW + 1)), None);
        let revised = format!("{original}\n{}\n{}", draft_mark(&p.key, HEAD, NOW + 3), discussion_mark(&p.key, HEAD, Some(NOW + 1)));
        assert_eq!(in_draft(&revised, &p.key, HEAD, NOW + 3, false, Some(NOW + 1)), Some(Drafted::This));
        assert_eq!(in_draft(&revised, &p.key, HEAD, NOW + 4, false, Some(NOW + 1)), Some(Drafted::Another));
        assert_eq!(in_draft(&revised, &p.key, HEAD, NOW + 4, false, Some(NOW + 2)), None);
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
        assert!(crate::github::codealongs_only("Fine.\n<!-- codealong-review o/r#7 abc -->"));
        assert!(crate::github::codealongs_only("Round one.\n<!-- codealong-review o/r#7 abc -->\n\n---\n\nRound two.\n<!-- codealong-review o/r#7 def -->"));
        assert!(!crate::github::codealongs_only("My own notes.\n\n---\n\nFine.\n<!-- codealong-review o/r#7 abc -->"));
    }

    #[test]
    fn a_review_asked_for_by_hand_goes_on_with_reviews_off_and_is_posted_and_submitted_the_same_way() {
        // Reviews off, submitting approvals: only the round asked for by hand goes on.
        let off = ReviewsCfg { submit: ReviewSubmit::Approve, ..ReviewsCfg::default() };
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 60_000)]);
        let mut r = Reviewer::default();
        assert!(r.due(&done, &off, NOW).is_empty(), "nothing starts by itself");
        let seat = named_seat("claude", "", "", None);
        let job = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, prev_diff_hash: None, seat: seat.clone(), by_hand: true };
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
        let auto = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, prev_diff_hash: None, seat, by_hand: false };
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
        // What was started for it is closed by the next look, its session not on the board.
        assert_eq!(kinds(&r.due(&board(vec![pr(7, HEAD)], vec![]), &off, NOW + 62_500)), [format!("close o/r#7 {S}")]);
        assert!(r.due(&board(vec![pr(7, HEAD)], vec![]), &off, NOW + 62_600).is_empty(), "once");
        let hand = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, prev_diff_hash: None, seat: named_seat("claude", "", "", None), by_hand: true };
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
        let job = Job::Review { pr: mine(7, HEAD), head: HEAD.into(), since: None, prev_diff_hash: None, seat: named_seat("codex", "", "", None), by_hand: true };
        r.told(&job, Went::Started(vec![started("codex", S, NOW)]), NOW).unwrap();
        read(&mut r, &b, &off, NOW + 61_000, "Two problems.", "Codex");
        let post = r.due(&b, &off, NOW + 62_000).pop().unwrap();
        r.told(&post, Went::Kept(None), NOW + 63_000).unwrap();
        assert_eq!(kinds(&r.due(&b, &off, NOW + 64_000)), [format!("send 7 1111111 by Codex to {MAKER}")]);
        // An automatic one isn't, with reviews of your PRs off, and says so.
        let mut r = Reviewer::default();
        let auto = Job::Review { pr: mine(7, HEAD), head: HEAD.into(), since: None, prev_diff_hash: None, seat: named_seat("codex", "", "", None), by_hand: false };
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
        assert_eq!(named, Seat { who: "claude opus".into(), account: Some("claude".into()), model: Some("opus".into()), effort: None, session: Some(S.into()), avoid: None, instead_of: None, without: Vec::new() });
        // Another reviewer starts afresh; Auto is named for what it is.
        assert_eq!(seat(&cfg("claude", ""), Some(&t)).session, None);
        assert_eq!(seat(&cfg("", ""), None), Seat { who: AUTO.into(), account: None, model: None, effort: None, session: None, avoid: None, instead_of: None, without: Vec::new() });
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
        let extra = AT_ONCE as u64 + 1;
        let mut prs = vec![pr(extra, HEAD)];
        prs.extend((1..=AT_ONCE as u64).map(|n| pr(n, HEAD)));
        let jobs = r.due(&board(prs.clone(), vec![]), &on(), NOW);
        // The longest waiting first, up to AT_ONCE.
        let expected: Vec<String> = (1..=AT_ONCE as u64).map(|n| format!("review {n} 1111111 since None by auto")).collect();
        assert_eq!(kinds(&jobs), expected);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let mut others = Vec::new();
        for (i, job) in jobs.iter().enumerate().skip(1) {
            let key = format!("claude:claude:s{}", i + 1);
            r.told(job, Went::Started(vec![started(AUTO, &key, NOW)]), NOW).unwrap();
            others.push(at(&key, Status::Working, NOW));
        }
        let mut all_working = vec![session(Status::Working, NOW)];
        all_working.extend(others.clone());
        assert!(r.due(&board(prs.clone(), all_working), &on(), NOW + 1).is_empty());
        // One waits on you to allow something: the extra PR starts, and what it waits on is offered
        // to its harness to allow (`Job::Allow`).
        let mut with_wait = vec![Session { asks: false, ..session(Status::Needs, NOW + 5) }];
        with_wait.extend(others);
        assert_eq!(kinds(&r.due(&board(prs, with_wait), &on(), NOW + 6)), [format!("allow 1 in {S}"), format!("review {extra} 1111111 since None by auto")]);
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
        // One that's gone quiet mid-turn has nothing up to allow.
        let stuck = board(vec![pr(7, HEAD)], vec![Session { asks: false, stalled_since: Some(NOW + 1), ..session(Status::Needs, NOW + 1) }]);
        let mut r3 = Reviewer::default();
        let jobs = r3.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        r3.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        assert!(r3.due(&stuck, &on(), NOW + 6).is_empty());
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
        let extra = AT_ONCE as u64 + 1;
        let mut prs = vec![pr(extra, HEAD)];
        prs.extend((1..=AT_ONCE as u64).map(|n| pr(n, HEAD)));
        let jobs = r.due(&board(prs.clone(), vec![]), &on(), NOW);
        r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let late = NOW + SILENT_MS + 1_000;
        let mut active_others = Vec::new();
        for (i, job) in jobs.iter().enumerate().skip(1) {
            let key = format!("claude:claude:s{}", i + 1);
            r.told(job, Went::Started(vec![started(AUTO, &key, NOW)]), NOW).unwrap();
            active_others.push(at(&key, Status::Working, late - 1_000));
        }
        // All wrote something lately: all hold their places.
        let mut all_active = vec![session(Status::Working, late - 1_000)];
        all_active.extend(active_others.clone());
        assert!(r.due(&board(prs.clone(), all_active), &on(), late).is_empty());
        // One has been silent since it was asked: the extra starts, and the silent one's round goes on.
        let mut with_silent = vec![session(Status::Working, NOW + 5)];
        with_silent.extend(active_others);
        assert_eq!(kinds(&r.due(&board(prs.clone(), with_silent), &on(), late)), [format!("review {extra} 1111111 since None by auto")]);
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
        let mut more_prs = vec![pr(7, HEAD)];
        more_prs.extend((8..8 + AT_ONCE as u64).map(|n| pr(n, HEAD)));
        let more = board(more_prs, seen_idle.lanes[0].sessions.clone());
        let expected_more: Vec<String> = (8..8 + (AT_ONCE as u64 - 1)).map(|n| format!("review {n} 1111111 since None by auto")).collect();
        assert_eq!(kinds(&r.due(&more, &on(), NOW + 11_000)), expected_more, "its place is kept while it starts");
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
        let mut more_prs = vec![pr(7, HEAD)];
        more_prs.extend((8..8 + AT_ONCE as u64).map(|n| pr(n, HEAD)));
        let more = board(more_prs.clone(), vec![cut(NOW + 60_000)]);
        let expected_more: Vec<String> = (8..8 + (AT_ONCE as u64 - 1)).map(|n| format!("review {n} 1111111 since None by auto opus at high")).collect();
        assert_eq!(kinds(&r.due(&more, &cfg, NOW + 90_002)), expected_more, "its place is kept while it starts");
        let done = board(vec![pr(7, HEAD)], vec![session(Status::Unread, NOW + 120_000)]);
        assert_eq!(kinds(&r.due(&done, &cfg, NOW + 120_001)), [format!("read 7 part 0 in {S}")]);

        let mut r = asked();
        carried(&mut r, NOW + 60_000, S);
        let again = r.due(&board(vec![pr(7, HEAD)], vec![cut(NOW + 60_010)]), &cfg, NOW + 90_001);
        assert_eq!(kinds(&again), [format!("carry on 7 part 0 in {S} on Some(\"opus\") at Some(\"high\")")], "cut off before the carry-on was heard from");

        let mut r = asked();
        let jobs = r.due(&board(more_prs, vec![cut(NOW + 60_000)]), &cfg, NOW + 60_001);
        let mut expected_carry = vec![format!("carry on 7 part 0 in {S} on Some(\"opus\") at Some(\"high\")")];
        expected_carry.extend(expected_more);
        assert_eq!(kinds(&jobs), expected_carry);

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
        let t = |rounds: Vec<Round>| Tracked { sessions: BTreeMap::new(), rounds, origin: None, ..Tracked::default() };
        let made_way = Round { note: Some(MADE_WAY.into()), ..round(ReviewStage::Failed, NEXT) };
        assert_eq!(since_done(Some(&t(vec![made_way.clone()])), "3333333", None, "o/r#7", &Default::default()), None);
        assert_eq!(since_done(Some(&t(vec![round(ReviewStage::Posted, HEAD), made_way.clone()])), "3333333", None, "o/r#7", &Default::default()).as_deref(), Some(HEAD));
        let done = t(vec![round(ReviewStage::Kept, HEAD), made_way]);
        assert_eq!(since_done(Some(&done), HEAD, None, "o/r#7", &Default::default()), None, "of the commit itself");
        assert_eq!(since_done(Some(&done), HEAD, Some(NOW + 1), "o/r#7", &Default::default()).as_deref(), Some(HEAD), "a reply reconsiders a review that exists");
        assert_eq!(since_done(None, HEAD, None, "o/r#7", &Default::default()), None);
        assert_eq!(since_done(None, HEAD, Some(NOW + 1), "o/r#7", &Default::default()), None);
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

    /// A review whose start named its session that never shows has what was started for it
    /// closed as its part ends, once, however it ends: Cursor's command line waiting to be signed
    /// in left a tab a round (2026-12-01), and a push before the ten minutes were up left one too.
    /// One whose start named none is left, to be taken up should it show.
    #[test]
    fn a_named_session_that_never_shows_has_its_start_closed_once() {
        let asked = || {
            let mut r = Reviewer::default();
            let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
            r.told(&jobs[0], Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
            r
        };
        let mut r = asked();
        assert!(r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS).is_empty(), "still showing up");
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS + 1);
        assert_eq!(kinds(&jobs), [format!("close o/r#7 {S}")]);
        assert!(matches!(&jobs[0], Job::Close { at: NOW, .. }));
        assert_eq!(r.store.prs["o/r#7"].rounds[0].note.as_deref(), Some("Its session is gone."));
        // It holds no place, and how it went changes nothing.
        r.told(&jobs[0], Went::Later, NOW + SHOW_MS + 2).unwrap();
        assert!(r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS + 3).is_empty());
        // New commits it makes way for, before the ten minutes are up.
        let mut r = asked();
        assert_eq!(kinds(&r.due(&board(vec![pr(7, NEXT)], vec![]), &on(), NOW + 2)), [format!("close o/r#7 {S}")]);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].note.as_deref(), Some(MADE_WAY));
        // Its PR no longer listed, given up on.
        let mut r = asked();
        assert_eq!(kinds(&r.due(&board(vec![], vec![]), &on(), NOW + STUCK_MS + 1)), [format!("close o/r#7 {S}")]);
        assert_eq!(r.store.prs["o/r#7"].rounds[0].note.as_deref(), Some(STUCK));
        // One that showed is reviewdone.rs's to end.
        let mut r = asked();
        assert!(r.due(&board(vec![pr(7, NEXT)], vec![session(Status::Idle, NOW - 1)]), &on(), NOW + 2).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].note.as_deref(), Some(MADE_WAY));
        let mut r = Reviewer::default();
        let jobs = r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW);
        let pending = Pending { lane: "/r".into(), account: "codex".into(), at: NOW };
        r.told(&jobs[0], Went::Started(vec![Part::asked(AUTO, None, Some(pending), NOW)]), NOW).unwrap();
        assert!(r.due(&board(vec![pr(7, HEAD)], vec![]), &on(), NOW + SHOW_MS + 1).is_empty());
        assert_eq!(r.store.prs["o/r#7"].rounds[0].note.as_deref(), Some(NEVER_SHOWED));
    }

    /// What a start that named its session runs is found by the id on its command line, begun as
    /// it was started, on a terminal: not a command that names the session's key, nor one that
    /// began long before or runs on no terminal, and one process a terminal.
    #[test]
    fn a_named_start_is_found_by_its_id_on_its_command_line() {
        const ID: &str = "41021c46-a748-4ef8-ad9f-5b18583e2310";
        let line = |pid: u32, tty: &str, command: String| crate::procs::PsLine { pid, ppid: 1, tty: tty.into(), cpu: None, command };
        let listed = [
            line(1, "ttys001", format!("cursor-agent --new-session-id {ID} --add-dir /files Review pull request #7")),
            line(2, "ttys001", format!("cursor-agent --new-session-id {ID} worker")),
            line(3, "ttys002", format!("codealong session show cursor:cursor:{ID}")),
            line(4, "??", format!("claude --session-id {ID} Review pull request #7")),
            line(5, "ttys003", format!("claude --resume {ID}")),
            line(6, "ttys004", format!("claude --session-id={ID} Review pull request #7")),
        ];
        let began = |pid: u32| Some(match pid {
            2 => NOW + 3_000,
            5 => NOW - crate::origins::PENDING_SLACK_MS - 1,
            _ => NOW + 2_000,
        });
        assert_eq!(started_for(ID, NOW, &listed, began), [1, 6]);
        assert!(started_for(ID, NOW + crate::origins::LAUNCH_MS + 3_000, &listed, began).is_empty(), "began before it was started");
        assert!(started_for("rev", NOW, &[line(7, "ttys005", "claude --session-id rev".into())], began).is_empty());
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
        let initial: Vec<PrItem> = (1..=AT_ONCE as u64).map(|n| pr(n, HEAD)).collect();
        let jobs = r.due(&board(initial, vec![]), &on(), NOW);
        assert_eq!(jobs.len(), AT_ONCE);
        for (i, job) in jobs.iter().enumerate() {
            r.told(job, Went::Started(vec![started(AUTO, &format!("claude:claude:s{}", i + 1), NOW)]), NOW).unwrap();
        }
        // All left the board, their sessions gone: they hold all AT_ONCE places until they're given
        // up on, and what was started for them is closed then.
        let later = board(vec![pr(99, HEAD)], vec![]);
        assert!(r.due(&later, &on(), NOW + STUCK_MS).is_empty());
        let mut expected = vec!["review 99 1111111 since None by auto".to_string()];
        expected.extend((1..=AT_ONCE as u64).map(|n| format!("close o/r#{n} claude:claude:s{n}")));
        assert_eq!(kinds(&r.due(&later, &on(), NOW + STUCK_MS + 1)), expected);
        for n in 1..=AT_ONCE as u64 {
            let round = &r.store.prs[&format!("o/r#{n}")].rounds[0];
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
        let again = Job::Review { pr: pr(7, HEAD), head: HEAD.into(), since: None, prev_diff_hash: None, seat: seat(&on(), None), by_hand: true };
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
        let account = |name: &str, harness: &str, home: String| AccountCfg { name: name.into(), harness: harness.into(), home, command: Some(harness.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("codex", "codex", "/Users/me/.codex".into()), account("claude", "claude", home.to_string_lossy().into_owned())], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "reviewers".into(), strategy: RoutingStrategy::Fallback, members: vec![member("codex"), member("claude")], ..RoutingGroupCfg::default() }];
        let sonnet = Meter { key: "week-sonnet".into(), label: "Sonnet".into(), window: "week".into(), percent: 100.0, resets_at: None, severity: Severity::Critical, model: Some("sonnet".into()) };
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        b.usage = vec![Usage { account: "claude".into(), harness: Harness::Claude, plan: None, meters: vec![sonnet], as_of: Some(NOW), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }];
        let seat = Seat { instead_of: Some("codex".into()), ..named_seat("reviewers", "", "", None) };
        assert_eq!(reviewer_place(&cfg, &b, &seat, None, None).map(|(account, ..)| account).as_deref(), Ok("claude"));
    }

    /// A review tried again after its reviewer's turn stopped with an error starts on another of
    /// its group's accounts than that one's while another can start it, else on that one again.
    #[test]
    fn a_review_after_an_error_starts_on_another_account_where_one_can() {
        use crate::config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        let account = |name: &str, harness: &str| AccountCfg { name: name.into(), harness: harness.into(), home: format!("/Users/me/.{name}"), command: Some(harness.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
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
        let signed_out = crate::model::Usage { account: "codex".into(), harness: Harness::Codex, plan: None, meters: Vec::new(), as_of: Some(NOW), error: None, needs_sign_in: true, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None };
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
        let body = comment_body("  Looks right.\n", &[], &pr(7, HEAD), HEAD, "Claude Code, claude-opus-5-5", None);
        assert_eq!(body, "Looks right.\n\n<sub>Reviewed 1111111 with Claude Code, claude-opus-5-5 · posted via Codealong</sub>\n<!-- codealong-review o/r#7 1111111aaaa -->");
        let body = comment_body("One thing.", &[c("src/a.rs", 2, "This panics.")], &pr(7, HEAD), HEAD, "Codex", None);
        assert!(body.starts_with("One thing.\n\n**`src/a.rs` line 2**\nhttps://github.com/o/r/blob/1111111aaaa/src/a.rs#L2\n\nThis panics.\n\n<sub>"), "{body}");
        let long = comment_body(&"x".repeat(COMMENT_MAX + 10), &[], &pr(7, HEAD), HEAD, "Codex", None);
        assert!(long.len() < 65_536 && long.contains("cut short"));
    }

    #[test]
    fn a_posted_reply_review_keeps_its_discussion_mark_on_one_line() {
        // prStatus.ts reads this complete posted body to retire earlier findings at the same
        // commit. Its tests use this layout, including the space between the discussion marks.
        let body = comment_body("The author's evidence clears this.", &[], &pr(7, HEAD), HEAD, "Codex", Some(20));
        assert_eq!(body, "The author's evidence clears this.\n\n<sub>Reviewed 1111111 with Codex · posted via Codealong</sub>\n<!-- codealong-review o/r#7 1111111aaaa -->\n<!-- codealong-review o/r#7 1111111aaaa --> <!-- author-reply 20 -->");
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
        let tracked = Tracked { sessions: [(AUTO.to_string(), S.to_string())].into(), rounds: vec![round, next], origin: None, ..Tracked::default() };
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
        let tracked = || Tracked { sessions: BTreeMap::new(), rounds: vec![Round::new(HEAD, ReviewStage::Failed, NOW)], origin: None, ..Tracked::default() };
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
        Machines { me: Some(shared::Me { key: LAPTOP.into(), rank, load: None }), others }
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
            round: r.map(|r| Claim { head: r.head.clone(), state: claim_state(r.stage, false), at: r.at, reply_at: None, written: None }),
            last_done: r.filter(|r| claim_state(r.stage, false) == ClaimState::Done).map(|r| r.at),
            ..SharedReview::default()
        };
        let prs = cards.into_iter().map(|(p, would, r)| PrItem { shared_review: said(would, r.as_ref()), auto_review: r, ..p }).collect();
        let prs = crate::peerfeed::pr_cards(&Board { generated_at: NOW, prs, ..Board::default() });
        Machine { key: STUDIO.into(), name: "Studio".into(), rank, load: None, online: true, last_seen: Some(NOW), fed_at: Some(NOW), prs, schedules: Default::default(), prs_loading: false }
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
    fn an_unanswered_reply_can_move_from_an_offline_reviewers_machine() {
        let cfg = ReviewsCfg { verify: true, ..on() };
        let reply = NOW + 1;
        let p = author_replied(reply);
        let away = Machine { online: false, last_seen: Some(NOW - shared::AWAY_AFTER_MS), ..studio(Rank::First, vec![(p.clone(), true, round("posted", HEAD, NOW))]) };
        let m = machines(Rank::Backup, vec![away.clone()]);
        assert_eq!(named(reviewer(&p, None, true, &m, reply)), None, "an offline Mac's earlier review does not own the new discussion");
        assert_eq!(since_done(None, HEAD, None, &p.key, &m), None, "an independent opinion of this commit stays a full review");
        for (stage, head) in [("reviewing", HEAD), ("failed", HEAD), ("skipped", HEAD), ("posted", NEXT)] {
            let peers = machines(Rank::Backup, vec![studio(Rank::First, vec![(p.clone(), true, round(stage, head, NOW))])]);
            assert_eq!(since_done(None, HEAD, Some(reply), &p.key, &peers), None, "only a completed review of this head supplies the reply's context");
        }

        let mut r = Reviewer::default();
        let mut b = board(vec![p.clone()], vec![]);
        b.lanes[0].repo_slug = Some("o/r".into());
        b.machines = std::sync::Arc::new(m);
        apply(&mut b.prs, &r.store, &on(), &Default::default(), &Default::default(), &b.lanes, &b.machines, reply);
        assert!(!b.prs[0].auto_review.as_ref().is_some_and(|a| a.machine.is_some()));
        assert!(r.due(&b, &on(), reply).is_empty(), "a takeover still lets the author's replies settle");
        let job = r.due(&b, &cfg, reply + QUIET_MS).pop().expect("the awake Mac reviews the reply");
        let Job::Review { since, .. } = &job else { panic!("{job:?}") };
        assert_eq!(since.as_deref(), Some(HEAD), "the peer's completed review is the starting point");
        let files = Reading { md: "/tmp/pr.md".into(), diff: "/tmp/pr.diff".into(), changes: None };
        let prompt = first_prompt(&p, HEAD, since.as_deref(), false, "me", &Goes::Post(ReviewPost::Comment), "Review carefully.", &files);
        assert!(prompt.contains("Reconsider the earlier findings against their reply"), "{prompt}");
        for stage in ["posted", "drafted", "kept"] {
            let mut covered = studio(Rank::First, vec![(p.clone(), true, round(stage, HEAD, NOW))]);
            covered.prs[0].shared_review.as_mut().unwrap().round.as_mut().unwrap().reply_at = Some(reply);
            let old = Machine { key: "older-peer".into(), ..away.clone() };
            let peers = machines(Rank::Backup, vec![old, covered]);
            let local = Tracked { rounds: vec![Round::new(HEAD, ReviewStage::Posted, NOW)], ..Default::default() };
            for t in [None, Some(&local)] {
                let since = since_done(t, HEAD, Some(reply), &p.key, &peers);
                assert_eq!(since, None, "a peer already covered the reply, even when a draft leaves Author replied showing");
                let prompt = first_prompt(&p, HEAD, since.as_deref(), false, "me", &Goes::Post(ReviewPost::Comment), "Review carefully.", &files);
                assert!(!prompt.contains("Only request changes for an unresolved earlier blocker"), "a manual second opinion gets a full review: {prompt}");
            }
        }
        r.told(&job, Went::Started(vec![started(AUTO, S, reply + QUIET_MS)]), reply + QUIET_MS).unwrap();
        let said = shared_review(r.store.prs.get("o/r#7"), HEAD, true);
        assert_eq!(said.round.as_ref().unwrap().reply_at, Some(reply));
        // The round keeps that context through a restart, even if the peer is no longer listed.
        r.store = serde_json::from_value(serde_json::to_value(&r.store).unwrap()).unwrap();
        b.machines = Default::default();
        b.lanes[0].sessions = vec![session(Status::Unread, reply + QUIET_MS + 10)];
        read(&mut r, &b, &cfg, reply + QUIET_MS + 11, "A blocker remains.\nVerdict: request changes", "Codex");
        let verify = r.due(&b, &cfg, reply + QUIET_MS + 12).pop().unwrap();
        assert!(matches!(verify, Job::Verify { is_rereview: true, .. }), "{verify:?}");

        // An available reviewer finishes its current turn, even if the reply arrived during it.
        let working = studio(Rank::First, vec![(p.clone(), true, round("reviewing", HEAD, NOW))]);
        assert!(reviewer(&p, None, true, &machines(Rank::Backup, vec![working]), reply).is_some());
        // The end time alone cannot say whether the reply was read. A newer peer records the
        // actual boundary; a done review that covered this reply still wins even while offline.
        for (covered, owns) in [(0, false), (reply, true)] {
            let mut them = away.clone();
            let claim = them.prs[0].shared_review.as_mut().unwrap().round.as_mut().unwrap();
            claim.at = reply + 10;
            claim.reply_at = Some(covered);
            assert_eq!(reviewer(&p, None, true, &machines(Rank::Backup, vec![them]), reply + 11).is_some(), owns);
        }
        let legacy: Claim = serde_json::from_value(serde_json::json!({"head": HEAD, "state": "done", "at": NOW})).unwrap();
        assert_eq!(legacy.reply_at, None, "older peers remain readable");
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
        let theirs_first = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::Backup, load: None }), others: vec![Machine { key: LAPTOP.into(), name: "Laptop".into(), ..studio(Rank::First, vec![(p.clone(), true, round("reviewing", HEAD, NOW - 600_000))]) }] };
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
        assert_eq!(kinds(&r.due(&b, &cfg, NOW)), [format!("cancel o/r#7 {S}")]);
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
        let yours = |at: i64| Some(crate::model::LastReview { state: LastReviewState::Commented, commit: Some(HEAD.into()), at: Some(at), words: false });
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
        let from_studio = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::Backup, load: None }), others: vec![laptop] };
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
        Machine { key: key.into(), name: name.into(), rank, load: None, online: true, last_seen: Some(NOW), fed_at: Some(NOW), prs: crate::peerfeed::pr_cards(&Board { generated_at: NOW, prs, ..Board::default() }), schedules: Default::default(), prs_loading: false }
    }

    fn checkout() -> Vec<Lane> {
        vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![]) }]
    }

    /// Which machine reviews `p` as machine `key`, standing at `rank` with reviews `store`, works it
    /// out among `others`: that machine's name, or none for itself.
    fn whose(key: &str, rank: Rank, store: &Store, others: Vec<Machine>, p: &PrItem) -> Option<String> {
        let mut prs = vec![p.clone()];
        apply(&mut prs, store, &on(), &Default::default(), &Default::default(), &checkout(), &Machines { me: Some(shared::Me { key: key.into(), rank, load: None }), others }, NOW);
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

    #[test]
    fn strained_machine_yields_reviews_and_sticky_follow_ups_to_unstrained_peer() {
        use LoadLevel::{Busy, Calm, Strained};

        let p = pr(7, HEAD);
        let me = |key: &str, rank: Rank, load: Option<LoadLevel>, others: Vec<Machine>| Machines { me: Some(shared::Me { key: key.into(), rank, load }), others };
        let peer = |key: &str, name: &str, rank: Rank, load: Option<LoadLevel>, cards: Vec<(PrItem, bool, Option<AutoReview>)>| Machine { key: key.into(), name: name.into(), load, ..studio(rank, cards) };

        // Strained First yields to a Busy Backup, and both machines agree on the winner.
        let mini_busy = peer(LAPTOP, "Mini", Rank::Backup, Some(Busy), vec![(p.clone(), true, None)]);
        let book_strained = peer(STUDIO, "Book", Rank::First, Some(Strained), vec![(p.clone(), true, None)]);
        assert_eq!(named(reviewer(&p, None, true, &me(STUDIO, Rank::First, Some(Strained), vec![mini_busy.clone()]), NOW)), Some(("Mini".into(), None)));
        assert_eq!(named(reviewer(&p, None, true, &me(LAPTOP, Rank::Backup, Some(Busy), vec![book_strained.clone()]), NOW)), None);

        // Healthy Busy First stays ahead of Calm Backup.
        let mini_calm = peer(LAPTOP, "Mini", Rank::Backup, Some(Calm), vec![(p.clone(), true, None)]);
        let book_busy = peer(STUDIO, "Book", Rank::First, Some(Busy), vec![(p.clone(), true, None)]);
        assert_eq!(named(reviewer(&p, None, true, &me(STUDIO, Rank::First, Some(Busy), vec![mini_calm]), NOW)), None);
        assert_eq!(named(reviewer(&p, None, true, &me(LAPTOP, Rank::Backup, Some(Calm), vec![book_busy]), NOW)), Some(("Book".into(), None)));

        // Within the same rank and unstrained, Calm beats Busy even when Busy has the smaller key.
        let mini_first_calm = peer(LAPTOP, "Mini", Rank::First, Some(Calm), vec![(p.clone(), true, None)]);
        let book_first_busy = peer(STUDIO, "Book", Rank::First, Some(Busy), vec![(p.clone(), true, None)]);
        assert_eq!(named(reviewer(&p, None, true, &me(STUDIO, Rank::First, Some(Busy), vec![mini_first_calm]), NOW)), Some(("Mini".into(), None)));
        assert_eq!(named(reviewer(&p, None, true, &me(LAPTOP, Rank::First, Some(Calm), vec![book_first_busy]), NOW)), None);

        // Sticky follow-up round: a strained machine that finished HEAD yields NEXT to an unstrained peer,
        // while an already-under-way round on the strained machine is not interrupted.
        let next_pr = pr(7, NEXT);
        let done_head = Tracked { rounds: vec![Round::new(HEAD, ReviewStage::Drafted, NOW - 600_000)], ..Tracked::default() };
        let book_done_strained = peer(STUDIO, "Book", Rank::First, Some(Strained), vec![(next_pr.clone(), true, round("drafted", HEAD, NOW - 600_000))]);
        let mini_fresh_busy = peer(LAPTOP, "Mini", Rank::Backup, Some(Busy), vec![(next_pr.clone(), true, None)]);
        assert_eq!(named(reviewer(&next_pr, Some(&done_head), true, &me(STUDIO, Rank::First, Some(Strained), vec![mini_fresh_busy.clone()]), NOW)), Some(("Mini".into(), None)));
        assert_eq!(named(reviewer(&next_pr, None, true, &me(LAPTOP, Rank::Backup, Some(Busy), vec![book_done_strained.clone()]), NOW)), None);

        // When both machines are strained, sticky follow-up still keeps the PR on Book.
        let mini_fresh_strained = peer(LAPTOP, "Mini", Rank::Backup, Some(Strained), vec![(next_pr.clone(), true, None)]);
        assert_eq!(named(reviewer(&next_pr, Some(&done_head), true, &me(STUDIO, Rank::First, Some(Strained), vec![mini_fresh_strained]), NOW)), None);
        assert_eq!(named(reviewer(&next_pr, None, true, &me(LAPTOP, Rank::Backup, Some(Strained), vec![book_done_strained]), NOW)), Some(("Book".into(), Some(HEAD.into()))));

        // An in-flight round on a strained machine keeps its commit until done.
        let running_head = Tracked { rounds: vec![Round::new(HEAD, ReviewStage::Reviewing, NOW - 60_000)], ..Tracked::default() };
        let book_running_strained = peer(STUDIO, "Book", Rank::First, Some(Strained), vec![(p.clone(), true, round("reviewing", HEAD, NOW - 60_000))]);
        assert_eq!(named(reviewer(&p, Some(&running_head), true, &me(STUDIO, Rank::First, Some(Strained), vec![mini_busy]), NOW)), None);
        assert_eq!(named(reviewer(&p, None, true, &me(LAPTOP, Rank::Backup, Some(Busy), vec![book_running_strained]), NOW)), Some(("Book".into(), Some(HEAD.into()))));
    }

    #[test]
    fn a_machine_that_doesnt_start_gives_way_to_the_next_in_line() {
        // Rule 2 (sticky last reviewer) doesn't start a round of the new commit: after TAKE_OVER_MS
        // the next machine in line takes over, and both machines agree so neither duplicates it.
        let pushed = NOW;
        let p = PrItem { updated_at: pushed, ..mine(7, NEXT) };
        let prev_done = pushed - 2 * 60 * 60_000;
        let studio_stuck = studio(Rank::First, vec![(p.clone(), true, round("kept", HEAD, prev_done))]);
        let studio_track = Tracked { rounds: vec![Round::new(HEAD, ReviewStage::Kept, prev_done)], ..Tracked::default() };
        let laptop_peer = Machine { key: LAPTOP.into(), name: "Laptop".into(), ..studio(Rank::Backup, vec![(p.clone(), true, None)]) };
        let from_studio = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::First, load: None }), others: vec![laptop_peer] };

        let before = pushed + TAKE_OVER_MS - 1;
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![studio_stuck.clone()]), before)), Some(("Studio".into(), Some(HEAD.into()))));
        assert_eq!(named(reviewer(&p, Some(&studio_track), true, &from_studio, before)), None);

        let after = pushed + TAKE_OVER_MS;
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![studio_stuck.clone()]), after)), None, "backup takes over once the sticky machine hasn't started");
        assert_eq!(named(reviewer(&p, Some(&studio_track), true, &from_studio, after)), Some(("Laptop".into(), None)), "the sticky machine agrees it's the backup's turn");

        // Rule 3 (no prior rounds): a first choice that lists the PR with would=true and never
        // starts also gives way to the backup after TAKE_OVER_MS, with both machines agreeing.
        let fresh = PrItem { requested_at: Some(pushed), updated_at: pushed, ..pr(7, HEAD) };
        let first_stuck = studio(Rank::First, vec![(fresh.clone(), true, None)]);
        let backup_peer = Machine { key: LAPTOP.into(), name: "Laptop".into(), ..studio(Rank::Backup, vec![(fresh.clone(), true, None)]) };
        let from_first = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::First, load: None }), others: vec![backup_peer] };
        assert_eq!(named(reviewer(&fresh, None, true, &machines(Rank::Backup, vec![first_stuck.clone()]), before)), Some(("Studio".into(), None)));
        assert_eq!(named(reviewer(&fresh, None, true, &machines(Rank::Backup, vec![first_stuck]), after)), None);
        assert_eq!(named(reviewer(&fresh, None, true, &from_first, after)), Some(("Laptop".into(), None)));

        // Three machines rotate one slot per TAKE_OVER_MS and wrap back to earlier candidates so
        // an unavailable backup doesn't strand the PR once an earlier machine frees up.
        const DEN: &str = "cc33";
        let sticky_backup = studio(Rank::Backup, vec![(p.clone(), true, round("kept", HEAD, prev_done))]);
        let den_first = Machine { key: DEN.into(), name: "Den".into(), ..studio(Rank::First, vec![(p.clone(), true, None)]) };
        let three = machines(Rank::Backup, vec![sticky_backup, den_first]);
        assert_eq!(named(reviewer(&p, None, true, &three, before)), Some(("Studio".into(), Some(HEAD.into()))));
        assert_eq!(named(reviewer(&p, None, true, &three, after)), Some(("Den".into(), None)));
        assert_eq!(named(reviewer(&p, None, true, &three, pushed + 2 * TAKE_OVER_MS)), None);
        assert_eq!(named(reviewer(&p, None, true, &three, pushed + 3 * TAKE_OVER_MS)), Some(("Studio".into(), Some(HEAD.into()))));
        assert_eq!(named(reviewer(&p, None, true, &three, pushed + 4 * TAKE_OVER_MS)), Some(("Den".into(), None)));

        // Rule 1 never times out: a round under way or done at NEXT stays with its machine hours
        // later, whether on the original machine or on the backup that took over.
        let studio_running = studio(Rank::First, vec![(p.clone(), true, round("reviewing", NEXT, pushed + 60_000))]);
        let studio_done = studio(Rank::First, vec![(p.clone(), true, round("kept", NEXT, pushed + 120_000))]);
        let hours = pushed + 5 * TAKE_OVER_MS;
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![studio_running]), hours)), Some(("Studio".into(), Some(NEXT.into()))));
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![studio_done]), hours)), Some(("Studio".into(), Some(NEXT.into()))));
        let laptop_running = Tracked { rounds: vec![Round::new(NEXT, ReviewStage::Reviewing, after)], ..Tracked::default() };
        assert_eq!(named(reviewer(&p, Some(&laptop_running), true, &machines(Rank::Backup, vec![studio_stuck.clone()]), hours)), None);
        let laptop_running_peer = Machine { key: LAPTOP.into(), name: "Laptop".into(), ..studio(Rank::Backup, vec![(p.clone(), true, round("reviewing", NEXT, after))]) };
        let from_studio_after = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::First, load: None }), others: vec![laptop_running_peer] };
        assert_eq!(named(reviewer(&p, Some(&studio_track), true, &from_studio_after, hours)), Some(("Laptop".into(), Some(NEXT.into()))));

        // Overtaken earlier round: if the sticky machine finished HEAD after NEXT was pushed, its
        // TAKE_OVER_MS window starts when HEAD finished, not when NEXT was pushed.
        let finished_late = pushed + 10 * 60_000;
        let overtaken = studio(Rank::First, vec![(p.clone(), true, round("kept", HEAD, finished_late))]);
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![overtaken.clone()]), after)), Some(("Studio".into(), Some(HEAD.into()))));
        assert_eq!(named(reviewer(&p, None, true, &machines(Rank::Backup, vec![overtaken]), finished_late + TAKE_OVER_MS)), None);

        // An author reply on an already-reviewed head also hands off after TAKE_OVER_MS if the
        // sticky reviewer doesn't start a reply round, preserving `since = Some(HEAD)` even after
        // the original reviewer publishes its post-handoff card without `auto_review`.
        let replied = PrItem { updated_at: pushed, ..author_replied(pushed) };
        let studio_old = studio(Rank::First, vec![(replied.clone(), true, round("posted", HEAD, prev_done))]);
        assert_eq!(named(reviewer(&replied, None, true, &machines(Rank::Backup, vec![studio_old.clone()]), before)), Some(("Studio".into(), Some(HEAD.into()))));
        assert_eq!(named(reviewer(&replied, None, true, &machines(Rank::Backup, vec![studio_old]), after)), None);

        let studio_card_after = |stage: ReviewStage| {
            let mut prs = vec![replied.clone()];
            let mut studio_round = Round::new(HEAD, stage, prev_done);
            studio_round.reply_at = Some(0);
            let studio_store = reviews(vec![studio_round]);
            let laptop_card = Machine { key: LAPTOP.into(), name: "Laptop".into(), ..studio(Rank::Backup, vec![(replied.clone(), true, None)]) };
            let studio_machines = Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::First, load: None }), others: vec![laptop_card] };
            apply(&mut prs, &studio_store, &on(), &Default::default(), &Default::default(), &checkout(), &studio_machines, after);
            assert_eq!(prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Laptop"));
            let cards = crate::peerfeed::pr_cards(&Board { generated_at: after, prs, ..Board::default() });
            assert!(cards[0].auto_review.is_none(), "peerfeed omits remote auto_review after handoff");
            Machine { key: STUDIO.into(), name: "Studio".into(), rank: Rank::First, load: None, online: true, last_seen: Some(after), fed_at: Some(after), prs: cards, schedules: Default::default(), prs_loading: false }
        };
        let mut reply_backup = Reviewer::default();
        let mut reply_board = board(vec![replied.clone()], vec![]);
        reply_board.lanes[0].repo_slug = Some("o/r".into());
        reply_board.machines = std::sync::Arc::new(machines(Rank::Backup, vec![studio_card_after(ReviewStage::Posted)]));
        apply(&mut reply_board.prs, &reply_backup.store, &on(), &Default::default(), &Default::default(), &reply_board.lanes, &reply_board.machines, after);
        assert_eq!(kinds(&reply_backup.due(&reply_board, &on(), after)), ["review 7 1111111 since Some(\"1111111\") by auto"]);
        // A skipped round on the original reviewer still provides no prior review context.
        let mut skip_backup = Reviewer::default();
        let mut skip_board = board(vec![replied.clone()], vec![]);
        skip_board.lanes[0].repo_slug = Some("o/r".into());
        skip_board.machines = std::sync::Arc::new(machines(Rank::Backup, vec![studio_card_after(ReviewStage::Skipped)]));
        apply(&mut skip_board.prs, &skip_backup.store, &on(), &Default::default(), &Default::default(), &skip_board.lanes, &skip_board.machines, after);
        assert_eq!(kinds(&skip_backup.due(&skip_board, &on(), after)), ["review 7 1111111 since None by auto"]);

        // Owner at max_rounds stops advertising ownership/would so neither the owner nor a backup
        // with empty local history starts another automatic review after TAKE_OVER_MS.
        let capped_cfg = ReviewsCfg { verify: false, own: crate::config::OwnReviewsCfg { auto: true, max_rounds: 1, ..Default::default() }, ..Default::default() };
        let maker = Session { status: Status::Idle, last_activity: pushed, ..fixtures::session(MAKER) };
        let owner_store = reviews(vec![Round::new(HEAD, ReviewStage::Kept, prev_done)]);
        let mut owner_board = board(vec![p.clone()], vec![maker.clone()]);
        owner_board.lanes[0].repo_slug = Some("o/r".into());
        let peer_empty = studio(Rank::Backup, vec![(p.clone(), true, None)]);
        owner_board.machines = std::sync::Arc::new(machines(Rank::First, vec![peer_empty]));
        apply(&mut owner_board.prs, &owner_store, &capped_cfg, &Default::default(), &Default::default(), &owner_board.lanes, &owner_board.machines, after);
        assert!(!owner_board.prs[0].shared_review.owner && !owner_board.prs[0].shared_review.would);
        let mut owner_r = Reviewer { store: owner_store, ..Reviewer::default() };
        assert!(owner_r.due(&owner_board, &capped_cfg, after).is_empty());
        let owner_card = Machine {
            key: LAPTOP.into(),
            name: "Owner".into(),
            rank: Rank::First,
            load: None,
            online: true,
            last_seen: Some(after),
            fed_at: Some(after),
            prs: crate::peerfeed::pr_cards(&Board { generated_at: after, prs: owner_board.prs.clone(), ..Board::default() }),
            schedules: Default::default(),
            prs_loading: false,
        };
        let mut backup_board = board(vec![p.clone()], vec![]);
        backup_board.lanes[0].repo_slug = Some("o/r".into());
        backup_board.machines = std::sync::Arc::new(Machines { me: Some(shared::Me { key: STUDIO.into(), rank: Rank::Backup, load: None }), others: vec![owner_card] });
        apply(&mut backup_board.prs, &Store::default(), &capped_cfg, &Default::default(), &Default::default(), &backup_board.lanes, &backup_board.machines, after);
        assert!(Reviewer::default().due(&backup_board, &capped_cfg, after).is_empty(), "backup respects owner's exhausted max_rounds budget");

        // End-to-end own PR with imported rounds: owner waits while the sticky peer holds NEXT,
        // then starts the review locally once TAKE_OVER_MS passes without the peer starting.
        let mut r = Reviewer {
            store: Store {
                prs: BTreeMap::from([(
                    "o/r#7".to_string(),
                    Tracked { rounds: vec![Round { from: Some("Studio".into()), ..Round::new(HEAD, ReviewStage::Kept, prev_done) }], ..Tracked::default() },
                )]),
            },
            ..Reviewer::default()
        };
        let board_at = |now: i64, store: &Store| {
            let mut b = board(vec![p.clone()], vec![maker.clone()]);
            b.lanes[0].repo_slug = Some("o/r".into());
            b.machines = std::sync::Arc::new(machines(Rank::Backup, vec![studio_stuck.clone()]));
            apply(&mut b.prs, store, &own(), &Default::default(), &Default::default(), &b.lanes, &b.machines, now);
            b
        };
        let b_wait = board_at(pushed, &r.store);
        assert_eq!(b_wait.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Studio"));
        assert!(r.due(&b_wait, &own(), pushed).is_empty());
        let b_take = board_at(after, &r.store);
        assert_eq!(b_take.prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), None);
        assert_eq!(kinds(&r.due(&b_take, &own(), after)), ["review 7 2222222 since Some(\"1111111\") by auto"]);
    }

    #[test]
    fn never_rank_offloads_own_prs_and_never_runs_reviews_locally() {
        use codealong_peer::pr::HandedReview;

        const MAKER: &str = "claude:claude:maker";
        let own_cfg = || ReviewsCfg { own: crate::config::OwnReviewsCfg { auto: true, send: true, ..Default::default() }, ..Default::default() };
        let maker = Session { status: Status::Idle, last_activity: NOW, ..fixtures::session(MAKER) };
        let own_pr = PrItem { mine: true, review_requested: false, primary: Some(MAKER.into()), ..pr(7, HEAD) };
        let lane = Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![maker]) };

        // With automations = "never", the owner publishes owner=true and would=false, hands off to
        // a linked peer, and imports + sends the peer's review back to the primary session.
        let peer_reviewing = Machine {
            prs: crate::peerfeed::pr_cards(&Board {
                generated_at: NOW,
                prs: vec![PrItem { shared_review: SharedReview { would: true, round: Some(Claim { head: HEAD.into(), state: ClaimState::UnderWay, at: NOW, reply_at: None, written: None }), ..Default::default() }, auto_review: round("reviewing", HEAD, NOW), ..own_pr.clone() }],
                ..Board::default()
            }),
            ..studio(Rank::First, vec![])
        };
        let mut prs = vec![own_pr.clone()];
        let never_with_peer = machines(Rank::Never, vec![peer_reviewing]);
        apply(&mut prs, &Store::default(), &own_cfg(), &Default::default(), &Default::default(), &[lane.clone()], &never_with_peer, NOW);
        assert_eq!((prs[0].shared_review.owner, prs[0].shared_review.would), (true, false));
        assert_eq!(prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Studio"));

        // Once the peer finishes and hands the review back, the Never owner imports and sends it.
        let handed = HandedReview { head: HEAD.into(), agent: "Codex, gpt-5.5".into(), review: "Bug.\n\nVerdict: request changes".into(), at: NOW + 60_000 };
        let peer_done = Machine {
            prs: crate::peerfeed::pr_cards(&Board {
                generated_at: NOW,
                prs: vec![PrItem { shared_review: SharedReview { would: true, handed: Some(handed), round: Some(Claim { head: HEAD.into(), state: ClaimState::Done, at: NOW + 60_000, reply_at: None, written: None }), ..Default::default() }, auto_review: round("kept", HEAD, NOW + 60_000), ..own_pr.clone() }],
                ..Board::default()
            }),
            ..studio(Rank::First, vec![])
        };
        let mut b = Board { github_login: Some("gwen".into()), lanes: vec![lane.clone()], prs: vec![own_pr.clone()], machines: std::sync::Arc::new(machines(Rank::Never, vec![peer_done])), ..Board::default() };
        apply(&mut b.prs, &Store::default(), &own_cfg(), &Default::default(), &Default::default(), &b.lanes, &b.machines, NOW + 61_000);
        let mut r = Reviewer::default();
        assert_eq!(kinds(&r.due(&b, &own_cfg(), NOW + 61_000)), [format!("send 7 1111111 by Codex, gpt-5.5 on Studio to {MAKER}")]);

        // With no peer online, Never starts neither own-PR nor external reviews locally, and doesn't
        // hold an external PR out of Waiting on you.
        let ext_pr = pr(8, HEAD);
        let mut solo = Board { github_login: Some("gwen".into()), lanes: vec![lane], prs: vec![own_pr, ext_pr.clone()], machines: std::sync::Arc::new(machines(Rank::Never, vec![])), ..Board::default() };
        let both = ReviewsCfg { auto: true, ..own_cfg() };
        apply(&mut solo.prs, &Store::default(), &both, &Default::default(), &Default::default(), &solo.lanes, &solo.machines, NOW);
        assert_eq!((solo.prs[0].shared_review.owner, solo.prs[0].shared_review.would), (true, false));
        assert!(!solo.prs[1].shared_review.would);
        assert!(!solo.prs[1].auto_review.as_ref().is_some_and(|a| a.holds));
        let mut r_solo = Reviewer::default();
        assert!(r_solo.due(&solo, &both, NOW).is_empty());

        // Another peer does not wait LISTS_WITHIN_MS for a Never machine that hasn't listed the PR.
        let never_blind = Machine { key: STUDIO.into(), name: "Book".into(), rank: Rank::Never, load: None, online: true, last_seen: Some(NOW), fed_at: Some(NOW), prs: vec![], schedules: Default::default(), prs_loading: false };
        assert_eq!(named(reviewer(&PrItem { requested_at: Some(NOW - 10_000), ..ext_pr }, None, true, &machines(Rank::Backup, vec![never_blind]), NOW)), None);
    }

    /// What a machine's reviews of a PR come to isn't in its windows, but has to reach your other
    /// machines: a board where only that changed is a change to publish (engine/publish.rs `board_hash`).
    #[test]
    fn a_change_in_what_a_machines_reviews_come_to_is_a_change_to_publish() {
        let board = |state: ClaimState| {
            let said = SharedReview { would: true, round: Some(Claim { head: HEAD.into(), state, at: NOW, reply_at: None, written: None }), ..SharedReview::default() };
            Board { prs: vec![PrItem { shared_review: said, ..pr(7, HEAD) }], ..Board::default() }
        };
        let (mut under_way, mut gave_way) = (board(ClaimState::UnderWay), board(ClaimState::GaveWay));
        assert_ne!(crate::engine::board_hash(&mut under_way), crate::engine::board_hash(&mut gave_way));
    }

    #[test]
    fn a_review_already_in_your_draft_isnt_drafted_again() {
        let body = format!("Two problems.\n\n{}", draft_mark("o/r#7", HEAD, NOW));
        assert_eq!(in_draft(&body, "o/r#7", HEAD, NOW, false, None), Some(Drafted::This), "this round's, before a restart");
        assert_eq!(in_draft(&body, "o/r#7", HEAD, NOW + 5, false, None), Some(Drafted::Another), "another machine's, of the same commit");
        assert_eq!(in_draft(&body, "o/r#7", HEAD, NOW + 5, true, None), None, "one asked for by hand goes beside it");
        assert_eq!(in_draft(&body, "o/r#7", NEXT, NOW + 5, false, None), None, "another commit's");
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
                    since: None,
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
                    diff_hash: None,
                    held: None,
                    reply_at: None,
                }],
                origin: None,
                ..Tracked::default()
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
            crate::board::compose_with(crate::board::Inputs {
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
                auto_reviews: &crate::autoreview::OverBoard::new(s, &own_cfg, &Default::default()),
                session_settings: &Default::default(),
                machines: &Default::default(),
                at_merged: &HashSet::new(),
                working_elsewhere: &BTreeSet::new(),
                repo_names: &empty_names,
            }, &crate::harness::board_hooks())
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
                    since: None,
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
                    diff_hash: None,
                    held: None,
                    reply_at: None,
                }],
                origin: None,
                ..Tracked::default()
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

    #[test]
    fn repeated_same_failure_on_one_harness_surfaces_a_notice() {
        let round = |stage: ReviewStage, session: Option<&str>, pending: Option<Pending>, who: &str, note: Option<&str>, at: i64| Round {
            since: None,
            head: HEAD.into(),
            stage,
            at,
            ended_at: Some(at + 600_000),
            comment: None,
            note: note.map(str::to_string),
            parts: vec![Part {
                state: if stage == ReviewStage::Failed { PartState::Failed } else { PartState::Done },
                note: (stage == ReviewStage::Failed).then(|| note.map(str::to_string)).flatten(),
                ..Part::asked(who, session.map(str::to_string), pending, at)
            }],
            sent: None,
            submitted: None,
            by_hand: false,
            from: None,
            diff_hash: None,
            held: None,
            reply_at: None,
        };
        let mut store = Store::default();
        let accounts = vec![AccountCfg { name: "kestrel".into(), harness: "codex".into(), home: "/Users/me/.codex".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }];
        // Two failures aren't a streak yet.
        store.prs.insert("o/r#1".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![round(ReviewStage::Failed, Some("cursor:cursor:a"), None, "reviewers", Some("Its session is gone."), NOW - 3_600_000)], origin: None, ..Tracked::default() });
        store.prs.insert("o/r#2".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![round(ReviewStage::Failed, Some("cursor:cursor:b"), None, "reviewers", Some("Its session is gone."), NOW - 2_400_000)], origin: None, ..Tracked::default() });
        // Another harness succeeding and a benign MADE_WAY round neither break nor trigger a streak.
        store.prs.insert("o/r#3".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![round(ReviewStage::Kept, Some("codex:kestrel:c"), None, "reviewers", None, NOW - 1_800_000)], origin: None, ..Tracked::default() });
        store.prs.insert("o/r#4".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![round(ReviewStage::Failed, Some("cursor:cursor:d"), None, "reviewers", Some(MADE_WAY), NOW - 1_200_000)], origin: None, ..Tracked::default() });
        assert!(failure_streak_notices(&store, &accounts, NOW).is_empty());

        // A third failure with the same reason triggers a notice for Cursor alone.
        store.prs.insert("o/r#5".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![round(ReviewStage::Failed, Some("cursor:cursor:e"), None, "reviewers", Some("Its session is gone."), NOW - 600_000)], origin: None, ..Tracked::default() });
        // Another machine's imported failure isn't counted here.
        let mut remote = round(ReviewStage::Failed, Some("cursor:cursor:r"), None, "reviewers", Some("Its session is gone."), NOW - 500_000);
        remote.from = Some("Studio".into());
        store.prs.insert("o/r#6".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![remote], origin: None, ..Tracked::default() });

        let said = failure_streak_notices(&store, &accounts, NOW);
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].key, "review-streak:cursor");
        assert_eq!(said[0].title, "Cursor reviews keep failing");
        assert_eq!(said[0].text, "The last 3 automatic reviews on Cursor failed the same way: Its session is gone.");

        // Past the 24-hour window the stale streak clears.
        assert!(failure_streak_notices(&store, &accounts, NOW + STREAK_WINDOW_MS + 1).is_empty());

        // A hand-started review (`by_hand: true`) neither triggers nor clears an automatic streak.
        let mut manual_ok = round(ReviewStage::Kept, Some("cursor:cursor:hand-ok"), None, "reviewers", None, NOW - 200_000);
        manual_ok.by_hand = true;
        store.prs.insert("o/r#6b".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![manual_ok], origin: None, ..Tracked::default() });
        let still_said = failure_streak_notices(&store, &accounts, NOW);
        assert_eq!(still_said.len(), 1);
        assert_eq!(still_said[0].key, "review-streak:cursor");

        let mut manual_only = Store::default();
        for i in 0..3 {
            let mut m = round(ReviewStage::Failed, Some("cursor:cursor:m"), None, "reviewers", Some("Its session is gone."), NOW - (3 - i) * 60_000);
            m.by_hand = true;
            manual_only.prs.insert(format!("o/r#{}", 30 + i), Tracked { sessions: BTreeMap::new(), rounds: vec![m], origin: None, ..Tracked::default() });
        }
        assert!(failure_streak_notices(&manual_only, &accounts, NOW).is_empty(), "hand-started failures don't claim automatic reviews keep failing");

        // A succeeding automatic review on Cursor clears the streak immediately.
        store.prs.insert("o/r#7".into(), Tracked { sessions: BTreeMap::new(), rounds: vec![round(ReviewStage::Kept, Some("cursor:cursor:ok"), None, "reviewers", None, NOW - 100_000)], origin: None, ..Tracked::default() });
        assert!(failure_streak_notices(&store, &accounts, NOW).is_empty());

        // A pending-only failure streak is attributed through `accounts`.
        for (i, n) in [10, 11, 12].into_iter().enumerate() {
            let p = Pending { lane: "/Users/me/projects/northwind".into(), account: "kestrel".into(), at: NOW - (3 - i as i64) * 60_000 };
            store.prs.insert(format!("o/r#{n}"), Tracked { sessions: BTreeMap::new(), rounds: vec![round(ReviewStage::Failed, None, Some(p), "reviewers", Some(NEVER_SHOWED), NOW - (3 - i as i64) * 60_000)], origin: None, ..Tracked::default() });
        }
        let codex = failure_streak_notices(&store, &accounts, NOW);
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].key, "review-streak:codex");
        assert_eq!(codex[0].title, "Codex reviews keep failing");

        // A routed/auto launch failure with `Part::failed_on` preserves the resolved account so
        // repeated start failures on one harness still surface a streak notice.
        let mut routed = Store::default();
        for i in 0..3 {
            let at = NOW - (3 - i as i64) * 60_000;
            routed.prs.insert(format!("o/r#{}", 40 + i), Tracked {
                sessions: BTreeMap::new(),
                rounds: vec![Round {
                    since: None,
                    head: HEAD.into(),
                    stage: ReviewStage::Failed,
                    at,
                    ended_at: Some(at + 10_000),
                    comment: None,
                    note: Some("launch failed".into()),
                    parts: vec![Part::failed_on("reviewers", "kestrel".into(), "launch failed".into(), at)],
                    sent: None,
                    submitted: None,
                    by_hand: false,
                    from: None,
                    diff_hash: None,
                    held: None,
                    reply_at: None,
                }],
                origin: None,
                ..Tracked::default()
            });
        }
        let routed_said = failure_streak_notices(&routed, &accounts, NOW);
        assert_eq!(routed_said.len(), 1);
        assert_eq!(routed_said[0].key, "review-streak:codex");

        // Multi-part rounds attribute each part to its own harness: Claude succeeding alongside
        // Cursor failing doesn't blame Claude and still counts Cursor's failure.
        let mut multi = Store::default();
        for i in 0..3 {
            let at = NOW - (3 - i as i64) * 60_000;
            multi.prs.insert(format!("o/r#{}", 20 + i), Tracked {
                sessions: BTreeMap::new(),
                rounds: vec![Round {
                    since: None,
                    head: HEAD.into(),
                    stage: ReviewStage::Kept,
                    at,
                    ended_at: Some(at + 60_000),
                    comment: None,
                    note: None,
                    parts: vec![
                        Part { state: PartState::Done, ..Part::asked("claude", Some(format!("claude:claude:ok{i}")), None, at) },
                        Part { state: PartState::Failed, note: Some("Its session is gone.".into()), ..Part::asked("cursor", Some(format!("cursor:cursor:bad{i}")), None, at) },
                    ],
                    sent: None,
                    submitted: None,
                    by_hand: false,
                    from: None,
                    diff_hash: None,
                    held: None,
                    reply_at: None,
                }],
                origin: None,
                ..Tracked::default()
            });
        }
        let multi_said = failure_streak_notices(&multi, &accounts, NOW);
        assert_eq!(multi_said.len(), 1);
        assert_eq!(multi_said[0].key, "review-streak:cursor");
    }

    /// An automatic review pinned to a Cursor account whose CLI switched to `agent-host` is
    /// deferred without recording a failed round, so the same head starts as soon as the CLI is
    /// restored.
    #[test]
    fn pinned_cursor_review_defers_while_cli_is_switched_and_starts_after_restore() {
        let home = std::env::temp_dir().join(format!("codealong-autoreview-cursor-pause-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let bin_dir = home.join(".local/bin");
        let prev_dir = home.join(".local/share/cursor-agent/versions/2026.11.30-test");
        let grok_bin = home.join(".grok/bin");
        for d in [&bin_dir, &prev_dir, &grok_bin] {
            std::fs::create_dir_all(d).unwrap();
        }
        let cli_name = if crate::os::is_windows() { "cursor-agent.cmd" } else { "cursor-agent" };
        let host_name = if crate::os::is_windows() { "agent-host.exe" } else { "agent-host" };
        let prev_bin = prev_dir.join(cli_name);
        let host_bin = grok_bin.join(host_name);
        let cli_link = bin_dir.join(cli_name);
        for p in [&prev_bin, &host_bin] {
            std::fs::write(p, "#!/bin/sh\n").unwrap();
            crate::os::files::set_mode(p, 0o755).unwrap();
        }
        crate::os::files::symlink(&host_bin, &cli_link).unwrap();

        let cursor = AccountCfg {
            name: "cursor".into(),
            harness: "cursor".into(),
            home: "~/.cursor".into(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };
        let cfg = ReviewsCfg { auto: true, account: "cursor".into(), ..ReviewsCfg::default() };
        let all = Config { accounts: vec![cursor], ..Config::default() };
        let b = board(vec![pr(7, HEAD)], vec![]);
        let mut rev = Reviewer::default();

        // While switched: no job is dispatched and no failed round is recorded for HEAD.
        let paused = rev.due_with(&b, &cfg, &all, &home, NOW);
        assert!(paused.is_empty(), "expected deferred review while switched, got {paused:?}");
        assert!(rev.store.prs.is_empty(), "must not record a failed round while deferred");

        // Once switched back to legacy cursor-agent, the exact same HEAD starts automatically.
        std::fs::remove_file(&cli_link).unwrap();
        crate::os::files::symlink(&prev_bin, &cli_link).unwrap();
        let resumed = rev.due_with(&b, &cfg, &all, &home, NOW + 60_000);
        assert!(matches!(resumed.as_slice(), [Job::Review { head, by_hand: false, .. }] if head == HEAD), "expected HEAD to start after restore, got {resumed:?}");

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn session_handback_cap_pauses_multi_pr_review_chains_notifies_once_and_resets_on_user_actions() {
        let mut r = Reviewer::default();
        // Default max_rounds = 3 -> session-wide backstop is 6.
        let cfg = ReviewsCfg { verify: false, own: crate::config::OwnReviewsCfg { auto: true, max_rounds: 3, ..Default::default() }, ..ReviewsCfg::default() };
        let maker_at = |prompted: i64, input: i64| Session {
            status: Status::Idle,
            last_activity: input,
            last_prompt_at: prompted,
            input_at: Some(input),
            live: true,
            ..fixtures::session(MAKER)
        };
        let run_pr = |r: &mut Reviewer, num: u64, head: &str, t: i64, review: &str, maker: &Session| {
            let b = board(vec![mine(num, head)], vec![maker.clone()]);
            let j = r.due(&b, &cfg, t).pop().expect("review job");
            r.told(&j, Went::StartedDiff { parts: vec![started(AUTO, S, t)], diff_hash: format!("hash-{num}-{head}") }, t).unwrap();
            let done = board(vec![mine(num, head)], vec![maker.clone(), session(Status::Unread, t + 10_000)]);
            read(r, &done, &cfg, t + 11_000, review, "Codex");
            let post = r.due(&done, &cfg, t + 12_000).pop().expect("post job");
            let note = own::not_sent_note(review, &cfg.own);
            r.told(&post, Went::Kept(note), t + 13_000).unwrap();
            (r.due(&done, &cfg, t + 14_000), done)
        };

        // 2026-12-03 case: 6 successive PRs hand back to MAKER with no clean review and no user
        // prompt; the 7th PR hits the backstop (6), annotates the round, and tells MAKER once.
        let maker = maker_at(NOW - 60_000, NOW - 60_000);
        for i in 0..6u64 {
            let t = NOW + i as i64 * 60_000;
            let (s, _) = run_pr(&mut r, 10 + i, HEAD, t, "Real bug.\n\nVerdict: request changes", &maker);
            assert_eq!(kinds(&s), [format!("send {} 1111111 by Codex to {MAKER}", 10 + i)]);
            r.told(&s[0], Went::Sent(MAKER.into()), t + 15_000).unwrap();
        }

        // 7th PR: held at backstop of 6 -> emits Job::SendHeld once, annotates round, retries on
        // transient delivery failure while keeping the review held, and stops once delivered.
        let t7 = NOW + 6 * 60_000;
        let (s7, done7) = run_pr(&mut r, 16, HEAD, t7, "Bug 7.\n\nVerdict: request changes", &maker);
        assert_eq!(kinds(&s7), [format!("held 16 1111111 (6) to {MAKER}")]);
        assert_eq!(
            r.store.prs["o/r#16"].rounds[0].note.as_deref(),
            Some("Automatic handback paused after 6 consecutive review handbacks in this session; review kept here for your call.")
        );
        // Transient failure surfaces a user-visible notice, backs off, and retries once ready.
        let err = r.told(&s7[0], Went::PostFailed("socket busy".into()), t7 + 15_000).unwrap_err();
        assert!(err.text.contains("is held: socket busy") && err.text.contains("tries again"), "{}", err.text);
        assert!(r.due(&done7, &cfg, t7 + 16_000).is_empty(), "waits for retry backoff");
        let retry = r.due(&done7, &cfg, t7 + 15_000 + RETRY_MS);
        assert_eq!(kinds(&retry), [format!("held 16 1111111 (6) to {MAKER}")], "retries held notice while keeping review held");
        r.told(&retry[0], Went::Sent(MAKER.into()), t7 + 16_000 + RETRY_MS).unwrap();
        assert!(r.due(&done7, &cfg, t7 + 20_000 + RETRY_MS).is_empty(), "held notice must never repeat after delivery");
        assert!(r.store.prs["o/r#16"].rounds[0].sent.is_none(), "held notice must not mark review as sent");

        // User types a prompt after the 6th handback: resets streak so PR #17 hands back again.
        let t8 = NOW + 7 * 60_000;
        let prompted_maker = maker_at(t7 + 30_000, t7 + 30_000);
        let (s8, _) = run_pr(&mut r, 17, HEAD, t8, "Bug 8.\n\nVerdict: request changes", &prompted_maker);
        assert_eq!(kinds(&s8), [format!("send 17 1111111 by Codex to {MAKER}")]);
        r.told(&s8[0], Went::Sent(MAKER.into()), t8 + 15_000).unwrap();

        // 2026-12-05 case: 2 handbacks on one PR, then first reviews of two unrelated PRs all hand
        // back (total 4 < 6); a by-hand approval resets the streak back to 0.
        let mut r2 = Reviewer::default();
        let m2 = maker_at(NOW - 60_000, NOW - 60_000);
        let (a1, _) = run_pr(&mut r2, 1, HEAD, NOW, "Bug 1a.\n\nVerdict: request changes", &m2);
        assert_eq!(kinds(&a1), [format!("send 1 1111111 by Codex to {MAKER}")]);
        r2.told(&a1[0], Went::Sent(MAKER.into()), NOW + 15_000).unwrap();
        // Second commit on PR #1 settles after OWN_QUIET_MS before starting round 2.
        let settle_b = board(vec![mine(1, NEXT)], vec![m2.clone()]);
        assert!(r2.due(&settle_b, &cfg, NOW + 20_000).is_empty());
        let (a2, _) = run_pr(&mut r2, 1, NEXT, NOW + 20_000 + own::OWN_QUIET_MS, "Bug 1b.\n\nVerdict: request changes", &m2);
        assert_eq!(kinds(&a2), [format!("send 1 2222222 by Codex to {MAKER}")]);
        r2.told(&a2[0], Went::Sent(MAKER.into()), NOW + 75_000).unwrap();
        // Unrelated PRs #2 and #3 both get their first reviews handed back.
        let (a3, _) = run_pr(&mut r2, 2, HEAD, NOW + 120_000, "Bug 2.\n\nVerdict: request changes", &m2);
        assert_eq!(kinds(&a3), [format!("send 2 1111111 by Codex to {MAKER}")]);
        r2.told(&a3[0], Went::Sent(MAKER.into()), NOW + 135_000).unwrap();
        let (a4, _) = run_pr(&mut r2, 3, HEAD, NOW + 180_000, "Bug 3.\n\nVerdict: request changes", &m2);
        assert_eq!(kinds(&a4), [format!("send 3 1111111 by Codex to {MAKER}")]);
        r2.told(&a4[0], Went::Sent(MAKER.into()), NOW + 195_000).unwrap();
        // A by-hand approving review on PR #2 resets the streak so 6 more handbacks would be needed.
        r2.store.prs.get_mut("o/r#2").unwrap().rounds.push(Round {
            by_hand: true,
            parts: vec![Part { state: PartState::Done, review: Some("LGTM.\n\nVerdict: approve".into()), ..Part::asked(AUTO, Some(S.to_string()), None, NOW + 210_000) }],
            ..Round::new(NEXT, ReviewStage::Kept, NOW + 210_000)
        });
        assert_eq!(own::session_send_streak(&r2.store, "o/r", MAKER, own::user_prompt_at(&m2), NOW + 220_000), 0);
    }

    #[test]
    fn unchanged_diff_skips_rebase_re_review_and_preserves_last_done_diff_hash() {
        let mut r = Reviewer::default();
        let cfg = own();
        let maker = Session { status: Status::Idle, last_activity: NOW, live: true, ..fixtures::session(MAKER) };
        let b1 = board(vec![mine(7, HEAD)], vec![maker.clone()]);
        let j1 = r.due(&b1, &cfg, NOW).pop().unwrap();
        r.told(&j1, Went::StartedDiff { parts: vec![started(AUTO, S, NOW)], diff_hash: "abc123".into() }, NOW).unwrap();
        let done1 = board(vec![mine(7, HEAD)], vec![maker.clone(), session(Status::Unread, NOW + 10_000)]);
        read(&mut r, &done1, &cfg, NOW + 11_000, "All good.\n\nVerdict: approve", "Codex");
        let post1 = r.due(&done1, &cfg, NOW + 12_000).pop().unwrap();
        r.told(&post1, Went::Kept(Some(NOTHING_TO_RAISE.into())), NOW + 13_000).unwrap();

        // Rebased commit NEXT: settles after OWN_QUIET_MS (30s, not 5m) and passes prev_diff_hash.
        let b2 = board(vec![mine(7, NEXT)], vec![maker.clone()]);
        assert!(r.due(&b2, &cfg, NOW + 20_000).is_empty(), "waits OWN_QUIET_MS");
        let j2 = r.due(&b2, &cfg, NOW + 20_000 + own::OWN_QUIET_MS).pop().expect("starts after OWN_QUIET_MS");
        assert!(matches!(&j2, Job::Review { prev_diff_hash, .. } if prev_diff_hash.as_deref() == Some("abc123")));
        r.told(&j2, Went::UnchangedDiff("abc123".into()), NOW + 55_000).unwrap();
        let skipped_round = r.store.prs["o/r#7"].rounds.last().unwrap();
        assert_eq!((skipped_round.stage, skipped_round.note.as_deref()), (ReviewStage::Skipped, Some(UNCHANGED_DIFF)));
        // A second rebase still sees the last completed round's diff_hash, and the skipped rebase
        // does not consume a max_rounds slot under a bounded budget (`max_rounds = 2`).
        assert_eq!(r.store.prs["o/r#7"].last_done_diff_hash(), Some("abc123"));
        assert_eq!(r.store.prs["o/r#7"].done_head(), Some(HEAD));
        let bounded = ReviewsCfg { verify: false, own: crate::config::OwnReviewsCfg { auto: true, max_rounds: 2, ..Default::default() }, ..ReviewsCfg::default() };
        let b3 = board(vec![mine(7, "3333333cccc")], vec![maker]);
        assert!(r.due(&b3, &bounded, NOW + 60_000).is_empty(), "waits OWN_QUIET_MS");
        let j3 = r.due(&b3, &bounded, NOW + 60_000 + own::OWN_QUIET_MS).pop().expect("skipped rebase must not consume max_rounds slot");
        assert!(matches!(j3, Job::Review { head, .. } if head == "3333333cccc"));
    }

    #[test]
    fn session_handback_cap_defers_second_send_in_same_scheduler_tick() {
        let mut r = Reviewer::default();
        // max_rounds = 1 -> session-wide backstop is 2.
        let cfg = ReviewsCfg { verify: false, own: crate::config::OwnReviewsCfg { auto: true, max_rounds: 1, ..Default::default() }, ..ReviewsCfg::default() };
        let busy_maker = Session { status: Status::Needs, asks: true, last_activity: NOW, live: true, ..fixtures::session(MAKER) };
        // Seed 1 prior completed handback so 1 more fills the backstop of 2.
        r.store.prs.insert(
            "o/r#9".into(),
            Tracked {
                origin: Some(MAKER.into()),
                rounds: vec![Round { sent: Some(Sent { session: MAKER.into(), at: NOW - 10_000, failed: None, by_hand: false }), ..Round::new(HEAD, ReviewStage::Kept, NOW - 10_000) }],
                ..Default::default()
            },
        );
        // Finish reviews on both PR #10 and PR #11 while MAKER waits on the user (cannot take sends yet).
        for (num, t) in [(10u64, NOW), (11u64, NOW + 20_000)] {
            let b = board(vec![mine(num, HEAD)], vec![busy_maker.clone()]);
            let j = r.due(&b, &cfg, t).pop().unwrap();
            let rev_key = format!("claude:claude:rev-{num}");
            r.told(&j, Went::Started(vec![started(AUTO, &rev_key, t)]), t).unwrap();
            let done = board(vec![mine(num, HEAD)], vec![busy_maker.clone(), at(&rev_key, Status::Unread, t + 5_000)]);
            let rd = r.due(&done, &cfg, t + 6_000).pop().unwrap();
            r.told(&rd, Went::Read { review: "Bug.\n\nVerdict: request changes".into(), agent: "Codex".into() }, t + 6_000).unwrap();
            let post = r.due(&done, &cfg, t + 7_000).pop().unwrap();
            r.told(&post, Went::Kept(None), t + 8_000).unwrap();
        }
        // Now MAKER becomes Idle: both PRs are ready on the same tick, but only 1 slot remains before backstop = 2.
        let idle_maker = Session { status: Status::Idle, last_activity: NOW + 50_000, live: true, ..fixtures::session(MAKER) };
        let both = board(vec![mine(10, HEAD), mine(11, HEAD)], vec![idle_maker]);
        let batch = r.due(&both, &cfg, NOW + 51_000);
        assert_eq!(batch.len(), 1, "must not exceed backstop=2 in a single tick: {batch:?}");
        assert!(matches!(batch[0], Job::Send { .. }));
        // A second board tick while the first send is still in flight must also keep #11 deferred.
        assert!(r.due(&both, &cfg, NOW + 51_500).is_empty(), "in-flight send reservation must hold across ticks");
        // The deferred PR was not prematurely annotated before the first send settled.
        assert_eq!(r.store.prs["o/r#11"].rounds[0].note, None);
        // Once the first send succeeds, the next tick caps #11, annotates it, and notifies MAKER once.
        r.told(&batch[0], Went::Sent(MAKER.into()), NOW + 52_000).unwrap();
        let held = r.due(&both, &cfg, NOW + 53_000);
        assert_eq!(kinds(&held), [format!("held 11 1111111 (2) to {MAKER}")]);
        assert!(r.store.prs["o/r#11"].rounds[0].note.as_deref().is_some_and(|n| n.contains("Automatic handback paused after 2 consecutive review handbacks")));
        r.told(&held[0], Went::Sent(MAKER.into()), NOW + 53_500).unwrap();
        assert!(r.due(&both, &cfg, NOW + 54_000).is_empty(), "held notice must not repeat on subsequent ticks");
    }

    #[test]
    fn own_comment_only_review_skips_verify_when_send_comments_is_off() {
        let mut r = Reviewer::default();
        let cfg = ReviewsCfg { verify: true, own: crate::config::OwnReviewsCfg { auto: true, send_comments: false, ..Default::default() }, ..ReviewsCfg::default() };
        let maker = Session { status: Status::Idle, last_activity: NOW, live: true, ..fixtures::session(MAKER) };
        let b = board(vec![mine(7, HEAD)], vec![maker.clone()]);
        let j = r.due(&b, &cfg, NOW).pop().unwrap();
        r.told(&j, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let done = board(vec![mine(7, HEAD)], vec![maker, session(Status::Unread, NOW + 10_000)]);
        read(&mut r, &done, &cfg, NOW + 11_000, "Small suggestion.\n\nVerdict: comment", "Codex");
        // Goes straight to Job::Post without spending a Job::Verify pass.
        let next_job = r.due(&done, &cfg, NOW + 12_000).pop().unwrap();
        assert!(matches!(next_job, Job::Post { .. }), "expected Post without Verify, got {next_job:?}");
    }

    #[test]
    fn stale_queued_reviews_evicts_on_same_tick_due_starts_new_review_unless_sending_by_hand() {
        let mut r = Reviewer::default();
        let cfg = own();
        let maker = Session { status: Status::Idle, last_activity: NOW, live: true, ..fixtures::session(MAKER) };
        let b1 = board(vec![mine(7, HEAD)], vec![maker.clone()]);
        let j = r.due(&b1, &cfg, NOW).pop().unwrap();
        r.told(&j, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let done = board(vec![mine(7, HEAD)], vec![maker.clone(), session(Status::Unread, NOW + 10_000)]);
        read(&mut r, &done, &cfg, NOW + 11_000, "Bug.\n\nVerdict: request changes", "Codex");
        let post = r.due(&done, &cfg, NOW + 12_000).pop().unwrap();
        r.told(&post, Went::Kept(None), NOW + 13_000).unwrap();
        let send = r.due(&done, &cfg, NOW + 14_000).pop().unwrap();
        assert!(matches!(send, Job::Send { by_hand: false, .. }));
        r.told(&send, Went::Sent(MAKER.into()), NOW + 15_000).unwrap();

        let queued = vec![("https://github.com/o/r/pull/7".to_string(), short(HEAD).to_string())];
        assert!(r.stale_queued_reviews(&done, &queued).is_empty(), "current commit is not stale");

        // PR advances to NEXT; `due` starts a new `Job::Review` (putting o/r#7 into `busy`),
        // yet `stale_queued_reviews` on the same tick still flags HEAD as stale immediately.
        let b2 = board(vec![mine(7, NEXT)], vec![maker]);
        let _ = r.due(&b2, &cfg, NOW + 20_000);
        let jobs = r.due(&b2, &cfg, NOW + 20_000 + QUIET_MS);
        assert!(matches!(jobs.as_slice(), [Job::Review { head, .. }] if head == NEXT), "{jobs:?}");
        assert!(r.busy.contains("o/r#7"));
        assert!(r.stale_queued_reviews(&b2, &queued).contains(&queued[0]), "new Job::Review in `busy` must not block evicting stale queued review");

        // An in-flight manual `send_now` (`sending_by_hand`) does protect it from eviction.
        r.sending_by_hand.insert("o/r#7".into());
        assert!(r.stale_queued_reviews(&b2, &queued).is_empty());
    }

    #[test]
    fn backup_waits_for_higher_ranked_peer_with_stale_draft_or_unrequested_card() {
        let theirs = Some(("Studio".to_string(), None));

        // 1. Draft -> Ready transition: requested hours ago while Draft, marked Ready 15 s ago.
        //    Studio still lists it as Draft with `would: false` until its next 60 s GitHub poll.
        let ready = PrItem { state: PrState::Open, review_requested: true, requested_at: Some(NOW - 3 * 60 * 60_000), updated_at: NOW - 15_000, ..pr(7, HEAD) };
        let studio_draft = studio(Rank::First, vec![(PrItem { state: PrState::Draft, ..ready.clone() }, false, None)]);
        assert_eq!(named(reviewer(&ready, None, true, &machines(Rank::Backup, vec![studio_draft.clone()]), NOW)), theirs, "backup waits while peer still sees Draft");
        // Once Studio catches up to Open and still says `would: false` (e.g. reviews off / no checkout), backup takes it immediately.
        let studio_opted_out = studio(Rank::First, vec![(ready.clone(), false, None)]);
        assert_eq!(named(reviewer(&ready, None, true, &machines(Rank::Backup, vec![studio_opted_out]), NOW)), None);
        // If Studio never updates, backup takes over after LISTS_WITHIN_MS from when it became Ready.
        assert_eq!(named(reviewer(&ready, None, true, &machines(Rank::Backup, vec![studio_draft.clone()]), NOW - 15_000 + LISTS_WITHIN_MS)), None);
        // First never waits for Backup.
        let backup_draft = Machine { rank: Rank::Backup, ..studio_draft };
        assert_eq!(named(reviewer(&ready, None, true, &machines(Rank::First, vec![backup_draft]), NOW)), None);

        // 2. Open, unrequested -> ReviewRequested 20 s ago: Studio still lists it with `review_requested: false, would: false`.
        let newly_requested = PrItem { state: PrState::Open, review_requested: true, requested_at: Some(NOW - 20_000), updated_at: NOW - 20_000, ..pr(7, HEAD) };
        let studio_unrequested = studio(Rank::First, vec![(PrItem { review_requested: false, requested_at: None, ..newly_requested.clone() }, false, None)]);
        assert_eq!(named(reviewer(&newly_requested, None, true, &machines(Rank::Backup, vec![studio_unrequested.clone()]), NOW)), theirs, "backup waits while peer still sees !review_requested");
        assert_eq!(named(reviewer(&newly_requested, None, true, &machines(Rank::Backup, vec![studio_unrequested]), NOW - 20_000 + LISTS_WITHIN_MS)), None);

        // 3. Peer already saw PR merged (`!c.state.is_open()`) or already tried (`Failed`) this commit: never wait.
        let studio_merged = studio(Rank::First, vec![(PrItem { state: PrState::Merged, merged_at: Some(NOW - 5_000), review_requested: false, ..newly_requested.clone() }, false, None)]);
        assert_eq!(named(reviewer(&newly_requested, None, true, &machines(Rank::Backup, vec![studio_merged]), NOW)), None);
        let studio_tried = studio(Rank::First, vec![(PrItem { state: PrState::Draft, ..ready.clone() }, false, round("failed", HEAD, NOW - 10_000))]);
        assert_eq!(named(reviewer(&ready, None, true, &machines(Rank::Backup, vec![studio_tried]), NOW)), None);

        // 4. Own PR moving Draft -> Ready: backup waits while higher-ranked peer still sees Draft.
        let own_ready = PrItem { state: PrState::Open, updated_at: NOW - 15_000, requested_at: None, ..mine(7, HEAD) };
        let studio_own_draft = studio(Rank::First, vec![(PrItem { state: PrState::Draft, ..own_ready.clone() }, false, None)]);
        assert_eq!(named(reviewer(&own_ready, None, true, &machines(Rank::Backup, vec![studio_own_draft]), NOW)), theirs);
    }

    #[test]
    fn backup_waits_while_peer_is_still_loading_prs_and_takes_over_after_take_over_ms() {
        let old_pr = PrItem { requested_at: Some(NOW - LISTS_WITHIN_MS - 60_000), updated_at: NOW - LISTS_WITHIN_MS - 60_000, ..pr(7, HEAD) };
        let loading_studio = Machine { prs_loading: true, ..studio(Rank::First, vec![]) };
        // PR is older than LISTS_WITHIN_MS, yet Studio is still completing its first GitHub poll.
        assert_eq!(named(reviewer(&old_pr, None, true, &machines(Rank::Backup, vec![loading_studio.clone()]), NOW)), Some(("Studio".into(), None)));
        // Once Studio finishes loading with no card for the PR, backup takes it immediately.
        let loaded_empty = Machine { prs_loading: false, ..loading_studio.clone() };
        assert_eq!(named(reviewer(&old_pr, None, true, &machines(Rank::Backup, vec![loaded_empty]), NOW)), None);
        // Even if `prs_loading` stayed stuck, TAKE_OVER_MS still hands off to the backup.
        assert_eq!(named(reviewer(&old_pr, None, true, &machines(Rank::Backup, vec![loading_studio]), NOW - LISTS_WITHIN_MS - 60_000 + TAKE_OVER_MS)), None);
    }

    #[test]
    fn posted_already_round_marks_commit_done_without_claiming_stickiness() {
        // Studio actually reviewed HEAD at NOW - 600_000; Backup discovered Studio's comment later
        // via `posted_already` (`parts: []`, `comment: Some(url)` at NOW - 300_000).
        let mut r_backup = Reviewer::default();
        let p_head = pr(7, HEAD);
        let job = Job::Review { pr: p_head.clone(), head: HEAD.into(), since: None, prev_diff_hash: None, seat: named_seat("", "", "", None), by_hand: false };
        r_backup.told(&job, Went::Posted("https://github.com/o/r/pull/7#issuecomment-1".into()), NOW - 300_000).unwrap();

        // On HEAD itself, the round still records Done so nobody re-reviews HEAD.
        let said_head = shared_review(r_backup.store.prs.get("o/r#7"), HEAD, true);
        assert_eq!(said_head.round.as_ref().map(|c| c.state), Some(ClaimState::Done));
        assert_eq!(said_head.last_done, None, "posted_already round ran no reviewer here and must not claim stickiness");

        // When NEXT arrives, Studio remains sticky (its real review at NOW - 600_000 beats None) on both machines.
        let p_next = pr(7, NEXT);
        let studio_real = reviews(vec![Round {
            parts: vec![Part { state: PartState::Done, review: Some("LGTM\nVerdict: approve".into()), ..started(AUTO, S, NOW - 610_000) }],
            comment: Some("https://github.com/o/r/pull/7#issuecomment-1".into()),
            ..Round::new(HEAD, ReviewStage::Posted, NOW - 600_000)
        }]);
        assert_eq!(whose(LAPTOP, Rank::Backup, &r_backup.store, vec![seen(STUDIO, "Studio", Rank::First, &studio_real, &p_next)], &p_next), Some("Studio".into()));
        assert_eq!(whose(STUDIO, Rank::First, &studio_real, vec![seen(LAPTOP, "Laptop", Rank::Backup, &r_backup.store, &p_next)], &p_next), None);
    }

    #[test]
    fn still_for_review_rejects_elsewhere_and_stale_board_does_not_abort_new_round() {
        let mut cfg = Config::default();
        cfg.reviews = on();
        let lanes = || vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![session(Status::Working, NOW)]) }];
        let fresh = PrItem { requested_at: Some(NOW - 900_000), updated_at: NOW - 900_000, ..pr(7, HEAD) };
        let studio_first = studio(Rank::First, vec![(fresh.clone(), true, round("reviewing", HEAD, NOW - 600_000))]);

        // 1. `still_for_review` bails on automatic rounds once another machine claims the PR, but
        //    still permits explicit `by_hand` reviews.
        let mut prs = vec![fresh.clone()];
        apply(&mut prs, &Store::default(), &cfg.reviews, &Default::default(), &Default::default(), &lanes(), &machines(Rank::Backup, vec![studio_first.clone()]), NOW);
        assert_eq!(prs[0].auto_review.as_ref().and_then(|a| a.machine.as_deref()), Some("Studio"));
        let claimed_board = Board { prs, lanes: lanes(), github_login: Some("gwen".into()), machines: std::sync::Arc::new(machines(Rank::Backup, vec![studio_first.clone()])), ..Board::default() };
        assert!(execute::still_for_review(&claimed_board, &cfg, &fresh.key, HEAD, false, NOW).is_none());
        assert!(execute::still_for_review(&claimed_board, &cfg, &fresh.key, HEAD, true, NOW).is_some());

        // 2. A stale board composed before `engine.reviewed()` reloaded the newly recorded round
        //    (`pr.shared_review.round == None`) must not abort the round as ELSEWHERE.
        let mut r = Reviewer::default();
        let mut solo_prs = vec![fresh.clone()];
        apply(&mut solo_prs, &r.store, &cfg.reviews, &Default::default(), &Default::default(), &lanes(), &Machines::default(), NOW - 1_000);
        let solo_board = Board { prs: solo_prs, lanes: lanes(), github_login: Some("gwen".into()), ..Board::default() };
        let start = r.due(&solo_board, &cfg.reviews, NOW - 1_000).pop().unwrap();
        r.told(&start, Went::Started(vec![started(AUTO, S, NOW - 500)]), NOW).unwrap();
        // Feed `claimed_board` (which has `shared_review.round == None`, as if composed before `reviewed()`):
        assert!(r.due(&claimed_board, &cfg.reviews, NOW - 10).is_empty(), "stale board without our UnderWay claim must not abort round");
        assert_eq!(r.store.prs["o/r#7"].rounds.last().unwrap().stage, ReviewStage::Reviewing);

        // Once the board IS composed with our round recorded, Studio's earlier UnderWay still wins
        // cleanly, ends our round ELSEWHERE, emits Job::Cancel, and keeps `t.sessions` for reuse.
        let mut fresh_prs = vec![fresh.clone()];
        apply(&mut fresh_prs, &r.store, &cfg.reviews, &Default::default(), &Default::default(), &lanes(), &machines(Rank::Backup, vec![studio_first]), NOW + 50);
        let fresh_board = Board { prs: fresh_prs, lanes: lanes(), github_login: Some("gwen".into()), ..Board::default() };
        let jobs = r.due(&fresh_board, &cfg.reviews, NOW + 50);
        assert_eq!(kinds(&jobs), [format!("cancel o/r#7 {S}")]);
        let round_after = r.store.prs["o/r#7"].rounds.last().unwrap();
        assert_eq!((round_after.stage, round_after.note.as_deref()), (ReviewStage::Failed, Some(ELSEWHERE)));
        assert_eq!(r.store.prs["o/r#7"].sessions.get(AUTO).map(String::as_str), Some(S), "session remains kept for the PR's next round");
        // Next round (`seat_in`) still reuses the cancelled session (not treated as errored).
        let idle_board = Board { lanes: vec![Lane { repo_slug: Some("o/r".into()), ..fixtures::lane("/r", vec![session(Status::Idle, NOW + 100)]) }], ..Board::default() };
        assert_eq!(seat_in(&cfg.reviews, r.store.prs.get("o/r#7"), &idle_board, &pr(7, NEXT), NOW + 200).session.as_deref(), Some(S));

        // 3. A manual (`by_hand: true`) round never gives way or emits Job::Cancel.
        let mut manual = Reviewer::default();
        let manual_job = Job::Review { pr: fresh.clone(), head: HEAD.into(), since: None, prev_diff_hash: None, seat: named_seat("", "", "", None), by_hand: true };
        manual.told(&manual_job, Went::Started(vec![started(AUTO, S, NOW - 500)]), NOW).unwrap();
        let mut manual_prs = vec![fresh];
        apply(&mut manual_prs, &manual.store, &cfg.reviews, &Default::default(), &Default::default(), &lanes(), &machines(Rank::Backup, vec![studio(Rank::First, vec![(pr(7, HEAD), true, round("reviewing", HEAD, NOW - 600_000))])]), NOW + 50);
        let manual_board = Board { prs: manual_prs, lanes: lanes(), github_login: Some("gwen".into()), ..Board::default() };
        assert!(manual.due(&manual_board, &cfg.reviews, NOW + 50).is_empty());
        assert_eq!(manual.store.prs["o/r#7"].rounds.last().unwrap().stage, ReviewStage::Reviewing);
    }

    #[test]
    fn cancel_guards_protect_taken_up_user_prompted_and_moved_on_sessions() {
        let lane = fixtures::lane("/northwind/app", vec![]);
        let asked_at = NOW;
        let max_since = NOW + 2_000;
        let review_session = || Session {
            status: Status::Working,
            live: true,
            last_prompt: Some("Review pull request #7 in northwind/app, “Fix queue” (https://github.com/northwind/app/pull/7)".into()),
            last_prompt_at: asked_at + 500,
            input_at: Some(asked_at + 500),
            helper: Some(crate::model::Helper { pr: Some("northwind/app#7".into()), yours: false, ..Default::default() }),
            ..fixtures::session(S)
        };

        // Unattended automatic review turn for this PR: allowed.
        let ok = review_session();
        assert!(execute::can_cancel_review_on_board(&lane, &ok, "northwind/app#7"));
        assert!(execute::can_cancel_non_hosted(&lane, &ok, "northwind/app#7", asked_at, max_since));

        // Follow-up review prompt (`again_prompt`) and `CARRY_ON`, both stripped past Codealong's
        // header (as Claude/Codex/OpenCode readers store `last_prompt`, leaving `last_prompt_at`
        // at round 1 while updating `input_at`) and with the header attached: allowed.
        let followup_stripped = Session {
            last_prompt: Some("#7 “Fix queue” has new commits since you reviewed 1111111: it's at 2222222 now.".into()),
            last_prompt_at: asked_at - 3_600_000,
            input_at: Some(asked_at + 500),
            ..review_session()
        };
        assert!(execute::can_cancel_non_hosted(&lane, &followup_stripped, "northwind/app#7", asked_at, max_since));
        let followup = Session { last_prompt: Some(crate::send::by_codealong("#7 “Fix queue” has new commits since you reviewed 1111111: it's at 2222222 now.")), ..review_session() };
        assert!(execute::can_cancel_non_hosted(&lane, &followup, "northwind/app#7", asked_at, max_since));
        let carry = Session { last_prompt: Some(crate::start::CARRY_ON.into()), last_prompt_at: asked_at - 3_600_000, input_at: Some(asked_at + 500), ..review_session() };
        assert!(execute::can_cancel_non_hosted(&lane, &carry, "northwind/app#7", asked_at, max_since));

        // Taken up (`yours: true`) or made own (`helper: None`) or helper of a different PR: refused.
        let mut yours = review_session();
        yours.helper.as_mut().unwrap().yours = true;
        assert!(!execute::can_cancel_review_on_board(&lane, &yours, "northwind/app#7"));
        assert!(!execute::can_cancel_review_on_board(&lane, &Session { helper: None, ..review_session() }, "northwind/app#7"));
        let mut other_pr = review_session();
        other_pr.helper.as_mut().unwrap().pr = Some("northwind/app#8".into());
        assert!(!execute::can_cancel_review_on_board(&lane, &other_pr, "northwind/app#7"));

        // Queued user/follow-up message, user-typed prompt (even mentioning `#7`), out-loud/given words, or another PR's follow-up: refused.
        let mut queued = review_session();
        queued.queued.push(crate::model::QueuedMessage { id: "q1".into(), text: "Also check tests".into(), at: asked_at + 1_000, said: None, from: None, from_key: None, from_side: None, fyi: false, own: None });
        assert!(!execute::can_cancel_review_on_board(&lane, &queued, "northwind/app#7"));
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { last_prompt: Some("Actually refactor the auth module".into()), ..review_session() }, "northwind/app#7", asked_at, max_since));
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { last_prompt: Some("#7 looks wrong, check auth".into()), ..review_session() }, "northwind/app#7", asked_at, max_since));
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { last_prompt: Some(crate::glance::out_loud("Review pull request #7 in northwind/app,")), ..review_session() }, "northwind/app#7", asked_at, max_since));
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { last_prompt: Some(crate::send::by_codealong("#8 “Other” has new commits")), ..review_session() }, "northwind/app#7", asked_at, max_since));
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { last_prompt: None, ..review_session() }, "northwind/app#7", asked_at, max_since));

        // Later external input (`input_at`), later turn (`last_prompt_at`), or ended turn: refused.
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { input_at: Some(max_since + 120_000), ..review_session() }, "northwind/app#7", asked_at, max_since));
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { last_prompt_at: max_since + 120_000, ..review_session() }, "northwind/app#7", asked_at, max_since));
        assert!(!execute::can_cancel_non_hosted(&lane, &Session { status: Status::Idle, ..review_session() }, "northwind/app#7", asked_at, max_since));
    }

    #[test]
    fn follow_up_push_schedules_wake_and_starts_after_quiet_ms_without_another_board() {
        let mut r = Reviewer::default();
        let cfg = on();
        let b1 = Board { rev: 1, ..board(vec![pr(7, HEAD)], vec![]) };
        let j1 = r.due(&b1, &cfg, NOW).pop().unwrap();
        r.told(&j1, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let done_b = Board { rev: 2, ..board(vec![pr(7, HEAD)], vec![session(Status::Idle, NOW + 1_000)]) };
        read(&mut r, &done_b, &cfg, NOW + 2_000, "Looks good.\nVerdict: approve", "Claude Code");
        let post = r.due(&done_b, &cfg, NOW + 2_000).pop().unwrap();
        r.told(&post, Went::Posted("https://github.com/o/r/pull/7#issuecomment-1".into()), NOW + 2_500).unwrap();

        // A new commit arrives on board rev 3: quiet wait defers the follow-up and schedules a wake.
        let pushed_at = NOW + 10_000;
        let b3 = Board { rev: 3, ..board(vec![pr(7, "2222222")], vec![session(Status::Idle, NOW + 1_000)]) };
        assert!(r.due(&b3, &cfg, pushed_at).is_empty());
        let wake_at = r.wake().expect("quiet wait must schedule a wake");
        assert_eq!(wake_at, pushed_at + QUIET_MS);

        // When the wake fires at `wake_at` with the exact same board (no further publish), the
        // follow-up round starts immediately.
        let (due, next) = r.woke(wake_at, &b3, &cfg, wake_at);
        assert!(matches!(due.as_slice(), [Job::Review { head, .. }] if head == "2222222"), "{due:?}");
        assert_eq!(next, None);
    }

    #[test]
    fn next_at_retry_schedules_wake_and_retries_without_another_board() {
        let mut r = Reviewer::default();
        let cfg = on();
        let b1 = Board { rev: 1, ..board(vec![pr(7, HEAD)], vec![]) };
        let j1 = r.due(&b1, &cfg, NOW).pop().unwrap();
        r.told(&j1, Went::Started(vec![started(AUTO, S, NOW)]), NOW).unwrap();
        let b2 = Board { rev: 2, ..board(vec![pr(7, HEAD)], vec![session(Status::Idle, NOW + 1_000)]) };

        // Read returning `NotYet` records `next_at` and schedules a wake without needing another board.
        let read_job = r.due(&b2, &cfg, NOW + 2_000).pop().unwrap();
        assert!(matches!(read_job, Job::Read { .. }));
        r.told(&read_job, Went::NotYet, NOW + 2_500).unwrap();
        let wake1 = r.wake().expect("NotYet must schedule a retry wake");
        assert_eq!(wake1, NOW + 2_500 + RETRY_MS);
        let (due1, _) = r.woke(wake1, &b2, &cfg, wake1);
        assert!(matches!(due1.as_slice(), [Job::Read { .. }]), "{due1:?}");
        r.told(&due1[0], Went::Read { review: "Summary.\nVerdict: comment".into(), agent: "Claude Code".into() }, wake1 + 100).unwrap();

        // Post failing with `PostFailed` also schedules a wake and retries on the same board.
        let post_job = r.due(&b2, &cfg, wake1 + 200).pop().unwrap();
        assert!(matches!(post_job, Job::Post { .. }));
        assert!(r.told(&post_job, Went::PostFailed("502".into()), wake1 + 300).is_err());
        let wake2 = r.wake().expect("PostFailed must schedule a retry wake");
        assert_eq!(wake2, wake1 + 300 + RETRY_MS);
        let (due2, _) = r.woke(wake2, &b2, &cfg, wake2);
        assert!(matches!(due2.as_slice(), [Job::Post { .. }]), "{due2:?}");
    }
}
