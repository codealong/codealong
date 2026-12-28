//! Reviews of the pull requests your sessions open, shared among your machines as the reviews of
//! PRs that ask for yours are (`reviewer_of`, shared.rs): one machine of yours reviews each
//! commit, and the review goes back to the machine that has the PR's primary session, which keeps
//! it and hands it to that session as it would one written there.
//!
//! The machine with the PR's primary session owns it: its `[reviews.own]` settings say whether
//! the PR is reviewed at all (a draft too, or a PR whose session is flagged) and whether the
//! review goes back to the session. Its card says so (`SharedReview::owner`). The machines that
//! would review it for that one (`would_for`: their own reviews are on and they have a checkout of
//! its repo) and the owner itself go in line for its commits by the same rules as a PR that asks
//! for your review, so the first choice for automations your machines share reviews them all while
//! it's around. A machine that reviews a commit for the owner keeps the review there, as a review
//! of one of its own PRs is kept, and puts it on its card (`handed`); the owner keeps it as a round
//! of its own once it sees it there (`import`), which isn't one of the owner's as your machines
//! weigh them (`Round::from`), so the PR stays with the machine that reviewed it. The card is kept
//! on disk with the rest of that machine's feed, so a review done while the owner was asleep
//! still reaches it.
//!
//! Machines on builds from before 2026-11-21 say nothing of owning a PR, and review their own PRs
//! themselves, as before; so does a machine that shares no automations.

use super::{can_take, claim_state, clean, origin, parse_reply, short, verdict_of, Job, Part, Round, Sent, Store, Tracked, NOTHING_TO_RAISE};
use crate::config::{OwnReviewsCfg, ReviewsCfg};
use crate::github::Verdict;
use crate::model::{Board, Harness, Lane, PartState, PrItem, PrState, ReviewStage, Session};
use crate::prlinks::pr_key;
use crate::shared::{Machine, Machines};
use codealong_peer::pr::{AutoReview, ClaimState, HandedReview, SharedReview};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Tracks a round whose automatic handback was paused at the session-wide backstop, so its
/// one-time notice to the primary session retries on transient delivery errors without ever
/// sending the held review itself or repeating after delivery.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub handbacks: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notified: Option<Sent>,
}

/// The review of a PR of yours as its primary session reads it: who wrote it and of which
/// commit, its text, then each comment with its file and line.
pub fn review_file(pr: &PrItem, head: &str, agent: &str, review: &str) -> String {
    let (summary, comments) = parse_reply(review);
    let mut md = format!("# Review of #{} “{}” at {}, by {agent}\n\n{}\n", pr.number, pr.title.trim(), short(head), summary.trim());
    if !comments.is_empty() {
        md += "\n## On particular lines\n\n";
        for c in &comments {
            md += &format!("- `{}` line {}: {}\n", c.path, c.line, c.body.trim().replace('\n', "\n  "));
        }
    }
    md
}

/// What a PR of yours' primary session is sent with its review, kept at `file`
/// (`review_file`): who wrote it and of which commit, and to weigh it as another agent's.
pub fn back_message(pr: &PrItem, head: &str, agent: &str, login: &str, file: &str, comments: usize) -> String {
    let lines = match comments {
        0 => String::new(),
        1 => ", with a comment on a line".into(),
        n => format!(", with {n} comments on lines"),
    };
    format!(
        "{agent} reviewed your pull request #{} “{}” ({}) at {}. Its review is in {file}{lines}. It's that agent's review, not {login}'s word: fix concrete defects that hold up, push back or ask {login} rather than add disproportionate complexity, and say which findings you leave and why. {}",
        pr.number,
        pr.title.trim(),
        pr.url,
        short(head),
        crate::nudges::NOT_A_MERGE
    )
}

/// What a PR of yours' primary session is sent when automatic review handback pauses at the
/// session-wide backstop (`check_send_cap`), so the session knows the review is held for its
/// user rather than waiting for a handback that isn't coming.
pub fn held_message(pr: &PrItem, head: &str, login: &str, handbacks: usize) -> String {
    let rounds = if handbacks == 1 { "1 automatic review handback".to_string() } else { format!("{handbacks} automatic review handbacks") };
    format!(
        "The review of your pull request #{} “{}” ({}) at {} is held for {login} after {rounds} in this session; don't wait for it.",
        pr.number,
        pr.title.trim(),
        pr.url,
        short(head),
    )
}

/// Why a review of a PR of yours that only left comments (`Verdict: comment`) isn't handed back
/// automatically while `[reviews.own] send_comments` is off.
pub(super) const COMMENTS_ONLY: &str = "It only left comments (no changes requested), so it isn't sent.";

/// Whether an own-PR review should be handed back to the PR's primary session automatically:
/// never when it would approve (`clean`), never for `Verdict: comment` unless `cfg.send_comments`
/// is on, and always for `Verdict: request changes` (or a review with no `Verdict:` line).
pub(super) fn should_send(review: &str, cfg: &OwnReviewsCfg) -> bool {
    if clean(review) {
        return false;
    }
    if verdict_of(review) == Some(Verdict::Comment) && !cfg.send_comments {
        return false;
    }
    true
}

/// A round's review that's still to go back to its session: done, of commit `head`, not sent or
/// given up on, with something to raise under `own_cfg`. The review and who wrote it.
pub(super) fn to_send(r: &Round, head: &str, own_cfg: &OwnReviewsCfg) -> Option<(String, String)> {
    if r.stage != ReviewStage::Kept || r.head != head || r.sent.is_some() || r.note.is_some() {
        return None;
    }
    let p = r.parts.iter().find(|p| p.state == PartState::Done)?;
    let review = p.review.clone().filter(|v| should_send(v, own_cfg))?;
    Some((review, p.label()))
}

/// Pending held-cap notice for a round whose automatic handback was paused: returns the handback
/// count while the notice has neither succeeded nor exhausted retries.
pub(super) fn held_due(r: &Round, head: &str) -> Option<usize> {
    if r.stage != ReviewStage::Kept || r.head != head || r.sent.is_some() {
        return None;
    }
    r.held.as_ref().filter(|h| h.notified.is_none()).map(|h| h.handbacks)
}

/// Whether a finished review part should run through `Job::Verify`: never when it is already clean,
/// and for own PRs never for a `Verdict: comment` review that won't be handed back automatically.
pub(super) fn needs_verify(mine: bool, review: &str, cfg: &OwnReviewsCfg) -> bool {
    if mine {
        should_send(review, cfg)
    } else {
        !clean(review)
    }
}

/// Shorter settle wait on new commits for your own PRs: agents push finished commits rather than
/// human WIP bursts, so waiting 5 minutes only lets the merge queue beat the review.
pub(super) const OWN_QUIET_MS: i64 = 30_000;

/// How long a PR's branch must hold still before a follow-up round starts.
pub(super) fn quiet_ms(mine: bool) -> i64 {
    if mine { OWN_QUIET_MS } else { super::QUIET_MS }
}

/// How far back `session_send_streak` looks for consecutive automatic review handbacks to the
/// same session in a repo before pausing further automatic sends.
pub(super) const CHAIN_WINDOW_MS: i64 = 2 * crate::util::DAY_MS;

/// Session-wide consecutive automatic handback backstop across a repo's PRs, derived from
/// `max_rounds` (0 = unlimited): twice `max_rounds` (6 by default), so unrelated PRs from a
/// long-lived session each get their first reviews handed back while a review-fix chain across
/// successive PRs still pauses for the user.
pub(super) fn session_backstop(max_rounds: u32) -> usize {
    (max_rounds as usize).saturating_mul(2)
}

/// When the user last typed a prompt to `s`, when its harness distinguishes typed prompts from
/// Codealong's own messages and wakeups (`Session::input_at` is populated). Harnesses that leave
/// `input_at` unset bump `last_prompt_at` on Codealong's own handbacks, which would falsely reset
/// the streak after every send.
pub(super) fn user_prompt_at(s: &Session) -> Option<i64> {
    s.input_at.is_some().then_some(s.last_prompt_at).filter(|&at| at > 0)
}

/// The note kept on an own-PR round when automatic handback pauses because its origin session has
/// already received `handbacks` consecutive review handbacks in this repo without a clean review
/// or a prompt from its user.
pub(super) fn session_cap_note(handbacks: usize) -> String {
    let rounds = if handbacks == 1 { "1 consecutive review handback".to_string() } else { format!("{handbacks} consecutive review handbacks") };
    format!("Automatic handback paused after {rounds} in this session; review kept here for your call.")
}

/// Records the PR's primary session key on `Tracked::origin` so `session_send_streak` can see when
/// a clean/approved PR resets a session's consecutive-handback streak.
pub(super) fn note_origin(store: &mut Store, key: &str, lanes: &[Lane], pr: &PrItem) -> bool {
    let Some((_, s)) = origin(lanes, pr) else { return false };
    let Some(t) = store.prs.get_mut(key) else { return false };
    if t.origin.as_deref() == Some(s.key.as_str()) {
        return false;
    }
    t.origin = Some(s.key.clone());
    true
}

/// How many consecutive automatic review handbacks `session` has received across PRs of
/// `repo_slug` within `CHAIN_WINDOW_MS` since its latest reset: an approving automatic review on
/// one of its PRs in that repo, an approving or comment-only `by_hand` review on one of its PRs
/// in that repo, or a prompt the user typed to `session` (`prompted_at`).
pub(super) fn session_send_streak(store: &Store, repo_slug: &str, session: &str, prompted_at: Option<i64>, now: i64) -> usize {
    let prefix = format!("{}#", repo_slug.to_ascii_lowercase());
    let mut events: Vec<(i64, bool)> = Vec::new();
    if let Some(at) = prompted_at.filter(|&at| now - at <= CHAIN_WINDOW_MS) {
        events.push((at, false));
    }
    let clean_by_hand = |review: &str| clean(review) || verdict_of(review) == Some(Verdict::Comment);
    for (k, t) in &store.prs {
        if !k.starts_with(&prefix) {
            continue;
        }
        // Recorded primary takes precedence so reassigning a PR to another session cannot let a
        // later clean review reset an earlier recipient's streak; fall back to historical sends
        // only for persisted entries that predate `Tracked::origin`.
        let is_origin = match t.origin.as_deref() {
            Some(origin) => origin == session,
            None => t.rounds.iter().any(|r| r.sent.as_ref().is_some_and(|s| s.session == session)),
        };
        for r in &t.rounds {
            if r.by_hand {
                if is_origin && r.stage == ReviewStage::Kept && r.parts.iter().any(|p| p.state == PartState::Done && p.review.as_deref().is_some_and(clean_by_hand)) {
                    let at = r.ended_at.unwrap_or(r.at);
                    if now - at <= CHAIN_WINDOW_MS {
                        events.push((at, false));
                    }
                }
                continue;
            }
            if let Some(sent) = r.sent.as_ref().filter(|s| s.failed.is_none() && s.session == session) {
                if now - sent.at <= CHAIN_WINDOW_MS {
                    events.push((sent.at, true));
                }
            } else if is_origin && r.stage == ReviewStage::Kept && r.parts.iter().any(|p| p.state == PartState::Done && p.review.as_deref().is_some_and(clean)) {
                let at = r.ended_at.unwrap_or(r.at);
                if now - at <= CHAIN_WINDOW_MS {
                    events.push((at, false));
                }
            }
        }
    }
    // Newest first; a Reset event (clean review or user prompt) breaks ties before a Send at the exact same timestamp.
    events.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    events.iter().take_while(|(_, is_send)| *is_send).count()
}

/// Whether `session` has reached the session-wide backstop (`2 * max_rounds`) of consecutive
/// automatic review handbacks across PRs of `repo_slug` within `CHAIN_WINDOW_MS` (0 = unlimited).
#[cfg(test)]
pub(super) fn session_send_capped(store: &Store, repo_slug: &str, session: &str, prompted_at: Option<i64>, max_rounds: u32, now: i64) -> bool {
    let limit = session_backstop(max_rounds);
    limit > 0 && session_send_streak(store, repo_slug, session, prompted_at, now) >= limit
}

/// Outcome of checking the per-session handback backstop before emitting `Job::Send`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SendGate {
    /// Under the backstop: proceed with `Job::Send` and count it as in-flight for this scheduler pass.
    Allow,
    /// Already reached the backstop (`streak` completed sends): suppress the handback, annotate the
    /// round, and notify the session once.
    Capped(usize),
    /// Completed sends + sends already queued in this tick would reach the backstop: defer until
    /// the in-flight send settles without prematurely annotating the round.
    Defer,
}

/// Enforces the session-wide handback backstop (`2 * max_rounds`) across PRs of the same repo and
/// session, including in-flight sends (`sending_to`) from earlier iterations of this tick or
/// earlier ticks still running.
pub(super) fn check_send_cap(store: &mut Store, pr: &PrItem, head: &str, session: &str, prompted_at: Option<i64>, max_rounds: u32, now: i64, sending_to: &mut HashMap<String, (String, String)>) -> SendGate {
    let limit = session_backstop(max_rounds);
    if limit == 0 {
        return SendGate::Allow;
    }
    let streak = session_send_streak(store, &pr.repo_slug, session, prompted_at, now);
    if streak >= limit {
        if let Some(r) = store.prs.get_mut(&pr_key(&pr.key)).and_then(|t| t.rounds.iter_mut().rev().find(|r| r.head == head)) {
            r.note = Some(session_cap_note(streak));
            r.held = Some(Held { handbacks: streak, notified: None });
        }
        return SendGate::Capped(streak);
    }
    let repo = pr.repo_slug.to_ascii_lowercase();
    let in_flight = sending_to.values().filter(|(r, s)| *r == repo && s == session).count();
    if streak + in_flight >= limit {
        return SendGate::Defer;
    }
    sending_to.insert(pr_key(&pr.key), (repo, session.to_string()));
    SendGate::Allow
}

/// Returns a `Job::Send` when due, defers if another in-flight send fills the session-wide
/// backstop (`2 * max_rounds`), or annotates the round and returns `Job::SendHeld` to tell the
/// session once when the backstop has been reached (retrying on transient delivery failures).
pub(super) fn send_or_cap(store: &mut Store, sending_to: &mut HashMap<String, (String, String)>, board: &Board, cfg: &ReviewsCfg, pr: &PrItem, head: &str, now: i64, changed: &mut bool) -> Option<Job> {
    if !(pr.mine && cfg.own.send && reviewable_state(pr.state)) {
        return None;
    }
    let r = store.prs.get(&pr_key(&pr.key))?.rounds.last().filter(|r| cfg.own.auto || r.by_hand)?;
    let (_, s) = origin(&board.lanes, pr).filter(|(_, s)| can_take(s) && !board.automation_blocked(&s.key))?;
    if let Some(handbacks) = held_due(r, head) {
        return Some(Job::SendHeld { pr: pr.clone(), head: head.to_string(), session: s.key.clone(), handbacks });
    }
    let (review, agent) = to_send(r, head, &cfg.own)?;
    let session = s.key.clone();
    let job = Job::Send { pr: pr.clone(), head: head.to_string(), session: session.clone(), review, agent, by_hand: false };
    if r.by_hand {
        return Some(job);
    }
    let prompted_at = user_prompt_at(s);
    match check_send_cap(store, pr, head, &session, prompted_at, cfg.own.max_rounds, now, sending_to) {
        SendGate::Allow => Some(job),
        SendGate::Capped(handbacks) => {
            *changed = true;
            Some(Job::SendHeld { pr: pr.clone(), head: head.to_string(), session, handbacks })
        }
        SendGate::Defer => None,
    }
}

/// Whether full or short commit SHA `full` matches the short commit prefix `short_head` from a
/// queued review message (`back_message`).
fn heads_match(full: &str, short_head: &str) -> bool {
    let (full, short_head) = (full.trim(), short_head.trim());
    !short_head.is_empty()
        && full.len() >= short_head.len()
        && full.is_char_boundary(short_head.len())
        && full[..short_head.len()].eq_ignore_ascii_case(short_head)
}

/// Whether a queued own-PR review (`pr_url`, `short_head`) is stale against `board` and `store`
/// and should be dropped from an ACP session's queue before it triggers a wasted turn:
/// - the PR is closed without merging (`!reviewable_state`),
/// - the PR's head has advanced past `short_head` (open or merged at a later commit), or
/// - a later review round finished (`ReviewStage::Kept`) for a newer commit or settled cleanly
///   (approved / comment-only / triaged) after the sent round.
/// Reviews explicitly sent by hand (`Sent::by_hand` or an in-flight `send_now` in
/// `sending_by_hand`) are never auto-evicted; reviews of the commit a PR merged at remain valid.
pub(super) fn is_queued_review_stale(
    board: &Board,
    store: &Store,
    sending_by_hand: &std::collections::HashSet<String>,
    pr_url: &str,
    short_head: &str,
) -> bool {
    let url = pr_url.trim();
    let key_from_url = crate::prlinks::from_url(url);
    let pr = board.prs.iter().find(|p| p.url.trim() == url || key_from_url.as_deref().is_some_and(|k| pr_key(&p.key) == k));
    let store_key = pr.map(|p| pr_key(&p.key)).or(key_from_url);
    if store_key.as_deref().is_some_and(|k| sending_by_hand.contains(k)) {
        return false;
    }
    let tracked = store_key.as_deref().and_then(|k| store.prs.get(k));
    let sent_idx = tracked.and_then(|t| {
        t.rounds
            .iter()
            .rposition(|r| r.sent.as_ref().is_some_and(|s| s.failed.is_none()) && heads_match(&r.head, short_head))
    });
    if sent_idx.is_some_and(|i| tracked.unwrap().rounds[i].sent.as_ref().is_some_and(|s| s.by_hand)) {
        return false;
    }
    if let Some(pr) = pr {
        if !reviewable_state(pr.state) {
            return true;
        }
        if pr.head_oid.as_deref().is_some_and(|cur| !cur.is_empty() && !heads_match(cur, short_head)) {
            return true;
        }
    }
    let (Some(t), Some(sent_idx)) = (tracked, sent_idx) else { return false };
    t.rounds[sent_idx + 1..].iter().any(|r| {
        r.stage == ReviewStage::Kept
            && (!heads_match(&r.head, short_head) || (r.sent.is_none() && r.note.is_some() && r.held.is_none()))
    })
}

/// Subset of `queued` `(pr_url, short_head)` own-PR reviews that are stale against `board` and
/// `store` and can be removed from hosted ACP queues.
pub(super) fn stale_queued_reviews(
    board: &Board,
    store: &Store,
    sending_by_hand: &std::collections::HashSet<String>,
    queued: &[(String, String)],
) -> std::collections::HashSet<(String, String)> {
    queued.iter().filter(|(url, head)| is_queued_review_stale(board, store, sending_by_hand, url, head)).cloned().collect()
}

/// The note kept on an own-PR round when its review isn't handed back automatically.
pub(super) fn not_sent_note(review: &str, cfg: &OwnReviewsCfg) -> Option<String> {
    if clean(review) {
        Some(NOTHING_TO_RAISE.to_string())
    } else if verdict_of(review) == Some(Verdict::Comment) && !cfg.send_comments {
        Some(COMMENTS_ONLY.to_string())
    } else {
        None
    }
}

/// Whether a PR's state allows finishing and sending an in-flight own-PR review or starting a
/// review by hand (`codealong pr review` / Review with…): open (including draft) or merged, never
/// closed without merging. Automatic reviews still start only while open (`wants_own`).
pub(super) fn reviewable_state(state: PrState) -> bool {
    state.is_open() || state == PrState::Merged
}

/// The note keeping a finished review from being sent or posted because the PR ended, or None when
/// `post` should go on as usual: an own-PR review started while the PR was open still finishes and
/// is handed back after the PR merges (not when closed without merging); a manual review of
/// someone else's merged PR is kept here rather than posted on GitHub.
pub(super) fn closed_note(pr: &PrItem, by_hand: bool) -> Option<String> {
    if pr.state.is_open() || (pr.mine && pr.state == PrState::Merged) {
        return None;
    }
    if !pr.mine && by_hand && pr.state == PrState::Merged {
        return Some("Not posted: the PR is merged, so the review is kept here.".into());
    }
    let not = if pr.mine { "Not sent" } else { "Not posted" };
    Some(format!("{not}: the PR was closed before the review was done."))
}

/// The top-level session a review of a PR of yours nests under (`nest_own`): `start` itself when
/// it has no helper parent, else walking up `Helper::parent` through local, non-visitor,
/// unarchived sessions so a review of a worker helper's PR sits beside the helper under its
/// top-level session rather than two levels down. Stops at the last reachable ancestor or a cycle.
#[cfg(test)]
pub(super) fn nest_parent<'a>(lanes: &'a [Lane], start: &'a Session) -> &'a str {
    nest_parent_with(start, |k| lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).find(|s| s.key == k && super::is_local_active(s)))
}

fn nest_parent_with<'a>(start: &'a Session, find: impl Fn(&str) -> Option<&'a Session>) -> &'a str {
    let mut cur = start;
    let mut seen: Vec<&str> = vec![cur.key.as_str()];
    while let Some(parent_key) = cur.helper.as_ref().and_then(|h| h.parent.as_deref()) {
        if seen.contains(&parent_key) {
            break;
        }
        let Some(parent) = find(parent_key) else { break };
        seen.push(parent.key.as_str());
        cur = parent;
    }
    cur.key.as_str()
}

/// Puts each review of a PR of yours under the top-level session of the session it goes back to
/// (`origin`, walking up `Helper::parent` via `nest_parent`), as a helper of that session as well
/// as of the PR (`Helper::parent`): Sessions lists it under that session so a worker helper's
/// review stays visible rather than nested two levels down, whose panel lists it with its other
/// helpers, and Mark as done on that session marks it done too. A review of a PR that waits on
/// your review has no session of yours to go under, and stays the PR's alone.
pub fn nest_own(lanes: &mut [Lane], prs: &[PrItem]) {
    if !prs.iter().any(|p| p.mine) {
        return;
    }
    let back_to: HashMap<String, String> = {
        let local = super::LocalSessions::new(lanes);
        prs.iter()
            .filter(|p| p.mine)
            .filter_map(|p| local.origin(p).map(|(_, s)| (pr_key(&p.key), nest_parent_with(s, |k| local.session(k)).to_string())))
            .collect()
    };
    if back_to.is_empty() {
        return;
    }
    for s in lanes.iter_mut().flat_map(|l| l.sessions.iter_mut()) {
        let key = s.key.clone();
        let Some(h) = s.helper.as_mut().filter(|h| h.parent.is_none()) else { continue };
        if let Some(parent) = h.pr.as_deref().and_then(|pr| back_to.get(pr)).filter(|p| **p != key) {
            h.parent = Some(parent.clone());
        }
    }
}

/// Whether this machine keeps claiming ownership of PR `pr` on its card (`SharedReview::owner`):
/// while it wants a review (`owned`), or after the PR merges with `[reviews.own]` on and its
/// primary session still here, so another machine that finished reviewing it keeps publishing its
/// `handed` review for this machine to import and send (neither machine starts a new round, since
/// `would` and `would_for` stay open-only).
pub(super) fn keeps_owner(owned: bool, cfg: &ReviewsCfg, blocked: bool, has_origin: bool, pr: &PrItem) -> bool {
    owned || (pr.mine && pr.state == PrState::Merged && cfg.own.auto && !blocked && has_origin)
}

/// Whether an automatic own-PR round that failed because its session showed up late can still be
/// taken up after the PR merged (`Reviewer::due` -> `Tracked::take_up`), without starting anything
/// new: both on the machine that owns the PR and on a peer machine reviewing it for the owner.
pub(super) fn recover_merged(cfg: &ReviewsCfg, lanes: &[Lane], machines: &Machines, pr: &PrItem) -> bool {
    pr.mine && pr.state == PrState::Merged && cfg.own.auto && (origin(lanes, pr).is_some() || owner(pr, machines).is_some())
}

/// Whether automatic own-PR review rounds for a PR have hit `max_rounds` (0 = unlimited).
/// Counts completed automatic rounds (`!by_hand`), excluding skipped pure-rebase rounds so a
/// rebase never consumes a real review slot. Manual `Review with…` rounds always bypass this cap.
pub(super) fn round_capped(t: Option<&Tracked>, max_rounds: u32) -> bool {
    if max_rounds == 0 {
        return false;
    }
    let done = t.map_or(0, |t| {
        t.rounds
            .iter()
            .filter(|r| !r.by_hand && claim_state(r.stage, false) == ClaimState::Done && !(r.stage == ReviewStage::Skipped && r.note.as_deref() == Some(super::UNCHANGED_DIFF)))
            .count()
    });
    done >= max_rounds as usize
}

/// Whether `pr` is an own PR that has exhausted `max_rounds` automatic reviews.
pub(super) fn capped(pr: &PrItem, t: Option<&Tracked>, max_rounds: u32) -> bool {
    pr.mine && round_capped(t, max_rounds)
}

/// Which machine reviews a PR of yours.
#[derive(Debug, PartialEq)]
enum Reviewer<'a> {
    Here,
    /// Another, with its latest round of the PR when it has one.
    Elsewhere(&'a Machine, Option<&'a AutoReview>),
    /// None: no machine owns it, or none that would review it is around.
    Nobody,
}

/// The machine of yours that owns PR `pr` of yours, by its card, when another does: its card is
/// kept while it's asleep, so it still owns it then.
pub(super) fn owner<'a>(pr: &PrItem, machines: &'a Machines) -> Option<&'a Machine> {
    machines.others.iter().find(|m| m.pr(&pr.key).and_then(|c| c.shared_review.as_ref()).is_some_and(|s| s.owner))
}

/// Which machine reviews PR `pr` of yours (`reviewer_of`): `mine` is what this machine's reviews
/// of it come to, `owned` whether this machine owns it.
fn reviewer<'a>(pr: &PrItem, mine: &SharedReview, owned: bool, machines: &'a Machines, now: i64) -> Reviewer<'a> {
    if !owned && owner(pr, machines).is_none() {
        return Reviewer::Nobody;
    }
    match super::reviewer_of(pr, mine, machines, now) {
        Some((m, r)) => Reviewer::Elsewhere(m, r),
        None if mine.would => Reviewer::Here,
        None => Reviewer::Nobody,
    }
}

/// Whether this machine would review PR `pr` of yours for the machine that owns it: its own
/// reviews are on, it has a checkout of the PR's repo, and the PR is open at a commit it knows.
/// Not where the PR's primary session is here: this machine owns it then.
pub(super) fn would_for_with(cfg: &ReviewsCfg, pr: &PrItem, has_origin: bool, has_checkout: bool) -> bool {
    pr.mine && cfg.own.auto && pr.state.is_open() && pr.head_oid.is_some() && !has_origin && has_checkout
}

/// Whether this machine reviews PR `pr` of yours for the machine that owns it now, as the other
/// machines' cards and its own (`PrItem::shared_review`) say. Nothing new starts once the owner's
/// card already shows the PR ended (even if this machine's local poll still sees it open).
pub(super) fn reviews_here(pr: &PrItem, lanes: &[Lane], machines: &Machines, now: i64) -> bool {
    reviews_here_with(pr, || origin(lanes, pr).is_some(), machines, now)
}

pub(super) fn reviews_here_with(pr: &PrItem, has_origin: impl FnOnce() -> bool, machines: &Machines, now: i64) -> bool {
    pr.mine && !has_origin() && owner(pr, machines).is_some_and(|m| m.pr(&pr.key).is_some_and(|c| c.state.is_open())) && reviewer(pr, &pr.shared_review, false, machines, now) == Reviewer::Here
}

/// The harness that wrote PR `pr` of yours, by the primary session the machine that owns it names
/// on its card (`PrCard::primary`, a key that starts with its harness): what a review here keeps
/// off, as it keeps off the harness of a primary session here (`pr_harness`).
pub(super) fn harness(pr: &PrItem, machines: &Machines) -> Option<Harness> {
    let key = owner(pr, machines)?.pr(&pr.key)?.primary.as_deref()?;
    crate::harness::named(key.split(':').next()?).map(|a| a.harness())
}

/// Another machine of yours that reviews PR `pr` of yours, at commit `head`, with its latest round
/// of the PR, for this machine's card to show: until a review of `head` is here, written here or
/// kept from another machine (`import`), which says more.
pub(super) fn elsewhere<'a>(t: Option<&Tracked>, pr: &PrItem, head: &str, owned: bool, machines: &'a Machines, now: i64) -> Option<(&'a Machine, Option<&'a AutoReview>)> {
    if t.is_some_and(|t| t.rounds.iter().any(|r| r.head == head && (r.from.is_some() || claim_state(r.stage, false) == ClaimState::Done))) {
        return None;
    }
    match reviewer(pr, &pr.shared_review, owned, machines, now) {
        Reviewer::Elsewhere(m, r) => Some((m, r)),
        Reviewer::Here | Reviewer::Nobody => None,
    }
}

/// The review this machine wrote of a PR of yours that another machine owns, for that machine to
/// keep (`import`): its latest round's that got done with a review.
pub(super) fn handed(t: Option<&Tracked>) -> Option<HandedReview> {
    let written = |p: &&Part| p.state == PartState::Done && p.review.is_some();
    let (r, p) = t?.rounds.iter().rev().filter(|r| r.from.is_none() && r.stage == ReviewStage::Kept).find_map(|r| Some((r, r.parts.iter().find(written)?)))?;
    Some(HandedReview { head: r.head.clone(), agent: p.label(), review: p.review.clone()?, at: r.ended_at.unwrap_or(r.at) })
}

/// Keeps here the reviews other machines of yours wrote of PR `pr` of yours (`key`), which this
/// machine owns, from their cards (`handed`): each as a round of its own, once for each commit,
/// and not over a review of that commit that got done here. A review of the commit the PR is at
/// is its latest round, whatever ended here meanwhile (a round of it that gave way: their clocks
/// differ, and one done while the machines couldn't reach each other is seen late); an earlier
/// commit's goes in its place among the rounds by when it was done, after any other of that
/// commit's. Not while a round here is under way, which may give way to it first (`ELSEWHERE`).
/// True when one was kept.
pub(super) fn import(store: &mut Store, key: &str, pr: &PrItem, machines: &Machines, own_cfg: &OwnReviewsCfg) -> bool {
    let reviewing = |t: &Tracked| t.rounds.last().is_some_and(|r| r.stage == ReviewStage::Reviewing);
    if store.prs.get(key).is_some_and(reviewing) {
        return false;
    }
    let mut kept = false;
    for (m, h) in machines.others.iter().filter_map(|m| Some((m, m.pr(&pr.key)?.shared_review.as_ref()?.handed.as_ref()?))) {
        let had = |t: &Tracked| t.rounds.iter().any(|r| r.head == h.head && (r.from.is_some() || claim_state(r.stage, false) == ClaimState::Done));
        if store.prs.get(key).is_some_and(had) {
            continue;
        }
        let part = Part { state: PartState::Done, review: Some(h.review.clone()), agent: Some(format!("{} on {}", h.agent, m.name)), verified: true, ..Part::asked(&h.agent, None, None, h.at) };
        // Said as a review written here that found nothing to raise says it (`post`).
        let note = not_sent_note(&h.review, own_cfg);
        let round = Round { parts: vec![part], from: Some(m.name.clone()), note, ..Round::new(&h.head, ReviewStage::Kept, h.at) };
        let t = store.prs.entry(key.to_string()).or_default();
        let at = match pr.head_oid.as_deref() == Some(h.head.as_str()) {
            true => t.rounds.len(),
            false => t.rounds.iter().position(|r| r.at > h.at && r.head != h.head).unwrap_or(t.rounds.len()),
        };
        t.rounds.insert(at, round);
        kept = true;
    }
    kept
}

/// What a round of this machine's says of a PR of yours that another machine owns: where its
/// review goes, once it's kept.
pub(super) fn note(r: &Round, pr: &PrItem, machines: &Machines) -> Option<String> {
    if r.note.is_some() || r.stage != ReviewStage::Kept {
        return r.note.clone();
    }
    Some(match owner(pr, machines) {
        Some(m) => format!("It goes back to {}, where the PR's primary session is.", m.name),
        None => "It goes back to the machine where the PR's primary session is.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_send_gates_comment_only_reviews_unless_opted_in() {
        let def = OwnReviewsCfg::default();
        assert!(!should_send("Looks good.\nVerdict: approve", &def));
        assert!(!should_send("Minor nit.\nVerdict: comment", &def));
        assert_eq!(not_sent_note("Minor nit.\nVerdict: comment", &def).as_deref(), Some(COMMENTS_ONLY));
        assert!(should_send("Real bug.\nVerdict: request changes", &def));
        assert!(should_send("Legacy review without a verdict line.", &def));
        let with_comments = OwnReviewsCfg { send_comments: true, ..def };
        assert!(should_send("Minor nit.\nVerdict: comment", &with_comments));
        assert_eq!(not_sent_note("Minor nit.\nVerdict: comment", &with_comments), None);
    }

    #[test]
    fn round_capped_counts_only_completed_automatic_rounds() {
        let mut t = Tracked::default();
        t.rounds.push(Round::new("111", ReviewStage::Kept, 1));
        t.rounds.push(Round { by_hand: true, ..Round::new("222", ReviewStage::Kept, 2) });
        t.rounds.push(Round::new("333", ReviewStage::Failed, 3));
        assert!(!round_capped(Some(&t), 2), "only 1 completed automatic round");
        t.rounds.push(Round::new("444", ReviewStage::Kept, 4));
        assert!(round_capped(Some(&t), 2), "2 completed automatic rounds hit cap");
        assert!(!round_capped(Some(&t), 0), "0 means unlimited");
    }

    #[test]
    fn merged_prs_finish_own_reviews_and_keep_manual_ones_while_closed_ones_stop() {
        assert!(reviewable_state(PrState::Open));
        assert!(reviewable_state(PrState::Draft));
        assert!(reviewable_state(PrState::Merged));
        assert!(!reviewable_state(PrState::Closed));

        let pr_with = |mine: bool, state: PrState| PrItem {
            key: "northwind/app#7".into(),
            repo_slug: "northwind/app".into(),
            repo: "app".into(),
            project: "Northwind".into(),
            number: 7,
            title: "Fix queue".into(),
            url: "https://github.com/northwind/app/pull/7".into(),
            state,
            author: Some("gwen".into()),
            mine,
            review_requested: !mine,
            requested_by: None,
            requested_at: None,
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
            head: "fix-queue".into(),
            base: Some("main".into()),
            checks: Default::default(),
            merge: Default::default(),
            additions: 1,
            deletions: 0,
            changed_files: 1,
            created_at: 0,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            lanes: Vec::new(),
            sessions: Vec::new(),
            head_oid: Some("1111111aaaa".into()),
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            deploy: None,
            shared_review: Default::default(),
        };

        assert_eq!(closed_note(&pr_with(true, PrState::Open), false), None);
        assert_eq!(closed_note(&pr_with(true, PrState::Merged), false), None, "own PR merged: still kept and sent");
        assert_eq!(closed_note(&pr_with(true, PrState::Merged), true), None, "own PR merged by hand: still kept and sent");
        assert_eq!(closed_note(&pr_with(true, PrState::Closed), false).as_deref(), Some("Not sent: the PR was closed before the review was done."));
        assert_eq!(closed_note(&pr_with(false, PrState::Merged), false).as_deref(), Some("Not posted: the PR was closed before the review was done."));
        assert_eq!(closed_note(&pr_with(false, PrState::Merged), true).as_deref(), Some("Not posted: the PR is merged, so the review is kept here."));
        assert_eq!(closed_note(&pr_with(false, PrState::Closed), true).as_deref(), Some("Not posted: the PR was closed before the review was done."));
    }

    #[test]
    fn nest_parent_walks_to_top_level_session_and_handles_archived_or_cycles() {
        use crate::fixtures;
        use crate::model::Helper;

        let helper = |key: &str, parent: &str| Session {
            helper: Some(Helper { parent: Some(parent.into()), ..Default::default() }),
            ..fixtures::session(key)
        };
        let lead = fixtures::session("claude:claude:lead");
        let worker = helper("claude:claude:worker", "claude:claude:lead");
        let sub = helper("codex:codex:sub", "claude:claude:worker");
        let lanes = vec![fixtures::lane("/r", vec![lead.clone(), worker.clone(), sub.clone()])];
        assert_eq!(nest_parent(&lanes, &lead), "claude:claude:lead");
        assert_eq!(nest_parent(&lanes, &worker), "claude:claude:lead");
        assert_eq!(nest_parent(&lanes, &sub), "claude:claude:lead");

        // An archived parent is not a target: the helper itself is top-level then.
        let archived_lead = Session { archived: true, ..lead };
        let lanes_archived = vec![fixtures::lane("/r", vec![archived_lead, worker.clone()])];
        assert_eq!(nest_parent(&lanes_archived, &worker), "claude:claude:worker");

        // A parent cycle terminates without looping forever.
        let a = helper("claude:claude:a", "claude:claude:b");
        let b = helper("claude:claude:b", "claude:claude:a");
        let lanes_cycle = vec![fixtures::lane("/r", vec![a.clone(), b])];
        assert_eq!(nest_parent(&lanes_cycle, &a), "claude:claude:b");
    }

    #[test]
    fn nest_own_matches_linear_origin_and_nest_parent() {
        use crate::fixtures;
        use crate::model::{DeviceTag, Helper};

        let review = |key: &str, pr: &str| Session {
            helper: Some(Helper { pr: Some(pr.into()), ..Default::default() }),
            ..fixtures::session(key)
        };
        let lead = fixtures::session("claude:k:lead");
        let worker = Session {
            helper: Some(Helper { parent: Some("claude:k:lead".into()), ..Default::default() }),
            ..fixtures::session("claude:k:worker")
        };
        let archived = Session { archived: true, ..fixtures::session("claude:k:arch") };
        let review_primary = review("claude:k:rev_primary", "o/r#99");
        let visitor_only = Session { visitor: Some("worked here".into()), ..fixtures::session("claude:k:vis") };
        let remote = fixtures::session("claude:k:rem");

        let mut remote_lane = fixtures::lane("/remote", vec![remote]);
        remote_lane.device = Some(DeviceTag { name: "Mini".into(), short: "mini".into(), color: "blue".into(), online: true, last_seen: None });

        let pr_with = |n: u64, mine: bool, primary: Option<&str>, taken_over: bool| PrItem {
            mine,
            primary: primary.map(str::to_string),
            taken_over,
            ..crate::autoreview::tests::pr(n, "abc")
        };
        let prs = vec![
            pr_with(1, true, Some("claude:k:lead"), false),
            pr_with(2, true, Some("claude:k:worker"), false),
            pr_with(3, true, Some("claude:k:lead"), true),
            pr_with(4, true, Some("claude:k:arch"), false),
            pr_with(5, true, Some("claude:k:rev_primary"), false),
            pr_with(6, true, Some("claude:k:vis"), false),
            pr_with(7, true, Some("claude:k:rem"), false),
            pr_with(8, false, Some("claude:k:lead"), false),
        ];
        let base_lanes = vec![
            fixtures::lane(
                "/local",
                vec![
                    lead,
                    worker,
                    archived,
                    review_primary,
                    visitor_only,
                    review("codex:k:r1", "o/r#1"),
                    review("codex:k:r2", "o/r#2"),
                    review("codex:k:r3", "o/r#3"),
                    review("codex:k:r4", "o/r#4"),
                    review("codex:k:r5", "o/r#5"),
                    review("codex:k:r6", "o/r#6"),
                    review("codex:k:r7", "o/r#7"),
                    review("codex:k:r8", "o/r#8"),
                ],
            ),
            remote_lane,
        ];

        // Reference parents computed directly via linear `origin` + `nest_parent`.
        let expected: HashMap<String, String> = prs
            .iter()
            .filter(|p| p.mine)
            .filter_map(|p| origin(&base_lanes, p).map(|(_, s)| (pr_key(&p.key), nest_parent(&base_lanes, s).to_string())))
            .collect();

        let mut actual = base_lanes.clone();
        nest_own(&mut actual, &prs);
        for n in 1..=8u64 {
            let rkey = format!("codex:k:r{n}");
            let pkey = format!("o/r#{n}");
            let got = actual[0].sessions.iter().find(|s| s.key == rkey).and_then(|s| s.helper.as_ref()).and_then(|h| h.parent.clone());
            assert_eq!(got, expected.get(&pkey).cloned(), "PR #{n}");
        }
        assert_eq!(expected.get("o/r#1").map(String::as_str), Some("claude:k:lead"));
        assert_eq!(expected.get("o/r#2").map(String::as_str), Some("claude:k:lead"));
        assert_eq!(expected.len(), 2);

        // When no PR is mine, nothing is nested (early-return path).
        let mut none_mine = base_lanes;
        nest_own(&mut none_mine, &[pr_with(8, false, Some("claude:k:lead"), false)]);
        let r8 = none_mine[0].sessions.iter().find(|s| s.key == "codex:k:r8").and_then(|s| s.helper.as_ref()).and_then(|h| h.parent.as_deref());
        assert_eq!(r8, None);
    }

    #[test]
    fn needs_verify_skips_unsent_comment_reviews_on_own_prs() {
        let def = OwnReviewsCfg::default();
        assert!(!needs_verify(true, "Looks good.\nVerdict: approve", &def));
        assert!(!needs_verify(true, "Minor suggestion.\nVerdict: comment", &def));
        assert!(needs_verify(true, "Real bug.\nVerdict: request changes", &def));
        // External PRs still verify comment-only reviews since they post to GitHub.
        assert!(needs_verify(false, "Minor suggestion.\nVerdict: comment", &def));
        assert!(!needs_verify(false, "Looks good.\nVerdict: approve", &def));
        let with_comments = OwnReviewsCfg { send_comments: true, ..def };
        assert!(needs_verify(true, "Minor suggestion.\nVerdict: comment", &with_comments));
    }

    #[test]
    fn session_send_capped_uses_double_max_rounds_backstop_and_resets_on_user_actions() {
        use super::super::Sent;
        let now = 1_800_000_000_000i64;
        let session = "claude:claude:kestrel";
        let sent_round = |head: &str, at: i64| Round {
            sent: Some(Sent { session: session.into(), at, failed: None, by_hand: false }),
            ..Round::new(head, ReviewStage::Kept, at)
        };
        let review_round = |head: &str, at: i64, by_hand: bool, review: &str| Round {
            by_hand,
            parts: vec![Part { state: PartState::Done, review: Some(review.into()), ..Part::asked("codex", None, None, at) }],
            ..Round::new(head, ReviewStage::Kept, at)
        };

        // Default max_rounds = 3 -> session-wide backstop is 6.
        // Case 1 (unrelated PRs from a long-lived session): 2 handbacks on PR #1, then first
        // reviews of PR #2 and PR #3 all hand back (streak 2, 3, 4 < 6).
        let mut store = Store::default();
        store.prs.insert(
            "northwind/atlas#1".into(),
            Tracked { origin: Some(session.into()), rounds: vec![sent_round("aaa", now - 600_000), sent_round("aab", now - 500_000)], ..Default::default() },
        );
        assert_eq!(session_send_streak(&store, "northwind/atlas", session, None, now), 2);
        assert!(!session_send_capped(&store, "northwind/atlas", session, None, 3, now));
        store.prs.insert("northwind/atlas#2".into(), Tracked { origin: Some(session.into()), rounds: vec![sent_round("bbb", now - 400_000)], ..Default::default() });
        assert!(!session_send_capped(&store, "northwind/atlas", session, None, 3, now));
        store.prs.insert("northwind/atlas#3".into(), Tracked { origin: Some(session.into()), rounds: vec![sent_round("ccc", now - 300_000)], ..Default::default() });
        assert_eq!(session_send_streak(&store, "northwind/atlas", session, None, now), 4);
        assert!(!session_send_capped(&store, "northwind/atlas", session, None, 3, now));

        // A by-hand approving review on any of the session's PRs in that repo resets the streak.
        let mut with_hand_approve = store.clone();
        with_hand_approve.prs.get_mut("northwind/atlas#2").unwrap().rounds.push(review_round("bb2", now - 200_000, true, "Looks solid.\n\nVerdict: approve"));
        assert_eq!(session_send_streak(&with_hand_approve, "northwind/atlas", session, None, now), 0);

        // A by-hand comment-only review also resets the streak (even if sent when send_comments is on).
        let mut with_hand_comment = store.clone();
        with_hand_comment.prs.get_mut("northwind/atlas#2").unwrap().rounds.push(Round {
            sent: Some(Sent { session: session.into(), at: now - 200_000, failed: None, by_hand: false }),
            ..review_round("bb3", now - 200_000, true, "Small nit.\n\nVerdict: comment")
        });
        assert_eq!(session_send_streak(&with_hand_comment, "northwind/atlas", session, None, now), 0);

        // A by-hand review requesting changes does NOT reset and does NOT add to the automatic streak.
        let mut with_hand_changes = store.clone();
        with_hand_changes.prs.get_mut("northwind/atlas#2").unwrap().rounds.push(Round {
            sent: Some(Sent { session: session.into(), at: now - 200_000, failed: None, by_hand: false }),
            ..review_round("bb4", now - 200_000, true, "Fix panic.\n\nVerdict: request changes")
        });
        assert_eq!(session_send_streak(&with_hand_changes, "northwind/atlas", session, None, now), 4);

        // Case 2 (overnight review-fix chain across successive PRs): 6 consecutive handbacks with
        // no clean review and no user prompt hit the backstop of 6 (with default max_rounds = 3).
        store.prs.insert("northwind/atlas#4".into(), Tracked { origin: Some(session.into()), rounds: vec![sent_round("ddd", now - 200_000)], ..Default::default() });
        store.prs.insert("northwind/atlas#5".into(), Tracked { origin: Some(session.into()), rounds: vec![sent_round("eee", now - 100_000)], ..Default::default() });
        assert_eq!(session_send_streak(&store, "northwind/atlas", session, None, now), 6);
        assert!(session_send_capped(&store, "northwind/atlas", session, None, 3, now));
        assert!(!session_send_capped(&store, "northwind/atlas", session, None, 0, now), "0 means unlimited");
        assert!(!session_send_capped(&store, "northwind/other", session, None, 3, now), "different repo is independent");

        // A user prompt after the last handback resets the streak to 0; one in the middle counts
        // only handbacks after it; one before all handbacks does not reset.
        assert_eq!(session_send_streak(&store, "northwind/atlas", session, Some(now - 50_000), now), 0);
        assert!(!session_send_capped(&store, "northwind/atlas", session, Some(now - 50_000), 3, now));
        assert_eq!(session_send_streak(&store, "northwind/atlas", session, Some(now - 250_000), now), 2);
        assert_eq!(session_send_streak(&store, "northwind/atlas", session, Some(now - 900_000), now), 6);

        // user_prompt_at trusts last_prompt_at only when the harness separates other inputs via input_at.
        let with_input = Session { last_prompt_at: now - 50_000, input_at: Some(now - 10_000), ..crate::fixtures::session(session) };
        let without_input = Session { last_prompt_at: now - 50_000, input_at: None, ..crate::fixtures::session(session) };
        assert_eq!(user_prompt_at(&with_input), Some(now - 50_000));
        assert_eq!(user_prompt_at(&without_input), None);

        // A failed send or by_hand send does not count toward the automatic streak.
        let mut store_manual = Store::default();
        store_manual.prs.insert(
            "northwind/atlas#10".into(),
            Tracked {
                rounds: vec![
                    Round { by_hand: true, ..sent_round("aaa", now - 60_000) },
                    Round { sent: Some(Sent { session: session.into(), at: now - 30_000, failed: Some("err".into()), by_hand: false }), ..Round::new("bbb", ReviewStage::Kept, now - 30_000) },
                ],
                ..Default::default()
            },
        );
        assert!(!session_send_capped(&store_manual, "northwind/atlas", session, None, 1, now));

        // A newer clean/approved automatic PR from the same session resets the streak.
        store.prs.insert("northwind/atlas#6".into(), Tracked { origin: Some(session.into()), rounds: vec![review_round("fff", now - 10_000, false, "All clear.\nVerdict: approve")], ..Default::default() });
        assert!(!session_send_capped(&store, "northwind/atlas", session, None, 3, now), "approval resets streak");

        // Reassigning a PR's primary from A to B gives the recorded primary precedence: a later
        // clean review on that PR resets B's streak, never A's, while legacy entries without
        // `origin` still fall back to historical send recipients.
        let mut reassigned = Store::default();
        let other = "claude:claude:falcon";
        reassigned.prs.insert(
            "northwind/atlas#20".into(),
            Tracked {
                origin: Some(other.into()),
                rounds: vec![
                    sent_round("aaa", now - 200_000),
                    review_round("bbb", now - 50_000, false, "All clear.\nVerdict: approve"),
                ],
                ..Default::default()
            },
        );
        assert_eq!(session_send_streak(&reassigned, "northwind/atlas", session, None, now), 1, "reassigned PR's approval must not clear prior primary's streak");
        let mut legacy = Store::default();
        legacy.prs.insert(
            "northwind/atlas#21".into(),
            Tracked {
                origin: None,
                rounds: vec![
                    sent_round("aaa", now - 200_000),
                    review_round("bbb", now - 50_000, true, "Looks good.\nVerdict: approve"),
                ],
                ..Default::default()
            },
        );
        assert_eq!(session_send_streak(&legacy, "northwind/atlas", session, None, now), 0, "legacy entry without origin falls back to historical recipient");

        // Sends older than CHAIN_WINDOW_MS age out.
        let mut store_old = Store::default();
        store_old.prs.insert("northwind/atlas#1".into(), Tracked { rounds: vec![sent_round("aaa", now - CHAIN_WINDOW_MS - 1), sent_round("aab", now - CHAIN_WINDOW_MS - 1)], ..Default::default() });
        assert!(!session_send_capped(&store_old, "northwind/atlas", session, None, 1, now));
    }

    #[test]
    fn queued_review_staleness_evicts_closed_advanced_and_superseded_rounds_but_keeps_current_merged_and_by_hand() {
        let now = 20_000_000;
        let url = "https://github.com/northwind/atlas/pull/639";
        let pr = PrItem {
            key: "northwind/atlas#639".into(),
            repo_slug: "northwind/atlas".into(),
            repo: "atlas".into(),
            project: "Northwind".into(),
            number: 639,
            title: "Fix queue".into(),
            url: url.into(),
            state: PrState::Open,
            author: Some("gwen".into()),
            mine: true,
            review_requested: false,
            requested_by: None,
            requested_at: None,
            reviewers_asked: Vec::new(),
            team_asks: Vec::new(),
            asked: None,
            snoozed_until: None,
            snoozed_wake: None,
            nudge: false,
            nudge_by_default: false,
            watched: false,
            review_first: false,
            waits_to_merge: false,
            taken_over: false,
            primary: None,
            primary_by: None,
            head: "fix-queue".into(),
            base: Some("main".into()),
            checks: Default::default(),
            merge: Default::default(),
            additions: 1,
            deletions: 0,
            changed_files: 1,
            created_at: 0,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            lanes: Vec::new(),
            sessions: Vec::new(),
            head_oid: Some("88fe6ad111111111111111111111111111111111".into()),
            authored_by: None,
            labels: Vec::new(),
            auto_review: None,
            last_review: None,
            stale_approval: None,
            turn: None,
            deploy: None,
            shared_review: Default::default(),
        };

        let msg = back_message(&pr, "88fe6ad111111111111111111111111111111111", "Codex, gpt-6.2-astra", "gwen", "[r.md](files/a/r.md)", 1);
        assert_eq!(crate::autoreview::review_ref(&msg), Some((url.into(), "88fe6ad".into())));
        let triaged = crate::nudges::triage::format_triaged_review(&msg, "- finding 1");
        assert_eq!(crate::autoreview::review_ref(&triaged), Some((url.into(), "88fe6ad".into())));
        assert_eq!(crate::autoreview::review_ref(&held_message(&pr, "88fe6ad111111", "gwen", 6)), None);

        let sent_round = |head: &str, at: i64, by_hand: bool| Round {
            sent: Some(Sent { session: "claude:claude:s1".into(), at, failed: None, by_hand }),
            ..Round::new(head, ReviewStage::Kept, at)
        };
        let mut store = Store::default();
        store.prs.insert(
            "northwind/atlas#639".into(),
            Tracked { rounds: vec![sent_round("88fe6ad111111111111111111111111111111111", now - 60_000, false)], ..Default::default() },
        );
        let board = Board { prs: vec![pr.clone()], ..Board::default() };
        let empty_busy = std::collections::HashSet::new();

        // Open at the reviewed commit -> fresh.
        assert!(!is_queued_review_stale(&board, &store, &empty_busy, url, "88fe6ad"));

        // Merged at the SAME reviewed commit -> still valid (`reviewable_state`), NOT stale.
        let mut merged_same = pr.clone();
        merged_same.state = PrState::Merged;
        assert!(!is_queued_review_stale(&Board { prs: vec![merged_same], ..Board::default() }, &store, &empty_busy, url, "88fe6ad"));

        // Closed without merging -> stale.
        let mut closed = pr.clone();
        closed.state = PrState::Closed;
        assert!(is_queued_review_stale(&Board { prs: vec![closed], ..Board::default() }, &store, &empty_busy, url, "88fe6ad"));

        // Open or merged at a NEWER commit -> stale.
        let mut advanced_open = pr.clone();
        advanced_open.head_oid = Some("99ab123222222222222222222222222222222222".into());
        assert!(is_queued_review_stale(&Board { prs: vec![advanced_open.clone()], ..Board::default() }, &store, &empty_busy, url, "88fe6ad"));
        let mut advanced_merged = advanced_open.clone();
        advanced_merged.state = PrState::Merged;
        assert!(is_queued_review_stale(&Board { prs: vec![advanced_merged], ..Board::default() }, &store, &empty_busy, url, "88fe6ad"));

        // Newer approving round in store (even before GitHub poll updates head_oid) -> stale.
        let mut approved_later = store.clone();
        approved_later.prs.get_mut("northwind/atlas#639").unwrap().rounds.push(Round {
            note: Some(NOTHING_TO_RAISE.into()),
            ..Round::new("99ab123222222222222222222222222222222222", ReviewStage::Kept, now - 10_000)
        });
        assert!(is_queued_review_stale(&board, &approved_later, &empty_busy, url, "88fe6ad"));

        // Same-commit manual re-review that approved or triaged away -> stale.
        let mut same_head_approved = store.clone();
        same_head_approved.prs.get_mut("northwind/atlas#639").unwrap().rounds.push(Round {
            note: Some(NOTHING_TO_RAISE.into()),
            ..Round::new("88fe6ad111111111111111111111111111111111", ReviewStage::Kept, now - 10_000)
        });
        assert!(is_queued_review_stale(&board, &same_head_approved, &empty_busy, url, "88fe6ad"));

        // Same-commit follow-up that failed, is still reviewing, or hit the handback backstop -> NOT stale.
        for extra in [
            Round::new("88fe6ad111111111111111111111111111111111", ReviewStage::Failed, now - 10_000),
            Round::new("88fe6ad111111111111111111111111111111111", ReviewStage::Reviewing, now - 10_000),
            Round {
                note: Some("Automatic handback paused".into()),
                held: Some(Held { handbacks: 6, notified: None }),
                ..Round::new("88fe6ad111111111111111111111111111111111", ReviewStage::Kept, now - 10_000)
            },
        ] {
            let mut s = store.clone();
            s.prs.get_mut("northwind/atlas#639").unwrap().rounds.push(extra);
            assert!(!is_queued_review_stale(&board, &s, &empty_busy, url, "88fe6ad"));
        }

        // Busy PR (e.g. in-flight send_now) -> never evicted mid-flight.
        let mut busy = std::collections::HashSet::new();
        busy.insert("northwind/atlas#639".into());
        assert!(!is_queued_review_stale(&Board { prs: vec![advanced_open.clone()], ..Board::default() }, &store, &busy, url, "88fe6ad"));

        // Explicitly sent by hand (`Sent::by_hand`) -> never auto-evicted even if PR moved on
        // or a later same-head review approved without sending.
        let mut by_hand_store = Store::default();
        by_hand_store.prs.insert(
            "northwind/atlas#639".into(),
            Tracked {
                rounds: vec![
                    sent_round("88fe6ad111111111111111111111111111111111", now - 60_000, true),
                    Round {
                        note: Some(NOTHING_TO_RAISE.into()),
                        ..Round::new("88fe6ad111111111111111111111111111111111", ReviewStage::Kept, now - 10_000)
                    },
                ],
                ..Default::default()
            },
        );
        assert!(!is_queued_review_stale(&board, &by_hand_store, &empty_busy, url, "88fe6ad"));
        assert!(!is_queued_review_stale(&Board { prs: vec![advanced_open], ..Board::default() }, &by_hand_store, &empty_busy, url, "88fe6ad"));

        // Transiently absent from board.prs with no superseding store round -> NOT evicted.
        assert!(!is_queued_review_stale(&Board::default(), &store, &empty_busy, url, "88fe6ad"));
    }
}
