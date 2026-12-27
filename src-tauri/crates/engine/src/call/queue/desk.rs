//! Where a talk with everything that waits on you stands (call/queue.rs): the one it's on, the ones
//! gone past, and what it's about to do as you; and what comes of each thing you say. Pure, on a
//! clock it's handed, so the rules have tests.
//!
//! What you say does a thing in one of two ways. What's easily undone, or does nothing to anyone,
//! is done at once: going on, a snooze. What isn't (a reply, a command let run, an approval, a
//! merge) is an `Act`: said back and shown on screen with the time you have to stop it, and done
//! once that runs out, one after another, so that the lock screen of a phone or a watch has each to stop (asked 2026-12-27: approvals and merges by voice, each with a timer and a way
//! to cancel it on screen). Its time stands still while you speak and until what you said is worked
//! out, so that a "wait, cancel that" is never overtaken by what it's about.

use std::collections::HashMap;

use codealong_peer::calls::{CallAct, CallQueue};

/// What you have to stop a reply, a pick, a done; and what can't be taken back.
const REPLY_MS: i64 = 5_000;
const LASTING_MS: i64 = 8_000;
/// More for each one past the first, when it's several at once.
const EACH_MS: i64 = 1_000;
/// How long after its time is out an act is still kept back: the first of your words is written about
/// 1.4 s after you begin to speak (measured 2026-12-27), and until then nobody knows you have.
const SETTLE_MS: i64 = 1_500;
/// What an act has at least once you've stopped speaking.
const AFTER_MS: i64 = 2_000;
/// How long since your last word you may still be speaking: what you said is passed on within a second
/// of it.
const SPEAKING_MS: i64 = 2_500;

/// What a row waits on you as, as the queue's kinds have it (config.rs `QUEUE_KINDS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Needs,
    Finished,
    Review,
    Merge,
    Due,
}

/// A PR as GitHub names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pr {
    pub repo: String,
    pub number: u64,
    /// The commit it stood at as you were told of it, which is all that's approved or merged.
    pub head: Option<String>,
}

/// One thing that waits on you.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its row's key in the windows: a session's, a PR's, or `todo:<id>`.
    pub key: String,
    pub kind: Kind,
    pub title: String,
    pub project: String,
    /// Since when it waits, by which one dealt with is known from one that waits anew.
    pub since: i64,
    /// Why it's ahead of the rest, when it is: "it paged you".
    pub ahead: Option<String>,
    /// The machine it's on, when that's another of yours.
    pub device: Option<String>,
    pub pr: Option<Pr>,
    /// Its boundary keeps it from the voice, which is told neither what it's called nor what it says.
    pub kept: bool,
}

impl Item {
    /// What it's called when something's done with it.
    pub fn called(&self) -> String {
        match &self.pr {
            Some(pr) => format!("#{}, {}", pr.number, self.title),
            None => self.title.clone(),
        }
    }

    /// What the voice is given to call it.
    pub fn said(&self) -> String {
        if self.kept { "that one".into() } else { self.called() }
    }
}

/// Something done as you.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Tells a session what you said.
    Reply(String),
    /// Picks a choice of a question it asks: the request's id, the question, the choice.
    Pick { id: String, question: String, label: String },
    /// Lets it do what it waits on you to allow, once: the request's id and what it is.
    Allow { id: String, call: String },
    Deny { id: String, words: Option<String> },
    Approve,
    Changes(String),
    Merge,
    Snooze { until: i64, said: String },
    Done,
}

impl What {
    /// How long you have to stop it; none for one that's done at once.
    fn time(&self, on: usize) -> Option<i64> {
        let more = EACH_MS * on.saturating_sub(1) as i64;
        match self {
            What::Reply(_) | What::Pick { .. } | What::Done => Some(REPLY_MS + more),
            What::Allow { .. } | What::Approve | What::Changes(_) | What::Merge => Some(LASTING_MS + more),
            What::Deny { words: Some(_), .. } => Some(REPLY_MS + more),
            What::Snooze { .. } if on > 1 => Some(REPLY_MS + more),
            What::Snooze { .. } | What::Deny { .. } => None,
        }
    }

    /// The talk stays on what it's done to until it's done, rather than going on meanwhile: what
    /// can't be taken back, so that "cancel" can only be about it.
    fn stays(&self) -> bool {
        matches!(self, What::Allow { .. } | What::Approve | What::Changes(_) | What::Merge)
    }

    /// Whether an item can have it done.
    pub fn fits(&self, item: &Item) -> bool {
        let session = matches!(item.kind, Kind::Needs | Kind::Finished);
        match self {
            What::Reply(_) | What::Pick { .. } | What::Allow { .. } | What::Deny { .. } | What::Done => session,
            What::Approve | What::Changes(_) => item.kind == Kind::Review,
            What::Merge => item.kind == Kind::Merge,
            What::Snooze { .. } => item.kind != Kind::Due,
        }
    }

    /// It on a button, before it's done.
    fn label(&self, on: &str) -> String {
        match self {
            What::Reply(words) => format!("Tell {on}: {words}"),
            What::Pick { label, .. } => format!("Answer {on}: {label}"),
            What::Allow { call, .. } => format!("Let {on} run {call}"),
            What::Deny { words: Some(words), .. } => format!("Deny {on}, and tell it: {words}"),
            What::Deny { .. } => format!("Deny {on}"),
            What::Approve => format!("Approve {on}"),
            What::Changes(words) => format!("Ask for changes on {on}: {words}"),
            What::Merge => format!("Merge {on}"),
            What::Snooze { said, .. } => format!("Snooze {on} until {said}"),
            What::Done => format!("Mark {on} done"),
        }
    }

    /// It said as it's about to be done to `on`: what one that's `kept` waits for left out.
    fn doing(&self, on: &str, kept: bool) -> String {
        match self {
            What::Pick { .. } if kept => format!("Answering {on} as you picked"),
            What::Allow { .. } if kept => format!("Letting {on} run what it waits to"),
            What::Reply(words) => format!("Telling {on}: {words}"),
            What::Pick { label, .. } => format!("Answering {on}: {label}"),
            What::Allow { call, .. } => format!("Letting {on} run {call}"),
            What::Deny { words: Some(words), .. } => format!("Denying {on}, and telling it: {words}"),
            What::Deny { .. } => format!("Denying {on}"),
            What::Approve => format!("Approving {on}"),
            What::Changes(words) => format!("Asking for changes on {on}: {words}"),
            What::Merge => format!("Merging {on}"),
            What::Snooze { said, .. } => format!("Snoozing {on} until {said}"),
            What::Done => format!("Marking {on} done"),
        }
    }

    /// It said once it's done.
    pub fn done(&self, on: &str) -> String {
        sentence(match self {
            What::Reply(_) | What::Pick { .. } => format!("{on} has your answer."),
            What::Allow { .. } => format!("{on} is running it."),
            What::Deny { .. } => format!("Denied. {on} knows."),
            What::Approve => format!("Approved {on}."),
            What::Changes(_) => format!("Asked for changes on {on}."),
            What::Merge => format!("Merged {on}."),
            What::Snooze { said, .. } => format!("Snoozed until {said}."),
            What::Done => format!("{on} is done."),
        })
    }
}

/// What an act is about, in words: its item, or how many.
fn named(on: &[Item]) -> String {
    match on {
        [one] => one.called(),
        several => format!("{} of them", several.len()),
    }
}

/// `named`, as the voice is given it to say.
pub fn said_of(on: &[Item]) -> String {
    match on {
        [one] => one.said(),
        several => named(several),
    }
}

/// A sentence that begins with what the voice calls something.
fn sentence(text: String) -> String {
    match text.strip_prefix("that one") {
        Some(rest) => format!("That one{rest}"),
        None => text,
    }
}

/// Something about to be done as you.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    pub id: String,
    pub what: What,
    pub on: Vec<Item>,
    for_ms: i64,
    /// What was left of its time at `at`, which stands still while `held`.
    left_ms: i64,
    at: i64,
    held: bool,
    /// Said, or pressed, to be done now.
    now: bool,
}

impl Act {
    fn left(&self, now: i64) -> i64 {
        if self.held { self.left_ms } else { self.left_ms - (now - self.at) }
    }

    /// It on its button.
    pub fn shown_label(&self) -> String {
        self.what.label(&named(&self.on))
    }

    /// It as a decision model is told what's on its way: what a session it may not read waits for left
    /// out, `kept` being whether it's about one.
    pub fn told(&self, kept: bool) -> String {
        self.what.doing(&named(&self.on), kept)
    }

    /// The talk has gone on from what it's done to already, rather than once it's done: one with a time
    /// to stop it, that can be taken back.
    fn went_on(&self) -> bool {
        !self.what.stays() && self.for_ms > 0
    }

    fn shown(&self) -> CallAct {
        CallAct {
            id: self.id.clone(),
            label: self.shown_label(),
            key: if self.on.len() == 1 { self.on[0].key.clone() } else { String::new() },
            for_ms: self.for_ms,
            left_ms: self.left_ms,
            held: self.held,
            at: self.at,
        }
    }
}

/// What you meant by what you said (call/queue/words.rs).
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Next,
    Back,
    /// Its row said again.
    Again,
    Go(Item),
    Do { what: What, on: Vec<Item> },
    /// A question about an item, for its session to answer on the side.
    Ask { on: Item, words: String },
    /// For whoever keeps watch over all of it.
    Wider(String),
    Open(Item),
    /// Stops what's about to be done.
    Cancel,
    /// Has it done now.
    Now,
    End,
    /// It's clear what you want done and not to which row.
    Which,
    Unclear,
}

/// What comes of something you said, or of the clock.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// It's on `item` now: the voice is told of it and says what it wants, after `said`.
    Show { said: String, item: Item },
    Say(String),
    /// Its turn is seen: you've gone on from it.
    Seen(Item),
    Run(Act),
    Ask { on: Item, words: String },
    Wider(String),
    Open(Item),
    End(String),
}

/// Where the talk is.
#[derive(Debug, Default)]
pub struct Desk {
    on: Option<Item>,
    /// Gone past or dealt with, by key and since when it waited: one that waits anew comes round.
    past: Vec<(String, i64)>,
    /// Those of them you went past without doing anything, which come round once at the end.
    skipped: Vec<(String, i64)>,
    /// The ones it was on before, the latest last.
    before: Vec<Item>,
    acts: Vec<Act>,
    dealt: u32,
    n: u32,
    /// When you were last heard to say a word, and whether what you said is being worked out.
    spoke_at: i64,
    working_out: bool,
    left: u32,
    /// How many times you've asked to see one, and which last, by key.
    opened: u32,
    open: Option<String>,
    /// The commit each PR stood at as you were last told of it, by its row's key.
    told: HashMap<String, Option<String>>,
    /// You've said that's all, with something still on its way: it ends once that's done or stopped.
    ending: bool,
}

impl Desk {
    pub fn on(&self) -> Option<&Item> {
        self.on.as_ref()
    }

    pub fn acts(&self) -> &[Act] {
        &self.acts
    }

    fn gone(&self, item: &Item) -> bool {
        self.past.iter().any(|(key, since)| *key == item.key && *since >= item.since)
    }

    /// What's still to be gone through, in the queue's order.
    fn ahead<'a>(&self, items: &'a [Item]) -> Vec<&'a Item> {
        items.iter().filter(|i| !self.gone(i)).collect()
    }

    /// The queue as it is now: how many are left, and the one it's on as its row says now.
    pub fn sees(&mut self, items: &[Item]) {
        self.left = self.ahead(items).len() as u32;
        if let Some(on) = &mut self.on {
            if let Some(now) = items.iter().find(|i| i.key == on.key) {
                *on = now.clone();
            }
        }
    }

    /// It's gone past `item`, dealt with or not.
    fn pass(&mut self, item: &Item, dealt: bool) {
        self.past.retain(|(key, _)| *key != item.key);
        self.skipped.retain(|(key, _)| *key != item.key);
        self.past.push((item.key.clone(), item.since));
        if dealt {
            self.dealt += 1;
        } else {
            self.skipped.push((item.key.clone(), item.since));
        }
    }

    /// It comes to `item`, which is told of as it stands now.
    fn show(&mut self, said: &str, item: Item) -> Do {
        if let Some(pr) = &item.pr {
            self.told.insert(item.key.clone(), pr.head.clone());
        }
        Do::Show { said: said.to_string(), item }
    }

    fn go(&mut self, item: Item) {
        if let Some(was) = self.on.replace(item.clone()).filter(|was| was.key != item.key) {
            self.before.retain(|b| b.key != was.key);
            self.before.push(was);
        }
    }

    /// On to the next that waits, saying `said` first; once there's none, that there isn't, and once
    /// more round the ones skipped.
    fn on_to_next(&mut self, said: &str, items: &[Item]) -> Do {
        let and = |more: &str| if said.is_empty() { more.to_string() } else { format!("{said} {more}") };
        let here = self.on.as_ref().map(|i| i.key.clone());
        if let Some(next) = self.ahead(items).into_iter().find(|i| Some(&i.key) != here.as_ref()).cloned() {
            self.go(next.clone());
            return self.show(said, next);
        }
        if let Some(was) = self.on.take() {
            self.before.push(was);
        }
        let still: Vec<&Item> = items.iter().filter(|i| self.skipped.iter().any(|(key, since)| *key == i.key && *since >= i.since)).collect();
        if still.is_empty() {
            return Do::Say(and("That's everything. Nothing else waits on you."));
        }
        let n = still.len();
        let round: Vec<String> = still.iter().map(|i| i.key.clone()).collect();
        self.past.retain(|(key, _)| !round.contains(key));
        self.skipped.clear();
        Do::Say(and(&format!("That's all of them. {} you went past still {}. Say next to go through {} again.", if n == 1 { "One".into() } else { n.to_string() }, if n == 1 { "waits" } else { "wait" }, if n == 1 { "it" } else { "them" })))
    }

    /// What you said, worked out: what to do about it.
    pub fn take(&mut self, intent: Intent, items: &[Item], now: i64) -> Vec<Do> {
        let mut out = Vec::new();
        self.ending &= matches!(intent, Intent::Cancel | Intent::Now | Intent::End | Intent::Unclear | Intent::Which);
        match intent {
            Intent::Next => {
                if let Some(was) = self.on.clone() {
                    // As Next goes on from it in a window: a turn that ended is seen, and what needs
                    // you stays in the queue.
                    if was.kind == Kind::Finished {
                        out.push(Do::Seen(was.clone()));
                    }
                    self.pass(&was, was.kind == Kind::Finished);
                }
                out.push(self.on_to_next("", items));
            }
            Intent::Back => out.push(match self.before.pop() {
                Some(item) => {
                    self.on = Some(item.clone());
                    self.show("", item)
                }
                None => Do::Say("There's nothing before this one.".into()),
            }),
            Intent::Again => out.push(match self.on.clone() {
                Some(item) => self.show("", item),
                None => self.on_to_next("", items),
            }),
            Intent::Go(item) => {
                self.go(item.clone());
                out.push(self.show("", item));
            }
            Intent::Do { what, on } => out.extend(self.act(what, on, items, now)),
            Intent::Ask { on, words } => out.push(Do::Ask { on, words }),
            Intent::Wider(words) => out.push(Do::Wider(words)),
            Intent::Open(item) => {
                self.go(item.clone());
                (self.opened, self.open) = (self.opened + 1, Some(item.key.clone()));
                out.push(Do::Open(item));
            }
            Intent::Cancel => {
                let latest = self.acts.last().map(|a| a.id.clone());
                out.push(latest.and_then(|id| self.cancel(&id)).unwrap_or_else(|| Do::Say("There's nothing on its way to stop.".into())));
            }
            Intent::Now => match self.acts.last_mut() {
                Some(act) => act.now = true,
                None => out.push(Do::Say("There's nothing on its way.".into())),
            },
            Intent::End if !self.acts.is_empty() => {
                self.ending = true;
                out.push(Do::Say(format!("I'll finish once {} done. Say cancel to stop it.", if self.acts.len() == 1 { "that's" } else { "those are" })));
            }
            Intent::End => out.push(Do::End(self.summary())),
            Intent::Which => out.push(Do::Say("I'm not sure which one you mean. Say its name.".into())),
            Intent::Unclear => out.push(Do::Say("I'm not sure what to do with that. Say it another way, or say next.".into())),
        }
        self.sees(items);
        out
    }

    fn act(&mut self, what: What, on: Vec<Item>, items: &[Item], now: i64) -> Vec<Do> {
        let mut on: Vec<Item> = on.into_iter().filter(|i| what.fits(i)).collect();
        // A PR as you were told of it, whatever has been read of it since (`Pr::head`).
        for (key, pr) in on.iter_mut().filter_map(|i| Some((&i.key, i.pr.as_mut()?))) {
            if let Some(head) = self.told.get(key) {
                pr.head = head.clone();
            }
        }
        if on.is_empty() {
            return vec![Do::Say(match what {
                What::Merge => "That one isn't ready to merge.".into(),
                What::Approve | What::Changes(_) => "That isn't a PR waiting on your review.".into(),
                What::Snooze { .. } => "A todo's day is changed on screen.".into(),
                _ => "That isn't a session, so there's nobody to tell.".into(),
            })];
        }
        let here = self.on.as_ref().is_some_and(|i| on.iter().any(|o| o.key == i.key));
        self.n += 1;
        let time = what.time(on.len());
        let act = Act { id: format!("a{}", self.n), what, on, for_ms: time.unwrap_or(0), left_ms: time.unwrap_or(0), at: now, held: true, now: false };
        if time.is_none() {
            // What to say of it, and going on, is `did`'s: it can fail.
            return vec![Do::Run(act)];
        }
        let said = format!("{}. Say cancel to stop it.", act.what.doing(&said_of(&act.on), act.on.iter().any(|i| i.kept || i.device.is_some())).trim_end_matches('.'));
        let goes_on = here && act.went_on();
        // What it's done to is dealt with, unless it doesn't go (`failed`) or you stop it.
        if act.went_on() {
            for item in &act.on {
                self.pass(item, true);
            }
        }
        self.acts.push(act);
        vec![if goes_on { self.on_to_next(&said, items) } else { Do::Say(said) }]
    }

    /// You're heard to say something.
    pub fn speaks(&mut self, now: i64) {
        self.spoke_at = now;
        self.hold(now);
    }

    /// What you said is being worked out, or has been.
    pub fn works_out(&mut self, on: bool, now: i64) {
        self.working_out = on;
        if on {
            self.hold(now);
        } else {
            // What it was is known: nothing more to wait for.
            self.spoke_at = 0;
        }
    }

    fn hold(&mut self, now: i64) {
        for act in self.acts.iter_mut().filter(|a| !a.held) {
            (act.left_ms, act.at, act.held) = (act.left(now).max(0), now, true);
        }
    }

    /// The acts whose time has run out, taken off, once you're not speaking; the first of the rest goes on
    /// counting, and each after it once that's gone. One that's new begins to here, once it's been shown
    /// and said: working out what you said, and saying it back, take none of its time. None count while
    /// where you'd stop them isn't `there`: a phone that hasn't heard of them yet, or has gone quiet.
    pub fn due(&mut self, now: i64, there: bool) -> Vec<Act> {
        if !there {
            self.hold(now);
        }
        if !there || self.working_out || now - self.spoke_at < SPEAKING_MS {
            return Vec::new();
        }
        if let Some(act) = self.acts.first_mut().filter(|a| a.held) {
            (act.left_ms, act.at, act.held) = (act.left_ms.max(AFTER_MS), now, false);
        }
        let (due, wait) = std::mem::take(&mut self.acts).into_iter().partition(|a| a.now || !a.held && a.left(now) + SETTLE_MS <= 0);
        self.acts = wait;
        due
    }

    /// What came of an act: `said` of what it was done to, and those of them it couldn't be, each with
    /// why, which wait on you again. What to say, and on from what it was done to where the talk stayed on
    /// it.
    pub fn came(&mut self, act: &Act, said: &str, wrong: &[(Item, String)], items: &[Item]) -> Option<Do> {
        let failed = |i: &Item| wrong.iter().any(|(w, _)| w.key == i.key);
        let (not, done): (Vec<Item>, Vec<Item>) = act.on.iter().cloned().partition(failed);
        if act.went_on() {
            self.back_in_line(&not);
        } else {
            for item in &done {
                self.pass(item, true);
            }
        }
        let why = |w: &str| w.trim_end_matches('.').to_string();
        let say = match wrong {
            [] => said.to_string(),
            [(item, w)] if act.on.len() == 1 => sentence(format!("{} didn't go through: {}. It's still in your queue.", item.said(), why(w))),
            _ => format!("{} of {} didn't go through, and {} still in your queue: {}.", wrong.len(), act.on.len(), if wrong.len() == 1 { "is" } else { "are" }, wrong.iter().map(|(i, w)| format!("{}, {}", i.said(), why(w))).collect::<Vec<_>>().join("; ")),
        };
        let here = self.on.as_ref().is_some_and(|i| done.iter().any(|o| o.key == i.key));
        let out = match act.went_on() {
            true => (!wrong.is_empty()).then_some(Do::Say(say)),
            false if here && !self.ending => Some(self.on_to_next(&say, items)),
            false => Some(Do::Say(say)),
        };
        self.sees(items);
        out
    }

    fn back_in_line(&mut self, on: &[Item]) {
        self.dealt = self.dealt.saturating_sub(on.len() as u32);
        self.past.retain(|(key, _)| !on.iter().any(|i| i.key == *key));
    }

    /// Cancel, on screen or said: what to say of it, and nothing for one that's gone already.
    pub fn cancel(&mut self, id: &str) -> Option<Do> {
        let at = self.acts.iter().position(|a| a.id == id)?;
        let act = self.acts.remove(at);
        if act.went_on() {
            self.back_in_line(&act.on);
        }
        Some(Do::Say(stopped(&act)))
    }

    /// Pressed to be done now.
    pub fn hurry(&mut self, id: &str) -> bool {
        self.acts.iter_mut().find(|a| a.id == id).map(|a| a.now = true).is_some()
    }

    /// You've said that's all, and nothing is on its way any more.
    pub fn over(&self) -> bool {
        self.ending && self.acts.is_empty()
    }

    /// What was still on its way, for one that ends before that's done: it isn't.
    pub fn undone(&self) -> Option<String> {
        let labels: Vec<String> = self.acts.iter().map(|a| format!("“{}”", a.shown_label().trim_end_matches('.'))).collect();
        match labels.len() {
            0 => None,
            1 => Some(format!("{} wasn’t done", labels[0])),
            _ => Some(format!("{} weren’t done", labels.join(" and "))),
        }
    }

    /// What to say as it ends, by you.
    pub fn summary(&self) -> String {
        let some = |n: u32, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
        match (self.dealt, self.left) {
            (0, 0) => "Nothing waits on you.".into(),
            (0, left) => format!("{} on you.", some(left, "waits", "wait")),
            (dealt, 0) => format!("You dealt with {}, and nothing else waits.", some(dealt, "thing", "things")),
            (dealt, left) => format!("You dealt with {}, and {} on you.", some(dealt, "thing", "things"), some(left, "still waits", "still wait")),
        }
    }

    pub fn shown(&self, asked: Vec<String>) -> CallQueue {
        CallQueue {
            at: self.on.as_ref().map(|i| i.key.clone()),
            title: self.on.as_ref().map(Item::called).unwrap_or_default(),
            left: self.left,
            dealt: self.dealt,
            acts: self.acts.iter().map(Act::shown).collect(),
            asked,
            opened: self.opened,
            open: self.open.clone(),
        }
    }
}

/// What's said of an act that was stopped.
fn stopped(act: &Act) -> String {
    let on = said_of(&act.on);
    match &act.what {
        What::Merge => format!("Cancelled. {on} isn't merged."),
        What::Approve | What::Changes(_) => format!("Cancelled. {on} has no review from you."),
        What::Allow { .. } => format!("Cancelled. {on} still waits for you to allow it."),
        _ => format!("Cancelled. {on} is back in your queue."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000_000;

    fn item(key: &str, kind: Kind, since: i64) -> Item {
        let pr = matches!(kind, Kind::Review | Kind::Merge).then(|| Pr { repo: "northwind/shop".into(), number: 400 + since as u64, head: Some("1a2b".into()) });
        Item { key: key.into(), kind, title: format!("{key} work"), project: "Northwind".into(), since, ahead: None, device: None, pr, kept: false }
    }

    fn queue() -> Vec<Item> {
        vec![item("retry", Kind::Needs, 1), item("tiles", Kind::Review, 2), item("hooks", Kind::Merge, 3), item("export", Kind::Finished, 4)]
    }

    fn shows(out: &[Do]) -> Vec<&str> {
        out.iter().filter_map(|d| if let Do::Show { item, .. } = d { Some(item.key.as_str()) } else { None }).collect()
    }

    fn said(out: &[Do]) -> String {
        out.iter().filter_map(|d| match d { Do::Say(s) | Do::Show { said: s, .. } | Do::End(s) => Some(s.as_str()), _ => None }).collect::<Vec<_>>().join(" / ")
    }

    /// A talk on the row `key` of `queue`.
    fn on(key: &str) -> Desk {
        let mut d = Desk::default();
        let items = queue();
        d.take(Intent::Go(items.iter().find(|i| i.key == key).unwrap().clone()), &items, NOW);
        d
    }

    /// None of what an act was about could be done to.
    fn gone(act: &Act) -> Vec<(Item, String)> {
        act.on.iter().map(|i| (i.clone(), "it's gone.".to_string())).collect()
    }

    fn on_one(what: What, key: &str) -> Intent {
        Intent::Do { what, on: vec![queue().into_iter().find(|i| i.key == key).unwrap()] }
    }

    #[test]
    fn next_goes_down_the_queue_and_comes_round_once_for_what_you_skipped() {
        let (mut d, items) = (Desk::default(), queue());
        let mut went = Vec::new();
        for _ in 0..4 {
            let out = d.take(Intent::Next, &items, NOW);
            went.extend(shows(&out).into_iter().map(String::from));
        }
        assert_eq!(went, ["retry", "tiles", "hooks", "export"]);
        // The finished turn is seen as you go on from it, and isn't one you skipped.
        let out = d.take(Intent::Next, &items, NOW);
        assert_eq!(out[0], Do::Seen(items[3].clone()));
        assert_eq!(said(&out), "That's all of them. 3 you went past still wait. Say next to go through them again.");
        assert_eq!(shows(&d.take(Intent::Next, &items, NOW)), ["retry"]);
        // One that waits anew comes round by itself.
        let mut later = queue();
        later[3].since = 9;
        for _ in 0..2 {
            d.take(Intent::Next, &later, NOW);
        }
        assert_eq!(shows(&d.take(Intent::Next, &later, NOW)), ["export"]);
    }

    #[test]
    fn asking_to_see_one_goes_to_it_and_counts_each_time() {
        let (mut d, items) = (on("retry"), queue());
        let opened = |d: &Desk| (d.shown(vec![]).at.unwrap_or_default(), d.shown(vec![]).opened);
        assert_eq!(opened(&d), ("retry".into(), 0));
        d.take(Intent::Open(items[2].clone()), &items, NOW);
        d.take(Intent::Open(items[2].clone()), &items, NOW);
        assert_eq!(opened(&d), ("hooks".into(), 2), "asked again, it's opened again");
        // Gone on from before a phone has asked, it's still that one that's opened.
        d.take(Intent::Next, &items, NOW);
        assert_eq!((d.shown(vec![]).opened, d.shown(vec![]).open.as_deref()), (2, Some("hooks")));
    }

    #[test]
    fn an_acts_time_begins_once_its_shown_however_long_your_words_took_to_work_out() {
        let (mut d, items) = (on("retry"), queue());
        d.take(on_one(What::Reply("Yes".into()), "retry"), &items, NOW);
        assert!(d.shown(vec![]).acts[0].held);
        let late = NOW + 60_000;
        assert_eq!(d.due(late, true), []);
        assert_eq!((d.shown(vec![]).acts[0].held, d.shown(vec![]).acts[0].left_ms, d.shown(vec![]).acts[0].at), (false, REPLY_MS, late));
        assert_eq!(d.due(late + REPLY_MS, true), []);
        assert_eq!(d.due(late + REPLY_MS + SETTLE_MS, true).len(), 1);
    }

    #[test]
    fn each_has_a_whole_time_of_its_own_one_after_another() {
        let (mut d, items) = (on("retry"), queue());
        d.take(on_one(What::Reply("Yes".into()), "retry"), &items, NOW);
        d.take(on_one(What::Reply("No".into()), "export"), &items, NOW);
        assert_eq!(d.due(NOW, true), []);
        assert_eq!(d.shown(vec![]).acts.iter().map(|a| a.held).collect::<Vec<_>>(), [false, true]);
        let first = NOW + REPLY_MS + SETTLE_MS;
        assert_eq!(d.due(first, true).iter().map(|a| a.on[0].key.as_str()).collect::<Vec<_>>(), ["retry"]);
        assert_eq!(d.due(first, true), []);
        assert_eq!((d.shown(vec![]).acts[0].held, d.shown(vec![]).acts[0].left_ms), (false, REPLY_MS));
        // Pressed, the later goes before its turn.
        d.take(on_one(What::Reply("Go".into()), "retry"), &items, first);
        let last = d.shown(vec![]).acts[1].id.clone();
        assert!(d.hurry(&last));
        assert_eq!(d.due(first + 1, true).len(), 1);
    }

    #[test]
    fn no_time_goes_by_while_a_phone_cant_stop_it() {
        let (mut d, items) = (on("hooks"), queue());
        d.take(on_one(What::Merge, "hooks"), &items, NOW);
        // The phone hasn't asked how it stands since.
        assert_eq!((d.due(NOW, false), d.due(NOW + 40_000, false)), (vec![], vec![]));
        assert_eq!(d.due(NOW + 50_000, true), []);
        assert_eq!(d.shown(vec![]).acts[0].left_ms, LASTING_MS);
        // It has gone quiet partway: what was left stands still, and there's a moment once it's back.
        assert_eq!(d.due(NOW + 57_000, false), []);
        assert_eq!((d.shown(vec![]).acts[0].held, d.shown(vec![]).acts[0].left_ms), (true, 1_000));
        assert_eq!(d.due(NOW + 90_000, true), []);
        assert_eq!(d.due(NOW + 90_000 + AFTER_MS + SETTLE_MS, true).len(), 1);
    }

    #[test]
    fn a_pr_is_dealt_with_as_you_were_told_of_it_not_as_its_read_since() {
        let (mut d, items) = (on("hooks"), queue());
        let mut later = queue();
        for item in later.iter_mut() {
            if let Some(pr) = &mut item.pr {
                pr.head = Some("3c4d".into());
            }
        }
        // Commits came after it was read out, and before you said to merge it.
        d.sees(&later);
        let head = |d: &Desk| d.acts().last().unwrap().on[0].pr.as_ref().unwrap().head.clone();
        d.take(Intent::Do { what: What::Merge, on: vec![later[2].clone()] }, &later, NOW);
        assert_eq!(head(&d).as_deref(), Some("1a2b"));
        // Hearing it again, it's what's there now.
        d.take(Intent::Again, &later, NOW);
        d.take(Intent::Do { what: What::Merge, on: vec![later[2].clone()] }, &later, NOW);
        assert_eq!(head(&d).as_deref(), Some("3c4d"));
        let _ = items;
    }

    #[test]
    fn a_command_on_another_machine_is_on_its_button_and_isnt_said() {
        let mut items = queue();
        items[0].device = Some("Studio".into());
        let mut d = Desk::default();
        d.take(Intent::Go(items[0].clone()), &items, NOW);
        let allow = What::Allow { id: "c1".into(), call: "npm publish".into() };
        assert_eq!(said(&d.take(Intent::Do { what: allow, on: vec![items[0].clone()] }, &items, NOW)), "Letting retry work run what it waits to. Say cancel to stop it.");
        assert_eq!(d.shown(vec![]).acts[0].label, "Let retry work run npm publish");
    }

    #[test]
    fn of_several_only_those_it_couldnt_be_done_to_wait_again() {
        let (mut d, items) = (on("tiles"), queue());
        d.take(Intent::Do { what: What::Reply("Rebase".into()), on: vec![items[0].clone(), items[3].clone()] }, &items, NOW);
        assert_eq!((d.due(NOW, true), d.shown(vec![]).left), (vec![], 2));
        let act = d.due(NOW + REPLY_MS + EACH_MS + SETTLE_MS, true).remove(0);
        let out = d.came(&act, "", &[(items[3].clone(), "it waits at a prompt.".into())], &items).unwrap();
        assert_eq!(out, Do::Say("1 of 2 didn't go through, and is still in your queue: export work, it waits at a prompt.".into()));
        assert_eq!((d.shown(vec![]).left, d.shown(vec![]).dealt), (3, 1), "counted again at once, as it can be the last thing said");
    }

    #[test]
    fn thats_all_waits_for_what_is_on_its_way() {
        let (mut d, items) = (on("hooks"), queue());
        d.take(on_one(What::Merge, "hooks"), &items, NOW);
        assert_eq!(said(&d.take(Intent::End, &items, NOW)), "I'll finish once that's done. Say cancel to stop it.");
        assert_eq!((d.over(), d.undone().unwrap()), (false, "“Merge #403, hooks work” wasn’t done".to_string()));
        assert_eq!(d.due(NOW, true), []);
        let due = d.due(NOW + LASTING_MS + SETTLE_MS, true);
        assert_eq!(d.came(&due[0], "Merged.", &[], &items), Some(Do::Say("Merged.".into())), "and goes to no other");
        assert!(d.over() && d.undone().is_none());
        // Stopped, it's over as well; going on, it isn't.
        let mut d = on("hooks");
        d.take(on_one(What::Merge, "hooks"), &items, NOW);
        d.take(Intent::End, &items, NOW);
        d.take(Intent::Cancel, &items, NOW);
        assert!(d.over());
        d.take(on_one(What::Merge, "hooks"), &items, NOW);
        d.take(Intent::Next, &items, NOW);
        assert!(!d.over());
    }

    #[test]
    fn one_kept_from_the_voice_is_named_on_screen_and_not_to_it() {
        let items: Vec<Item> = queue().into_iter().map(|i| Item { kept: true, ..i }).collect();
        let mut d = Desk::default();
        d.take(Intent::Go(items[0].clone()), &items, NOW);
        let allow = What::Allow { id: "c1".into(), call: "npm publish".into() };
        assert_eq!(said(&d.take(Intent::Do { what: allow, on: vec![items[0].clone()] }, &items, NOW)), "Letting that one run what it waits to. Say cancel to stop it.");
        assert_eq!(d.shown(vec![]).acts[0].label, "Let retry work run npm publish");
        assert_eq!(d.due(NOW, true), []);
        let act = d.due(NOW + LASTING_MS + SETTLE_MS, true).remove(0);
        assert_eq!(act.what.done(&said_of(&act.on)), "That one is running it.");
        assert_eq!(d.came(&act, "", &gone(&act), &items).unwrap(), Do::Say("That one didn't go through: it's gone. It's still in your queue.".into()));
    }

    #[test]
    fn back_is_the_one_before() {
        let (mut d, items) = (on("retry"), queue());
        d.take(Intent::Next, &items, NOW);
        assert_eq!(shows(&d.take(Intent::Back, &items, NOW)), ["retry"]);
        assert_eq!(said(&d.take(Intent::Back, &items, NOW)), "There's nothing before this one.");
    }

    #[test]
    fn a_reply_is_said_back_and_goes_once_its_time_is_out_while_the_talk_goes_on() {
        let (mut d, items) = (on("retry"), queue());
        let out = d.take(on_one(What::Reply("Thirty seconds".into()), "retry"), &items, NOW);
        assert_eq!((shows(&out), said(&out)), (vec!["tiles"], "Telling retry work: Thirty seconds. Say cancel to stop it.".to_string()));
        assert_eq!(d.due(NOW, true), []);
        assert_eq!((d.due(NOW + REPLY_MS, true), d.shown(vec![]).acts.len()), (vec![], 1), "not before it's sure you aren't speaking");
        let due = d.due(NOW + REPLY_MS + SETTLE_MS, true);
        assert_eq!((due.len(), due[0].on[0].key.as_str(), d.came(&due[0], "", &[], &items)), (1, "retry", None), "it has gone on already");
        assert_eq!((d.shown(vec![]).left, d.shown(vec![]).dealt), (3, 1));
    }

    #[test]
    fn a_merge_waits_longer_with_the_talk_on_it_and_goes_on_once_its_merged() {
        let (mut d, items) = (on("hooks"), queue());
        let out = d.take(on_one(What::Merge, "hooks"), &items, NOW);
        assert_eq!((shows(&out), said(&out)), (vec![], "Merging #403, hooks work. Say cancel to stop it.".to_string()));
        assert_eq!(d.shown(vec![]).acts[0].label, "Merge #403, hooks work");
        assert_eq!((d.due(NOW, true), d.due(NOW + REPLY_MS + SETTLE_MS, true)), (vec![], vec![]));
        let due = d.due(NOW + LASTING_MS + SETTLE_MS, true);
        let out = d.came(&due[0], &due[0].what.done("#403, hooks work"), &[], &items).unwrap();
        assert_eq!(out, Do::Show { said: "Merged #403, hooks work.".into(), item: items[0].clone() });
    }

    #[test]
    fn nothing_is_done_while_you_speak_nor_until_what_you_said_is_known() {
        let (mut d, items) = (on("hooks"), queue());
        d.take(on_one(What::Merge, "hooks"), &items, NOW);
        assert_eq!(d.due(NOW, true), []);
        // Your first word is written as its time runs out, a second and more after you began.
        let end = NOW + LASTING_MS;
        d.speaks(end + SETTLE_MS - 100);
        assert!(d.shown(vec![]).acts[0].held);
        assert_eq!(d.due(end + SETTLE_MS + 500, true), []);
        // It's being worked out for as long as that takes.
        d.works_out(true, end + 3_000);
        assert_eq!(d.due(end + 60_000, true), []);
        assert_eq!(said(&d.take(Intent::Cancel, &items, end + 60_000)), "Cancelled. #403, hooks work isn't merged.");
        d.works_out(false, end + 60_000);
        assert_eq!(d.due(end + 120_000, true), []);
        // Said of something else, it goes on, with a moment to stop it still.
        d.take(on_one(What::Merge, "hooks"), &items, NOW);
        assert_eq!(d.due(NOW, true), []);
        d.speaks(end);
        d.works_out(true, end + 1_000);
        d.works_out(false, end + 2_000);
        assert_eq!(d.due(end + 2_000, true), []);
        assert!(!d.shown(vec![]).acts[0].held);
        assert_eq!(d.due(end + 2_000 + AFTER_MS + SETTLE_MS, true).len(), 1);
    }

    #[test]
    fn cancel_stops_the_latest_and_puts_it_back_in_line_and_a_press_stops_its_own() {
        let (mut d, items) = (on("retry"), queue());
        d.take(on_one(What::Reply("Yes".into()), "retry"), &items, NOW);
        d.take(on_one(What::Approve, "tiles"), &items, NOW);
        let first = d.shown(vec![]).acts[0].id.clone();
        assert_eq!(said(&d.take(Intent::Cancel, &items, NOW)), "Cancelled. #402, tiles work has no review from you.");
        assert_eq!(d.cancel(&first), Some(Do::Say("Cancelled. retry work is back in your queue.".into())));
        d.sees(&items);
        assert_eq!((d.cancel(&first), d.shown(vec![]).left, d.shown(vec![]).dealt), (None, 4, 0));
        // Said, it's back in line as well.
        d.take(on_one(What::Reply("Yes".into()), "retry"), &items, NOW);
        d.take(Intent::Cancel, &items, NOW);
        assert_eq!((d.shown(vec![]).left, d.shown(vec![]).dealt), (4, 0));
        assert_eq!(said(&d.take(Intent::Cancel, &items, NOW)), "There's nothing on its way to stop.");
    }

    #[test]
    fn done_now_doesnt_wait_and_what_failed_waits_on_you_again() {
        let (mut d, items) = (on("retry"), queue());
        d.take(on_one(What::Reply("Yes".into()), "retry"), &items, NOW);
        d.take(Intent::Now, &items, NOW);
        let due = d.due(NOW + 1, true);
        assert_eq!(due.len(), 1);
        assert_eq!(d.came(&due[0], "", &gone(&due[0]), &items).unwrap(), Do::Say("retry work didn't go through: it's gone. It's still in your queue.".into()));
        assert_eq!((d.shown(vec![]).left, d.shown(vec![]).dealt), (4, 0));
    }

    #[test]
    fn a_snooze_is_done_at_once_and_several_have_a_time_to_stop() {
        let (mut d, items) = (on("tiles"), queue());
        let snooze = || What::Snooze { until: NOW + 1, said: "Monday 9 AM".into() };
        let out = d.take(on_one(snooze(), "tiles"), &items, NOW);
        let [Do::Run(act)] = out.as_slice() else { panic!("{out:?}") };
        // It's said to be done, and gone on from, only once it is.
        assert_eq!(d.came(act, "", &gone(act), &items).unwrap(), Do::Say("#402, tiles work didn't go through: it's gone. It's still in your queue.".into()));
        assert_eq!((d.shown(vec![]).at.as_deref(), d.shown(vec![]).dealt), (Some("tiles"), 0));
        let out = [d.came(act, &act.what.done(&said_of(&act.on)), &[], &items).unwrap()];
        assert_eq!((shows(&out), said(&out)), (vec!["retry"], "Snoozed until Monday 9 AM.".to_string()));
        let out = d.take(Intent::Do { what: snooze(), on: vec![items[0].clone(), items[2].clone()] }, &items, NOW);
        assert_eq!((shows(&out), said(&out)), (vec!["export"], "Snoozing 2 of them until Monday 9 AM. Say cancel to stop it.".to_string()));
        assert_eq!(d.shown(vec![]).acts[0].for_ms, REPLY_MS + EACH_MS);
    }

    #[test]
    fn what_doesnt_fit_an_item_isnt_done_to_it() {
        let (mut d, items) = (on("tiles"), queue());
        assert_eq!(said(&d.take(on_one(What::Merge, "tiles"), &items, NOW)), "That one isn't ready to merge.");
        assert_eq!(said(&d.take(on_one(What::Approve, "retry"), &items, NOW)), "That isn't a PR waiting on your review.");
        assert_eq!(said(&d.take(on_one(What::Reply("Yes".into()), "hooks"), &items, NOW)), "That isn't a session, so there's nobody to tell.");
        assert!(d.acts().is_empty());
        // Of several, the ones it fits.
        d.take(Intent::Do { what: What::Approve, on: items.clone() }, &items, NOW);
        assert_eq!(d.acts()[0].on.len(), 1);
    }

    #[test]
    fn it_ends_with_what_came_of_it() {
        let (mut d, items) = (on("retry"), queue());
        assert_eq!(said(&d.take(Intent::End, &items, NOW)), "4 wait on you.");
        d.take(on_one(What::Reply("Yes".into()), "retry"), &items, NOW);
        d.due(NOW, true);
        assert_eq!(d.due(NOW + REPLY_MS + SETTLE_MS, true).len(), 1);
        assert_eq!(said(&d.take(Intent::End, &items, NOW)), "You dealt with 1 thing, and 3 still wait on you.");
        d.sees(&[]);
        assert_eq!(d.summary(), "You dealt with 1 thing, and nothing else waits.");
    }
}
