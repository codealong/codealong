//! Bots a project's team shares: one definition everyone's copy starts from (its name, emoji and
//! instructions), who has a copy, and what the copies know together (team memory). Each person's copy
//! runs on their own computer and accounts (network/copies.rs); where it works, what it runs on, its
//! notes and its conversation are never here.
//!
//! Kept as team todos are (tasks.rs): posts in the room's signed public log, on #general, each known
//! by a versioned anchor and a body of its shape, so an older computer carries them and shows them
//! as readable posts. Anyone on the team can change the definition or the memory, since a copy goes
//! by a changed definition only once its person has accepted it; only the computer that shared a bot,
//! or the team's creator's, stops sharing it. What's removed is no longer shown or handed to a copy, but the log it
//! was in is kept, as every post's is.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyhow::{anyhow, ensure, Result};
use codealong_peer::sharing::{PostAction, TeamMessage, TeamPost, TeamTopic};
use serde::Serialize;

use super::team::{token, Room};

const PREFIX: &str = "codealong.shared-bot/1/";
const SHARED: &str = "Shared bot: ";
const CHANGED: &str = "Changed the shared bot: ";
const EMOJI: &str = "\nEmoji: ";
const KNOWS: &str = "Team memory: ";
const FROM: &str = "\n\nFrom: ";
const COPY: &str = "Has a copy of the shared bot";
const DROPPED: &str = "Removed their copy of the shared bot";
const FORGOT: &str = "Removed this from the shared bot’s memory";
const STOPPED: &str = "Stopped sharing the bot";

/// What one entry of team memory may say, and how many a bot keeps: each copy reads them all.
pub const KNOWS_LEN: usize = 1_000;
pub const KNOWS_MAX: usize = 200;
/// Under a team message's 16 KB, with its name and emoji.
pub const PROMPT_LEN: usize = 16_000;

/// What everyone's copy of a shared bot starts from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub emoji: String,
    pub prompt: String,
}

impl Definition {
    pub fn of(bot: &crate::bots::Bot) -> Definition {
        Definition { name: bot.name.trim().into(), emoji: bot.emoji.trim().into(), prompt: bot.prompt.trim().into() }
    }

    /// Why the team can't be given it as it is.
    pub fn check(&self) -> Result<()> {
        let name = self.name.trim();
        ensure!(!name.is_empty() && name.chars().count() <= 60 && !name.contains(['\n', '\r']), "Give a shared bot a name of up to 60 characters.");
        ensure!(self.emoji.chars().count() <= 8 && !self.emoji.contains(['\n', '\r']), "Pick one emoji.");
        ensure!(!self.prompt.trim().is_empty(), "Say who it is and what it does, for everyone’s copy.");
        ensure!(self.prompt.len() <= PROMPT_LEN, "Keep the shared instructions under 16 KB.");
        Ok(())
    }

    fn body(&self, opens: &str) -> String {
        format!("{opens}{}{EMOJI}{}\n\n{}", self.name.trim(), self.emoji.trim(), self.prompt.trim())
    }

    fn read(body: &str, opens: &str) -> Option<Definition> {
        let (name, rest) = body.strip_prefix(opens)?.split_once(EMOJI)?;
        let (emoji, prompt) = rest.split_once("\n\n")?;
        let read = Definition { name: name.into(), emoji: emoji.into(), prompt: prompt.into() };
        read.check().is_ok().then_some(read)
    }
}

/// One change to a room's shared bots, as this computer writes it (`Room::write_bot`).
#[derive(Clone, Debug)]
pub(super) enum Edit {
    Share(Definition),
    /// Over version `after`, the one its writer was shown.
    Change { bot: String, after: String, to: Definition },
    /// This computer keeps a copy, going by version `on` of the definition.
    Copy { bot: String, on: String },
    Drop { bot: String },
    /// Something every copy should know, and where it was learned; `by_hand` when a person wrote it.
    /// `thread` is the message whose thread it was learned in, empty for elsewhere.
    Know { bot: String, text: String, from: String, by_hand: bool, thread: String },
    Forget { bot: String, entry: String },
    Stop { bot: String },
}

/// A bot the team shares, as its room's records come to, its people by their computers.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shared {
    pub id: String,
    pub author: String,
    pub at: i64,
    /// The definition now, the record that made it so, and who wrote that.
    pub now: Definition,
    pub version: String,
    pub changed_by: String,
    pub changed_at: i64,
    /// Each computer with a copy: the version its copy goes by, and since when it has had one.
    pub copies: BTreeMap<String, Copy>,
    pub memory: Vec<Known>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Copy {
    pub on: String,
    pub since: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Known {
    pub id: String,
    pub text: String,
    pub from: String,
    /// The start of the id of the message whose thread it was learned in, where it was in one.
    pub thread: Option<String>,
    pub by_hand: bool,
    pub author: String,
    pub at: i64,
}

/// A person, as the windows name them.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Who {
    pub person: String,
    pub name: String,
    pub mine: bool,
}

/// The teams this computer is on and the bots they share, for the windows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamBots {
    pub teams: Vec<BotTeam>,
    pub bots: Vec<TeamBot>,
}

/// A project whose team a bot can be shared with, and your name there.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct BotTeam {
    pub project: String,
    pub room: String,
    pub you: String,
}

/// A bot your team shares, for the windows.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamBot {
    pub id: String,
    pub project: String,
    pub room: String,
    pub name: String,
    pub emoji: String,
    pub prompt: String,
    pub version: String,
    pub shared_by: Who,
    pub shared_at: i64,
    pub changed_by: Who,
    pub changed_at: i64,
    /// Everyone on the team, you first: whether they have a copy, and whether it goes by the
    /// instructions as they are now.
    pub people: Vec<TeamBotCopy>,
    pub memory: Vec<TeamMemory>,
    /// Your copy on this computer, by its bot's id.
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub copy: Option<String>,
    /// This computer shared it, or made the team: you can stop sharing it here.
    pub yours: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamBotCopy {
    pub who: Who,
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub since: Option<i64>,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamMemory {
    pub id: String,
    pub text: String,
    pub from: String,
    /// The start of the id of the message whose thread it was learned in, which shows it.
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub thread: Option<String>,
    pub by_hand: bool,
    pub who: Who,
    pub at: i64,
}

/// What a record does, by its anchor and the shape of its body.
#[derive(Debug, PartialEq)]
enum Said<'a> {
    Share,
    Change,
    Copy(&'a str),
    Drop,
    Know { by_hand: bool, thread: &'a str },
    Forget(&'a str),
    Stop,
}

fn said(post: &TeamPost) -> Option<Said<'_>> {
    if post.action != PostAction::Discuss || post.link.is_some() || !post.mention.is_empty() { return None; }
    if !matches!(&post.topic, TeamTopic::Channel { name } if name == "general") { return None; }
    let anchor = post.anchor.as_deref()?.strip_prefix(PREFIX)?;
    let body = post.body.as_str();
    if anchor == "share" {
        return (post.reply.is_none() && Definition::read(body, SHARED).is_some()).then_some(Said::Share);
    }
    // A chat reply can take the whole anchor of what it answers: each record names what it's about
    // in its anchor too, and has a body only a record has (tasks.rs `tag`).
    let (what, parent) = anchor.rsplit_once('/')?;
    if post.reply.as_ref()?.get(..20)? != parent { return None; }
    let (kind, of) = what.split_once('/').unwrap_or((what, ""));
    match kind {
        "change" => Definition::read(body, CHANGED).map(|_| Said::Change),
        "copy" => (token(of) && body == COPY).then_some(Said::Copy(of)),
        "drop" => (body == DROPPED).then_some(Said::Drop),
        "learned" | "written" => (of.is_empty() || of.len() == 20).then(|| known(body)).flatten().map(|_| Said::Know { by_hand: kind == "written", thread: of }),
        "forget" => (of.len() == 20 && body == FORGOT).then_some(Said::Forget(of)),
        "stop" => (body == STOPPED).then_some(Said::Stop),
        _ => None,
    }
}

fn known(body: &str) -> Option<(&str, &str)> {
    let (text, from) = body.strip_prefix(KNOWS)?.rsplit_once(FROM)?;
    (!text.trim().is_empty() && text.chars().count() <= KNOWS_LEN && !from.contains('\n')).then_some((text, from))
}

/// Whether a message is one of these records, which no list of messages shows.
pub(super) fn record(m: &TeamMessage) -> bool {
    said(&m.post).is_some()
}

fn short(id: &str) -> Result<&str> {
    id.get(..20).ok_or_else(|| anyhow!("Unknown shared bot."))
}

impl Edit {
    /// What the record says, its anchor past the prefix without what it's about, and what that is.
    fn parts(self) -> Result<(String, String, Option<String>)> {
        Ok(match self {
            Edit::Share(d) => { d.check()?; (d.body(SHARED), "share".into(), None) }
            Edit::Change { after, to, .. } => { to.check()?; (to.body(CHANGED), "change".into(), Some(after)) }
            Edit::Copy { bot, on } => (COPY.into(), format!("copy/{on}"), Some(bot)),
            Edit::Drop { bot } => (DROPPED.into(), "drop".into(), Some(bot)),
            Edit::Know { bot, text, from, by_hand, thread } => {
                let text = text.trim();
                ensure!(!text.is_empty(), "Say what every copy should know.");
                ensure!(text.chars().count() <= KNOWS_LEN, "Keep it under {KNOWS_LEN} characters: one thing every copy should know.");
                let from = from.split_whitespace().collect::<Vec<_>>().join(" ");
                (format!("{KNOWS}{text}{FROM}{}", crate::util::clip(&from, 120)), format!("{}{}", if by_hand { "written" } else { "learned" }, if thread.is_empty() { String::new() } else { format!("/{}", short(&thread)?) }), Some(bot))
            }
            Edit::Forget { bot, entry } => (FORGOT.into(), format!("forget/{}", short(&entry)?), Some(bot)),
            Edit::Stop { bot } => (STOPPED.into(), "stop".into(), Some(bot)),
        })
    }

    fn bot(&self) -> Option<&str> {
        match self {
            Edit::Share(_) => None,
            Edit::Change { bot, .. } | Edit::Copy { bot, .. } | Edit::Drop { bot } | Edit::Know { bot, .. } | Edit::Forget { bot, .. } | Edit::Stop { bot } => Some(bot),
        }
    }
}

impl Room {
    /// The bots this room's team shares now, oldest first.
    pub(super) fn shared_bots(&self) -> Vec<Shared> {
        collect(self.public(), |shared, by| self.may_stop(shared, by))
            .into_iter().map(|mut b| { b.copies.retain(|computer, _| self.member(computer).is_ok()); b }).collect()
    }

    fn public(&self) -> impl Iterator<Item = &TeamMessage> {
        let history = self.history.iter().flat_map(|h| h.logs.values().flatten().map(|r| &r.message));
        self.log.iter().chain(history).chain(&self.outbox)
    }

    /// Whether computer `by` may stop sharing a bot computer `shared` shared: that one, or the team's
    /// creator's. By the computers their records are signed by, not by whose they are, which can
    /// change after: a stop would come undone as its computer was unlinked.
    fn may_stop(&self, shared: &str, by: &str) -> bool {
        by == self.host || by == shared
    }

    /// Bot `id` as it was when the team stopped sharing it, what it knew as this computer has been
    /// told it since included; none while it's shared, or isn't known here.
    pub(super) fn stopped_sharing(&self, id: &str) -> Option<Shared> {
        if self.shared_bots().iter().any(|b| b.id == id) { return None; }
        collect(self.public(), |_, _| false).into_iter().find(|b| b.id == id)
    }

    /// Writes one change, checked against what the room has now, and answers with its record's id.
    pub(super) fn write_bot(&mut self, me: &str, key: &iroh::SecretKey, edit: Edit, now: i64) -> Result<String> {
        self.member(me)?;
        ensure!(self.waiting.is_none(), "Wait for team approval.");
        if let Some(id) = edit.bot() {
            let all = self.shared_bots();
            let bot = all.iter().find(|b| b.id == id).ok_or_else(|| anyhow!("The team no longer shares that bot."))?;
            match &edit {
                Edit::Change { after, .. } => ensure!(*after == bot.version, "Someone changed the shared instructions since. Look at theirs, then try again."),
                Edit::Know { .. } => ensure!(bot.memory.len() < KNOWS_MAX, "{}’s team memory is full: remove what no longer holds first.", bot.now.name),
                Edit::Forget { entry, .. } => ensure!(bot.memory.iter().any(|k| k.id == *entry), "That’s no longer in the team’s memory."),
                Edit::Stop { .. } => ensure!(self.may_stop(&bot.author, me), "Only the computer that shared it, or the one that made the team, stops sharing it."),
                _ => {}
            }
        }
        let (body, what, about) = edit.parts()?;
        let anchor = match &about {
            Some(parent) => format!("{PREFIX}{what}/{}", short(parent)?),
            None => format!("{PREFIX}{what}"),
        };
        let post = TeamPost { topic: TeamTopic::Channel { name: "general".into() }, action: PostAction::Discuss, body, anchor: Some(anchor), reply: about, mention: vec![], link: None, carries: None };
        ensure!(said(&post).is_some(), "Couldn’t write that for the team.");
        self.write(me, key, post, now)?;
        self.latest_own(me)
    }

    fn who(&self, me: &str, computer: &str) -> Who {
        let person = self.person_id(computer);
        Who { person: person.into(), name: self.member(person).map_or_else(|_| "Someone who left".into(), |m| m.name.clone()), mine: person == self.person_id(me) }
    }

    /// The shared bots as the windows show them; `copy` names your copy of one on this computer.
    pub(super) fn team_bots(&self, project: &str, me: &str, copy: impl Fn(&str) -> Option<String>) -> Vec<TeamBot> {
        if self.waiting.is_some() || self.member(me).is_err() { return vec![]; }
        self.shared_bots().into_iter().map(|b| {
            let mut people: Vec<TeamBotCopy> = self.members.iter().filter(|m| self.person_id(&m.id) == m.id).map(|m| {
                let theirs = b.copies.iter().filter(|(c, _)| self.person_id(c) == m.id).map(|(_, c)| c);
                TeamBotCopy { who: self.who(me, &m.id), since: theirs.clone().map(|c| c.since).min(), current: theirs.clone().count() > 0 && theirs.clone().all(|c| c.on == b.version) }
            }).collect();
            people.sort_by_key(|p| !p.who.mine);
            let yours = self.may_stop(&b.author, me);
            TeamBot {
                copy: copy(&b.id), id: b.id, project: project.into(), room: self.id.clone(), name: b.now.name, emoji: b.now.emoji, prompt: b.now.prompt, version: b.version,
                shared_by: self.who(me, &b.author), shared_at: b.at, changed_by: self.who(me, &b.changed_by), changed_at: b.changed_at, people, yours,
                memory: b.memory.into_iter().rev().map(|k| TeamMemory { who: self.who(me, &k.author), id: k.id, text: k.text, from: k.from, thread: k.thread, by_hand: k.by_hand, at: k.at }).collect(),
            }
        }).collect()
    }
}

/// What the records come to. Changes to a definition are followed out from the record that shared the
/// bot, so one that comes before what it changed waits for it, and two made at once settle alike
/// everywhere: by depth, then by id. A computer's copy is as its latest word has it. `stops` says who
/// may stop sharing a bot someone shared.
fn collect<'a>(messages: impl Iterator<Item = &'a TeamMessage>, stops: impl Fn(&str, &str) -> bool) -> Vec<Shared> {
    let mut about: BTreeMap<&str, Vec<(&TeamMessage, Said)>> = BTreeMap::new();
    let mut roots = vec![];
    for m in messages {
        match (said(&m.post), m.post.reply.as_deref()) {
            (Some(Said::Share), _) => roots.push(m),
            (Some(s), Some(parent)) => about.entry(parent).or_default().push((m, s)),
            _ => {}
        }
    }
    roots.sort_unstable_by_key(|m| (m.at, &m.id));
    for group in about.values_mut() { group.sort_unstable_by_key(|(m, _)| (m.at, &m.id)); }
    let none = vec![];
    roots.into_iter().filter_map(|root| {
        let said_of = about.get(root.id.as_str()).unwrap_or(&none);
        if said_of.iter().any(|(m, s)| *s == Said::Stop && stops(&root.author, &m.author)) { return None; }
        let mut bot = Shared {
            id: root.id.clone(), author: root.author.clone(), at: root.at, now: Definition::read(&root.post.body, SHARED)?, version: root.id.clone(),
            changed_by: root.author.clone(), changed_at: root.at, copies: BTreeMap::new(), memory: vec![],
        };
        let mut queue = VecDeque::from([root.id.as_str()]);
        while let Some(at) = queue.pop_front() {
            let mut changes: Vec<&TeamMessage> = about.get(at).into_iter().flatten().filter(|(_, s)| *s == Said::Change).map(|(m, _)| *m).collect();
            changes.sort_unstable_by_key(|m| &m.id);
            for m in changes {
                let Some(now) = Definition::read(&m.post.body, CHANGED) else { continue };
                (bot.now, bot.version, bot.changed_by, bot.changed_at) = (now, m.id.clone(), m.author.clone(), m.at);
                queue.push_back(&m.id);
            }
        }
        let gone: BTreeSet<&str> = said_of.iter().filter_map(|(_, s)| match s { Said::Forget(entry) => Some(*entry), _ => None }).collect();
        for (m, s) in said_of {
            match s {
                Said::Copy(on) => { bot.copies.entry(m.author.clone()).or_insert(Copy { on: String::new(), since: m.at }).on = on.to_string(); }
                Said::Drop => { bot.copies.remove(&m.author); }
                Said::Know { by_hand, thread } if !m.id.get(..20).is_some_and(|id| gone.contains(id)) => {
                    let Some((text, from)) = known(&m.post.body) else { continue };
                    bot.memory.push(Known { id: m.id.clone(), text: text.into(), from: from.into(), thread: Some(thread.to_string()).filter(|t| !t.is_empty()), by_hand: *by_hand, author: m.author.clone(), at: m.at });
                }
                _ => {}
            }
        }
        Some(bot)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::team::Live;
    use crate::peerproto;
    use codealong_peer::sharing::ProjectMember;
    use iroh::SecretKey;

    struct Team { room: Room, alex: SecretKey, sam: SecretKey }

    fn id(key: &SecretKey) -> String { peerproto::key_hex(&key.public()) }

    fn team() -> Team {
        let (alex, sam) = (SecretKey::generate(), SecretKey::generate());
        let mut room = Room::create("Northwind", &id(&alex), "Alex").unwrap();
        room.history = Some(Default::default());
        room.members.push(ProjectMember { id: id(&sam), name: "Sam".into(), comment: false });
        room.issue(&alex).unwrap();
        Team { room, alex, sam }
    }

    fn deploys(prompt: &str) -> Definition {
        Definition { name: "Deploys".into(), emoji: "🚀".into(), prompt: prompt.into() }
    }

    impl Team {
        fn write(&mut self, key: &SecretKey, edit: Edit, now: i64) -> Result<String> { self.room.write_bot(&id(key), key, edit, now) }
        fn one(&self) -> Shared { let mut all = self.room.shared_bots(); assert_eq!(all.len(), 1); all.remove(0) }
    }

    #[test]
    fn a_shared_bot_is_its_definition_its_copies_and_its_memory_and_none_of_it_shows_as_messages() {
        let mut t = team();
        let (alex, sam) = (t.alex.clone(), t.sam.clone());
        let bot = t.write(&alex, Edit::Share(deploys("Look after deploys.\n\nNever start one.")), 1).unwrap();
        t.write(&alex, Edit::Copy { bot: bot.clone(), on: bot.clone() }, 2).unwrap();
        t.write(&sam, Edit::Copy { bot: bot.clone(), on: bot.clone() }, 3).unwrap();
        let learned = t.write(&sam, Edit::Know { bot: bot.clone(), text: "Run migrate first.\n\nFrom: the runbook".into(), from: "#general".into(), by_hand: false, thread: "a".repeat(64) }, 4).unwrap();
        t.write(&alex, Edit::Know { bot: bot.clone(), text: "Fridays need approval.".into(), from: String::new(), by_hand: true, thread: String::new() }, 5).unwrap();
        let shared = t.one();
        assert_eq!((&shared.now, &shared.version), (&deploys("Look after deploys.\n\nNever start one."), &bot));
        assert_eq!(shared.copies.len(), 2);
        assert_eq!(shared.memory.iter().map(|k| k.thread.clone()).collect::<Vec<_>>(), [Some("a".repeat(20)), None]);
        let read: Vec<_> = shared.memory.iter().map(|k| (k.text.as_str(), k.from.as_str(), k.by_hand)).collect();
        assert_eq!(read, [("Run migrate first.\n\nFrom: the runbook", "#general", false), ("Fridays need approval.", "", true)]);
        let seen = t.room.view(&id(&sam), &Live::default(), 9);
        assert!(seen.messages.is_empty() && seen.unread.is_empty() && seen.todos.is_empty());
        assert_eq!(t.room.badge(&id(&sam), None, 9), 0);
        t.write(&alex, Edit::Forget { bot: bot.clone(), entry: learned.clone() }, 10).unwrap();
        assert_eq!(t.one().memory.len(), 1, "anyone removes an entry for everyone");
        assert!(t.write(&alex, Edit::Forget { bot: bot.clone(), entry: learned }, 11).is_err());
        t.write(&sam, Edit::Drop { bot }, 12).unwrap();
        assert_eq!(t.one().copies.keys().collect::<Vec<_>>(), [&id(&alex)]);
    }

    #[test]
    fn a_changed_definition_leaves_each_copy_on_the_one_it_accepted() {
        let mut t = team();
        let (alex, sam) = (t.alex.clone(), t.sam.clone());
        let bot = t.write(&alex, Edit::Share(deploys("One.")), 1).unwrap();
        for key in [&alex, &sam] { t.write(key, Edit::Copy { bot: bot.clone(), on: bot.clone() }, 2).unwrap(); }
        let two = t.write(&sam, Edit::Change { bot: bot.clone(), after: bot.clone(), to: deploys("Two.") }, 3).unwrap();
        assert!(t.write(&alex, Edit::Change { bot: bot.clone(), after: bot.clone(), to: deploys("Mine.") }, 4).is_err(), "over one it wasn't shown");
        t.write(&sam, Edit::Copy { bot: bot.clone(), on: two.clone() }, 5).unwrap();
        let shown = &t.room.team_bots("Northwind", &id(&alex), |_| Some("b-1".into()))[0];
        assert_eq!((shown.prompt.as_str(), shown.version.as_str(), shown.changed_by.name.as_str(), shown.shared_by.mine), ("Two.", two.as_str(), "Sam", true));
        let people: Vec<_> = shown.people.iter().map(|p| (p.who.name.as_str(), p.since, p.current)).collect();
        assert_eq!(people, [("Alex", Some(2), false), ("Sam", Some(3), true)]);
    }

    #[test]
    fn only_who_shared_it_or_made_the_team_stops_sharing_it() {
        let mut t = team();
        let (alex, sam) = (t.alex.clone(), t.sam.clone());
        let bot = t.write(&alex, Edit::Share(deploys("One.")), 1).unwrap();
        assert!(t.write(&sam, Edit::Stop { bot: bot.clone() }, 2).is_err());
        // One written anyway, by a computer that didn't check, stops nothing.
        let forged = TeamPost { topic: TeamTopic::Channel { name: "general".into() }, action: PostAction::Discuss, body: STOPPED.into(),
            anchor: Some(format!("{PREFIX}stop/{}", &bot[..20])), reply: Some(bot.clone()), mention: vec![], link: None, carries: None };
        t.room.write(&id(&sam), &sam, forged, 3).unwrap();
        assert_eq!(t.one().id, bot);
        assert!(!t.room.stopped_sharing(&bot).is_some());
        t.write(&alex, Edit::Stop { bot: bot.clone() }, 4).unwrap();
        assert!(t.room.shared_bots().is_empty() && t.room.stopped_sharing(&bot).is_some());
        assert!(t.write(&sam, Edit::Know { bot, text: "Late.".into(), from: String::new(), by_hand: true, thread: String::new() }, 5).is_err());
    }

    #[test]
    fn a_reply_that_carries_a_records_anchor_is_an_ordinary_message() {
        let mut t = team();
        let (alex, sam) = (t.alex.clone(), t.sam.clone());
        let bot = t.write(&alex, Edit::Share(deploys("One.")), 1).unwrap();
        let entry = t.write(&alex, Edit::Know { bot: bot.clone(), text: "A thing.".into(), from: String::new(), by_hand: true, thread: String::new() }, 2).unwrap();
        for (of, anchor) in [(&bot, "share".to_string()), (&bot, format!("written/{}", &bot[..20])), (&entry, format!("written/{}", &bot[..20]))] {
            let post = TeamPost { topic: TeamTopic::Channel { name: "general".into() }, action: PostAction::Discuss, body: "Nice".into(), anchor: Some(format!("{PREFIX}{anchor}")), reply: Some(of.clone()), mention: vec![], link: None, carries: None };
            t.room.write(&id(&sam), &sam, post, 3).unwrap();
        }
        assert_eq!(t.room.view(&id(&alex), &Live::default(), 5).messages.len(), 3);
        assert_eq!(t.one().memory.len(), 1);
    }

    #[test]
    fn what_a_definition_or_an_entry_may_hold_is_checked_before_its_written() {
        let mut t = team();
        let alex = t.alex.clone();
        assert!(t.write(&alex, Edit::Share(deploys("  ")), 1).is_err());
        assert!(t.write(&alex, Edit::Share(deploys(&"x".repeat(PROMPT_LEN + 1))), 1).is_err());
        assert!(t.write(&alex, Edit::Share(Definition { name: "Two\nlines".into(), ..deploys("One.") }), 1).is_err());
        // The longest that's allowed fits a team message, with a name and emoji.
        let bot = t.write(&alex, Edit::Share(Definition { name: "界".repeat(60), ..deploys(&"x".repeat(PROMPT_LEN)) }), 1).unwrap();
        assert!(t.write(&alex, Edit::Know { bot: bot.clone(), text: "x".repeat(KNOWS_LEN + 1), from: String::new(), by_hand: true, thread: String::new() }, 2).is_err());
        t.write(&alex, Edit::Know { bot, text: "Told in two lines".into(), from: "a\nthread".into(), by_hand: false, thread: String::new() }, 2).unwrap();
        assert_eq!(t.one().memory[0].from, "a thread");
    }
}
