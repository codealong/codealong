//! Your answers to what a PR asks you (board/asked.rs `PrAsked`).
//!
//! The answers you pick are posted as one comment of yours, in the words the window showed you
//! (`answer`), and only by your click. That puts the questions away, as Dismiss does (`put_away`):
//! by their own words, so one asked anew in others comes back. A teammate's agent's card
//! (`PrAsked::from`) is put away whole, and what you answered goes back to that agent
//! (sharing/network/cards.rs `settled`).
//!
//! Kept in pr-answers.json, this machine's own: what you say on the PR is what your other machines
//! go by.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use anyhow::{bail, ensure, Result};
use codealong_peer::pr::PrQuestion;
use serde::{Deserialize, Serialize};

use crate::engine::Handle;
use crate::model::TeamAsk;
use crate::prlinks::pr_key;
use crate::sharing::network::requests;
use crate::util::{now_ms, DAY_MS};

/// How long what's kept of a PR outlasts the last thing done about it.
const KEEP_MS: i64 = 60 * DAY_MS;
const FILE: &str = "pr-answers.json";
const WHAT: &str = "your answers to pull requests";

/// What's kept of each PR, by its key (`pr_key`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    prs: BTreeMap<String, OfPr>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct OfPr {
    /// The questions you answered or put away.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    away: Vec<Away>,
    /// When it last changed.
    at: i64,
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

fn words(questions: &[PrQuestion]) -> impl Iterator<Item = &String> {
    questions.iter().map(|q| &q.question.question)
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

/// What's kept, read again only once the file changes; nothing where it doesn't read.
pub fn kept() -> Arc<Kept> {
    static KEPT: crate::store::Cached<Kept> = crate::store::Cached::new();
    KEPT.read_or_default(&crate::config::support_dir().join(FILE))
}

fn change(now: i64, f: impl FnOnce(&mut Kept)) -> Result<()> {
    crate::store::change(&crate::config::support_dir().join(FILE), WHAT, |k: &mut Kept| {
        k.prs.retain(|_, p| now - p.at <= KEEP_MS);
        f(k);
        true
    })
    .map(|_| ())
}

/// Puts `questions` of PR `pr` away, as the window showed them: they're not asked again in those
/// words. `answers`: what you answered, by question, where you did rather than dismiss them; none
/// of them where you said it in words of your own on the PR. A teammate's agent that asked is told
/// those, and nobody is told of a dismissal.
pub fn put_away(engine: &Handle, pr: &str, questions: &[String], answers: Option<&BTreeMap<String, String>>) -> Result<()> {
    settled(engine, pr, questions, answers, None)
}

/// `put_away`, for answers posted as the comment at `posted` where they were.
fn settled(engine: &Handle, pr: &str, questions: &[String], answers: Option<&BTreeMap<String, String>>, posted: Option<&str>) -> Result<()> {
    let board = engine.board();
    let by = board.prs.iter().find(|p| pr_key(&p.key) == pr_key(pr)).and_then(|p| p.asked.as_ref()?.session.as_deref());
    for (card, answers) in cards_settled(&requests::open(), pr, questions, answers, posted) {
        crate::sharing::network::cards::settled(engine, &card.project, &card.id, answers, posted)?;
    }
    change(now_ms(), |k| k.put_away(pr, questions, by, now_ms()))?;
    engine.asks_changed();
    Ok(())
}

/// Answers that say only that they're on the PR.
static ON_THE_PR: BTreeMap<String, String> = BTreeMap::new();

/// The teammates' agents' cards that `questions` of PR `pr`, answered or put away, settle, with what
/// each agent is told: the card that asks them, and with a review of yours, whose words answer every
/// card there is, the others too. They're found in what's asked of you, not on the board: the review
/// that answered them has taken them off it by now (board/teamasks.rs).
fn cards_settled<'a>(open: &'a requests::Open, pr: &str, questions: &[String], answers: Option<&'a BTreeMap<String, String>>, posted: Option<&str>) -> Vec<(&'a TeamAsk, Option<&'a BTreeMap<String, String>>)> {
    let cards = || open.asks.get(&pr_key(pr)).into_iter().flatten().filter_map(|a| Some((a, a.card.as_ref()?)));
    let shown = cards().find(|(_, c)| words(&c.questions).any(|q| questions.contains(q))).map(|(a, _)| &a.id);
    let reviewed = answers.is_some() && posted.is_none();
    cards().filter(|(a, _)| reviewed || Some(&a.id) == shown).map(|(a, _)| (a, if Some(&a.id) == shown { answers } else { Some(&ON_THE_PR) })).collect()
}

/// The PRs an answer is on its way to.
static POSTING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Holds a PR's place among them until it's dropped, however its answer went.
struct Posting(String);

impl Posting {
    fn of(pr: &str) -> Result<Posting> {
        let key = pr_key(pr);
        let mut on = POSTING.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(on.get_or_insert_default().insert(key.clone()), "Your answer is on its way.");
        Ok(Posting(key))
    }
}

impl Drop for Posting {
    fn drop(&mut self) {
        POSTING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().remove(&self.0);
    }
}

/// Your phone's review of PR `pr` said something: that answers the teammates' agents' cards on it, as
/// it would said on GitHub (board/teamasks.rs). The phone doesn't say what you picked, so they're told
/// your answer is on the PR.
pub fn reviewed_with_words(engine: &Handle, pr: &str) {
    // The review is on the PR all the same, and answers them here once GitHub is read.
    if let Err(e) = put_away(engine, pr, &[], Some(&ON_THE_PR)) {
        eprintln!("Teammates' agents' questions on {pr}: {e:#}");
    }
}

/// Posts `text`, your `answers` to `questions` (by question) as the window showed them, as your
/// comment on PR `pr`, which puts the questions away. `answers` has none where they came as `text`
/// alone, from your phone. One at a time for a PR, whatever windows show it.
pub fn answer(engine: &Handle, pr: &str, questions: &[String], answers: &BTreeMap<String, String>, text: &str) -> Result<()> {
    let text = text.trim();
    ensure!(!text.is_empty(), "There's nothing to post.");
    let Some((slug, number)) = pr.rsplit_once('#').and_then(|(slug, n)| Some((slug, n.parse().ok()?))) else { bail!("{pr} isn't a PR.") };
    let _posting = Posting::of(pr)?;
    let url = crate::github::comment(slug, number, text)?;
    let kept = settled(engine, pr, questions, Some(answers), Some(&url));
    engine.pr_changed();
    kept.map_err(|e| anyhow::anyhow!("Your answer is on the PR, but Codealong couldn't put the questions away: {e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR: &str = "Northwind/Shop#12";
    const NOW: i64 = 1_800_000_000_000;

    fn question(text: &str) -> PrQuestion {
        serde_json::from_value(serde_json::json!({ "question": { "question": text, "options": [] }, "replies": [] })).unwrap()
    }

    /// A review that answers a card has it off the board before its answers are settled, so they go
    /// back by what's asked of you, whatever the board shows by then. Its words answer every card on
    /// the PR, from your phone too; a comment with one card's answers, and Dismiss, settle that one.
    #[test]
    fn a_cards_answers_go_back_though_the_review_took_it_off_the_board() {
        let ask = |id: &str, text: &str, card: bool| TeamAsk {
            id: id.into(), project: "Northwind".into(), from: "Sam".into(), bot: None, text: text.into(), at: NOW, draft: None,
            card: card.then(|| codealong_peer::pr::AskCard { text: None, by: None, questions: vec![question(text)] }),
        };
        let open = requests::Open { asks: [(pr_key(PR), vec![ask("m-1", "Ship it?", true), ask("m-2", "Five retries?", true), ask("m-3", "In words?", false)])].into(), ..Default::default() };
        let picks: BTreeMap<String, String> = [("Five retries?".to_string(), "Three".to_string())].into();
        let told = |pr: &str, questions: &[&str], answers: Option<&BTreeMap<String, String>>, posted: Option<&str>| {
            let questions: Vec<String> = questions.iter().map(|q| q.to_string()).collect();
            cards_settled(&open, pr, &questions, answers, posted).into_iter().map(|(a, said)| (a.id.clone(), said.map(BTreeMap::len))).collect::<Vec<_>>()
        };
        let at = |id: &str, said: Option<usize>| (id.to_string(), said);
        assert_eq!(told(PR, &["Five retries?"], Some(&picks), None), [at("m-1", Some(0)), at("m-2", Some(1))]);
        assert_eq!(told(PR, &[], Some(&ON_THE_PR), None), [at("m-1", Some(0)), at("m-2", Some(0))], "your phone's");
        assert_eq!(told(PR, &["Five retries?"], Some(&picks), Some("https://github.com/northwind/shop/pull/12#issuecomment-1")), [at("m-2", Some(1))]);
        assert_eq!(told(PR, &["Ship it?"], None, None), [at("m-1", None)]);
        assert!(told(PR, &["The reviewer's?"], None, None).is_empty() && told("northwind/shop#13", &["Ship it?"], Some(&picks), None).is_empty());
    }

    #[test]
    fn one_answer_goes_to_a_pr_at_a_time() {
        let first = Posting::of("northwind/kestrel#1").unwrap();
        assert!(Posting::of("Northwind/Kestrel#1").is_err());
        assert!(Posting::of("northwind/kestrel#2").is_ok());
        drop(first);
        assert!(Posting::of("northwind/kestrel#1").is_ok());
    }

    #[test]
    fn what_was_kept_reads_back_and_a_repo_goes_by_any_case() {
        let mut k = Kept::default();
        k.put_away(PR, &["Now?".into(), "Now?".into()], Some("claude:claude:rev"), NOW);
        let back: Kept = serde_json::from_str(&serde_json::to_string(&k).unwrap()).unwrap();
        assert_eq!(back, k);
        assert_eq!(back.away("northwind/shop#12").collect::<Vec<_>>(), [&Away { question: "Now?".into(), by: Some("claude:claude:rev".into()) }]);
        assert!(back.is_away(PR, "Now?") && !back.is_away(PR, "Which?"));
        // An older pr-answers.json with legacy `told` entries still parses cleanly.
        let legacy: Kept = serde_json::from_str(r#"{"prs":{"northwind/shop#12":{"away":[{"question":"Now?"}],"told":{"bot":"b-1","at":1,"questions":["Now?"]},"at":1}}}"#).unwrap();
        assert!(legacy.is_away(PR, "Now?"));
    }
}
