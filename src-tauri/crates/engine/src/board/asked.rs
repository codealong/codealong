//! What a PR asks you (`PrAsked`): the questions its reviewer found in its description and its
//! discussion, with the answers it suggests (autoreview/questions.rs), until you've answered them;
//! or a bot's own card about the PR, which goes first. One thing asks you about a PR at a time:
//!
//! - A bot of yours with a question open about the PR asks it, whatever the reviewer found: it has
//!   what you told it before to go by, and its card is what's answered.
//! - A teammate's agent's card (`TeamAsk::card`) asks before the reviewer does: it knows what it
//!   needs, and offers its own answers.
//! - Questions a bot already put to you, open since or answered, aren't put to you again in the
//!   reviewer's words while its reply is on its way to the PR (`SETTLES_MS`). Nor is a teammate's
//!   card, by a bot that's told of those, and the PR doesn't wait on you for it (`TeamAsk::seen_to`).
//! - A PR that's a bot's, by hand-over, by its work or as the last to ask you about it, has the bot
//!   told of what's asked, and a while to ask it itself (pranswers.rs `PREPARES_MS`).
//!   Of a teammate's agent's words, only one you set to draft your replies to those is.
//! - Else they're yours to answer as they came.
//!
//! What you say on the PR yourself answers them, as it does a teammate's agent's question
//! (teamasks.rs), an approval too where it has words of yours. One without says nothing of them: a PR
//! can be approved with what it asked still open, and what merges then is a record of a decision
//! nobody made.

use codealong_peer::pr::PrQuestions;

use super::*;
use crate::pranswers::Kept;

/// How far a review Codealong posted or submitted can be, by GitHub's clock, from when a machine
/// of yours says it did.
const SLACK_MS: i64 = 30_000;
/// How long a bot's asking you, or your answer to it, keeps the same question from being put to you
/// again: its reply goes on the PR in that time, or the question still waits.
const SETTLES_MS: i64 = DAY_MS;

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

/// Which of a PR's questions are put to you, and by whom, once the board has its bots: a bot's open
/// card, else a teammate's agent's, else what its reviewer found, less what you put away or a bot
/// has seen to. `owner`: the bot a PR is with (bots/owner.rs), by its id.
pub fn who_asks(prs: &mut [PrItem], bots: &[crate::bots::Item], owner: impl Fn(&str) -> Option<String>, kept: &Kept, now: i64) {
    for pr in prs.iter_mut().filter(|p| p.state.is_open()) {
        let key = crate::prlinks::pr_key(&pr.key);
        if let Some(asked) = by_bot(&key, bots) {
            pr.asked = Some(asked);
            continue;
        }
        let last = bots.iter().filter_map(|b| Some((*b.asked_about.get(&key)?, b))).max_by_key(|(at, _)| *at);
        let seen_to = |at: i64, since: i64| at >= since && now - at < SETTLES_MS;
        // Only a bot that's told of teammates' cards can have asked you what one does.
        let drafter = bots.iter().filter(|b| b.bot.drafts_replies).filter_map(|b| b.asked_about.get(&key)).max();
        for card in pr.team_asks.iter_mut().filter(|a| a.card.is_some()) {
            card.seen_to = drafter.is_some_and(|at| seen_to(*at, card.at));
        }
        let reviewers = pr.asked.take().and_then(|mut a| {
            a.questions.retain(|q| !kept.is_away(&key, &q.question.question) && !last.is_some_and(|(at, _)| seen_to(at, q.since)));
            a.count = a.questions.len();
            (a.count > 0).then_some(a)
        });
        // A card you put away is gone from what's asked, and one asked anew in its words is asked.
        let card = pr.team_asks.iter().filter(|a| a.waits()).find_map(by_teammate);
        let Some(mut asked) = card.or(reviewers) else { continue };
        let mine = |b: &&crate::bots::Item| can_ask(b) && (asked.from.is_none() || b.bot.drafts_replies);
        let drafts = || asked.from.as_ref().and_then(|f| bots.iter().find(|b| mine(b) && b.project.as_deref() == Some(f.project.as_str())));
        let with = owner(&pr.key).and_then(|id| bots.iter().find(|b| b.bot.id == id)).filter(mine).or(last.map(|(_, b)| b).filter(mine)).or_else(drafts);
        let bot = with.filter(|b| kept.has_time(&key, &b.bot.id, &asked.questions, now)).map(|b| AskingBot { id: b.bot.id.clone(), name: b.bot.name.clone(), preparing: true });
        asked.bot = bot;
        pr.asked = Some(asked);
    }
}

/// What a teammate's agent asks you with a card, as the PR's.
fn by_teammate(a: &TeamAsk) -> Option<PrAsked> {
    let card = a.card.as_ref()?;
    let from = AskedBy { id: a.id.clone(), name: a.asker(), project: a.project.clone(), text: card.text.clone(), by: card.by.clone() };
    Some(PrAsked { count: card.questions.len(), at: a.at, questions: card.questions.clone(), agent: None, session: None, from: Some(from), bot: None })
}

/// Whether a bot can be told of something and ask you about it: here, and neither paused nor put
/// away.
fn can_ask(b: &crate::bots::Item) -> bool {
    !b.bot.paused && b.bot.archived_at.is_none() && !b.bot.id.starts_with('@')
}

/// The bot whose open card asks you about PR `key`, the one that has waited longest, with how many
/// questions its cards about it hold.
fn by_bot(key: &str, bots: &[crate::bots::Item]) -> Option<PrAsked> {
    let about = |b: &crate::bots::Item| b.asks.iter().filter(|a| crate::bots::is_about(&a.about, key)).map(|a| (a.at, a.questions.len().max(1))).collect::<Vec<_>>();
    let (b, asks) = bots.iter().filter(|b| b.bot.archived_at.is_none()).map(|b| (b, about(b))).filter(|(_, asks)| !asks.is_empty()).min_by_key(|(_, asks)| asks.iter().map(|(at, _)| *at).min())?;
    Some(PrAsked {
        count: asks.iter().map(|(_, n)| n).sum(),
        at: asks.iter().map(|(at, _)| *at).min().unwrap_or_default(),
        questions: vec![],
        agent: None,
        session: None,
        from: None,
        bot: Some(AskingBot { id: b.bot.id.clone(), name: b.bot.name.clone(), preparing: false }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::fixtures::pr as raw;
    use crate::bots::{Bot, Item};
    use crate::github::Said;
    use crate::pranswers::PREPARES_MS;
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

    fn bot(id: &str) -> Item {
        Item { bot: Bot { id: id.into(), name: "Triage".into(), ..Bot::default() }, ..Item::default() }
    }

    fn asking(id: &str, at: i64, about: &str) -> Item {
        let ask = crate::bots::voice::OpenAsk { id: "ask-1".into(), at, about: vec![about.into()], questions: vec![question("Five?", 0).question, question("Ship?", 0).question], ..Default::default() };
        Item { asks: vec![ask], asked_about: [(KEY.to_string(), at)].into(), ..bot(id) }
    }

    fn put(texts: &[&str], bots: &[Item], owner: Option<&str>, kept: &Kept, now: i64) -> Option<PrAsked> {
        let item = pr_item_of(texts);
        let mut prs = [item];
        who_asks(&mut prs, bots, |_| owner.map(String::from), kept, now);
        prs[0].asked.clone()
    }

    fn pr_item_of(texts: &[&str]) -> PrItem {
        let l = PrLinks { asks: [(KEY.to_string(), found(texts))].into(), ..PrLinks::default() };
        let p = raw(PrState::Open, 0);
        let asked = unanswered(&p, KEY, Some("gwen"), &l);
        PrItem { key: "Northwind/shop#12".into(), asked, ..pr_card(&[], &[], "Northwind/shop", &HashMap::new(), &p, Some("gwen"), &PrLinks::default(), &BTreeSet::new()) }
    }

    #[test]
    fn a_bots_open_card_about_a_pr_goes_before_the_reviewers_words() {
        let kept = Kept::default();
        let url = "https://github.com/northwind/shop/pull/12";
        let asked = put(&["Five retries?"], &[asking("b-1", NOW, url)], None, &kept, NOW).unwrap();
        assert_eq!((asked.count, asked.questions.len(), asked.bot.as_ref().map(|b| (b.id.as_str(), b.preparing))), (2, 0, Some(("b-1", false))));
        // About a PR nothing was found on too, and only that one.
        let mut prs = [PrItem { asked: None, ..pr_item_of(&[]) }];
        who_asks(&mut prs, &[asking("b-1", NOW, "northwind/shop#12")], |_| None, &kept, NOW);
        assert!(prs[0].asked.is_some());
        let mut prs = [PrItem { asked: None, ..pr_item_of(&[]) }];
        who_asks(&mut prs, &[asking("b-1", NOW, "northwind/shop#120")], |_| None, &kept, NOW);
        assert_eq!(prs[0].asked, None);
        // With no bot on it, the reviewer's.
        let asked = put(&["Five retries?"], &[bot("b-1")], None, &kept, NOW).unwrap();
        assert_eq!((asked.count, asked.agent.as_deref(), asked.bot), (1, Some("Codex"), None));
    }

    #[test]
    fn a_question_a_bot_has_seen_to_isnt_put_to_you_again_until_its_reply_is_overdue() {
        let answered = |at: i64| Item { asked_about: [(KEY.to_string(), at)].into(), ..bot("b-1") };
        let kept = Kept::default();
        assert_eq!(put(&["Five retries?"], &[answered(FROM + MIN)], None, &kept, NOW), None);
        assert!(put(&["Five retries?"], &[answered(FROM + MIN)], None, &kept, FROM + MIN + SETTLES_MS).is_some(), "a day on, the PR still asks it");
        // What it asked you before this was asked was something else: it's the bot's to ask now.
        let asked = put(&["Five retries?"], &[answered(FROM - MIN)], None, &kept, NOW).unwrap();
        assert!(asked.bot.is_some_and(|b| b.preparing));
    }

    #[test]
    fn a_bot_the_pr_is_with_has_a_while_to_ask_it_first() {
        let questions = found(&["Five retries?"]).questions;
        let mut kept = Kept::default();
        let who = |kept: &Kept, bots: &[Item], now: i64| put(&["Five retries?"], bots, Some("b-1"), kept, now).unwrap().bot.map(|b| b.id);
        assert_eq!(who(&kept, &[bot("b-1")], NOW), Some("b-1".into()));
        kept.told(KEY, "b-1", &questions, NOW);
        assert_eq!(who(&kept, &[bot("b-1")], NOW + PREPARES_MS - 1), Some("b-1".into()));
        assert_eq!(who(&kept, &[bot("b-1")], NOW + PREPARES_MS), None, "then they're yours in the reviewer's words");
        // One that can't be told anything is nobody to wait for.
        for off in [Item { bot: Bot { paused: true, ..bot("b-1").bot }, ..bot("b-1") }, Item { bot: Bot { archived_at: Some(1), ..bot("b-1").bot }, ..bot("b-1") }] {
            assert_eq!(who(&Kept::default(), &[off], NOW), None);
        }
    }

    fn card(id: &str, at: i64, texts: &[&str]) -> TeamAsk {
        let card = codealong_peer::pr::AskCard { text: None, by: Some("2026-12-30".into()), questions: texts.iter().map(|t| question(t, at)).collect() };
        TeamAsk { id: id.into(), project: "Northwind".into(), from: "Sam".into(), bot: None, text: String::new(), at, card: Some(card), draft: None, seen_to: false }
    }

    #[test]
    fn a_teammates_agents_card_asks_before_the_reviewer_does() {
        let with = |asks: Vec<TeamAsk>, bots: &[Item], kept: &Kept| {
            let mut prs = [PrItem { team_asks: asks, ..pr_item_of(&["Five retries?"]) }];
            who_asks(&mut prs, bots, |_| Some("b-1".into()), kept, NOW);
            prs[0].asked.clone().unwrap()
        };
        let mut kept = Kept::default();
        let asked = with(vec![card("m-1", NOW, &["Ship it?"])], &[], &kept);
        let from = asked.from.unwrap();
        assert_eq!((from.id.as_str(), from.name.as_str(), from.by.as_deref(), asked.questions[0].question.question.as_str()), ("m-1", "Sam’s agent", Some("2026-12-30"), "Ship it?"));
        // Asked anew in the same words, it's asked: only the reviewer's words stay away.
        kept.put_away(KEY, &["Ship it?".to_string()], None, NOW);
        assert!(with(vec![card("m-2", NOW, &["Ship it?"])], &[], &kept).from.is_some());
        // A teammate's agent's words go to a bot only where you have it draft your replies.
        let drafts = |on: bool| Item { bot: Bot { drafts_replies: on, ..bot("b-1").bot }, ..bot("b-1") };
        assert_eq!(with(vec![card("m-1", NOW, &["Ship it?"])], &[drafts(false)], &kept).bot, None);
        assert!(with(vec![card("m-1", NOW, &["Ship it?"])], &[drafts(true)], &kept).bot.is_some_and(|b| b.preparing));
        // A bot's own card about the PR goes before it, and what it saw to since isn't asked again.
        assert!(with(vec![card("m-1", NOW, &["Ship it?"])], &[asking("b-1", NOW, "northwind/shop#12")], &kept).from.is_none());
        // Nor does the PR wait on you for it: there'd be nothing on it to answer. Another bot's
        // question about the PR was something else.
        let after = |drafts_replies: bool, now: i64| {
            let saw = Item { bot: Bot { drafts_replies, ..bot("b-1").bot }, asked_about: [(KEY.to_string(), NOW)].into(), ..bot("b-1") };
            let mut prs = [PrItem { review_requested: false, team_asks: vec![card("m-1", NOW - MIN, &["Ship it?"])], asked: None, ..pr_item_of(&[]) }];
            who_asks(&mut prs, &[saw], |_| None, &kept, now);
            assert_eq!(prs[0].team_asks.len(), 1);
            (prs[0].asked.is_some(), prs[0].waits_on_review())
        };
        assert_eq!(after(true, NOW), (false, false));
        assert_eq!(after(false, NOW), (true, true));
        assert_eq!(after(true, NOW + SETTLES_MS), (true, true), "its reply never came");
    }

    #[test]
    fn what_you_put_away_stays_away_while_its_asked_in_the_same_words() {
        let mut kept = Kept::default();
        kept.put_away(KEY, &["Five retries?".to_string()], None, NOW);
        assert_eq!(put(&["Five retries?"], &[], None, &kept, NOW), None);
        let left = put(&["Five retries?", "Three retries?"], &[], None, &kept, NOW).unwrap();
        assert_eq!((left.count, left.questions[0].question.question.as_str()), (1, "Three retries?"));
    }
}
