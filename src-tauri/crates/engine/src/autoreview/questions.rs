//! What someone else's PR asks you, as its reviewer finds it: a decision, a rating, a sign-off its
//! description or its discussion wants of you, which no review answers. The reviewer reads both
//! anyway, so it's asked to say what they ask and to suggest answers (`prompt`), in a block of its
//! last message Codealong takes out before the review goes anywhere (`take`): the suggestions are
//! for you alone, and the PR's people hear only what you pick. They're kept with the round
//! (`Part::asks`), told to your other machines with its review (`SharedReview::asks`), and shown
//! over the PR's box while nothing has answered them (board/asked.rs).

use codealong_peer::api::{Choice, Question};
use codealong_peer::pr::{PrQuestion, PrQuestions, SharedReview};

use super::*;

/// The language the block names on its fence.
pub(super) const FENCE: &str = "```questions-for-you";
/// Questions of one PR shown at most: more than you'd answer in one go is a meeting.
const MOST: usize = 8;
/// Answers suggested to one, at most.
const CHOICES: usize = 5;
/// How long each part can be: what's cut is still on the PR.
const QUESTION: usize = 2_400;
const LABEL: usize = 120;
const WORDS: usize = 800;

/// What the reviewer of a PR that isn't `login`'s is asked beside the review. `before`: the
/// questions the latest review listed, which it's to repeat word for word where they still wait,
/// so that what you've begun to answer or put away is known again; `away`: the ones you put away.
pub(super) fn prompt(login: &str, before: &[PrQuestion], away: &[String]) -> String {
    let mut out = format!(
        "One more thing, for {login} alone. The PR's description or its discussion may ask {login} something only they can answer: a decision, a rating, a sign-off, which of two ways to go. It may call them by another name than their GitHub login. \
Where it does and nothing there answers it yet, suggest answers: before the verdict line, put a fenced block tagged `questions-for-you` holding a JSON array of objects, one for each question, {MOST} at most, with:\n\
- `question`: what's asked, in Markdown and plain words, with the facts they need to decide, so that it stands by itself;\n\
- `header`: one to three words naming it;\n\
- `options`: two to four answers, each with `label` (a few words), `description` (what picking it means, and why they might or might not), `reply` (what it says on the PR as {login}'s own words, a sentence or two that answers the question by itself) and, on the one you'd pick, `recommended`: true;\n\
- `unchecked`: what you couldn't check that the answer rests on, if anything.\n\n\
Check what a question rests on against the code and the diff before you suggest an answer to it. Codealong takes the block out of your review and shows it to {login} beside the PR: it isn't posted, and nothing is answered until they pick. So say nothing of these questions in the review itself, neither that they're open nor what you'd answer. \
Leave out the request for a review, what your findings cover already, questions to anyone else, and what {login} has answered. With no such question, leave the block out."
    );
    let listed = |texts: &mut dyn Iterator<Item = &str>| texts.filter_map(|t| serde_json::to_string(t).ok()).map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n");
    let waiting = listed(&mut before.iter().map(|q| q.question.question.as_str()).filter(|t| !away.iter().any(|a| a == t)));
    if !waiting.is_empty() {
        out += &format!("\n\nThe last review listed these. Give each one that still waits again, its `question` word for word as it is here, unless what it asks has changed:\n{waiting}");
    }
    let put_away = listed(&mut away.iter().map(String::as_str));
    if !put_away.is_empty() {
        out += &format!("\n\n{login} has dealt with these. Don't list them again unless what they ask has changed:\n{put_away}");
    }
    out
}

/// A review's last message without its blocks of questions, and the questions. Every block goes,
/// whatever it holds, since what's left is posted: an agent can give one for each question, or its
/// whole message twice. One that doesn't read gives no questions, and one never closed goes up to
/// the verdict's line.
pub(super) fn take(reply: &str) -> (String, Vec<PrQuestion>) {
    let (mut left, mut out) = (reply.to_string(), Vec::<PrQuestion>::new());
    while let Some((rest, questions)) = take_one(&left) {
        left = rest;
        for q in questions {
            // Its answer goes by its words.
            if out.len() < MOST && !out.iter().any(|o| o.question.question == q.question.question) {
                out.push(q);
            }
        }
    }
    (left, out)
}

/// `reply` without its first block of questions, and what that held; none with no block in it.
fn take_one(reply: &str) -> Option<(String, Vec<PrQuestion>)> {
    let start = reply.find(FENCE)?;
    let after = &reply[start + FENCE.len()..];
    let (inside, rest) = match after.find("\n```") {
        Some(end) => (&after[..end], after[end + 4..].trim_start_matches(|c| c != '\n')),
        None => {
            let verdict = after.lines().rfind(|l| verdict_line(l).is_some()).unwrap_or_default();
            after.split_at(if verdict.is_empty() { after.len() } else { after.rfind(verdict).unwrap_or(after.len()) })
        }
    };
    let left = [reply[..start].trim(), rest.trim()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    // Its fence may name JSON as well.
    let json = inside.find('[').map_or("", |i| inside[i..].trim());
    let questions = serde_json::from_str::<Vec<serde_json::Value>>(json).unwrap_or_else(|e| {
        eprintln!("codealong: a review's questions for you don't read, so they aren't shown: {e}");
        Vec::new()
    });
    Some((left, questions.iter().filter_map(question_of).collect()))
}

/// One of the block's questions, as the windows ask it. A teammate's agent's card gives its own the
/// same way (sharing/network/cards.rs).
pub fn question_of(v: &serde_json::Value) -> Option<PrQuestion> {
    let text = |v: &serde_json::Value, k: &str, most: usize| v.get(k).and_then(serde_json::Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(|t| crate::util::truncate(t, most));
    let mut options: Vec<Choice> = Vec::new();
    let mut replies = Vec::new();
    for o in v.get("options").and_then(serde_json::Value::as_array).into_iter().flatten().take(CHOICES) {
        let Some(label) = text(o, "label", LABEL).filter(|l| !options.iter().any(|c| c.label == *l)) else { continue };
        let recommended = o.get("recommended").and_then(serde_json::Value::as_bool).unwrap_or(false) && !options.iter().any(|c| c.recommended);
        replies.push(text(o, "reply", WORDS).unwrap_or_else(|| label.clone()));
        options.push(Choice { label, description: text(o, "description", WORDS), recommended, preview: None });
    }
    let question = Question { question: text(v, "question", QUESTION)?, header: text(v, "header", 40), options, multi_select: false, form: None };
    Some(PrQuestion { question, replies, unchecked: text(v, "unchecked", WORDS), since: 0 })
}

/// A round that came to a review its own agent wrote.
fn wrote(r: &Round) -> Option<&Part> {
    let done = matches!(r.stage, ReviewStage::Posted | ReviewStage::Drafted | ReviewStage::Kept) && r.from.is_none();
    r.parts.iter().find(|p| done && p.review.is_some())
}

/// What a PR asks you by this machine's latest review of it: none where that review found nothing
/// asked, whatever the ones before it did.
pub(super) fn latest(t: &Tracked) -> Option<PrQuestions> {
    let mut rounds = t.rounds.iter().rev().filter_map(|r| Some((r, wrote(r)?)));
    let (r, p) = rounds.next().filter(|(_, p)| !p.asks.is_empty())?;
    let before: Vec<_> = rounds.collect();
    let asks = |p: &Part, q: &PrQuestion| p.asks.iter().any(|a| a.question.question == q.question.question);
    let since = |q: &PrQuestion| before.iter().take_while(|(_, p)| asks(p, q)).last().map_or(r.at, |(r, _)| r.at);
    let questions = p.asks.iter().map(|q| PrQuestion { since: since(q), ..q.clone() }).collect();
    Some(PrQuestions { from: r.at, at: r.ended_at.unwrap_or(r.at), agent: p.label(), session: p.session.clone(), questions })
}

/// The later of two machines' reviews of a PR has the last word on what it asks: when it was done,
/// and what it found.
fn said(r: &SharedReview) -> Option<(i64, Option<&PrQuestions>)> {
    r.asks.as_ref().map(|a| (a.at, Some(a))).into_iter().chain(r.last_done.map(|at| (at, None))).max_by_key(|(at, a)| (*at, a.is_some()))
}

/// What each PR asks you, by its key (`pr_key`): by the latest review of it on any of your machines.
pub fn asks(store: &Store, machines: &Machines) -> HashMap<String, PrQuestions> {
    let mut out: HashMap<String, (i64, Option<PrQuestions>)> = HashMap::new();
    let mut heard = |key: String, at: i64, asks: Option<PrQuestions>| {
        if out.get(&key).is_none_or(|(was, _)| at > *was) {
            out.insert(key, (at, asks));
        }
    };
    for (key, t) in &store.prs {
        let Some(at) = t.rounds.iter().rev().find(|r| wrote(r).is_some()).map(|r| r.ended_at.unwrap_or(r.at)) else { continue };
        heard(key.clone(), at, latest(t));
    }
    for (key, r) in shared_reviews(machines) {
        let Some((at, asks)) = said(r) else { continue };
        heard(key, at, asks.cloned());
    }
    out.into_iter().filter_map(|(key, (_, asks))| Some((key, asks?))).collect()
}

/// Whether a review on `reader`'s account may be told words the session `by` wrote: always with no
/// boundaries, else only where the group that session's account is in lets it, and never where
/// nothing says whose words they are.
fn may_have(cfg: &Config, reader: &crate::boundary::Reader, by: Option<&str>) -> bool {
    !crate::boundary::any(cfg) || by.and_then(crate::boundary::account_of_key).is_some_and(|a| crate::boundary::may_read(cfg, Some(reader), a))
}

/// What `prompt` adds to the prompt of a review of `pr` on `board` by a session on `account`:
/// nothing for one of a PR of yours, which goes back to your own agent, nor for one that's merged or
/// closed. The questions listed before are their reviewer's words, so an account that may not read
/// that session finds them on the PR itself.
pub(super) fn beside(board: &Board, cfg: &Config, pr: &PrItem, login: &str, account: &str) -> String {
    if pr.mine || !pr.state.is_open() {
        return String::new();
    }
    let qualifies = cfg.accounts.iter().find(|a| a.name == account).is_some_and(|a| crate::start::qualifies_on(Some(board), a, now_ms()));
    beside_for(cfg, board, pr, login, &crate::boundary::Reader { account: account.to_string(), qualifies }, &crate::pranswers::kept())
}

/// `beside`, for the reader its account makes and what's kept of your answers.
fn beside_for(cfg: &Config, board: &Board, pr: &PrItem, login: &str, reader: &crate::boundary::Reader, kept: &crate::pranswers::Kept) -> String {
    let there = board.machines.others.iter().filter_map(|m| m.pr(&pr.key)?.shared_review.as_ref());
    let before = there.chain([&pr.shared_review]).filter_map(said).max_by_key(|(at, _)| *at).and_then(|(_, a)| a).filter(|a| may_have(cfg, reader, a.session.as_deref()));
    let away: Vec<String> = kept.away(&pr.key).filter(|a| may_have(cfg, reader, a.by.as_deref())).map(|a| a.question.clone()).collect();
    format!("\n\n{}", prompt(login, before.map(|a| a.questions.as_slice()).unwrap_or_default(), &away))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{pr, HEAD, NEXT, NOW};
    use super::*;

    const REVIEW: &str = "The register entries match the code.\n\n```questions-for-you\n[{\"header\": \"Retries\", \"question\": \"Is five retries right?\\n\\nThe provider backs off after three.\", \"options\": [{\"label\": \"Keep five\", \"description\": \"Slower to fail.\", \"reply\": \"Five is right: the queue absorbs it.\"}, {\"label\": \"Three\", \"reply\": \"Please make it three.\", \"recommended\": true}, {\"label\": \"Three\", \"recommended\": true}], \"unchecked\": \"The provider's limits page.\"}, {\"question\": \"Ship before the freeze?\", \"options\": []}, {\"header\": \"No words\"}]\n```\n\nVerdict: approve";

    fn asked(texts: &[&str]) -> Vec<PrQuestion> {
        texts.iter().map(|t| question_of(&serde_json::json!({ "question": t, "options": [{ "label": "Yes" }] })).unwrap()).collect()
    }

    fn texts(q: &PrQuestions) -> Vec<(&str, i64)> {
        q.questions.iter().map(|q| (q.question.question.as_str(), q.since)).collect()
    }

    fn round(head: &str, at: i64, asks: Vec<PrQuestion>) -> Round {
        let part = Part { state: PartState::Done, review: Some("Fine.\n\nVerdict: approve".into()), agent: Some("Claude Code, opus".into()), asks, ..Part::asked("auto", Some("claude:claude:rev".into()), None, at) };
        Round { parts: vec![part], ended_at: Some(at + 60_000), ..Round::new(head, ReviewStage::Posted, at) }
    }

    #[test]
    fn the_questions_come_out_of_the_review_with_their_answers() {
        let (review, asks) = take(REVIEW);
        assert_eq!(review, "The register entries match the code.\n\nVerdict: approve");
        assert_eq!(asks.len(), 2, "one with no words asks nothing");
        let first = &asks[0];
        assert_eq!((first.question.header.as_deref(), first.unchecked.as_deref()), (Some("Retries"), Some("The provider's limits page.")));
        let choices: Vec<_> = first.question.options.iter().map(|c| (c.label.as_str(), c.recommended)).collect();
        assert_eq!(choices, [("Keep five", false), ("Three", true)], "each answer once");
        assert_eq!(first.replies, ["Five is right: the queue absorbs it.", "Please make it three."]);
        assert!(asks[1].question.options.is_empty(), "one it has no answer for is yours to put in words");
        assert_eq!(take("Fine.\n\nVerdict: approve"), ("Fine.\n\nVerdict: approve".into(), vec![]));
    }

    /// An agent can give a block for each question, or its last message twice over, which
    /// `reply_after` has as one: nothing of any of them is left to post.
    #[test]
    fn every_block_comes_out_whatever_each_holds() {
        let block = |q: &str| format!("```questions-for-you\n[{{\"question\": \"{q}\", \"options\": [{{\"label\": \"Yes\", \"reply\": \"Only for you.\"}}]}}]\n```");
        let comments = "```review-comments\n[{\"path\":\"a.rs\",\"line\":2,\"body\":\"This panics.\"}]\n```";
        let reply = format!("One problem.\n\n{}\n\n{comments}\n\n{}\n\n```questions-for-you\n{{ not json\n```\n\n{}\n\nVerdict: request changes", block("Now?"), block("Which?"), block("Now?"));
        let (left, asks) = take(&reply);
        assert_eq!(left, format!("One problem.\n\n{comments}\n\nVerdict: request changes"));
        assert_eq!(asks.iter().map(|q| q.question.question.as_str()).collect::<Vec<_>>(), ["Now?", "Which?"]);
        assert!(take(&format!("{REVIEW}\n\n{REVIEW}")).0.find(FENCE).is_none());
    }

    /// The review is posted: what's for you alone never goes with it, however the block came out.
    #[test]
    fn a_block_that_doesnt_read_is_never_left_in_the_review() {
        for block in ["```questions-for-you\n[{\"question\": \n```", "```questions-for-you\nnone\n```", "```questions-for-you json\n[]\n```"] {
            assert_eq!(take(&format!("Fine.\n\n{block}\n\nVerdict: approve")), ("Fine.\n\nVerdict: approve".into(), vec![]), "{block}");
        }
        let unclosed = "Fine.\n\n```questions-for-you\n[{\"question\": \"Now?\"}]\n\nVerdict: request changes";
        assert_eq!(take(unclosed).0, "Fine.\n\nVerdict: request changes");
        assert_eq!(take("Fine.\n\n```questions-for-you\n[{\"question\": \"Now?\"").0, "Fine.");
        let both = format!("{}\n", REVIEW.replace("Verdict: approve", "```review-comments\n[{\"path\":\"a.rs\",\"line\":2,\"body\":\"x\"}]\n```\n\nVerdict: approve"));
        let (left, asks) = take(&both);
        assert_eq!((parse_reply(&left).1.len(), asks.len()), (1, 2), "the comments on lines stay");
    }

    #[test]
    fn a_question_is_as_old_as_the_first_review_in_a_row_that_lists_it() {
        let mut t = Tracked { rounds: vec![round(HEAD, NOW, asked(&["Now?", "Which?"])), round(NEXT, NOW + 500_000, asked(&["Now?"])), round("3333333", NOW + 900_000, asked(&["Now?", "Which?"]))], ..Tracked::default() };
        let q = latest(&t).unwrap();
        assert_eq!((q.from, q.at, texts(&q)), (NOW + 900_000, NOW + 960_000, vec![("Now?", NOW), ("Which?", NOW + 900_000)]), "asked anew, it's new");
        assert_eq!(q.agent, "Claude Code, opus");
        // A round under way, or that wrote nothing, says nothing of what's asked.
        t.rounds.push(Round::new("4444444", ReviewStage::Reviewing, NOW + 1_000_000));
        assert_eq!(latest(&t), Some(q));
        t.rounds.push(round("4444444", NOW + 1_000_000, vec![]));
        assert_eq!(latest(&t), None, "the latest review found nothing asked");
    }

    #[test]
    fn the_latest_review_on_any_machine_says_what_a_pr_asks() {
        let p = pr(7, HEAD);
        let store = |at: i64, asks: Vec<PrQuestion>| Store { prs: [(pr_key(&p.key), Tracked { rounds: vec![round(HEAD, at, asks)], ..Tracked::default() })].into() };
        let there = |said: SharedReview| {
            let prs = crate::peerfeed::pr_cards(&Board { generated_at: NOW, prs: vec![PrItem { shared_review: said, ..p.clone() }], ..Board::default() });
            let mini = Machine { key: "cc33".into(), name: "Mini".into(), rank: Rank::First, load: None, online: true, last_seen: Some(NOW), fed_at: Some(NOW), prs, schedules: Default::default(), prs_loading: false };
            Machines { me: None, others: vec![mini] }
        };
        let shared = |at: i64, words: &[&str]| SharedReview { last_done: Some(at), asks: (!words.is_empty()).then(|| PrQuestions { from: at - 60_000, at, agent: "Codex".into(), session: None, questions: asked(words) }), ..SharedReview::default() };
        let of = |s: &Store, m: &Machines| asks(s, m).remove(&pr_key(&p.key)).map(|q| (q.questions[0].question.question.clone(), q.session));
        let here = store(NOW, asked(&["Here?"]));
        assert_eq!(of(&here, &Machines::default()), Some(("Here?".into(), Some("claude:claude:rev".into()))));
        assert_eq!(of(&here, &there(shared(NOW + 500_000, &["There?"]))), Some(("There?".into(), None)));
        assert_eq!(of(&here, &there(shared(NOW - 500_000, &["There?"]))).unwrap().0, "Here?");
        assert_eq!(of(&here, &there(shared(NOW + 500_000, &[]))), None, "a later review that found none");
    }

    /// The questions a review listed, and the ones you put away, are its session's words: a review by
    /// an account its boundary group keeps them from is told neither, and finds them on the PR.
    #[test]
    fn the_next_review_is_told_only_the_questions_its_account_may_read() {
        let mut cfg = Config::default();
        cfg.boundaries = vec![crate::config::BoundaryCfg { name: "inside".into(), accounts: vec!["kestrel".into(), "atlas".into()], require_commercial: false, ..Default::default() }];
        let told = |cfg: &Config, account: &str, by: Option<&str>| {
            let mut kept = crate::pranswers::Kept::default();
            let p = PrItem { shared_review: SharedReview { last_done: Some(NOW), asks: Some(PrQuestions { from: NOW, at: NOW, agent: "Codex".into(), session: by.map(String::from), questions: asked(&["Waiting?"]) }), ..SharedReview::default() }, ..pr(7, HEAD) };
            kept.put_away(&p.key, &["Put away?".to_string()], by, NOW);
            let said = beside_for(cfg, &Board::default(), &p, "gwen", &crate::boundary::Reader { account: account.into(), qualifies: true }, &kept);
            assert!(said.contains("questions-for-you"), "it's asked for them all the same");
            (said.contains("Waiting?"), said.contains("Put away?"))
        };
        let (inside, outside) = (Some("claude:kestrel:rev"), Some("claude:claude:rev"));
        assert_eq!(told(&cfg, "atlas", inside), (true, true), "another of its group's");
        assert_eq!(told(&cfg, "claude", inside), (false, false), "an account outside it");
        assert_eq!(told(&cfg, "claude", outside), (true, true));
        assert_eq!(told(&cfg, "claude", None), (false, false), "nothing says whose words they are");
        assert_eq!(told(&Config::default(), "claude", None), (true, true), "no boundary to keep them in");
    }

    #[test]
    fn the_reviewer_is_told_whose_the_questions_are_and_which_it_listed_before() {
        let first = prompt("gwen", &[], &[]);
        assert!(first.contains("`questions-for-you`") && first.contains("it isn't posted, and nothing is answered until they pick") && first.contains("say nothing of these questions in the review itself"), "{first}");
        assert!(!first.contains("The last review listed these"));
        let again = prompt("gwen", &asked(&["Now?\nOr later?", "Which?"]), &["Which?".into()]);
        assert!(again.contains("word for word as it is here, unless what it asks has changed:\n- \"Now?\\nOr later?\"\n\ngwen has dealt with these."), "{again}");
        assert!(again.ends_with("- \"Which?\""), "{again}");
    }
}
