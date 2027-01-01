//! What a PR asks you (`PrAsked`): the questions its reviewer found in its description and its
//! discussion, with the answers it suggests (autoreview/questions.rs), until you've answered them;
//! or a teammate's agent's card about the PR, which goes first. One thing asks you about a PR at a
//! time:
//!
//! - A teammate's agent's card (`TeamAsk::card`) asks before the reviewer does: it knows what it
//!   needs, and offers its own answers.
//! - Else the reviewer's questions, less any you already answered or put away (`pranswers::Kept`).
//! - Your bots' own asks stay on the bots themselves, never over a PR's review box.
//!
//! What you say on the PR yourself answers them, as it does a teammate's agent's question
//! (teamasks.rs), an approval too where it has words of yours. One without says nothing of them: a PR
//! can be approved with what it asked still open, and what merges then is a record of a decision
//! nobody made.

use std::collections::BTreeMap;

use codealong_peer::pr::PrQuestions;
use serde::{Deserialize, Serialize};

use super::*;
use crate::prlinks::pr_key;

/// How far a review Codealong posted or submitted can be, by GitHub's clock, from when a machine
/// of yours says it did.
const SLACK_MS: i64 = 30_000;

/// What PR `key` (`pr_key`) asks you, by its reviewer, while it's open and you've said nothing on
/// it since what that review read of it.
pub(super) fn unanswered(p: &PrRaw, key: &str, login: Option<&str>, links: &PrLinks) -> Option<PrAsked> {
    let q = links.asks.get(key).filter(|_| p.state.is_open())?;
    if spoke(p, key, login, links, q) {
        return None;
    }
    Some(PrAsked { count: q.questions.len(), at: q.at, questions: q.questions.clone(), agent: Some(q.agent.clone()), session: q.session.clone(), from: None, bot: None })
}

/// Whether you, not an agent of yours, said something on the PR since the review that found `q`
/// read it. Your approval says nothing without words of yours. Another machine's agent's review is known only by
/// when it was posted.
fn spoke(p: &PrRaw, key: &str, login: Option<&str>, links: &PrLinks, q: &PrQuestions) -> bool {
    let near = |a: i64, b: i64| (a - b).abs() <= SLACK_MS;
    let submitted = links.agent_submitted.get(key).map(Vec::as_slice).unwrap_or_default();
    let agents = |s: &crate::github::Said| near(s.at, q.at) || submitted.iter().any(|t| near(s.at, *t)) || s.url.as_ref().is_some_and(|u| links.agent_posts.contains(u) || links.replies.contains(u));
    p.said.iter().filter(|s| s.asked.is_none() && s.at > q.from && login.is_some_and(|me| s.who.eq_ignore_ascii_case(me))).any(|s| !agents(s) && !super::teamasks::approves_only(p, s))
}

/// Which of a PR's questions are put to you: a teammate's agent's card, else what its reviewer
/// found, less what you put away.
pub fn who_asks(prs: &mut [PrItem], kept: &Kept) {
    for pr in prs.iter_mut().filter(|p| p.state.is_open()) {
        let key = pr_key(&pr.key);
        let reviewers = pr.asked.take().and_then(|mut a| {
            a.questions.retain(|q| !kept.is_away(&key, &q.question.question));
            a.count = a.questions.len();
            (a.count > 0).then_some(a)
        });
        // A card you put away is gone from what's asked, and one asked anew in its words is asked.
        let card = pr.team_asks.iter().filter(|a| a.waits()).find_map(by_teammate);
        pr.asked = card.or(reviewers);
    }
}

/// What a teammate's agent asks you with a card, as the PR's.
fn by_teammate(a: &TeamAsk) -> Option<PrAsked> {
    let card = a.card.as_ref()?;
    let from = AskedBy { id: a.id.clone(), name: a.asker(), project: a.project.clone(), text: card.text.clone(), by: card.by.clone() };
    Some(PrAsked { count: card.questions.len(), at: a.at, questions: card.questions.clone(), agent: None, session: None, from: Some(from), bot: None })
}

/// What's kept of each PR, by its key (`pr_key`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub(crate) prs: BTreeMap<String, OfPr>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct OfPr {
    /// The questions you answered or put away.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    away: Vec<Away>,
    /// When it last changed.
    pub(crate) at: i64,
}

/// A question you answered or put away, in its own words, and the session that wrote it, by its key,
/// whose boundary group keeps them in; none where nothing says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Away {
    pub question: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

impl Kept {
    fn of(&self, pr: &str) -> Option<&OfPr> {
        self.prs.get(&pr_key(pr))
    }

    /// The questions of PR `pr` you answered or put away.
    pub fn away(&self, pr: &str) -> impl Iterator<Item = &Away> {
        self.of(pr).into_iter().flat_map(|p| &p.away)
    }

    pub fn is_away(&self, pr: &str, question: &str) -> bool {
        self.away(pr).any(|a| a.question == question)
    }

    pub fn put_away(&mut self, pr: &str, questions: &[String], by: Option<&str>, at: i64) {
        let of = self.prs.entry(pr_key(pr)).or_default();
        for q in questions {
            if !of.away.iter().any(|a| a.question == *q) {
                of.away.push(Away { question: q.clone(), by: by.map(String::from) });
            }
        }
        of.at = at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::fixtures::pr as raw;
    use crate::github::Said;
    use codealong_peer::api::Question;
    use codealong_peer::pr::PrQuestion;

    const KEY: &str = "northwind/shop#12";
    const MIN: i64 = 60_000;
    const FROM: i64 = 100 * MIN;
    const NOW: i64 = 200 * MIN;

    fn question(text: &str, since: i64) -> PrQuestion {
        PrQuestion { question: Question { question: text.into(), header: None, options: vec![], multi_select: false, form: None }, replies: vec![], unchecked: None, since }
    }

    fn found(texts: &[&str]) -> PrQuestions {
        PrQuestions { from: FROM, at: FROM + 10 * MIN, agent: "Codex".into(), session: Some("codex:codex:rev".into()), questions: texts.iter().map(|t| question(t, FROM)).collect() }
    }

    fn links() -> PrLinks {
        PrLinks { asks: [(KEY.to_string(), found(&["Five retries?"]))].into(), ..PrLinks::default() }
    }

    fn said(at: i64, url: Option<&str>) -> Said {
        Said { who: "Gwen".into(), at, asked: None, url: url.map(String::from) }
    }

    fn waits(p: PrRaw, l: &PrLinks) -> bool {
        unanswered(&p, KEY, Some("gwen"), l).is_some()
    }

    #[test]
    fn what_a_pr_asks_waits_until_you_speak_on_it() {
        let l = links();
        let open = || raw(PrState::Open, 0);
        let url = Some("https://github.com/northwind/shop/pull/12#issuecomment-1");
        assert!(waits(open(), &l));
        assert!(waits(PrRaw { said: vec![said(FROM - 1, url)], ..open() }, &l), "the review read what you said before");
        assert!(!waits(PrRaw { said: vec![said(FROM + MIN, url)], ..open() }, &l), "you answered while it was written");
        assert!(!waits(PrRaw { said: vec![said(NOW, url)], ..open() }, &l));
        assert!(waits(PrRaw { said: vec![Said { who: "ana".into(), ..said(NOW, url) }], ..open() }, &l), "someone else's words");
        assert!(!waits(raw(PrState::Merged, 0), &l));
        assert!(unanswered(&open(), "northwind/shop#13", Some("gwen"), &l).is_none());
    }

    #[test]
    fn neither_your_approval_nor_what_your_agents_post_answers_for_you() {
        let mut l = links();
        let open = || raw(PrState::Open, 0);
        let gave = |state| PrRaw { said: vec![said(NOW, None)], last_review: Some(LastReview { state, commit: None, at: Some(NOW), words: false }), ..open() };
        assert!(waits(gave(LastReviewState::Approved), &l));
        let answers = PrRaw { last_review: gave(LastReviewState::Approved).last_review.map(|r| LastReview { words: true, ..r }), ..gave(LastReviewState::Approved) };
        assert!(!waits(answers, &l), "one with your answers in it does");
        assert!(!waits(gave(LastReviewState::Commented), &l), "a review with words does");
        // The review that found them, posted as you: here by its link, from another machine by when.
        assert!(waits(PrRaw { said: vec![said(FROM + 10 * MIN + 5_000, Some("https://x/1"))], ..open() }, &l));
        l.agent_posts.insert("https://x/2".into());
        assert!(waits(PrRaw { said: vec![said(NOW, Some("https://x/2"))], ..open() }, &l));
        l.agent_submitted.insert(KEY.into(), vec![NOW + 4_000]);
        assert!(waits(gave(LastReviewState::Changes), &l), "nor a review submitted for you");
    }

    fn put(texts: &[&str], kept: &Kept) -> Option<PrAsked> {
        let mut prs = [pr_item_of(texts)];
        who_asks(&mut prs, kept);
        prs[0].asked.clone()
    }

    fn pr_item_of(texts: &[&str]) -> PrItem {
        let l = if texts.is_empty() { PrLinks::default() } else { PrLinks { asks: [(KEY.to_string(), found(texts))].into(), ..PrLinks::default() } };
        let p = raw(PrState::Open, 0);
        let asked = unanswered(&p, KEY, Some("gwen"), &l);
        PrItem { key: "Northwind/shop#12".into(), asked, ..pr_card(&[], &[], "Northwind/shop", &HashMap::new(), &p, Some("gwen"), &PrLinks::default(), &BTreeSet::new()) }
    }

    fn card(id: &str, at: i64, texts: &[&str]) -> TeamAsk {
        let card = codealong_peer::pr::AskCard { text: None, by: Some("2026-12-30".into()), questions: texts.iter().map(|t| question(t, at)).collect() };
        TeamAsk { id: id.into(), project: "Northwind".into(), from: "Sam".into(), bot: None, text: String::new(), at, card: Some(card), draft: None }
    }

    #[test]
    fn a_pr_asks_only_what_it_or_a_teammates_agent_asks() {
        let kept = Kept::default();
        assert_eq!(put(&[], &kept), None);
        let asked = put(&["Five retries?"], &kept).unwrap();
        assert_eq!((asked.count, asked.agent.as_deref(), asked.bot), (1, Some("Codex"), None));
    }

    #[test]
    fn a_teammates_agents_card_asks_before_the_reviewer_does() {
        let with = |asks: Vec<TeamAsk>, kept: &Kept| {
            let mut prs = [PrItem { team_asks: asks, ..pr_item_of(&["Five retries?"]) }];
            who_asks(&mut prs, kept);
            prs[0].asked.clone().unwrap()
        };
        let mut kept = Kept::default();
        let asked = with(vec![card("m-1", NOW, &["Ship it?"])], &kept);
        let from = asked.from.unwrap();
        assert_eq!((from.id.as_str(), from.name.as_str(), from.by.as_deref(), asked.questions[0].question.question.as_str(), asked.bot), ("m-1", "Sam’s agent", Some("2026-12-30"), "Ship it?", None));
        // Asked anew in the same words, it's asked: only the reviewer's words stay away.
        kept.put_away(KEY, &["Ship it?".to_string()], None, NOW);
        assert!(with(vec![card("m-2", NOW, &["Ship it?"])], &kept).from.is_some());
    }

    #[test]
    fn what_you_put_away_stays_away_while_its_asked_in_the_same_words() {
        let mut kept = Kept::default();
        kept.put_away(KEY, &["Five retries?".to_string()], None, NOW);
        assert_eq!(put(&["Five retries?"], &kept), None);
        let left = put(&["Five retries?", "Three retries?"], &kept).unwrap();
        assert_eq!((left.count, left.questions[0].question.question.as_str()), (1, "Three retries?"));
    }
}
