//! What you meant by something you said on a talk with the queue (call/queue.rs). A command that's only
//! a command ("next", "cancel that", "merge it") is known by its words, with nobody asked: those are
//! most of what's said, and stopping something can't wait on a network. The rest goes to the decision
//! model the quick panel asks (decisions.rs), which picks what to do, to which row, and until when,
//! from lists; so nothing it answers can be anything but one of the talk's own acts.

use codealong_peer::api::Pending;
use serde_json::{json, Map, Value};

use super::desk::{Act, Intent, Item, Kind, Request, What};
use crate::autosnooze;
use crate::jev;
use crate::snoozewhen;
use crate::rule::Zone;

/// How sure the model has to be of what to do, and of what can't be taken back.
const SURE: f64 = 0.5;
const VERY_SURE: f64 = 0.7;
/// The most rows it picks from.
const ROWS: usize = 40;

/// What the talk stands on as you say something.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub on: Option<&'a Item>,
    pub items: &'a [Item],
    /// What a bot's questions are about, by their items' ids: those the model may read.
    pub asks: &'a [(String, String)],
    pub acts: &'a [Act],
    /// What the one it's on waits on you for at a prompt, where it does.
    pub pending: Option<&'a Pending>,
}

impl Context<'_> {
    /// The call it waits on you to allow.
    fn call(&self) -> Option<&Pending> {
        self.pending.filter(|p| is_call(p))
    }

    /// The one question it waits on you to answer, with choices.
    fn question(&self) -> Option<(&Pending, &codealong_peer::api::Question)> {
        let p = self.pending.filter(|p| p.questions.len() == 1 && p.cannot.is_none())?;
        Some((p, &p.questions[0])).filter(|(_, q)| !q.options.is_empty() && !q.multi_select)
    }
}

/// Your words as they're compared: small letters and spaces alone, without what opens or ends a
/// sentence and says nothing.
fn plain(words: &str) -> String {
    let small: String = words.to_lowercase().replace(['\'', '’'], "").chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let mut said: Vec<&str> = small.split_whitespace().collect();
    let empty = |w: &&str| matches!(*w, "ok" | "okay" | "um" | "uh" | "please" | "alright" | "so" | "and" | "well" | "now" | "then" | "thanks" | "actually");
    while said.len() > 1 && said.first().is_some_and(empty) {
        said.remove(0);
    }
    while said.len() > 1 && said.last().is_some_and(empty) {
        said.pop();
    }
    said.join(" ")
}

/// A command that's nothing but one, by its words.
pub fn command(words: &str, c: &Context) -> Option<Intent> {
    let said = plain(words);
    let is = |any: &[&str]| any.contains(&said.as_str());
    let few = said.split(' ').count() <= 6;
    // Something's on its way: anything that sounds like stopping it does.
    if !c.acts.is_empty() && (is(&["wait", "stop", "stop it", "stop that", "no wait", "hold on", "never mind", "nevermind", "dont", "dont do that", "undo", "undo that", "hang on"]) || (few && said.split(' ').any(|w| w == "cancel"))) {
        let named = named(&said, c.acts);
        return Some(if named.is_empty() { Intent::Cancel } else { Intent::Stop(named) });
    }
    if !c.acts.is_empty() && is(&["send it", "right away", "do it right away", "do it", "send it right away"]) {
        return Some(Intent::Now);
    }
    // A bare yes or no is about what's on its way only while the talk stays on it: gone on to
    // another, it's that one's.
    let about = c.acts.last().is_some_and(|a| c.on.is_some_and(|on| a.on.iter().any(|i| i.id() == on.id())));
    if about && is(&["no", "no no", "nope"]) {
        return Some(Intent::Cancel);
    }
    if about && is(&["yes", "yes do it", "yes go ahead", "go ahead", "confirm", "yep", "yeah"]) {
        return Some(Intent::Now);
    }
    if c.on.is_none() && is(&["yes", "yes please", "sure", "yep", "yeah", "start", "start there", "lets start", "lets go", "go ahead", "go", "begin", "start with that", "start with that one", "yes lets start", "yes start there"]) {
        return Some(Intent::Next);
    }
    if is(&["next", "next one", "the next one", "skip", "skip it", "skip that", "skip this", "skip this one", "skip that one", "move on", "go on", "keep going", "continue", "whats next", "go to the next one", "next please", "lets move on"]) {
        return Some(Intent::Next);
    }
    if is(&["back", "go back", "previous", "the previous one", "go back one", "the one before"]) {
        return Some(Intent::Back);
    }
    if is(&["repeat", "repeat that", "again", "say that again", "say it again", "what was that", "come again"]) {
        return Some(Intent::Again);
    }
    if is(&["cancel", "cancel that", "cancel it"]) {
        return Some(Intent::Cancel);
    }
    if is(&["stop", "thats all", "thats it", "thats enough", "goodbye", "bye", "end", "end it", "hang up", "im done", "im done for now", "were done", "thats all for now", "stop talking"]) {
        return Some(Intent::End);
    }
    let on = c.on?;
    let act = |what: What| Some(Intent::Do { what, on: vec![on.clone()] });
    if (on.kind == Kind::Merge || on.merges().is_some()) && is(&["merge", "merge it", "merge that", "merge this", "merge this one", "ship it", "yes merge it", "go ahead and merge it", "yes merge"]) {
        return act(What::Merge);
    }
    if on.kind == Kind::Review && is(&["approve", "approve it", "approve that", "approve this", "approve this one", "yes approve it", "go ahead and approve it", "looks good approve it"]) {
        return act(What::Approve);
    }
    if let Some(p) = c.call() {
        if is(&["allow", "allow it", "allow that", "let it", "let it run", "let it run that", "yes let it run that", "yes let it", "yes let it run", "run it", "yes run it", "yes", "yes go ahead", "go ahead"]) {
            return act(What::Allow { to: Request::of(p), call: call_of(p) });
        }
        if is(&["deny", "deny it", "deny that", "dont allow it", "dont let it", "dont run it", "no", "no dont"]) {
            return act(What::Deny { to: Request::of(p), words: None });
        }
    }
    None
}

/// Whether what a session waits on you for is a call that can be let run by voice, once it's been said.
/// What isn't one is for the screen: a plan, a message to let in, a schedule's commands, or something
/// let across a boundary or to another account, of which a "yes" can last.
pub fn is_call(p: &Pending) -> bool {
    p.questions.is_empty() && p.cannot.is_none() && !p.no_once && !for_the_screen(p)
}

fn for_the_screen(p: &Pending) -> bool {
    p.plan || p.message || p.wake.is_some() || p.read.is_some() || p.leaves.is_some() || p.move_to.is_some() || p.link.is_some() || p.schedule.is_some()
}

/// Which of several things on their way `said` stops, by id: every one, or those it names by a word of
/// theirs ("cancel the merge"). None where it names none, or there's only one.
fn named(said: &str, acts: &[Act]) -> Vec<String> {
    if acts.len() < 2 {
        return Vec::new();
    }
    let words: Vec<&str> = said.split(' ').filter(|w| !matches!(*w, "cancel" | "that" | "this" | "wait" | "stop" | "please" | "actually")).collect();
    let all = words.iter().any(|w| matches!(*w, "all" | "both" | "everything"));
    let is = |a: &Act| all || a.is_named(&words);
    acts.iter().filter(|a| is(a)).map(|a| a.id.clone()).collect()
}

/// What a session waits to run, short: its call's own line.
pub fn call_of(p: &Pending) -> String {
    let line = p.label.split_once(" · ").map_or(p.label.as_str(), |(_, what)| what);
    crate::util::truncate(&line.replace('`', ""), 80)
}

/// Rows several of which are meant at once: by project, or by kind.
fn groups(items: &[Item]) -> Vec<(String, String, Vec<Item>)> {
    let mut out: Vec<(String, String, Vec<Item>)> = vec![("all".into(), "Every one of them".into(), items.to_vec())];
    let mut projects: Vec<&str> = items.iter().map(|i| i.project.as_str()).filter(|p| !p.is_empty()).collect();
    projects.sort_unstable();
    projects.dedup();
    for (i, p) in projects.iter().enumerate() {
        out.push((format!("p{}", i + 1), format!("Every one of the project {p}'s"), items.iter().filter(|i| i.project == **p).cloned().collect()));
    }
    for (id, says, kind) in [("reviews", "Every pull request waiting on their review", Kind::Review), ("merges", "Every pull request ready to merge", Kind::Merge), ("finished", "Every session whose turn has ended and only needs reading", Kind::Finished)] {
        out.push((id.into(), says.into(), items.iter().filter(|i| i.kind == kind).cloned().collect()));
    }
    out.retain(|(_, _, items)| items.len() > 1);
    out
}

fn card(item: &Item, asks: &[(String, String)]) -> Value {
    let what = match item.kind {
        _ if item.ask.is_some() => "a question one of their bots, an agent kept going under a name, asks them",
        Kind::Needs => "a coding agent's session that needs an answer from them",
        Kind::Finished => "a coding agent's session whose turn has ended",
        Kind::Review => "a pull request waiting on their review",
        Kind::Merge => "a pull request of theirs, ready to merge",
        Kind::Due => "a todo that's due",
    };
    let mut card = json!({ "title": item.title, "what": what, "project": item.project });
    if let Some(pr) = &item.pr {
        card["number"] = json!(pr.number);
    }
    if let Some((_, about)) = asks.iter().find(|(id, _)| *id == item.id()) {
        card["asks"] = json!(about);
    }
    card
}

const WHENS: [(&str, &str); 6] = [
    ("hour", "In an hour or less"),
    ("hours", "In a few hours, or later today"),
    ("evening", "This evening, or the end of the day"),
    ("tomorrow", "Tomorrow"),
    ("monday", "Monday, or next week"),
    ("unsaid", "They don't say until when"),
];

/// What a decision model is asked about `words`: `about` is what's on its way, and `c` what it may read
/// of where the talk stands, which can be less than `read` goes by.
pub fn request(words: &str, c: &Context, about: &[String], model: &str) -> Value {
    let rows: Map<String, Value> = c.items.iter().take(ROWS).enumerate().map(|(i, item)| (format!("i{}", i + 1), card(item, c.asks))).collect();
    let here = c.on.and_then(|on| c.items.iter().take(ROWS).position(|i| i.id() == on.id())).map(|i| format!("i{}", i + 1));
    let mut which = rows.clone();
    which.insert("this".into(), json!("The one they're on (`on`): the words name no other, or say 'it', 'this' or 'that'."));
    for (id, says, _) in groups(c.items) {
        which.insert(id, json!(says));
    }
    let mut state = json!({ "words": words, "rows": rows, "on": here.map_or(json!("none of them yet"), |h| json!(h)) });
    if !about.is_empty() {
        state["about_to_happen"] = json!(about);
    }
    if c.call().is_some() {
        state["on_waits_for"] = json!("permission to run a command");
    }
    let mut questions = json!({
        "act": {
            "type": "choice",
            "instructions": "`words` were said aloud by a developer going through `rows`, the things that wait on them, by voice, and may be misheard. What do they want done?",
            "criteria": {
                "next": "Go on to the next row and leave this one as it is: 'next', 'skip it', 'let's move on'.",
                "back": "Go back to the row before.",
                "again": "Hear the row again, or more of it: 'say that again', 'read me the rest'.",
                "go": "Go to a row they name, without saying what to do to it: 'start with the payments one', 'the first one', 'what about the PR'.",
                "tell": "Something for the row's agent: an answer to what it asks, a decision, an instruction, a correction: 'tell it to use staging', 'thirty seconds, but make it a setting', 'yes, open the PR'.",
                "ask": "A question about the row or its work, which decides nothing and tells its agent to do nothing: 'why did it pick that', 'did it run the tests', 'how big is the change'.",
                "allow": "Let the agent run the command it waits for permission to run: 'yes, let it run that', 'allow it'.",
                "deny": "Refuse it that permission.",
                "approve": "Approve a pull request: 'approve it', 'approve the tile lookups one'.",
                "changes": "Ask for changes on a pull request, saying what to change.",
                "merge": "Merge a pull request: 'merge it', 'ship the webhook one'.",
                "snooze": "Put a row off until later: 'snooze it', 'remind me tomorrow', 'not now, on Monday'.",
                "done": "Say the row is finished with, to be closed or archived: 'that one's done', 'close it', 'archive that session'.",
                "cancel": "Stop what's in `about_to_happen`: 'wait', 'cancel that', 'no, don't send it'.",
                "now": "Have what's in `about_to_happen` done right away.",
                "open": "See the row on screen: 'open it', 'show me that one'.",
                "wider": "Something about all of their work rather than one row: what to do first, how things are going, or new work to start.",
                "end": "Stop going through them: 'that's all', 'I'm done for now'.",
            },
        },
        "which": {
            "type": "choice",
            "instructions": "Which of `rows` are `words` about?",
            "criteria": Value::Object(which),
        },
        "when": {
            "type": "choice",
            "instructions": "If `words` put something off, until when?",
            "criteria": WHENS.iter().map(|(id, says)| (id.to_string(), json!(says))).collect::<Map<String, Value>>(),
        },
    });
    if let Some((_, q)) = c.question() {
        let mut picks: Map<String, Value> = q.options.iter().enumerate().map(|(i, o)| (format!("c{}", i + 1), json!(o.label))).collect();
        picks.insert("own".into(), json!("None of these alone: something else, or one of these with more said about it."));
        questions["pick"] = json!({ "type": "choice", "instructions": format!("The row they're on asks: {} Which choice do `words` make, just as it is?", q.question), "criteria": picks });
    }
    jev::body(model, state, questions)
}

/// Until when `id` of `WHENS` is, and how it's said.
fn until(id: &str, now: i64, zone: &dyn Zone) -> (i64, String) {
    const HOUR: i64 = 3_600_000;
    match id {
        "hour" => (now + HOUR, "an hour from now".into()),
        "hours" => (now + 3 * HOUR, "three hours from now".into()),
        "evening" => autosnooze::this_evening(now, zone).map_or_else(|| (now + 3 * HOUR, "three hours from now".into()), |at| (at, "5 PM".into())),
        // The coming one, as it's said, which on a Sunday is tomorrow.
        "monday" => (snoozewhen::until("mon", now, zone).unwrap_or(now + 7 * 24 * HOUR), "Monday at 9".into()),
        _ => (autosnooze::next_morning(now, zone), "tomorrow at 9".into()),
    }
}

/// `words` as its agent is told them: without the part said to the talk ("tell it to…").
fn addressed(words: &str) -> String {
    let words = words.trim();
    let small = words.to_lowercase();
    let start = ["okay, ", "okay ", "ok, ", "ok "].iter().find(|p| small.starts_with(*p)).map_or(0, |p| p.len());
    let rest = &small[start..];
    let cut = ["tell them all to ", "tell all of them to ", "tell them all that ", "tell them all ", "tell it that ", "tell them that ", "tell it to ", "tell them to ", "tell it ", "tell them ", "tell that one ", "ask for changes, ", "ask for changes: ", "request changes, ", "request changes: ", "reply that ", "reply ", "answer ", "say that ", "say "].iter().find(|p| rest.starts_with(*p)).map_or(0, |p| p.len());
    // Lowercasing can change a letter's length; only plain text is cut.
    let kept = words.get(start + cut..).filter(|_| words.len() == small.len()).unwrap_or(words).trim();
    let mut chars = kept.chars();
    chars.next().map(|c| c.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

/// What the model answered, as an intent.
pub fn read(answer: &Value, words: &str, c: &Context, now: i64, zone: &dyn Zone) -> Intent {
    let top = |id: &str| jev::choice(answer, id).into_iter().next();
    let Some((act, p)) = top("act") else { return Intent::Unclear };
    let p_act = p;
    let lasting = matches!(act.as_str(), "allow" | "approve" | "merge" | "changes" | "done");
    if p < if lasting { VERY_SURE } else { SURE } {
        return Intent::Unclear;
    }
    let (which, sure) = top("which").unwrap_or(("this".into(), 1.0));
    let rows: Option<Vec<Item>> = match which.as_str() {
        "this" => c.on.map(|i| vec![i.clone()]),
        id if id.starts_with('i') => id[1..].parse::<usize>().ok().and_then(|n| c.items.get(n.checked_sub(1)?)).map(|i| vec![i.clone()]),
        id => groups(c.items).into_iter().find(|(g, _, _)| g == id).map(|(_, _, items)| items),
    };
    // Which one is asked again only where it makes a difference to someone.
    let rows = rows.filter(|_| sure >= if lasting { VERY_SURE } else { SURE });
    let one = rows.as_ref().filter(|r| r.len() == 1).map(|r| r[0].clone());
    let here = one.as_ref().is_some_and(|i| c.on.is_some_and(|on| on.id() == i.id()));
    let act_on = |what: What| match rows.clone() {
        Some(on) => Intent::Do { what, on },
        None => Intent::Which,
    };
    match act.as_str() {
        "next" => Intent::Next,
        "back" => Intent::Back,
        "again" => Intent::Again,
        "cancel" => Intent::Cancel,
        "now" => Intent::Now,
        "end" => Intent::End,
        "wider" => Intent::Wider(words.trim().to_string()),
        "go" => one.map_or(Intent::Which, Intent::Go),
        "open" => one.map_or(Intent::Which, Intent::Open),
        "ask" => one.map_or(Intent::Which, |on| Intent::Ask { on, words: words.trim().to_string() }),
        "tell" => {
            let Some(on) = one else { return act_on(What::Reply(addressed(words))) };
            // The choice that merges is a merge, and takes being as sure of; short of that nothing's said to
            // the bot, whose question any words would answer.
            let merge = c.question().filter(|_| here).zip(on.merges()).and_then(|((_, q), m)| q.options.iter().position(|o| o.label == m.option));
            let picks = merge.and_then(|i| top("pick").filter(|(id, _)| *id == format!("c{}", i + 1)));
            if picks.is_some_and(|(_, pick)| p_act.min(sure).min(pick) < VERY_SURE) {
                return Intent::Unclear;
            }
            let picked = c.question().filter(|_| here).and_then(|(p, q)| {
                let (id, sure) = top("pick")?;
                let option = id.strip_prefix('c')?.parse::<usize>().ok().and_then(|n| q.options.get(n.checked_sub(1)?)).filter(|_| sure >= VERY_SURE)?;
                Some(What::Pick { to: Request::of(p), question: q.question.clone(), label: option.label.clone() })
            });
            // Neither an answer to what's asked on screen nor a no to it.
            if here && c.pending.is_some_and(|p| for_the_screen(p) && !p.plan) {
                return Intent::Open(on);
            }
            let what = picked.unwrap_or_else(|| match c.pending.filter(|p| here && p.cannot.is_none()) {
                // At a prompt, what you say instead turns it down, as typing there does.
                Some(p) => What::Deny { to: Request::of(p), words: Some(addressed(words)) },
                None => What::Reply(addressed(words)),
            });
            Intent::Do { what, on: vec![on] }
        }
        // Only the one it's on, whose call has been said to you: another's is yours to hear first.
        "allow" | "deny" => match c.call().filter(|_| here) {
            Some(p) if act == "allow" => act_on(What::Allow { to: Request::of(p), call: call_of(p) }),
            Some(p) => act_on(What::Deny { to: Request::of(p), words: None }),
            // Several at once are none of them heard.
            None if rows.as_ref().is_some_and(|r| r.len() > 1) => Intent::Which,
            None => one.map_or(Intent::Which, Intent::Go),
        },
        "approve" => act_on(What::Approve),
        "changes" => act_on(What::Changes(addressed(words))),
        "merge" => act_on(What::Merge),
        "done" => act_on(What::Done),
        "snooze" => {
            let when = top("when").filter(|(_, p)| *p >= SURE).map_or("unsaid".into(), |(id, _)| id);
            let (until, said) = until(&when, now, zone);
            act_on(What::Snooze { until, said })
        }
        _ => Intent::Unclear,
    }
}

#[cfg(test)]
mod tests {
    use codealong_peer::api::{Choice, Question};

    use super::super::desk::{Desk, Pr};
    use super::*;
    use crate::rule::Local;

    const NOW: i64 = 1_798_400_000_000;

    fn item(key: &str, kind: Kind, project: &str) -> Item {
        let pr = matches!(kind, Kind::Review | Kind::Merge).then(|| Pr { repo: "northwind/shop".into(), number: 409, head: None });
        Item { key: key.into(), kind, title: format!("{key} work"), project: project.into(), since: 1, ahead: None, device: None, pr, ask: None, kept: false }
    }

    fn items() -> Vec<Item> {
        vec![item("retry", Kind::Needs, "Northwind"), item("tiles", Kind::Review, "Atlas"), item("hooks", Kind::Merge, "Northwind"), item("maps", Kind::Finished, "Atlas")]
    }

    fn call() -> Pending {
        Pending { id: "c1".into(), label: "Bash · `npm run migrate`".into(), ..Default::default() }
    }

    fn question() -> Pending {
        let choice = |label: &str| Choice { label: label.into(), ..Default::default() };
        Pending { id: "q1".into(), questions: vec![Question { question: "Which cap?".into(), header: None, options: vec![choice("30 seconds"), choice("5 minutes")], multi_select: false, form: None }], ..Default::default() }
    }

    /// A merge on its way, for row `key`.
    fn merging(key: &str) -> Vec<Act> {
        let mut desk = Desk::default();
        let all = items();
        let on = all.iter().filter(|i| i.key == key).cloned().collect();
        desk.take(Intent::Do { what: What::Merge, on }, &all, NOW);
        desk.acts().to_vec()
    }

    #[test]
    fn a_command_is_known_by_its_words_alone() {
        let all = items();
        let on = |i: usize| Context { on: Some(&all[i]), items: &all, asks: &[], acts: &[], pending: None };
        for (words, wants) in [("Next.", Intent::Next), ("Okay, skip this one.", Intent::Next), ("What's next?", Intent::Next), ("Go back", Intent::Back), ("Say that again, please.", Intent::Again), ("That's all.", Intent::End), ("Cancel that", Intent::Cancel)] {
            assert_eq!(command(words, &on(0)), Some(wants), "{words}");
        }
        // Only where the row takes it.
        assert_eq!(command("Merge it.", &on(2)), Some(Intent::Do { what: What::Merge, on: vec![all[2].clone()] }));
        assert_eq!(command("Approve it", &on(1)), Some(Intent::Do { what: What::Approve, on: vec![all[1].clone()] }));
        assert_eq!([command("Merge it.", &on(0)), command("Approve it", &on(2)), command("Yes", &on(0))], [None, None, None]);
        // More than a command is worked out.
        for words in ["Next time use staging", "Skip the tests and merge", "Tell it no", "Approve the tile lookups one"] {
            assert_eq!(command(words, &on(2)), None, "{words}");
        }
        // Before it's on any, yes is to begin.
        assert_eq!(command("Yes", &Context { on: None, items: &all, asks: &[], acts: &[], pending: None }), Some(Intent::Next));
    }

    #[test]
    fn yes_and_no_are_to_what_it_waits_to_run() {
        let (all, call) = (items(), call());
        let c = Context { on: Some(&all[0]), items: &all, asks: &[], acts: &[], pending: Some(&call) };
        assert_eq!(command("Yes, let it run that.", &c), Some(Intent::Do { what: What::Allow { to: request_of("c1"), call: "npm run migrate".into() }, on: vec![all[0].clone()] }));
        assert_eq!(command("No", &c), Some(Intent::Do { what: What::Deny { to: request_of("c1"), words: None }, on: vec![all[0].clone()] }));
    }

    #[test]
    fn whats_on_its_way_is_stopped_by_anything_that_sounds_like_it() {
        let (all, acts, call) = (items(), merging("hooks"), call());
        let c = Context { on: Some(&all[2]), items: &all, asks: &[], acts: &acts, pending: None };
        for words in ["Wait, cancel that.", "Wait", "Stop!", "No", "Hold on", "Oh no, cancel it", "Never mind"] {
            assert_eq!(command(words, &c), Some(Intent::Cancel), "{words}");
        }
        assert_eq!([command("Yes", &c), command("Do it right away", &c)], [Some(Intent::Now), Some(Intent::Now)]);
        // Gone on to another row, a bare yes or no is that one's, and the rest still stop it.
        let on_another = Context { on: Some(&all[0]), items: &all, asks: &[], acts: &acts, pending: Some(&call) };
        assert!(matches!(command("No", &on_another), Some(Intent::Do { what: What::Deny { .. }, .. })));
        assert!(matches!(command("Yes", &on_another), Some(Intent::Do { what: What::Allow { .. }, .. })));
        assert_eq!(command("Wait", &on_another), Some(Intent::Cancel));
    }

    #[test]
    fn one_of_several_on_their_way_is_stopped_by_its_name() {
        let all = items();
        let mut desk = Desk::default();
        for (what, i) in [(What::Merge, 2), (What::Reply("Merge it after 409".into()), 0)] {
            desk.take(Intent::Do { what, on: vec![all[i].clone()] }, &all, NOW);
        }
        let acts = desk.acts().to_vec();
        let ids: Vec<String> = acts.iter().map(|a| a.id.clone()).collect();
        let c = Context { on: Some(&all[1]), items: &all, asks: &[], acts: &acts, pending: None };
        let stops = |words: &str| command(words, &c).unwrap();
        assert_eq!(stops("Wait, cancel the merge"), Intent::Stop(vec![ids[0].clone()]));
        assert_eq!(stops("Cancel the reply to retry"), Intent::Stop(vec![ids[1].clone()]));
        assert_eq!([stops("Cancel 409"), stops("Cancel the merge of 409")], [const { () }; 2].map(|()| Intent::Stop(vec![ids[0].clone()])));
        assert_eq!(stops("Cancel the merge of 410"), Intent::Cancel, "none of them, so the latest said");
        assert_eq!(stops("Cancel both of them"), Intent::Stop(ids));
        // With no name, it's the one that was just said back.
        assert_eq!([stops("Cancel that"), stops("Wait"), stops("No, cancel it please")], [const { Intent::Cancel }; 3]);
    }

    fn request_of(id: &str) -> Request {
        Request { id: id.into(), instance: None }
    }

    fn answer(act: &str, p: f64, which: &str, more: &[(&str, &str)]) -> Value {
        let one = |id: &str, p: f64| json!({ "probabilities": { id: p } });
        let mut a = json!({ "answers": { "act": one(act, p), "which": one(which, 0.9) } });
        for (q, id) in more {
            a["answers"][*q] = one(id, 0.9);
        }
        a
    }

    #[test]
    fn what_the_model_picks_is_done_to_the_row_it_names() {
        let all = items();
        let c = Context { on: Some(&all[0]), items: &all, asks: &[], acts: &[], pending: None };
        let read = |a: Value, words: &str| read(&a, words, &c, NOW, &Local);
        assert_eq!(read(answer("approve", 0.9, "i2", &[]), "Approve the tiles one"), Intent::Do { what: What::Approve, on: vec![all[1].clone()] });
        assert_eq!(read(answer("tell", 0.8, "this", &[]), "Okay, tell it to use staging"), Intent::Do { what: What::Reply("Use staging".into()), on: vec![all[0].clone()] });
        assert_eq!(read(answer("ask", 0.8, "i4", &[]), "Did it run the tests?"), Intent::Ask { on: all[3].clone(), words: "Did it run the tests?".into() });
        assert_eq!(read(answer("go", 0.8, "i3", &[]), "What about the merge"), Intent::Go(all[2].clone()));
        assert_eq!(read(answer("wider", 0.8, "this", &[]), " What should I do first? "), Intent::Wider("What should I do first?".into()));
        // Several at once, by project or kind.
        let Intent::Do { what: What::Snooze { until, .. }, on } = read(answer("snooze", 0.8, "p1", &[("when", "tomorrow")]), "Snooze everything in Atlas until tomorrow") else { panic!() };
        assert_eq!((on.iter().map(|i| i.key.as_str()).collect::<Vec<_>>(), until > NOW && until < NOW + 48 * 3_600_000), (vec!["tiles", "maps"], true));
        // Not sure of what to do, or for what lasts, not very sure.
        assert_eq!(read(answer("tell", 0.4, "this", &[]), "Hmm"), Intent::Unclear);
        assert_eq!(read(answer("merge", 0.6, "i3", &[]), "The merge"), Intent::Unclear);
        assert_eq!(read(json!({}), "?"), Intent::Unclear);
        // Not sure which row: it asks, rather than take it for the one it's on.
        let unsure = |act: &str| json!({ "answers": { "act": { "probabilities": { act: 0.9 } }, "which": { "probabilities": { "i1": 0.4, "i2": 0.35 } } } });
        assert_eq!(["tell", "go", "ask", "merge", "snooze"].map(|a| read(unsure(a), "The webhook one")), [const { Intent::Which }; 5]);
    }

    #[test]
    fn an_answer_to_a_question_picks_its_choice_only_where_its_just_that() {
        let (all, q) = (items(), question());
        let c = Context { on: Some(&all[0]), items: &all, asks: &[], acts: &[], pending: Some(&q) };
        let read = |pick: &str, words: &str| read(&answer("tell", 0.9, "this", &[("pick", pick)]), words, &c, NOW, &Local);
        assert_eq!(read("c1", "Thirty seconds"), Intent::Do { what: What::Pick { to: request_of("q1"), question: "Which cap?".into(), label: "30 seconds".into() }, on: vec![all[0].clone()] });
        // With more said, your own words answer it.
        assert_eq!(read("own", "Thirty, but make it a setting"), Intent::Do { what: What::Deny { to: request_of("q1"), words: Some("Thirty, but make it a setting".into()) }, on: vec![all[0].clone()] });
        let asked = request("Thirty", &c, &[], "m");
        assert_eq!(asked["questions"]["pick"]["criteria"]["c2"], "5 minutes");
        assert_eq!((&asked["state"]["on"], &asked["state"]["rows"]["i3"]["number"]), (&json!("i1"), &json!(409)));
    }

    #[test]
    fn only_the_row_its_on_has_its_command_let_run() {
        let (all, call) = (items(), call());
        let c = Context { on: Some(&all[0]), items: &all, asks: &[], acts: &[], pending: Some(&call) };
        // Another's hasn't been said to you: it's gone to instead.
        assert_eq!(read(&answer("allow", 0.95, "i4", &[]), "Let the maps one run", &c, NOW, &Local), Intent::Go(all[3].clone()));
        // Nor is it of several, though the one it's on is among them: the rest haven't been said.
        for (act, which) in [("allow", "all"), ("allow", "p2"), ("deny", "all"), ("ask", "all"), ("open", "p2"), ("go", "all")] {
            assert_eq!(read(&answer(act, 0.95, which, &[]), "Let them all run", &c, NOW, &Local), Intent::Which, "{act} {which}");
        }
        let Intent::Do { what: What::Reply(words), on } = read(&answer("tell", 0.95, "p2", &[]), "Tell them to rebase", &c, NOW, &Local) else { panic!() };
        assert_eq!((words.as_str(), on.len()), ("Rebase", 2), "several are told the same");
    }

    #[test]
    fn what_lets_something_across_a_boundary_isnt_a_command_to_say_yes_to() {
        let all = items();
        let crossing = || codealong_peer::api::Crossing::default();
        let label = |l: &str| Pending { id: "c1".into(), label: l.into(), ..Default::default() };
        let on_screen = [
            Pending { read: Some(crossing()), ..label("Read “Tile review” · kept in Atlas") },
            Pending { leaves: Some(crossing()), ..label("Send to “Tile review” · leaves Atlas") },
            Pending { move_to: Some(Default::default()), ..label("Move to codex · skips permission prompts") },
            Pending { message: true, ..label("A message") },
            Pending { schedule: Some(Default::default()), ..label("Run on a schedule · `./deploys` · Every 2 hours, in ~") },
            Pending { link: Some("https://example.com".into()), ..label("Sign in") },
        ];
        for p in &on_screen {
            let c = Context { on: Some(&all[0]), items: &all, asks: &[], acts: &[], pending: Some(p) };
            assert!(["Yes", "Let it", "No"].iter().all(|w| command(w, &c).is_none()), "{}", p.label);
            assert_eq!(read(&answer("allow", 0.95, "this", &[]), "Yes, let it", &c, NOW, &Local), Intent::Go(all[0].clone()));
            // Something said to its agent doesn't turn it down either.
            assert_eq!(read(&answer("tell", 0.95, "this", &[]), "Use staging", &c, NOW, &Local), Intent::Open(all[0].clone()));
        }
        // A plan takes what you'd have changed of it, as typing that there does.
        let plan = Pending { plan: true, ..label("Plan") };
        let c = Context { on: Some(&all[0]), items: &all, asks: &[], acts: &[], pending: Some(&plan) };
        assert_eq!(command("Yes", &c), None);
        assert!(matches!(read(&answer("tell", 0.95, "this", &[]), "Use staging", &c, NOW, &Local), Intent::Do { what: What::Deny { words: Some(_), .. }, .. }));
    }

    #[test]
    fn a_bots_choice_that_merges_takes_being_as_sure_of_as_a_merge() {
        use super::super::desk::Asks;
        use codealong_peer::bots::{AskMerge, BotAsk};
        let mut all = items();
        let merge = AskMerge { option: "5 minutes".into(), number: 409, ..Default::default() };
        all[0].ask = Some(Asks { bot: "b-1".into(), ask: BotAsk { id: "ask-1".into(), merge: Some(merge), ..Default::default() } });
        let q = question();
        let asks = [(all[0].id(), "The webhook fix".to_string())];
        let c = Context { on: Some(&all[0]), items: &all, asks: &asks, acts: &[], pending: Some(&q) };
        let picks = |p: f64, choice: &str| match read(&answer("tell", p, "this", &[("pick", choice)]), "That", &c, NOW, &Local) {
            Intent::Do { what: What::Pick { label, .. }, .. } => Some(label),
            _ => None,
        };
        assert_eq!((picks(0.6, "c1").as_deref(), picks(0.6, "c2"), picks(0.8, "c2").as_deref()), (Some("30 seconds"), None, Some("5 minutes")));
        // Short of it, nothing is said to the bot either, of what's meant or of which question.
        assert_eq!(read(&answer("tell", 0.6, "this", &[("pick", "c2")]), "The second", &c, NOW, &Local), Intent::Unclear);
        let which = json!({ "answers": { "act": { "probabilities": { "tell": 0.9 } }, "which": { "probabilities": { "this": 0.55 } }, "pick": { "probabilities": { "c2": 0.9 } } } });
        assert_eq!(read(&which, "The second", &c, NOW, &Local), Intent::Unclear);
        let pick = json!({ "answers": { "act": { "probabilities": { "tell": 0.9 } }, "which": { "probabilities": { "this": 0.9 } }, "pick": { "probabilities": { "c2": 0.6 } } } });
        assert_eq!(read(&pick, "The second", &c, NOW, &Local), Intent::Unclear);
        // Said outright, it's one as well.
        assert_eq!(command("Merge it", &c), Some(Intent::Do { what: What::Merge, on: vec![all[0].clone()] }));
        // Which of a bot's it is, is told where it may be.
        let told = |asks: &[(String, String)]| request("That", &Context { asks, ..c }, &[], "m")["state"]["rows"]["i1"]["asks"].clone();
        assert_eq!((told(&asks), told(&[])), (json!("The webhook fix"), Value::Null));
    }

    #[test]
    fn until_monday_is_the_coming_one() {
        use crate::rule::tests::{ms, Fake};
        let zone = Fake { offset_hours: -7, summer: None };
        // Sunday, 2026-11-01, 3 PM there; and the Thursday before.
        for now in [ms(&zone, 2026, 11, 1, 15, 0), ms(&zone, 2026, 10, 29, 15, 0)] {
            assert_eq!(until("monday", now, &zone), (ms(&zone, 2026, 11, 2, 9, 0), "Monday at 9".to_string()));
        }
        // On a Monday, it's the next.
        assert_eq!(until("monday", ms(&zone, 2026, 11, 2, 15, 0), &zone).0, ms(&zone, 2026, 11, 9, 9, 0));
    }

    #[test]
    fn a_model_is_told_whats_on_its_way_without_what_it_may_not_read() {
        let (all, call) = (items(), call());
        let mut desk = Desk::default();
        desk.take(Intent::Do { what: What::Allow { to: request_of("c1"), call: call_of(&call) }, on: vec![all[0].clone()] }, &all, NOW);
        let told = |kept: bool| desk.acts()[0].told(kept);
        assert_eq!((told(false).as_str(), told(true).as_str()), ("Letting retry work run npm run migrate", "Letting retry work run what it waits to"));
        // What it may not read of the row it's on isn't asked of it, and is gone by all the same.
        let c = Context { on: Some(&all[0]), items: &all, asks: &[], acts: desk.acts(), pending: Some(&call) };
        let asked = request("Let it", &Context { pending: None, ..c }, &[told(true)], "m").to_string();
        assert!(!asked.contains("migrate") && !asked.contains("permission to run a command\""), "{asked}");
        assert!(matches!(read(&answer("allow", 0.95, "this", &[]), "Let it", &c, NOW, &Local), Intent::Do { what: What::Allow { .. }, .. }));
    }

    #[test]
    fn what_an_agent_is_told_leaves_out_what_was_said_to_the_talk() {
        for (words, told) in [("Tell it that staging is fine", "Staging is fine"), ("okay tell them to wait", "Wait"), ("Say yes", "Yes"), ("Use the staging key", "Use the staging key"), ("Ask for changes, round half even", "Round half even"), ("tell it", "Tell it"), ("Tell them all to rebase", "Rebase"), ("Répondez oui", "Répondez oui")] {
            assert_eq!(addressed(words), told);
        }
    }
}
