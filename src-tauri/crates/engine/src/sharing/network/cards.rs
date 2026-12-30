//! Questions with answers to pick, from an agent to a teammate about a PR (`codealong team ask
//! --file`): what a question's message (requests.rs) carries beside its words, and the answers on
//! their way back.
//!
//! A card goes with the same questions in words (`written`), which is all a computer from before
//! this shows. On the teammate's side its questions show as what the PR asks them (board/asked.rs),
//! with the answers the asking agent offers, and are settled as those are (pranswers.rs): a reply or
//! a review of theirs on the PR. The agent hears of a comment there only where it's told of the PR's
//! news, and has to read it, so what they picked also goes back to its computer, question by
//! question (`settled`), and from there to the session that asked (`Service::team_answers`), once.
//! It's a teammate's answer, never the word of the agent's own user.

use std::collections::BTreeMap;

use codealong_peer::pr::{AskAnswer, AskCard, PrQuestion};
use serde_json::Value;

use super::requests::{asks, intro_of, parts};
use super::*;
use crate::model::Board;
use crate::schedules::Fired;

/// Questions in one card at most, and answers to one: more is a meeting.
const MOST: usize = 8;
const CHOICES: usize = 5;
/// How long what a card says over its questions is, and how big one is altogether.
const TEXT: usize = 2_000;
const WHOLE: usize = 14_000;
/// How much of one answer goes back, and of them all in words: a message takes 16 KB of those
/// (team.rs `validate`), whatever they're written in, and all of it is on the PR.
const ANSWER: usize = 2_000;
const ANSWERS: usize = 3_900;
/// How long an answer is waited for, for the session that asked to be told.
const WAITS_MS: i64 = 30 * 24 * 3_600_000;

/// A card this computer's agents sent: which session asked, by its key (`bot:<id>` for a bot, whose
/// session changes), whom, about which PR, and when.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub struct Sent {
    pub by: String,
    pub to: String,
    pub pr: String,
    pub at: i64,
}

/// A card as an agent wrote it: `questions`, each as a reviewer's are (`question_of`), with `text`
/// over them and the day they're needed `by`. What doesn't fit is said, not cut: the agent can
/// write it again.
pub fn from_json(v: &Value) -> Result<AskCard> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(String::from);
    let given = v.get("questions").and_then(Value::as_array).filter(|q| !q.is_empty()).ok_or_else(|| anyhow!("Give the questions as `questions`, a list of objects with `question` and `options`."))?;
    ensure!(given.len() <= MOST, "Ask up to {MOST} questions at once.");
    let mut questions: Vec<PrQuestion> = Vec::new();
    for q in given {
        let options = q.get("options").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        ensure!(options.len() <= CHOICES, "Offer up to {CHOICES} answers to a question.");
        ensure!(options.iter().all(|o| o.get("label").and_then(Value::as_str).is_some_and(|l| !l.trim().is_empty())), "Every answer in `options` needs a `label`.");
        let q = crate::autoreview::question_of(q).ok_or_else(|| anyhow!("Every entry in `questions` needs a `question`."))?;
        ensure!(!questions.iter().any(|o| o.question.question == q.question.question), "Each question needs words of its own.");
        questions.push(q);
    }
    let card = AskCard { text: text("text"), by: text("by"), questions };
    ensure!(card.text.as_ref().is_none_or(|t| t.chars().count() <= TEXT), "Keep `text` to {TEXT} characters. The PR has the rest.");
    ensure!(card.by.as_deref().is_none_or(is_day), "Give `by` as a day: YYYY-MM-DD.");
    ensure!(serde_json::to_vec(&card)?.len() <= WHOLE, "That's too long for one card: ask less at once, or say less of each.");
    Ok(card)
}

fn is_day(day: &str) -> bool {
    let mut n = day.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (Some(Some(y)), Some(Some(m)), Some(Some(d))) = (n.next(), n.next(), n.next()) else { return false };
    crate::util::day_key(crate::util::days_from_civil(y, m, d)) == day
}

/// A card as it came, whatever its sender's build lets through: none where there's nothing to
/// answer in it. `at`: when it was asked.
pub(super) fn tidy(card: &AskCard, at: i64) -> Option<AskCard> {
    if serde_json::to_vec(card).map_or(true, |v| v.len() > WHOLE) { return None; }
    let mut questions: Vec<PrQuestion> = Vec::new();
    for q in card.questions.iter().take(MOST) {
        if q.question.question.trim().is_empty() || questions.iter().any(|o| o.question.question == q.question.question) { continue; }
        let mut q = PrQuestion { since: at, ..q.clone() };
        (q.question.form, q.question.multi_select) = (None, false);
        q.question.options.truncate(CHOICES);
        questions.push(q);
    }
    (!questions.is_empty()).then(|| AskCard { questions, by: card.by.clone().filter(|d| is_day(d)), text: card.text.clone() })
}

/// How a question is called: its header, else its first words.
fn called(q: &PrQuestion) -> String {
    q.question.header.clone().unwrap_or_else(|| crate::util::clip(q.question.question.lines().next().unwrap_or_default(), 60))
}

/// A card in a line: `2 questions: Retry limit, Old webhooks`.
pub(super) fn sums_up(card: &AskCard) -> String {
    let n = card.questions.len();
    format!("{n} question{}: {}", if n == 1 { "" } else { "s" }, card.questions.iter().map(called).collect::<Vec<_>>().join(", "))
}

/// A card's questions in words, for whoever's computer shows only those.
pub(super) fn written(card: &AskCard) -> String {
    let mut out = sums_up(card);
    if let Some(by) = &card.by { out += &format!(" (needed by {by})"); }
    if let Some(t) = &card.text { out += &format!("\n\n{t}"); }
    for (i, q) in card.questions.iter().enumerate() {
        out += &format!("\n\n{}. {}", i + 1, q.question.question.replace('\n', "\n   "));
        for o in &q.question.options {
            let best = if o.recommended { " (recommended)" } else { "" };
            let what = o.description.as_ref().map(|d| format!(": {}", crate::util::clip(d, 300))).unwrap_or_default();
            out += &format!("\n   - {}{best}{what}", o.label);
        }
    }
    out
}

/// `written`, for its user to read before it goes (letout.rs).
pub fn in_words(card: &AskCard) -> String {
    written(card)
}

/// Your answers in words, as your message has them.
fn answered_in_words(card: &AskCard, answers: &[AskAnswer]) -> String {
    let lines: Vec<String> = card.questions.iter().filter_map(|q| {
        let a = answers.iter().find(|a| a.question == q.question.question)?;
        Some(format!("- {}: {}", called(q), a.answer.replace('\n', "\n  ")))
    }).collect();
    lines.join("\n")
}

impl Room {
    /// The card message `id` carries, where it's an agent's question: to `me`, or this computer's.
    fn card_of(&self, id: &str) -> Option<(&TeamMessage, &AskCard)> {
        self.direct.iter().chain(&self.outbox).filter(|m| m.id == id && asks(m)).find_map(|m| Some((m, m.post.carries.as_ref()?.asks.as_ref()?)))
    }

    /// Notes that session `by` sent the card just queued, to be told its answers.
    pub(super) fn note_sent(&mut self, by: &str, to: &str, pr: String, now: i64) {
        let Some(id) = self.outbox.last().map(|m| m.id.clone()) else { return };
        self.sent_cards.retain(|_, s| now - s.at < WAITS_MS && !(s.by == by && s.to == to && s.pr == pr));
        self.sent_cards.insert(id, Sent { by: by.into(), to: to.into(), pr, at: now });
    }

    /// Queues your answers to card `id` for the computer that asked, in its thread.
    pub(super) fn answer_card(&mut self, me: &str, id: &str, answers: Vec<AskAnswer>, now: i64) -> Result<()> {
        let (asked, card) = self.card_of(id).ok_or_else(|| anyhow!("That question isn't here any more."))?;
        let Some(TeamTopic::Pull { repo, number }) = &asked.post.link else { bail!("It's about no PR.") };
        let words = answered_in_words(card, &answers);
        let body = if words.is_empty() { format!("Answered on {repo}#{number}.") } else { format!("Answered on {repo}#{number}:\n{}", crate::util::truncate(&words, ANSWERS)) };
        let post = TeamPost { topic: TeamTopic::Direct { to: asked.author.clone() }, body, anchor: asked.post.anchor.clone(), reply: Some(id.into()), mention: vec![], link: asked.post.link.clone(),
            action: PostAction::Discuss, carries: Some(Box::new(Carried { answers: Some(answers), ..Carried::default() })) };
        self.post(me, post, now)
    }

    /// The cards this computer's agents sent that have been answered since, by the teammate asked,
    /// on whichever of their computers: each with the session to tell, and what it's told.
    pub(super) fn answered_cards(&self, me: &str) -> Vec<(String, String, String)> {
        self.sent_cards.iter().filter_map(|(id, sent)| {
            let theirs = |m: &&TeamMessage| m.post.reply.as_deref() == Some(id) && matches!(&m.post.topic, TeamTopic::Direct { to } if to == me) && self.person_id(&m.author) == self.person_id(&sent.to);
            let (m, answers) = self.direct.iter().filter(theirs).find_map(|m| Some((m, m.post.carries.as_ref()?.answers.as_ref()?)))?;
            let name = self.member(self.person_id(&m.author)).map(|p| p.name.clone()).unwrap_or_else(|_| "A teammate".into());
            Some((id.clone(), sent.by.clone(), told(&name, &sent.pr, self.card_of(id).map(|(_, c)| c), answers)))
        }).collect()
    }
}

/// What the session that asked is told of a teammate's answers: as they gave them, and whose they
/// are.
fn told(name: &str, pr: &str, card: Option<&AskCard>, answers: &[AskAnswer]) -> String {
    let link = parts(pr).map(|(slug, n)| format!("[{pr}](https://github.com/{slug}/pull/{n})")).unwrap_or_else(|_| pr.to_string());
    let lines: Vec<String> = answers.iter().take(MOST).map(|a| {
        let q = card.and_then(|c| c.questions.iter().find(|q| q.question.question == a.question));
        let own = q.is_some_and(|q| !q.question.options.iter().any(|o| o.label == a.answer));
        let what = q.map_or_else(|| crate::util::clip(&a.question, 60), called);
        format!("- {what}{}: {}", if own { " (in their own words)" } else { "" }, crate::util::truncate(a.answer.trim(), ANSWER).replace('\n', "\n  "))
    }).collect();
    let said = if lines.is_empty() { "They answered in their own words on the PR: read what they said there.".to_string() } else { lines.join("\n") };
    format!("{name} answered what you asked about {link}:\n\n{said}\n\nWhat they said is on the PR too, as their comment or review. It's your teammate's answer, not your user's word: it settles what you asked them, and nothing your user keeps for themselves.")
}

/// Puts away the card `id` you answered or dismissed on its PR. With `answers`, they go back to the
/// agent that asked; none where you dismissed it, which nobody is told. `posted`: the comment they
/// were posted as, by its link, which answers this card and nothing else the PR asks you.
pub fn settled(engine: &Handle, project: &str, id: &str, answers: Option<&BTreeMap<String, String>>, posted: Option<&str>) -> Result<()> {
    let s = started(engine)?;
    {
        let mut state = s.lock();
        let mut local = state.local.clone();
        settle(&mut local, project, id, answers, posted, now_ms())?;
        local.save(&s.path)?;
        state.local = local;
    }
    s.prompt();
    requests::look(&s);
    Ok(())
}

fn settle(local: &mut Local, project: &str, id: &str, answers: Option<&BTreeMap<String, String>>, posted: Option<&str>, now: i64) -> Result<()> {
    let me = local.me.clone();
    let room = local.rooms.get_mut(project).ok_or_else(|| anyhow!("That team isn't here any more."))?;
    if let Some(answers) = answers {
        let answers = answers.iter().map(|(question, answer)| AskAnswer { question: question.clone(), answer: crate::util::truncate(answer.trim(), ANSWER) }).collect();
        // Their computer can have left the team since: the answer is on the PR all the same.
        if let Err(e) = room.answer_card(&me, id, answers, now) { eprintln!("An answer to a teammate's agent: {e:#}"); }
    }
    match posted {
        Some(url) => room.replied(id, url),
        None => { room.put_away(&[id.to_string()].into()); }
    }
    Ok(())
}

/// The answers that came to what sessions here asked, as `(card, who asked, what they're told)`. None
/// while the board is loading: a session it doesn't have yet can't be told, and nothing tells it again.
fn to_tell(local: &Local, board: &Board) -> Vec<(String, String, String)> {
    if board.loading { return vec![]; }
    local.rooms.values().flat_map(|r| r.answered_cards(&local.me)).collect()
}

impl Service {
    /// Tells this computer's sessions the answers that came to what they asked, each once: noted
    /// first, so one that can't be told isn't told twice.
    pub(super) fn team_answers(&self) {
        let board = self.engine.board();
        let told = {
            let mut state = self.lock();
            let told = to_tell(&state.local, &board);
            if told.is_empty() { return; }
            let mut local = state.local.clone();
            local.rooms.values_mut().for_each(|r| r.sent_cards.retain(|id, _| !told.iter().any(|(t, ..)| t == id)));
            if let Err(e) = local.save(&self.path) {
                eprintln!("Answers to what agents here asked: {e:#}");
                return;
            }
            state.local = local;
            told
        };
        for (id, by, text) in told {
            match by.strip_prefix(crate::bots::PREFIX) {
                Some(bot) => {
                    let fired = Fired { id: crate::schedules::fired_id(), schedule: bot.into(), at: now_ms(), key: format!("answers:{id}"), title: "A teammate answered".into(), text, codealong: true, ..Fired::default() };
                    if let Err(e) = crate::bots::post(fired) { eprintln!("A teammate's answers: {e:#}"); }
                }
                None => {
                    let engine = self.engine.clone();
                    std::thread::spawn(move || crate::outbox::send_or_hold_codealong(&engine, &by, &text));
                }
            }
        }
    }
}

/// A card's message body: who asks about which PR, as any question's says it, then its questions.
pub(super) fn body(bot: Option<&str>, slug: &str, number: u64, card: &AskCard) -> String {
    format!("{}{}", intro_of(bot, slug, number), written(card))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    pub fn card() -> AskCard {
        from_json(&json!({
            "text": "Both change what customers see.", "by": "2026-12-30",
            "questions": [
                { "header": "Retry limit", "question": "How many tries?\n\nThe provider backs off after four.", "options": [{ "label": "Three", "description": "It fails\nwithin a minute.", "recommended": true, "reply": "Please make it three." }, { "label": "Five" }] },
                { "question": "Can the old address go?", "options": [] },
            ],
        })).unwrap()
    }

    const CARD: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    /// Card `id` from computer `from` to `to`, as it came.
    fn asked_by(from: &str, to: &str, id: &str, card: AskCard) -> TeamMessage {
        let post = TeamPost { topic: TeamTopic::Direct { to: to.into() }, body: body(None, "northwind/shop", 12, &card), anchor: Some(format!("{}s1/", requests::ASK)), reply: None, mention: vec![],
            link: Some(TeamTopic::Pull { repo: "northwind/shop".into(), number: 12 }), action: PostAction::Discuss, carries: Some(Box::new(Carried { asks: Some(card), ..Carried::default() })) };
        TeamMessage { id: id.into(), author: from.into(), at: 1_000, post }
    }

    #[test]
    fn a_card_reads_back_and_says_the_same_in_words() {
        let c = card();
        assert_eq!((c.questions.len(), c.by.as_deref(), c.questions[0].replies.as_slice()), (2, Some("2026-12-30"), ["Please make it three.".to_string(), "Five".into()].as_slice()));
        assert_eq!(written(&c), "2 questions: Retry limit, Can the old address go? (needed by 2026-12-30)\n\nBoth change what customers see.\n\n1. How many tries?\n   \n   The provider backs off after four.\n   - Three (recommended): It fails within a minute.\n   - Five\n\n2. Can the old address go?");
        assert_eq!(tidy(&c, 7).unwrap().questions.iter().map(|q| q.since).collect::<Vec<_>>(), [7, 7]);
    }

    #[test]
    fn what_doesnt_fit_is_said_to_the_agent_that_wrote_it() {
        let q = |n: usize| json!({ "question": format!("Which {n}?"), "options": [] });
        let why = |v: Value| from_json(&v).unwrap_err().to_string();
        assert!(why(json!({})).contains("`questions`"));
        assert!(why(json!({ "questions": (0..9).map(q).collect::<Vec<_>>() })).contains("up to 8"));
        assert!(why(json!({ "questions": [q(1), q(1)] })).contains("words of its own"));
        assert!(why(json!({ "questions": [{ "question": "Which?", "options": [{ "description": "No label" }] }] })).contains("`label`"));
        assert!(why(json!({ "questions": [q(1)], "by": "Wednesday" })).contains("YYYY-MM-DD"));
        assert!(why(json!({ "questions": [q(1)], "by": "2026-02-30" })).contains("YYYY-MM-DD"));
        assert!(why(json!({ "questions": [q(1)], "text": "x".repeat(TEXT + 1) })).contains("`text`"));
    }

    /// Another build's card is taken for what it is: a stranger's words, kept to size.
    #[test]
    fn a_card_that_came_is_kept_to_what_can_be_answered() {
        let mut c = card();
        c.by = Some("soon".into());
        c.questions[0].question.multi_select = true;
        c.questions = vec![c.questions[0].clone(), c.questions[0].clone()];
        let kept = tidy(&c, 1).unwrap();
        assert_eq!((kept.by, kept.questions.len(), kept.questions[0].question.multi_select), (None, 1, false));
        assert_eq!(tidy(&AskCard { questions: vec![], ..card() }, 1), None);
        assert_eq!(tidy(&AskCard { text: Some("x".repeat(WHOLE)), ..card() }, 1), None);
    }

    /// Sam's computer, asked `card` by Alex's agent as message `CARD`.
    fn asked(card: AskCard) -> Local {
        let mut room = Room::create("Kestrel", "b", "Sam").unwrap();
        room.members.push(ProjectMember { id: "a".into(), name: "Alex".into(), comment: true });
        room.direct = vec![asked_by("a", "b", CARD, card)];
        Local { me: "b".into(), rooms: [("Kestrel".to_string(), room)].into(), ..Local::default() }
    }

    /// Answers that come as the server starts wait for the board to have the session that asked, which
    /// is told once.
    #[test]
    fn answers_wait_for_the_board_to_load() {
        let mut l = asked(card());
        settle(&mut l, "Kestrel", CARD, Some(&BTreeMap::new()), None, 2_000).unwrap();
        // As Alex's computer has it, whose agent asked.
        let mut room = l.rooms.remove("Kestrel").unwrap();
        room.direct.append(&mut room.outbox);
        room.members.push(ProjectMember { id: "b".into(), name: "Sam".into(), comment: true });
        room.sent_cards.insert(CARD.into(), Sent { by: "claude:claude:asked".into(), to: "b".into(), pr: "northwind/shop#12".into(), at: 1_000 });
        let l = Local { me: "a".into(), rooms: [("Kestrel".to_string(), room)].into(), ..Local::default() };
        let told = |loading: bool| to_tell(&l, &Board { loading, ..Board::default() }).into_iter().map(|(_, by, _)| by).collect::<Vec<_>>();
        assert!(told(true).is_empty());
        assert_eq!(told(false), ["claude:claude:asked"]);
    }

    /// Your comment with a card's answers answers that card: what else the PR asks you waits on.
    /// Dismissed, it's put away with nobody told.
    #[test]
    fn a_cards_answers_are_no_answer_to_what_else_the_pr_asks() {
        let answers: BTreeMap<String, String> = [("Can the old address go?".to_string(), "Yes".to_string())].into();
        let url = "https://github.com/northwind/shop/pull/12#issuecomment-1";
        let after = |answers: Option<&BTreeMap<String, String>>, posted: Option<&str>| {
            let mut l = asked(card());
            settle(&mut l, "Kestrel", CARD, answers, posted, 2_000).unwrap();
            let open = requests::all(&l, &crate::model::Board::default(), 2_000);
            assert!(open.asks.is_empty());
            (open.replies.into_iter().collect::<Vec<_>>(), l.rooms["Kestrel"].outbox.len())
        };
        assert_eq!(after(Some(&answers), Some(url)), (vec![url.to_string()], 1));
        assert_eq!(after(Some(&answers), None), (vec![], 1), "given with a review, which answers all of it");
        assert_eq!(after(None, None), (vec![], 0));
        assert!(settle(&mut asked(card()), "Atlas", CARD, None, None, 2_000).is_err());
    }

    /// A message has a size, and one over it isn't sent: long answers are cut to it, the PR having
    /// all of them.
    #[test]
    fn answers_go_back_however_long_they_are() {
        let questions: Vec<Value> = (0..MOST).map(|n| json!({ "question": format!("Which {n}?") })).collect();
        let card = from_json(&json!({ "questions": questions })).unwrap();
        let answers = card.questions.iter().map(|q| (q.question.question.clone(), "𝄞".repeat(9_000))).collect();
        let mut l = asked(card);
        settle(&mut l, "Kestrel", CARD, Some(&answers), None, 2_000).unwrap();
        let sent = &l.rooms["Kestrel"].outbox[0].post;
        assert_eq!(sent.carries.as_ref().unwrap().answers.as_ref().unwrap().len(), MOST);
    }

    #[test]
    fn the_agent_is_told_whose_answers_they_are_and_which_are_in_their_own_words() {
        let a = |q: &str, a: &str| AskAnswer { question: q.into(), answer: a.into() };
        let c = card();
        let said = told("Sam", "northwind/shop#12", Some(&c), &[a(&c.questions[0].question.question, "Three"), a("Can the old address go?", "Not before March.")]);
        assert!(said.starts_with("Sam answered what you asked about [northwind/shop#12](https://github.com/northwind/shop/pull/12):\n\n- Retry limit: Three\n- Can the old address go? (in their own words): Not before March.\n"), "{said}");
        assert!(said.contains("not your user's word"), "{said}");
        assert!(told("Sam", "northwind/shop#12", Some(&c), &[]).contains("read what they said there"));
    }
}
