//! Pull requests as one device tells another of them: the Mac's PR list (its PRs view, cut down to a
//! card each), a PR's detail as its PR panel shows it, and its merge box. A Mac reads all of them
//! from GitHub through `gh`, signed in as you; a phone has no GitHub of its own, so it asks a Mac
//! (`api::PR_DETAIL`, `PR_MERGE_BOX`, `PR_REVIEW`, `PR_MERGE`, `PR_SNOOZE`).
//!
//! The engine keeps its own types for these (model.rs `PrItem`, github.rs `PrDetail`, prmerge.rs
//! `MergeBox` and `Op`), which it writes to its windows. What goes between devices is written here,
//! in the same shape, and the engine's tests read what it sends into these types, so the two can't
//! drift apart.

use serde::{Deserialize, Serialize};

use crate::bots::PrBot;
use crate::model::{Checks, Merge, PrLabel, PrState, SnoozeWake};

/// A PR on a device's board, for a linked device's PR list: open ones, and ones merged or closed in
/// the last day. Only devices that say they know PRs (`proto::PRS`) are sent them (`FeedMsg::prs`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrCard {
    /// `owner/name#number`, as the requests about it name it with `repo` and `number`.
    pub key: String,
    /// `owner/name`.
    pub repo: String,
    /// The project its repo is in on the sending device.
    pub project: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PrState,
    pub author: Option<String>,
    /// You opened it.
    #[serde(default)]
    pub mine: bool,
    /// Your review is asked for, and it isn't snoozed or held by Codealong's own review of it: it
    /// waits on you, as the Mac's Review requested and its notch count it.
    #[serde(default)]
    pub waits: bool,
    /// It's yours to merge and waits on you for that (the engine's `PrItem::waits_on_merge`): GitHub
    /// would merge it now, nothing else brings it to you, and you haven't snoozed it. Missing from
    /// machines before 0.63.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_to_merge: bool,
    /// Its review goes ahead of everything else that waits on you, as `[pull_requests]
    /// reviews_first` has it for its repo there. Missing from machines before 0.63.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_first: bool,
    /// Your review is asked for, snoozed or not.
    #[serde(default)]
    pub review_requested: bool,
    /// Who asked for your review, when GitHub says.
    #[serde(default)]
    pub requested_by: Option<String>,
    /// When your review was last asked for.
    #[serde(default)]
    pub requested_at: Option<i64>,
    /// You snoozed your review until then.
    #[serde(default)]
    pub snoozed_until: Option<i64>,
    /// What wakes the review snooze early before `snoozed_until`, when snoozed until an event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_wake: Option<SnoozeWake>,
    /// Pinned on the sending device.
    #[serde(default)]
    pub pinned: bool,
    pub head: String,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub checks: Checks,
    #[serde(default)]
    pub merge: Merge,
    #[serde(default)]
    pub additions: u64,
    #[serde(default)]
    pub deletions: u64,
    #[serde(default)]
    pub changed_files: u64,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub merged_at: Option<i64>,
    #[serde(default)]
    pub closed_at: Option<i64>,
    /// The sessions that worked on it, by their keys on the sending device.
    #[serde(default)]
    pub sessions: Vec<String>,
    /// The worktree each of `sessions` is listed under on the sending device, in their order: its
    /// own, or the one on the PR's branch it made or worked in, where it's a visitor, which lends
    /// the PR none of its status. Missing from Macs before 2026-10-29.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session_lanes: Vec<String>,
    /// The sessions listed on it only through a helper of theirs while it's open (the engine's
    /// `PrSession::via_helper`): the conversation or bot a helper that worked on it reports to, by
    /// key on the sending device, so it shows the PR here as it does there. Kept out of `sessions`,
    /// which a Mac from before takes as at work on the PR whenever the session works. Missing from
    /// Macs before 2026-12-17.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_parents: Vec<String>,
    /// The worktree each of `helper_parents` is listed under on the sending device, in their order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_parent_lanes: Vec<String>,
    /// Its primary session on the sending device, of `sessions`: the one that device's nudges tell
    /// (the engine's board.rs `pr_primary`). Missing from machines before 2026-10-29.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
    /// Why `primary` is the one it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_by: Option<PrimaryBy>,
    /// Its labels on GitHub, in the order of their names. Missing from Macs before 2026-10-17.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<PrLabel>,
    /// Where Codealong's own review of it stands on the sending device, once it's had one. Missing
    /// from Macs before 2026-10-16.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_review: Option<AutoReview>,
    /// What the sending machine's automatic reviews of it come to, for your other machines.
    /// Missing from machines before 2026-10-22, which share no reviews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_review: Option<SharedReview>,
    /// Whose move it is, where that says more than its review state (the engine's board.rs
    /// `turn_of`): a request for changes GitHub keeps after its fixes are in, or an author who
    /// answered your review. Missing from Macs before 2026-10-23.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<Turn>,
    /// The bot it's with on the sending device, which alone asks you about it there. None for a PR
    /// that's no bot's, and from machines before 0.66.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<PrBot>,
    /// What it asks you on the sending device, for your phone to show over its box as the windows do
    /// there, less what you answered or put away: its reviewer's questions with the answers it
    /// suggests, or which bot asks you. Your other computers work theirs out from
    /// `SharedReview::asks`. None where it asks nothing, for another computer where a boundary keeps
    /// the words in, and from machines before `proto::PHONE_ASKS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<PrAsked>,
}

/// What a machine's automatic reviews of a PR come to, for your other machines: which of them
/// reviews it (the engine's autoreview.rs `reviewer_of`, which weighs a machine's own the same
/// way), and whether it waits on you again (`brought_back`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(rename_all = "camelCase", default)]
pub struct SharedReview {
    /// It reviews the PR by itself when that's its to do: its reviews are on for it, and it has a
    /// checkout of its repo.
    pub would: bool,
    /// Its latest round of the commit the PR is at, as it has the PR.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<Claim>,
    /// When its latest review of the PR that got done ended: the machine whose ended last keeps
    /// the PR.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_done: Option<i64>,
    /// The latest review it submitted for you by itself (`[reviews] submit`), which brings the PR
    /// back to wait on you once commits come after it; none when the latest was submitted from the
    /// PR's box, which was yours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<Submitted>,
    /// A PR of yours whose primary session is on it, which it wants reviewed (`[reviews.own]`):
    /// it keeps the review another machine of yours writes of it (`handed`) and hands it to that
    /// session. False from machines before 2026-11-21, which review their own PRs themselves.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub owner: bool,
    /// Its latest review of a PR of yours that another machine owns, for that machine to keep.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handed: Option<HandedReview>,
    /// What someone else's PR asks you, as its latest review of it found, with the answers that
    /// review suggests: every machine of yours shows them, whichever reviewed the PR. None from
    /// machines before 2026-12-28.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asks: Option<PrQuestions>,
}

/// What someone else's PR asks you, as an agent's review of it for you found (the engine's
/// autoreview/questions.rs).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrQuestions {
    /// When the review that found them began: what it read of the PR's discussion is from then.
    pub from: i64,
    /// When that review was done.
    pub at: i64,
    /// Who suggests the answers: the reviewer's harness, and its model where that's known.
    pub agent: String,
    /// The session that wrote them, by its key, on the machine it ran on: whose words they are, for
    /// what a boundary group keeps in. No other device is told it, so there nothing says whose.
    #[serde(skip)]
    pub session: Option<String>,
    pub questions: Vec<PrQuestion>,
}

/// Questions an agent puts to a teammate about a PR, each with answers to pick
/// (`codealong team ask --file`): what its message carries beside the words an older build shows.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AskCard {
    /// What the questions have in common, over them: Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub text: Option<String>,
    /// The day its answers are needed by, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub by: Option<String>,
    /// Each choice's `recommended` is the asking agent's word.
    pub questions: Vec<PrQuestion>,
}

/// An answer to one of them, for the agent that asked.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AskAnswer {
    /// The question, in its own words.
    pub question: String,
    /// The label of the choice picked, or their own words.
    pub answer: String,
}

/// A question a PR asks you. Its choices are the answers suggested, the one its reviewer would
/// pick marked `Choice::recommended`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrQuestion {
    pub question: crate::api::Question,
    /// What each choice says on the PR as your reply, in the choices' order.
    pub replies: Vec<String>,
    /// What its reviewer couldn't check that the answer rests on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub unchecked: Option<String>,
    /// When it was first asked in these words: the start of the earliest review in a row that
    /// lists it so. What you were asked about the PR since then can have been this.
    #[serde(default)]
    pub since: i64,
}

/// What a PR asks you that nothing has answered yet, with answers suggested, over its box
/// (the engine's board/asked.rs), as the windows and your phone (`PrCard::asked`) have it: in the
/// card of a bot of yours that asks you about it, else a teammate's agent's (`from`), else in the
/// words of the agent that reviewed it for you (autoreview/questions.rs).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrAsked {
    /// How many questions there are.
    pub count: usize,
    /// Since when they wait.
    pub at: i64,
    /// The reviewer's, with its suggested answers: none where a bot's card asks (`bot`), whose
    /// questions are its own (`bots::Item::asks`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<PrQuestion>,
    /// Who suggests `questions`' answers, as `PrQuestions::agent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub agent: Option<String>,
    /// The session that wrote `questions`, by its key, whose boundary group keeps them in
    /// (boundary.rs `veil_drafts`); none for one on another machine of yours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub session: Option<String>,
    /// The teammate's agent that asks, where `questions` are its card's (`AskCard`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub from: Option<AskedBy>,
    /// The bot of yours that asks you, or that has them to ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub bot: Option<AskingBot>,
}

/// A teammate's agent that asks you about a PR with a card (`PrAsked::from`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AskedBy {
    /// Its message, by the engine's `TeamAsk::id`, and who it is in words (`TeamAsk::asker`).
    pub id: String,
    pub name: String,
    /// The project whose team it was asked in.
    pub project: String,
    /// What it says over its questions, and the day it needs the answers by (`AskCard`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub by: Option<String>,
}

/// The bot of yours that asks you what a PR does (`PrAsked::bot`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AskingBot {
    /// By its id, and its name.
    pub id: String,
    pub name: String,
    /// It hasn't asked yet: it was told of the questions, and has a while to put them to you
    /// itself (pranswers.rs) before the reviewer's words do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub preparing: bool,
}

/// A review a machine wrote of a PR of yours for the machine that owns it (`SharedReview::owner`),
/// whole, as its agent wrote it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HandedReview {
    /// The commit it reviewed.
    pub head: String,
    /// Who wrote it: its harness, and its model where that's known.
    pub agent: String,
    /// Its agent's last message: the review, its comments on lines and its verdict.
    pub review: String,
    /// When it was done.
    pub at: i64,
}

/// A machine's round of a commit, as your machines weigh it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub head: String,
    pub state: ClaimState,
    /// When it began, or ended once it has.
    pub at: i64,
    /// Latest author reply its prompt included; zero when there was none, or the start time for
    /// rounds recorded before replies were tracked. Older peers leave this out, so their claim's
    /// time is the best boundary they provide. Retire that fallback once every linked Mac reads
    /// feed::READS >= 47.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub reply_at: Option<i64>,
    /// Whether a `Done` claim wrote a review (`Posted`, `Drafted`, `Kept`) rather than skipping it
    /// (`Skipped`): kept on the claim so another machine taking over an author's reply still gets
    /// that context after this machine's `auto_review` card switches to the peer. Older peers leave
    /// this out, so callers fall back to `auto_review`. Retire that fallback once every linked Mac
    /// reads feed::READS >= 49.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub written: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum ClaimState {
    /// Its review got done: posted, drafted, kept, or passed on.
    Done,
    UnderWay,
    /// It didn't get done, and its machine doesn't try the commit again by itself.
    Failed,
    /// It ended for another machine's round of the commit, and holds nothing.
    GaveWay,
    /// One a later version names.
    #[serde(other)]
    Other,
}

/// A review Codealong submitted for you by itself: of which commit, as what, and when.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Submitted {
    pub head: String,
    pub verdict: Verdict,
    pub at: i64,
}

/// The latest round of Codealong's automatic review of a PR (the engine's autoreview.rs), as the
/// line over a PR's review box says it: the engine's `AutoReview` cut down, in the same shape.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PeerAutoReview"))]
#[serde(rename_all = "camelCase")]
pub struct AutoReview {
    pub stage: ReviewStage,
    /// The commit it reviews, as GitHub names it.
    pub head: String,
    /// What its agent would do with the PR, which the review box suggests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggests: Option<Verdict>,
    /// What its review was submitted as yours as (`[reviews] submit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<Verdict>,
    /// When the round began, or ended once it has: the latest round of a PR among your machines
    /// says which of them goes on reviewing it. 0 from machines before 2026-10-22.
    #[serde(default)]
    pub at: i64,
    /// The commit the agent's latest written review approved, while someone else's PR still waits
    /// on your review (the engine's `AutoReview::approves`): your sign-off is what's asked once
    /// it's the PR's commit, and one of an earlier commit is what the agent made of it while it
    /// reviews the commits since (the Mac's prStatus.ts `agentApproves`, `approvedBefore`). None
    /// from Macs before 2026-11-09.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approves: Option<String>,
    /// Its review of the PR's commit isn't done, so the PR is held out of what waits on you until
    /// it is (the engine's `AutoReview::holds`). False from Macs before 2026-11-09.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds: bool,
}

/// Where a round of the automatic review stands.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PeerReviewStage"))]
#[serde(rename_all = "lowercase")]
pub enum ReviewStage {
    /// Its commit is to be reviewed, and no session has started on it yet.
    Queued,
    Reviewing,
    /// Reviewed, and posted on the PR as a comment.
    Posted,
    /// Reviewed, and put in a draft review on your account, for you to finish.
    Drafted,
    /// Reviewed, and left in its session: its Mac's settings say not to post.
    Kept,
    /// Its agent said it couldn't review it.
    Skipped,
    /// It didn't get done.
    Failed,
    /// One a later version names.
    #[serde(other)]
    Other,
}

/// Why a PR's primary session is the one it is (the engine's board.rs `pr_primary`, which makes
/// these).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PrimaryBy {
    /// It was picked (`codealong pr nudge --session`, the PR's menu).
    Picked,
    /// It pushed to the PR's branch more often than the session that opened it, or, with no
    /// session known to have opened it, more often than the rest.
    Pushed,
    /// It opened the PR, and no other session pushed to it more.
    Opened,
    /// No session's records show it opened the PR or pushed to it: it started first.
    Started,
    /// Every session that worked on it is done with, and a helper of its was among them: it
    /// started that helper, and takes the PR over from it. Machines before 2026-11-19 read it as
    /// `Other`.
    Helper,
    /// One a later version names.
    #[serde(other)]
    Other,
}

/// Whose move an open PR is, where its review state doesn't say, as the Mac's PR pill says it (the
/// engine's board.rs `turn_of`, which makes these).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub kind: TurnKind,
    /// The reviewer or the author it's about, by login.
    pub who: String,
    /// The other reviewers it holds for alike, by login.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// Since when: the push, the words or the request that made it so, where GitHub says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TurnKind {
    /// A PR of yours: a reviewer asked for changes, commits came after their last word, and nobody
    /// has said so on it. Your move.
    ReplyNeeded,
    /// A PR of yours: the reviewer who asked for changes is asked again, or was written to since
    /// they last wrote. Their move.
    RereviewAsked,
    /// A PR of yours: the reviewer who asked for changes wrote again after asking, and after
    /// anything since from you. Your move.
    ReviewerReplied,
    /// Someone else's PR you reviewed or wrote on: its author wrote since you (or your agent's
    /// review, posted as you) last did. Your move.
    AuthorReplied,
    /// Someone else's PR that `who` assigned you to after your last review of it, where GitHub
    /// doesn't ask for your review: it waits on it as a request would. Your move.
    Assigned,
    /// One a later version names.
    #[serde(other)]
    Other,
}

/// A PR's description, reviews, comments and changed files with their diffs, as the Mac's PR panel
/// shows them (`api::PR_DETAIL`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrDetail"))]
#[serde(rename_all = "camelCase", default)]
pub struct Detail {
    /// The description as written, in Markdown.
    pub body: String,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN`.
    pub mergeable: Option<String>,
    pub commits: u64,
    /// Each reviewer's standing review: their last approval or change request, else comment.
    pub reviews: Vec<Review>,
    /// Who's asked to review it and hasn't yet.
    pub requested: Vec<String>,
    /// Comments with something written in them, newest first.
    pub comments: Vec<Comment>,
    pub files: Vec<File>,
    /// More files than the first page holds.
    pub more_files: bool,
    /// Your review of it that you began and haven't submitted (an agent's, or one you started on
    /// GitHub). A review submits it, its comments and all, as GitHub's Finish your review does, so
    /// it's shown before one, and the review says which it showed (`params::PrReview::draft`).
    /// None when there's none, or GitHub couldn't say.
    pub draft: Option<Draft>,
}

/// Your review of a PR that you began and haven't submitted.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrDraft"))]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    /// Its text, without Codealong's hidden marks.
    pub body: String,
    pub url: Option<String>,
    /// Its comments on lines, the first hundred.
    pub comments: Vec<DraftComment>,
    /// How many comments it has in all.
    pub count: u64,
    /// The draft as it is now, in a word: a review sends it back, and the Mac submits the draft
    /// only while it's still this one, so nothing written or edited since goes unseen.
    pub stamp: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrDraftComment"))]
#[serde(rename_all = "camelCase", default)]
pub struct DraftComment {
    pub path: String,
    /// Its line in the file's new version; none for one on the file as a whole.
    pub line: Option<u64>,
    /// The PR's changes since have moved or changed its line.
    pub outdated: bool,
    pub body: String,
}

/// What a review did (`api::PR_REVIEW`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrReviewed"))]
#[serde(rename_all = "camelCase", default)]
pub struct Reviewed {
    /// It submitted your draft review, with this many comments.
    pub draft: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrReview"))]
#[serde(rename_all = "camelCase", default)]
pub struct Review {
    pub author: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED` or `DISMISSED`.
    pub state: String,
    pub at: Option<i64>,
    /// Given by whoever the Mac's `gh` is signed in as. Missing from Macs before 2026-10-12.
    pub mine: bool,
}

/// A comment on a PR: on its conversation, a review's own text, or the first of a thread on the
/// code.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrComment"))]
#[serde(rename_all = "camelCase", default)]
pub struct Comment {
    pub id: String,
    pub author: String,
    /// As written, in Markdown.
    pub body: String,
    pub at: Option<i64>,
    pub url: Option<String>,
    /// The file a thread on the code is about.
    pub path: Option<String>,
    /// A thread on the code: its line in the file's new version, or the old one's when `before`,
    /// none for one on the whole file or one the PR's changes since moved. Missing from Macs
    /// before 2026-10-12.
    pub line: Option<u64>,
    /// A thread on the code on the file as it was before the PR: on a line it removes, or one
    /// beside them, numbered as the file was.
    pub before: bool,
    /// A thread on the code whose line the PR's changes since moved or changed.
    pub outdated: bool,
    /// A thread on the code: how many replies follow its first comment.
    pub replies: u64,
    /// A thread on the code that's been resolved.
    pub resolved: bool,
    /// Written by whoever the Mac's `gh` is signed in as.
    pub mine: bool,
    /// A review's own text: that review's state (`APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`,
    /// `DISMISSED`), which tells an earlier approval's words from a comment.
    pub review: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrFile"))]
#[serde(rename_all = "camelCase", default)]
pub struct File {
    pub path: String,
    /// `added`, `modified`, `removed`, `renamed`…
    pub status: String,
    pub additions: u64,
    pub deletions: u64,
    /// The unified diff; GitHub leaves it out for very large files.
    pub patch: Option<String>,
}

/// What a review of a PR says: approved, a comment, or changes asked for. A comment or a request for
/// changes needs something written; an approval's text is optional.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrVerdict"))]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    Approve,
    Comment,
    RequestChanges,
}

/// How a PR's commits go onto its base: GitHub's three ways.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrMethod"))]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    /// A merge commit.
    Merge,
    Squash,
    Rebase,
}

/// A commit's title and message, as GitHub would write them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct CommitText {
    pub title: String,
    pub body: String,
}

/// Auto-merge, while it's on: who turned it on and when, and how it'll merge.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrAutoMerge"))]
#[serde(rename_all = "camelCase")]
pub struct AutoMerge {
    pub method: Option<Method>,
    pub by: Option<String>,
    pub at: Option<i64>,
}

/// Its place in the merge queue.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrQueued"))]
#[serde(rename_all = "camelCase")]
pub struct Queued {
    pub position: Option<u64>,
    /// `QUEUED`, `AWAITING_CHECKS`, `MERGEABLE`, `UNMERGEABLE` or `LOCKED`.
    pub state: Option<String>,
}

/// What a PR's merge box offers you, and where the PR stands for it, as GitHub's has it
/// (`api::PR_MERGE_BOX`; the engine's prmerge.rs reads it).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MergeBox {
    /// The PR's node id, which every act names it by.
    pub id: String,
    /// Its title; none from a Mac before it was asked.
    #[serde(default)]
    pub title: String,
    /// The head commit the box was read at, which a merge or an update names.
    pub head: String,
    pub branch: String,
    /// `OPEN`, `MERGED` or `CLOSED`.
    pub state: String,
    pub draft: bool,
    /// `MERGEABLE`, `CONFLICTING`, or `UNKNOWN` while GitHub works it out.
    pub mergeable: String,
    /// `mergeStateStatus`: `CLEAN`, `HAS_HOOKS`, `UNSTABLE`, `BLOCKED`, `BEHIND`, `DIRTY` or
    /// `UNKNOWN`.
    pub merge_state: String,
    /// `APPROVED`, `CHANGES_REQUESTED` or `REVIEW_REQUIRED`; None where the repo needs no review.
    pub review_decision: Option<String>,
    /// You can write to the repo, which merging needs.
    pub can_merge: bool,
    /// The methods the repo allows, in GitHub's order.
    pub methods: Vec<Method>,
    /// The one GitHub picks for you in this repo, when the repo allows it.
    pub default_method: Option<Method>,
    pub merge_text: CommitText,
    pub squash_text: CommitText,
    /// The emails a commit you make can be under, and the one GitHub picks.
    pub emails: Vec<String>,
    pub default_email: Option<String>,
    /// You can take it out of draft.
    pub can_ready: bool,
    /// You can merge it before its requirements are met, past the rules.
    pub can_bypass: bool,
    pub can_auto: bool,
    pub can_stop_auto: bool,
    pub auto: Option<AutoMerge>,
    /// Its branch is behind its base and you can bring it up to date.
    pub can_update_branch: bool,
    /// Its base branch merges through a queue.
    pub queue: bool,
    pub queued: Option<Queued>,
    /// GitHub deletes the branch itself once it's merged.
    pub deletes_branch: bool,
    /// The branch's ref, while it's there and you can push to its repo: what deleting it names.
    pub branch_ref: Option<String>,
    pub merged_by: Option<String>,
}

/// What a merge or auto-merge writes: the method, and for a merge commit or a squash the commit's
/// title, message and email (None leaves each to GitHub).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrCommit"))]
#[serde(rename_all = "camelCase")]
pub struct Commit {
    pub method: Method,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// One thing the merge box does (`api::PR_MERGE`). What merges or moves the branch names the head
/// commit the box was read at, so GitHub refuses it when the branch has moved since.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrOp"))]
#[serde(tag = "op", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Op {
    /// Merges it now: past the rules too, for one who may.
    Merge {
        #[serde(flatten)]
        commit: Commit,
        head: String,
        /// The branch's ref, to delete once it's merged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delete_branch: Option<String>,
    },
    /// Merges it once its requirements are met.
    Auto {
        #[serde(flatten)]
        commit: Commit,
        head: String,
    },
    StopAuto,
    /// Into the queue its base branch merges through, which picks the method.
    Enqueue { head: String },
    Dequeue,
    /// Brings the branch up to date with its base, by a merge commit or a rebase.
    UpdateBranch { rebase: bool, head: String },
    /// Takes it out of draft.
    Ready,
    DeleteBranch { branch_ref: String },
}

/// What a merge box's act did (`api::PR_MERGE`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PrMerged"))]
#[serde(rename_all = "camelCase", default)]
pub struct Merged {
    /// What it couldn't do after (a branch that stayed).
    pub note: Option<String>,
    /// It merged the PR, rather than queueing it, turning on auto-merge or the rest.
    pub merged: bool,
}
