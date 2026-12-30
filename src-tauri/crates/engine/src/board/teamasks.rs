//! What teammates' agents asked you about a PR (`TeamAsk`, sharing/network/requests.rs), and when
//! you've answered. A question waits until you've said something on the PR since it reached
//! you, a review or a comment on GitHub, however you gave it, until the PR merges or closes, or
//! until you put it away with Done (requests.rs `done`, which leaves it out of what's asked here).
//! A comment posted as the reply to one question, your bot's draft (drafts.rs `reply`), puts that
//! one away and answers no other: you were asked about each.
//!
//! A card's questions (`TeamAsk::card`) take more than an approval: one without words of yours leaves
//! them open, as it does what a PR asks you itself (asked.rs).
//!
//! What Codealong's agent posts or submits for you reads as yours on GitHub and answers nobody: a
//! question it cleared would go unanswered with nobody told. This machine knows its own agent's
//! posts and submissions. Of another machine's it knows only the latest, so once one of those has
//! reviewed the PR since the question, only your latest review counts, never a comment.

use super::*;

/// How far a review Codealong submitted can be, by GitHub's clock, from when this machine says it
/// did.
const SLACK_MS: i64 = 30_000;

/// The questions about PR `key` (`pr_key`) that wait on you, the longest wait first: none once
/// it's merged or closed, nor those you've spoken on it since.
pub(super) fn unanswered(p: &PrRaw, key: &str, login: Option<&str>, links: &PrLinks) -> Vec<TeamAsk> {
    let Some(asks) = links.team_asks.get(key).filter(|_| p.state.is_open()) else { return vec![] };
    let mut left: Vec<TeamAsk> = asks.iter().filter(|a| !answered(p, key, login, links, a.at, a.card.is_some())).cloned().collect();
    left.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
    left
}

/// Whether you, not an agent of yours, said something on the PR after `at`: for a card's questions
/// (`words`), more than an approval alone.
fn answered(p: &PrRaw, key: &str, login: Option<&str>, links: &PrLinks, at: i64, words: bool) -> bool {
    let submitted = links.agent_submitted.get(key).map(Vec::as_slice).unwrap_or_default();
    let yours = |t: i64| t > at && !submitted.iter().any(|s| (t - s).abs() <= SLACK_MS);
    if p.last_review.as_ref().filter(|r| !(words && wordless(r))).and_then(|r| r.at).is_some_and(yours) {
        return true;
    }
    if links.reviewed_elsewhere.get(key).is_some_and(|t| *t > at) {
        return false;
    }
    p.said.iter()
        .filter(|s| s.asked.is_none() && login.is_some_and(|me| s.who.eq_ignore_ascii_case(me)))
        .filter(|s| !s.url.as_ref().is_some_and(|u| links.agent_posts.contains(u) || links.replies.contains(u)))
        .any(|s| yours(s.at) && !(words && approves_only(p, s)))
}

/// An approval of yours with no words of your own.
fn wordless(r: &LastReview) -> bool {
    r.state == LastReviewState::Approved && !r.words
}

/// What you said on the PR is that approval: a review has no link of its own, and is dated as your
/// last one is.
pub(super) fn approves_only(p: &PrRaw, s: &crate::github::Said) -> bool {
    s.url.is_none() && p.last_review.as_ref().is_some_and(|r| wordless(r) && r.at.is_some_and(|at| (at - s.at).abs() <= SLACK_MS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::fixtures::pr as raw;
    use crate::github::Said;

    const KEY: &str = "northwind/shop#12";

    fn ask(id: &str, at: i64) -> TeamAsk {
        TeamAsk { id: id.into(), project: "Northwind".into(), from: "Sam".into(), bot: None, text: "Is the retry limit right?".into(), at, card: None, draft: None, seen_to: false }
    }

    fn links(asks: Vec<TeamAsk>) -> PrLinks {
        PrLinks { team_asks: [(KEY.to_string(), asks)].into(), ..PrLinks::default() }
    }

    fn said(who: &str, at: i64, url: Option<&str>) -> Said {
        Said { who: who.into(), at, asked: None, url: url.map(String::from) }
    }

    fn pr() -> PrRaw {
        raw(PrState::Open, 0)
    }

    fn ids(p: &PrRaw, links: &PrLinks) -> Vec<String> {
        unanswered(p, KEY, Some("gwen"), links).into_iter().map(|a| a.id).collect()
    }

    fn reviewed(at: i64) -> PrRaw {
        PrRaw { last_review: Some(LastReview { state: LastReviewState::Commented, commit: None, at: Some(at), words: false }), ..pr() }
    }

    #[test]
    fn a_question_waits_until_you_speak_on_the_pr_after_it() {
        let l = links(vec![ask("late", 300_000), ask("early", 100_000)]);
        assert_eq!(ids(&pr(), &l), ["early", "late"], "the longest wait first");
        assert_eq!(ids(&PrRaw { said: vec![said("Gwen", 200_000, None), said("sam", 400_000, None)], ..pr() }, &l), ["late"], "someone else's words answer nothing");
        assert_eq!(ids(&reviewed(90_000), &l), ["early", "late"], "nor yours from before");
        assert!(ids(&reviewed(400_000), &l).is_empty());
        for state in [PrState::Merged, PrState::Closed] {
            assert!(ids(&PrRaw { state, ..pr() }, &l).is_empty());
        }
        assert!(unanswered(&pr(), "northwind/shop#13", Some("gwen"), &l).is_empty());
    }

    #[test]
    fn an_approval_without_a_word_leaves_a_cards_questions_open() {
        let card = codealong_peer::pr::AskCard { text: None, by: None, questions: vec![] };
        let l = links(vec![TeamAsk { card: Some(card), ..ask("card", 100_000) }, ask("plain", 100_000)]);
        let approved = |words: bool| PrRaw { said: vec![said("gwen", 200_000, None)], last_review: Some(LastReview { state: LastReviewState::Approved, commit: None, at: Some(200_000), words }), ..pr() };
        assert_eq!(ids(&approved(false), &l), ["card"]);
        assert!(ids(&approved(true), &l).is_empty(), "one with your answers in it does");
        assert!(ids(&reviewed(200_000), &l).is_empty(), "as a comment does");
    }

    #[test]
    fn what_your_agent_posts_or_submits_for_you_answers_nobody() {
        let mut l = links(vec![ask("q", 100_000)]);
        l.agent_posts.insert("https://github.com/northwind/shop/pull/12#issuecomment-1".into());
        let posted = said("gwen", 200_000, Some("https://github.com/northwind/shop/pull/12#issuecomment-1"));
        assert_eq!(ids(&PrRaw { said: vec![posted.clone()], ..pr() }, &l), ["q"]);
        l.agent_submitted.insert(KEY.into(), vec![250_000]);
        let submitted = PrRaw { said: vec![posted, said("gwen", 251_000, None)], ..reviewed(251_000) };
        assert_eq!(ids(&submitted, &l), ["q"], "a review it submitted is no answer of yours");
        assert!(ids(&PrRaw { said: vec![said("gwen", 300_000, None)], ..submitted }, &l).is_empty(), "your own comment is");
    }

    #[test]
    fn a_reply_posted_to_one_question_leaves_the_others_waiting() {
        let mut l = links(vec![ask("q", 100_000)]);
        let url = "https://github.com/northwind/shop/pull/12#issuecomment-2";
        let replied = PrRaw { said: vec![said("gwen", 200_000, Some(url))], ..pr() };
        l.replies.insert(url.into());
        assert_eq!(ids(&replied, &l), ["q"]);
        assert!(ids(&PrRaw { said: vec![said("gwen", 200_000, Some(url)), said("gwen", 300_000, None)], ..pr() }, &l).is_empty(), "a comment of your own answers all");
    }

    #[test]
    fn a_comment_counts_for_nothing_once_another_machine_reviewed_the_pr_since() {
        let mut l = links(vec![ask("q", 100_000)]);
        let commented = PrRaw { said: vec![said("gwen", 200_000, None)], ..pr() };
        l.reviewed_elsewhere.insert(KEY.into(), 90_000);
        assert!(ids(&commented, &l).is_empty(), "one from before the question can't have posted it");
        l.reviewed_elsewhere.insert(KEY.into(), 400_000);
        assert_eq!(ids(&commented, &l), ["q"], "it may be that machine's agent's");
        assert!(ids(&PrRaw { said: commented.said, ..reviewed(200_000) }, &l).is_empty(), "your review still answers it");
    }

    #[test]
    fn without_your_login_only_your_review_answers() {
        let l = links(vec![ask("q", 100_000)]);
        assert_eq!(unanswered(&PrRaw { said: vec![said("gwen", 200_000, None)], ..pr() }, KEY, None, &l).len(), 1);
        assert!(unanswered(&reviewed(200_000), KEY, None, &l).is_empty());
    }
}
