//! An agent's question to a teammate about a PR (`codealong team ask`). The other way an agent
//! writes to people is a session's link (links.rs), whose words are fixed. Here the words are the
//! agent's own, so its user turns it on for the team (`PublishOptions::agent_asks`), it's about one
//! PR in a repo both sides share, and it's short. It goes as a direct message to each of the
//! teammate's computers, marked by its anchor (`ASK`) and saying in its own words that an agent
//! asks, so a computer from before this shows it whole.
//!
//! On the teammate's side it's a request, never an instruction: it asks no bot, starts no review
//! and goes to no session. The PR waits on them with it (board/teamasks.rs) until they answer on
//! the PR or put it away (`done`), and what's answered is kept (`Room::answered`), as GitHub's
//! latest words, which say so, move on. Each agent's latest question about a PR is the one that
//! counts, so asking again replaces it.
//!
//! A bot of theirs set to is given the question first and drafts their reply (drafts.rs), which is
//! the one way it reaches an agent, and only they post it.
//!
//! What's open is published for the board to take (`open`), which never waits on this service.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::config::Config;
use crate::model::{Board, TeamAsk};
use crate::prlinks::pr_key;
use crate::sharing::Publication;

/// How a question's anchor starts: then who asks, as this publication names it, and its bot's name.
pub const ASK: &str = "codealong.ask/1/";
/// How long a question is: one to answer, not a brief.
const TEXT: usize = 1_000;
/// The most one computer asks a teammate in a day, and the most of one teammate's shown at once,
/// whatever their build lets their agents send.
const DAILY: usize = 20;
const SHOWN: usize = 20;
const DAY_MS: i64 = 24 * 3_600_000;
/// How long a question is off the board's PR before it's kept as answered. What took it off can
/// turn out not to be yours: a review an agent submitted as you, here or on another machine whose
/// word of it comes after GitHub's.
const SETTLE_MS: i64 = 10 * 60_000;

/// The questions the board has shown on their PRs, each with since when it hasn't, if it stopped.
pub(super) type Shown = BTreeMap<String, Option<i64>>;

/// What's asked of you now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Open {
    /// The questions, by PR (`pr_key`).
    pub asks: HashMap<String, Vec<TeamAsk>>,
    /// The comments you posted as the reply to one question (drafts.rs `reply`), by link.
    pub replies: HashSet<String>,
}

static OPEN: Mutex<Option<Arc<Open>>> = Mutex::new(None);

/// What teammates' agents have asked you and you haven't put away, as last looked at.
pub fn open() -> Arc<Open> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).clone()
}

/// A question on its way.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Asked {
    pub project: String,
    pub recipient: String,
    pub computers: usize,
    /// One of their computers is connected now. It waits on this one until then.
    pub online: bool,
    /// It took the place of what this agent asked about the PR before.
    pub again: bool,
}

/// Who asks: an id of this publication's, and the name of the bot it is.
struct Asker {
    id: String,
    bot: Option<String>,
}

/// Asks teammate `to` the question `text` about PR `pr` (`owner/name#number`), for the agent's
/// session `caller`.
pub fn ask(engine: &Handle, caller: Option<&str>, pr: &str, to: &str, text: &str) -> Result<Asked> {
    let service = started(engine)?;
    let cfg = config::current()?;
    let board = engine.board();
    let (slug, number) = parts(pr)?;
    let mut state = service.lock();
    let mut local = state.local.clone();
    let project = project_of(&local, &board, caller, slug)?;
    let me = local.me.clone();
    let room = local.rooms.get_mut(&project).expect("one of the rooms");
    let asker = asker(&room.publication, &cfg, &board, caller)?;
    let live = state.live.get(&room.id);
    let now = now_ms();
    let asked = room.ask_about(&me, &asker, (slug, number), to, text, now, |id| live.is_some_and(|l| l.online(id, now)))?;
    local.save(&service.path)?;
    state.local = local;
    service.prompt();
    Ok(asked)
}

pub(super) fn parts(pr: &str) -> Result<(&str, u64)> {
    pr.split_once('#').and_then(|(slug, n)| Some((slug, n.parse().ok()?))).filter(|(slug, _)| slug.split('/').count() == 2)
        .ok_or_else(|| anyhow!("Give the PR as owner/name#number."))
}

/// The project whose team hears about a PR in `slug`: one that shares the repo, the asking
/// session's own where several do.
fn project_of(local: &Local, board: &Board, caller: Option<&str>, slug: &str) -> Result<String> {
    let shares = |r: &Room| r.publication.sources.iter().any(|s| s.strip_prefix("repo:").is_some_and(|s| s.eq_ignore_ascii_case(slug)));
    let found: Vec<&String> = local.rooms.iter().filter(|(_, r)| r.waiting.is_none() && !r.revoked && shares(r)).map(|(p, _)| p).collect();
    let own = caller.and_then(|k| crate::decisions::own_row(&board.lanes, k)).map(|(l, _)| &l.project);
    match found.as_slice() {
        [] => bail!("No team here shares {slug}. Your user shares its work in Team settings → Sharing."),
        [one] => Ok(one.to_string()),
        several => several.iter().find(|p| Some(**p) == own).map(|p| p.to_string())
            .ok_or_else(|| anyhow!("Several teams share {slug}. Ask from a session in the project whose team you mean.")),
    }
}

/// The session that asks, when it may: one of this project's alone, whose words no boundary group
/// keeps, and which has worked in no other project's folder, nor in a repo of this one's that isn't
/// shared (`Session::work`: a session started here can edit another's checkout and still be listed
/// here alone). A folder in no worktree is nobody's: scratch, or a bot's own notes. A bot may
/// ask, though its session is never published: what it asks is all that leaves.
fn asker(publication: &Publication, cfg: &Config, board: &Board, caller: Option<&str>) -> Result<Asker> {
    let Some(key) = caller else { return Ok(Asker { id: publication.id("asker", ""), bot: None }) };
    let (_, s) = crate::decisions::own_row(&board.lanes, key).ok_or_else(|| anyhow!("Ask from a session on this computer."))?;
    ensure!(crate::boundary::group_of(cfg, &s.account).is_none(), "This session's account is in a boundary group, which keeps what it says from the team.");
    ensure!(crate::decisions::session_projects(cfg, &board.lanes, key) == Some(vec![Some(publication.project().to_string())]),
        "Ask from a session that has worked only in {}.", publication.project());
    let strayed = std::iter::once(&s.cwd).chain(&s.work).any(|at| board.lanes.iter()
        .filter(|l| !l.path.is_empty() && std::path::Path::new(at).starts_with(&l.path)).max_by_key(|l| l.path.len())
        .is_some_and(|l| !publication.includes(l)));
    ensure!(!strayed, "This session has worked in a repository the {} team doesn’t share. Ask from one that hasn’t.", publication.project());
    // A bot goes on asking as itself from its next session.
    let id = s.bot.as_ref().map_or(key, |b| b.id.as_str());
    Ok(Asker { id: publication.id("asker", id), bot: s.bot.as_ref().map(|b| b.name.trim().to_string()).filter(|n| !n.is_empty()) })
}

/// A question's anchor, cut to what a message takes.
fn anchor(asker: &Asker) -> String {
    let mut out = format!("{ASK}{}/", asker.id);
    for c in asker.bot.iter().flat_map(|b| b.chars()).filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > 128 { break; }
        out.push(c);
    }
    out
}

/// What goes before the question, for a computer that shows it as any other message.
fn intro(bot: Option<&str>, slug: &str, number: u64) -> String {
    let who = bot.map_or_else(|| "An agent".to_string(), |b| format!("{b}, a bot,"));
    format!("{who} asks about {slug}#{number}: ")
}

/// Whether a message is an agent's question. One that replies never is: a person's reply in a
/// question's thread takes its first message's anchor (TeamThread.tsx), and can link a PR too.
pub(super) fn asks(m: &TeamMessage) -> bool {
    m.post.reply.is_none() && m.post.anchor.as_deref().is_some_and(|a| a.starts_with(ASK))
}

/// Who asked and what, of a message that's a question about a PR.
fn read(m: &TeamMessage) -> Option<(String, String, TeamAsk)> {
    if !asks(m) { return None; }
    let (id, bot) = m.post.anchor.as_deref()?.strip_prefix(ASK)?.split_once('/')?;
    let Some(TeamTopic::Pull { repo, number }) = &m.post.link else { return None };
    let bot = Some(bot.trim()).filter(|b| !b.is_empty());
    let said = m.post.body.strip_prefix(&intro(bot, repo, *number)).unwrap_or(&m.post.body);
    let ask = TeamAsk { id: m.id.clone(), project: String::new(), from: String::new(), bot: bot.map(String::from), text: crate::util::clip(said.trim(), TEXT), at: m.at, draft: None };
    Some((id.to_string(), pr_key(&format!("{repo}#{number}")), ask))
}

impl Room {
    fn ask_about(&mut self, me: &str, asker: &Asker, (slug, number): (&str, u64), to: &str, text: &str, now: i64, online: impl Fn(&str) -> bool) -> Result<Asked> {
        self.member(me)?;
        ensure!(self.waiting.is_none() && self.publication.options.agent_asks,
            "Asking teammates is off. Only a person can let agents ask, in Team settings → Sharing on this computer.");
        let text = text.trim();
        ensure!(!text.is_empty(), "Say what you're asking.");
        ensure!(text.chars().count() <= TEXT, "Ask one question, in up to {TEXT} characters. The PR has the rest.");
        let (recipient, devices) = self.reaches(me, to)?;
        let anchor = anchor(asker);
        let to_them = |m: &TeamMessage| m.author == me && matches!(&m.post.topic, TeamTopic::Direct { to } if devices.contains_key(to))
            && asks(m);
        let link = TeamTopic::Pull { repo: slug.into(), number };
        let before = |m: &TeamMessage| to_them(m) && m.post.anchor.as_ref() == Some(&anchor) && m.post.link.as_ref() == Some(&link);
        let body = format!("{}{text}", intro(asker.bot.as_deref(), slug, number));
        let latest = self.direct.iter().chain(&self.outbox).filter(|m| before(m)).max_by_key(|m| m.at);
        ensure!(latest.is_none_or(|m| m.post.body != body), "You've asked {} that already. Their answer comes on the PR.", recipient.name);
        let again = latest.is_some();
        let today: BTreeSet<&str> = self.direct.iter().chain(&self.outbox).filter(|m| m.at >= now - DAY_MS && to_them(m)).map(|m| m.id.as_str()).collect();
        ensure!(today.len() < DAILY, "This computer's agents have asked {} {DAILY} questions in a day already. Ask your user.", recipient.name);
        let post = TeamPost { topic: TeamTopic::Direct { to: recipient.id.clone() }, body, anchor: Some(anchor.clone()), reply: None, mention: vec![], link: Some(link.clone()), action: PostAction::Discuss };
        let mut kept = self.outbox.clone();
        // One not delivered yet goes no further: this one says it better.
        kept.retain(|m| !before(m));
        std::mem::swap(&mut kept, &mut self.outbox);
        if let Err(e) = self.direct_all(me, &recipient.id, &devices, post, now) {
            self.outbox = kept;
            return Err(e);
        }
        Ok(Asked { project: self.publication.project().into(), recipient: recipient.name, computers: devices.len(), online: devices.keys().any(|d| online(d)), again })
    }

    /// What teammates' agents asked computer `me` and you haven't put away: each agent's latest
    /// question about a PR, and one teammate's latest few.
    fn asked_of(&self, project: &str, me: &str) -> Vec<(String, TeamAsk)> {
        let mine = self.person_id(me);
        let mut latest: BTreeMap<(&str, String, String), TeamAsk> = BTreeMap::new();
        for m in self.direct.iter().filter(|m| matches!(&m.post.topic, TeamTopic::Direct { to } if to == me)) {
            let person = self.person_id(&m.author);
            let (Ok(from), true) = (self.member(person), person != mine) else { continue };
            let Some((asker, pr, ask)) = read(m) else { continue };
            let ask = TeamAsk { project: project.into(), from: from.name.clone(), ..ask };
            // Later in the list came later: two in one millisecond too.
            let slot = latest.entry((person, asker, pr)).or_insert_with(|| ask.clone());
            if ask.at >= slot.at { *slot = ask; }
        }
        let mut by_person: BTreeMap<&str, Vec<(String, TeamAsk)>> = BTreeMap::new();
        for ((person, _, pr), ask) in latest.into_iter().filter(|(_, a)| !self.answered.contains(&a.id)) {
            by_person.entry(person).or_default().push((pr, ask));
        }
        by_person.into_values().flat_map(|mut asks| {
            asks.sort_by_key(|(_, a)| std::cmp::Reverse(a.at));
            asks.truncate(SHOWN);
            asks
        }).collect()
    }

    /// Puts questions `ids` away, where they're here, and forgets the ones no longer kept.
    pub(super) fn put_away(&mut self, ids: &BTreeSet<String>) -> bool {
        self.forget_drafts();
        let before = self.answered.clone();
        let here: BTreeSet<&String> = self.direct.iter().map(|m| &m.id).collect();
        self.answered.extend(ids.iter().filter(|id| here.contains(id)).cloned());
        self.answered.retain(|id| here.contains(id));
        self.answered != before
    }
}

/// Everything asked of you, each question with what your bot in its project makes of it.
pub(super) fn all(local: &Local, board: &Board, now: i64) -> Open {
    let mut out = Open { replies: drafts::posted(local), ..Open::default() };
    for (project, room) in local.rooms.iter().filter(|(_, r)| !r.revoked && r.waiting.is_none()) {
        let by = drafts::drafter(board, project);
        for (pr, ask) in room.asked_of(project, &local.me) {
            out.asks.entry(pr).or_default().push(room.with_draft(ask, by.as_ref(), now));
        }
    }
    out.asks.values_mut().for_each(|asks| asks.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id))));
    out
}

/// The questions the board showed on their PR and hasn't for `SETTLE_MS`: answered there, or the PR
/// has ended. Kept, since GitHub tells only the latest of what was said on a PR, and your answer
/// drops out of that. One the board has yet to show, or whose PR it doesn't list now, stays, and
/// one it shows again was never answered.
fn answered_since(open: &Open, board: &Board, shown: &mut Shown, now: i64) -> BTreeSet<String> {
    let mut gone = BTreeSet::new();
    for pr in &board.prs {
        let Some(asks) = open.asks.get(&pr_key(&pr.key)) else { continue };
        for ask in asks {
            if pr.team_asks.iter().any(|a| a.id == ask.id) {
                shown.insert(ask.id.clone(), None);
            } else if let Some(since) = shown.get_mut(&ask.id) {
                if now - *since.get_or_insert(now) >= SETTLE_MS { gone.insert(ask.id.clone()); }
            }
        }
    }
    shown.retain(|id, _| !gone.contains(id));
    gone
}

impl Service {
    /// Keeps what the board shows answered, gives your bots what's theirs to draft, and has the
    /// board show what's asked now: each tick, once it has loaded and says which bots there are.
    pub(super) fn team_asks(&self) {
        let board = self.engine.board();
        if board.loading { return; }
        let now = now_ms();
        let mut state = self.lock();
        let gone = answered_since(&open(), &board, &mut state.shown, now);
        if let Err(e) = self.put_away(&mut state, &gone) { eprintln!("Teammates' questions: {e:#}"); }
        let given = self.give(&mut state, &board, now);
        let asked = all(&state.local, &board, now);
        drop(state);
        self.show(asked);
        for f in given {
            // A bot that's gone or moved since drafts nothing, and the question is yours in a while.
            if let Err(e) = crate::bots::post(f) { eprintln!("Drafts of replies: {e:#}"); }
        }
    }

    fn put_away(&self, state: &mut State, ids: &BTreeSet<String>) -> Result<()> {
        if ids.is_empty() { return Ok(()); }
        let mut local = state.local.clone();
        let changed = local.rooms.values_mut().fold(false, |any, r| r.put_away(ids) || any);
        if changed {
            local.save(&self.path)?;
            state.local = local;
        }
        Ok(())
    }

    pub(super) fn show(&self, now: Open) {
        let mut slot = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_deref().is_some_and(|was| *was == now) || (slot.is_none() && now == Open::default()) { return; }
        *slot = Some(Arc::new(now));
        drop(slot);
        self.engine.team_asks_changed();
    }
}

/// Puts questions away (Done on one, in a window): the PR no longer waits on you for them. Nobody
/// is told.
pub fn done(engine: &Handle, ids: Vec<String>) -> Result<()> {
    let s = started(engine)?;
    let mut state = s.lock();
    s.put_away(&mut state, &ids.into_iter().collect())?;
    let now = all(&state.local, &engine.board(), now_ms());
    drop(state);
    s.show(now);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing::tests::example;

    const NOW: i64 = 1_000_000_000;

    fn room() -> (Config, Board, Room) {
        let (cfg, b, publication) = example();
        let mut room = Room::create("P", "a", "Alex").unwrap();
        room.members.push(ProjectMember { id: "b".into(), name: "Sam Smith".into(), comment: false });
        room.host_admissions();
        room.publication = publication;
        room.publication.options.agent_asks = true;
        (cfg, b, room)
    }

    fn agent(id: &str) -> Asker {
        Asker { id: id.into(), bot: None }
    }

    fn send(r: &mut Room, asker: &Asker, n: u64, text: &str, now: i64) -> Result<Asked> {
        r.ask_about("a", asker, ("test/r", n), "sam", text, now, |_| false)
    }

    /// Everything Alex's computer queued, as it reaches Sam's.
    fn at_sams(r: &Room) -> Room {
        let mut there = r.clone();
        there.direct = std::mem::take(&mut there.outbox);
        there
    }

    fn texts(r: &Room) -> Vec<String> {
        let mut asks = r.asked_of("P", "b");
        asks.sort_by_key(|(_, a)| a.at);
        asks.into_iter().map(|(_, a)| a.text).collect()
    }

    #[test]
    fn a_question_reaches_the_teammate_with_its_pr_and_says_an_agent_asked() {
        let (_, _, mut r) = room();
        let asked = send(&mut r, &agent("s1"), 12, " Is the retry limit right? ", NOW).unwrap();
        assert_eq!((asked.recipient.as_str(), asked.computers, asked.online, asked.again), ("Sam Smith", 1, false, false));
        assert_eq!(r.outbox[0].post.body, "An agent asks about test/r#12: Is the retry limit right?", "a build from before this shows it whole");
        let there = at_sams(&r);
        let (pr, ask) = there.asked_of("P", "b").remove(0);
        assert_eq!((pr.as_str(), ask.from.as_str(), ask.text.as_str(), ask.asker().as_str()), ("test/r#12", "Alex", "Is the retry limit right?", "Alex’s agent"));
        assert!(there.asked_of("P", "a").is_empty(), "what you asked isn't asked of you");
    }

    #[test]
    fn a_bot_asks_by_its_name() {
        let (_, _, mut r) = room();
        let bot = Asker { id: "s1".into(), bot: Some("Triage".into()) };
        send(&mut r, &bot, 12, "Ship it?", NOW).unwrap();
        assert_eq!(r.outbox[0].post.body, "Triage, a bot, asks about test/r#12: Ship it?");
        let (_, ask) = at_sams(&r).asked_of("P", "b").remove(0);
        assert_eq!((ask.text.as_str(), ask.asker().as_str()), ("Ship it?", "Triage, Alex’s bot"));
        let long = Asker { id: "c".repeat(32), bot: Some("界".repeat(60)) };
        assert!(anchor(&long).len() <= 128);
    }

    #[test]
    fn only_your_user_lets_agents_ask_and_only_one_short_question() {
        let (_, _, mut r) = room();
        r.publication.options.agent_asks = false;
        r.publication.options.agent_links = true;
        assert!(send(&mut r, &agent("s1"), 12, "Hi?", NOW).unwrap_err().to_string().contains("Team settings"), "links allow no words");
        r.publication.options.agent_asks = true;
        assert!(send(&mut r, &agent("s1"), 12, "  ", NOW).is_err());
        assert!(send(&mut r, &agent("s1"), 12, &"x".repeat(TEXT + 1), NOW).is_err());
        assert!(r.ask_about("a", &agent("s1"), ("test/r", 12), "Alex", "Hi?", NOW, |_| false).is_err(), "nor asks its own user");
        assert!(r.outbox.is_empty());
        assert!(!serde_json::from_str::<PublishOptions>(r#"{"activity":true,"titles":true,"conversations":true,"todos":false,"agentLinks":true}"#).unwrap().agent_asks);
    }

    #[test]
    fn asking_again_replaces_the_question_and_another_agents_stands() {
        let (_, _, mut r) = room();
        send(&mut r, &agent("s1"), 12, "First?", NOW).unwrap();
        assert!(send(&mut r, &agent("s1"), 12, "First?", NOW + 1).unwrap_err().to_string().contains("already"));
        assert!(send(&mut r, &agent("s1"), 12, "Better?", NOW + 2).unwrap().again);
        assert_eq!(r.outbox.len(), 1, "the undelivered one goes no further");
        r.direct.append(&mut r.outbox);
        send(&mut r, &agent("s1"), 12, "Best?", NOW + 3).unwrap();
        send(&mut r, &agent("s2"), 12, "Another's?", NOW + 4).unwrap();
        send(&mut r, &agent("s1"), 13, "Other PR?", NOW + 5).unwrap();
        r.direct.append(&mut r.outbox);
        assert_eq!(texts(&r), ["Best?", "Another's?", "Other PR?"]);
        // The question it replaced doesn't come back once the one in its place is put away.
        let best = r.asked_of("P", "b").into_iter().find(|(_, a)| a.text == "Best?").unwrap().1.id;
        assert!(r.put_away(&[best.clone(), "unknown".into()].into()));
        assert_eq!(texts(&r), ["Another's?", "Other PR?"]);
        assert_eq!(r.answered, [best].into());
    }

    #[test]
    fn a_teammate_is_asked_so_much_a_day_and_shown_no_more_whatever_was_sent() {
        let (_, _, mut r) = room();
        for n in 0..DAILY as u64 { send(&mut r, &agent("s1"), n + 1, "Hi?", NOW + n as i64).unwrap(); }
        assert!(send(&mut r, &agent("s2"), 99, "Hi?", NOW + 50).unwrap_err().to_string().contains("in a day"));
        assert!(send(&mut r, &agent("s2"), 99, "Hi?", NOW + 50 + DAY_MS).is_ok());
        let mut there = at_sams(&r);
        let one = there.direct[0].clone();
        there.direct.extend((0..50u64).map(|n| TeamMessage { id: format!("{n:064}"), at: NOW + DAY_MS + n as i64, post: TeamPost { link: Some(TeamTopic::Pull { repo: "test/r".into(), number: 200 + n }), ..one.post.clone() }, ..one.clone() }));
        assert_eq!(there.asked_of("P", "b").len(), SHOWN);
    }

    #[test]
    fn a_message_that_only_looks_like_one_asks_nothing() {
        let (_, _, mut r) = room();
        send(&mut r, &agent("s1"), 12, "Hi?", NOW).unwrap();
        let there = at_sams(&r);
        let with = |post: TeamPost| Room { direct: vec![TeamMessage { post, ..there.direct[0].clone() }], ..there.clone() };
        let post = there.direct[0].post.clone();
        assert_eq!(with(post.clone()).asked_of("P", "b").len(), 1);
        assert!(with(TeamPost { anchor: None, ..post.clone() }).asked_of("P", "b").is_empty(), "a person's message");
        assert!(with(TeamPost { link: None, ..post.clone() }).asked_of("P", "b").is_empty(), "about no PR");
        // A person's reply in its thread has its anchor, and may link the same PR: it's their own
        // words, and asking again doesn't take it back.
        let reply = TeamPost { reply: Some("1".repeat(64)), body: "Ask me instead".into(), ..post.clone() };
        assert!(with(reply.clone()).asked_of("P", "b").is_empty());
        r.outbox.push(TeamMessage { id: "2".repeat(64), author: "a".into(), at: NOW + 1, post: reply });
        send(&mut r, &agent("s1"), 12, "Better?", NOW + 2).unwrap();
        assert_eq!(r.outbox.iter().map(|m| m.post.body.as_str()).collect::<Vec<_>>(), ["Ask me instead", "An agent asks about test/r#12: Better?"]);
        let gone = Room { members: there.members.iter().filter(|m| m.id != "a").cloned().collect(), ..there.clone() };
        assert!(gone.asked_of("P", "b").is_empty(), "nor someone's who left the team");
    }

    #[test]
    fn a_session_asks_only_from_the_project_alone_and_outside_a_boundary_group() {
        let (mut cfg, b, r) = room();
        let key = b.lanes[0].sessions[0].key.clone();
        let of = |cfg: &Config, b: &Board, key: &str| asker(&r.publication, cfg, b, Some(key));
        assert!(of(&cfg, &b, &key).unwrap().bot.is_none());
        assert!(of(&cfg, &b, "gone").is_err());
        let mut elsewhere = b.clone();
        elsewhere.lanes[0].project = "Other".into();
        assert!(of(&cfg, &elsewhere, &key).is_err());
        // Edits in another project's checkout count, though the session is listed here alone.
        let mut strayed = b.clone();
        strayed.lanes.push(crate::model::Lane { repo_slug: Some("test/q".into()), project: "Q".into(), ..crate::fixtures::lane("/q", vec![]) });
        strayed.lanes[0].sessions[0].work = vec!["/tmp/scratch".into(), "/r/src".into()];
        assert!(of(&cfg, &strayed, &key).is_ok(), "scratch is no project's");
        strayed.lanes[0].sessions[0].work.push("/q/src/main.rs".into());
        assert!(of(&cfg, &strayed, &key).err().unwrap().to_string().contains("doesn’t share"));
        let mut bots = b.clone();
        bots.lanes[0].sessions[0].bot = Some(crate::model::SessionBot { id: "b-1".into(), name: "Triage".into(), ..Default::default() });
        assert_eq!(of(&cfg, &bots, &key).unwrap().bot.as_deref(), Some("Triage"));
        let account = &b.lanes[0].sessions[0].account;
        cfg.routing.groups = vec![serde_json::from_value(serde_json::json!({ "name": "kept", "boundary": true, "members": [{ "account": account }] })).unwrap()];
        assert!(of(&cfg, &b, &key).err().unwrap().to_string().contains("boundary"));
    }

    #[test]
    fn a_question_is_kept_answered_only_once_the_board_showed_it_and_has_stopped_for_a_while() {
        let ask = TeamAsk { id: "q".into(), project: "P".into(), from: "Alex".into(), bot: None, text: "Hi?".into(), at: NOW, draft: None };
        let open = Open { asks: [("test/r#12".to_string(), vec![ask.clone()])].into(), ..Open::default() };
        let board = |prs: Vec<crate::model::PrItem>| Board { prs, ..Board::default() };
        let pr = |asks: Vec<TeamAsk>| -> crate::model::PrItem {
            serde_json::from_value(serde_json::json!({
                "key": "Test/R#12", "repoSlug": "Test/R", "repo": "R", "project": "P", "number": 12, "title": "Retries", "url": "", "state": "open", "author": "ana", "mine": false,
                "reviewRequested": false, "teamAsks": asks, "head": "h", "base": null, "checks": { "passed": 0, "failed": 0, "pending": 0, "skipped": 0, "failing": [] }, "merge": "clean",
                "additions": 0, "deletions": 0, "changedFiles": 0, "createdAt": 0, "updatedAt": 0, "mergedAt": null, "closedAt": null, "lanes": [], "sessions": []
            })).expect("a PR")
        };
        let mut shown = Shown::new();
        let mut look = |b: &Board, at: i64| answered_since(&open, b, &mut shown, at);
        let (asked, unasked) = (board(vec![pr(vec![ask])]), board(vec![pr(vec![])]));
        assert!(look(&unasked, 0).is_empty() && look(&unasked, SETTLE_MS).is_empty(), "a board from before it came");
        assert!(look(&asked, SETTLE_MS).is_empty());
        assert!(look(&board(vec![]), 5 * SETTLE_MS).is_empty(), "a PR it doesn't list now says nothing");
        // A review submitted as you takes it off until the board knows whose it was.
        let off = 6 * SETTLE_MS;
        assert!(look(&unasked, off).is_empty() && look(&unasked, off + SETTLE_MS - 1).is_empty());
        assert!(look(&asked, off + SETTLE_MS).is_empty(), "it's back, and was never answered");
        let again = off + 2 * SETTLE_MS;
        assert!(look(&unasked, again).is_empty());
        assert_eq!(look(&unasked, again + SETTLE_MS), ["q".to_string()].into());
    }
}
