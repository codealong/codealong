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
//! A question can be a card instead: several, each with answers to pick (cards.rs), which show as
//! what the PR asks them.
//!
//! A session a boundary group keeps doesn't send one itself: it's held for its user to let out
//! (letout.rs), as its messages to sessions outside the group are.
//!
//! What's open is published for the board to take (`open`), which never waits on this service.

use std::collections::{HashMap, HashSet};

use super::*;
use codealong_peer::pr::AskCard;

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
    /// The repos (lower case) a team here shares from this computer without letting its agents ask
    /// teammates about them: where a repo's team file can offer that (teamfile.rs `offers_asking`).
    pub asking_off: BTreeSet<String>,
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
    /// The boundary group its session is in, which holds it for its user to let out: not sent yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub held: Option<String>,
}

/// What an agent asks: a question in words, or a card of them.
#[derive(Clone, Debug, PartialEq, Serialize, serde::Deserialize)]
pub enum What {
    Words(String),
    Card(AskCard),
}

/// Who asks: an id of this publication's, the name of the bot it is, who's told the answers
/// (`cards::Sent::by`), and the boundary group that keeps what it says.
struct Asker {
    id: String,
    bot: Option<String>,
    by: Option<String>,
    kept: Option<String>,
}

/// Asks teammate `to` about PR `pr` (`owner/name#number`), for the agent's session `caller`: held
/// for its user where a boundary group keeps what that session says.
pub fn ask(engine: &Handle, caller: Option<&str>, pr: &str, to: &str, what: What) -> Result<Asked> {
    ask_as(engine, caller, pr, to, what, false)
}

/// `ask` for a session whose user let the question out of its boundary group (letout.rs).
pub fn ask_let_out(engine: &Handle, caller: &str, pr: &str, to: &str, what: What) -> Result<Asked> {
    ask_as(engine, Some(caller), pr, to, what, true)
}

fn ask_as(engine: &Handle, caller: Option<&str>, pr: &str, to: &str, what: What, let_out: bool) -> Result<Asked> {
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
    let asked = room.ask_about(&me, &asker, (slug, number), to, &what, now, |id| live.is_some_and(|l| l.online(id, now)))?;
    if let (Some(group), Some(key), false) = (&asker.kept, caller, let_out) {
        // It would go: nothing of what that did to `local` is kept.
        drop(state);
        crate::letout::hold_question(engine, key, group, crate::letout::Question { pr: pr.into(), to: to.into(), recipient: asked.recipient.clone(), what })?;
        return Ok(Asked { held: Some(group.clone()), ..asked });
    }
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
    let shares = |r: &Room| r.publication.repos().any(|s| s.eq_ignore_ascii_case(slug));
    let found: Vec<&String> = local.rooms.iter().filter(|(_, r)| r.waiting.is_none() && !r.revoked && shares(r)).map(|(p, _)| p).collect();
    let own = caller.and_then(|k| crate::decisions::own_row(&board.lanes, k)).map(|(l, _)| &l.project);
    match found.as_slice() {
        [] => bail!("No team here shares {slug}. Your user shares its work in Team settings → Sharing."),
        [one] => Ok(one.to_string()),
        several => several.iter().find(|p| Some(**p) == own).map(|p| p.to_string())
            .ok_or_else(|| anyhow!("Several teams share {slug}. Ask from a session in the project whose team you mean.")),
    }
}

/// The session that asks, when it may: one of this project's alone, which has worked in no other
/// project's folder, nor in a repo of this one's that isn't shared (`Session::work`: a session
/// started here can edit another's checkout and still be listed here alone). A folder in no worktree is nobody's: scratch, or a bot's own notes. A bot may
/// ask, though its session is never published: what it asks is all that leaves.
fn asker(publication: &Publication, cfg: &Config, board: &Board, caller: Option<&str>) -> Result<Asker> {
    let Some(key) = caller else { return Ok(Asker { id: publication.id("asker", ""), bot: None, by: None, kept: None }) };
    let (_, s) = crate::decisions::own_row(&board.lanes, key).ok_or_else(|| anyhow!("Ask from a session on this computer."))?;
    ensure!(s.incognito.is_none(), "This session is incognito, so the team isn’t told of it. Ask your user to ask them.");
    ensure!(crate::decisions::session_projects(cfg, &board.lanes, key) == Some(vec![Some(publication.project().to_string())]),
        "Ask from a session that has worked only in {}.", publication.project());
    let strayed = std::iter::once(&s.cwd).chain(&s.work).any(|at| board.lanes.iter()
        .filter(|l| !l.path.is_empty() && std::path::Path::new(at).starts_with(&l.path)).max_by_key(|l| l.path.len())
        .is_some_and(|l| !publication.includes(l)));
    ensure!(!strayed, "This session has worked in a repository the {} team doesn’t share. Ask from one that hasn’t.", publication.project());
    // A bot goes on asking as itself from its next session.
    let id = s.bot.as_ref().map_or(key, |b| b.id.as_str());
    let by = s.bot.as_ref().map_or_else(|| key.to_string(), |b| crate::bots::stand_in_key(&b.id));
    let kept = crate::boundary::group_of(cfg, &s.account)
        .filter(|_| !crate::boundary::allows_team(cfg, &s.account, publication.project()))
        .map(|b| b.name.trim().to_string());
    Ok(Asker { id: publication.id("asker", id), by: Some(by), kept, bot: s.bot.as_ref().map(|b| b.name.trim().to_string()).filter(|n| !n.is_empty()) })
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
pub(super) fn intro_of(bot: Option<&str>, slug: &str, number: u64) -> String {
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
    let said = m.post.body.strip_prefix(&intro_of(bot, repo, *number)).unwrap_or(&m.post.body);
    let card = m.post.carries.as_ref().and_then(|c| c.asks.as_ref()).and_then(|c| cards::tidy(c, m.at));
    let text = card.as_ref().map_or_else(|| crate::util::clip(said.trim(), TEXT), cards::sums_up);
    let ask = TeamAsk { id: m.id.clone(), project: String::new(), from: String::new(), bot: bot.map(String::from), text, at: m.at, card, draft: None, seen_to: false };
    Some((id.to_string(), pr_key(&format!("{repo}#{number}")), ask))
}

impl Room {
    /// This computer shares repos here and doesn't let its agents ask teammates about them.
    fn asking_off(&self) -> bool {
        self.publication.options.activity && !self.publication.options.agent_asks
    }

    /// The repos shared here whose team file, on their default branch, suggests letting agents ask
    /// (`TeamView::asking_suggested`).
    pub(super) fn asking_suggested(&self, files: &[crate::teamfile::TeamFile]) -> Vec<String> {
        files.iter().filter(|f| f.default && f.settings.as_ref().is_some_and(|t| t.suggests_asking)).map(|f| &f.repo)
            .filter(|repo| self.publication.repos().any(|s| s.eq_ignore_ascii_case(repo))).cloned().collect()
    }

    fn ask_about(&mut self, me: &str, asker: &Asker, (slug, number): (&str, u64), to: &str, what: &What, now: i64, online: impl Fn(&str) -> bool) -> Result<Asked> {
        self.member(me)?;
        ensure!(self.waiting.is_none() && self.publication.options.agent_asks,
            "Asking teammates is off. Only a person can let agents ask, in Team settings → Sharing on this computer.");
        let (body, card) = match what {
            What::Words(text) => {
                let text = text.trim();
                ensure!(!text.is_empty(), "Say what you're asking.");
                ensure!(text.chars().count() <= TEXT, "Ask one question, in up to {TEXT} characters, or several with answers to pick from in `--file`. The PR has the rest.");
                (format!("{}{text}", intro_of(asker.bot.as_deref(), slug, number)), None)
            }
            What::Card(card) => (cards::body(asker.bot.as_deref(), slug, number, card), Some(card.clone())),
        };
        let (recipient, devices) = self.reaches(me, to)?;
        let anchor = anchor(asker);
        let to_them = |m: &TeamMessage| m.author == me && matches!(&m.post.topic, TeamTopic::Direct { to } if devices.contains_key(to))
            && asks(m);
        let link = TeamTopic::Pull { repo: slug.into(), number };
        let before = |m: &TeamMessage| to_them(m) && m.post.anchor.as_ref() == Some(&anchor) && m.post.link.as_ref() == Some(&link);
        let latest = self.direct.iter().chain(&self.outbox).filter(|m| before(m)).max_by_key(|m| m.at);
        ensure!(latest.is_none_or(|m| m.post.body != body), "You've asked {} that already. Their answer comes on the PR.", recipient.name);
        let again = latest.is_some();
        let today: BTreeSet<&str> = self.direct.iter().chain(&self.outbox).filter(|m| m.at >= now - DAY_MS && to_them(m)).map(|m| m.id.as_str()).collect();
        ensure!(today.len() < DAILY, "This computer's agents have asked {} {DAILY} questions in a day already. Ask your user.", recipient.name);
        let post = TeamPost { topic: TeamTopic::Direct { to: recipient.id.clone() }, body, anchor: Some(anchor.clone()), reply: None, mention: vec![], link: Some(link.clone()), action: PostAction::Discuss, carries: card.map(|c| Box::new(Carried { asks: Some(c), ..Carried::default() })) };
        let mut kept = self.outbox.clone();
        // One not delivered yet goes no further: this one says it better.
        kept.retain(|m| !before(m));
        std::mem::swap(&mut kept, &mut self.outbox);
        if let Err(e) = self.direct_all(me, &recipient.id, &devices, post, now) {
            self.outbox = kept;
            return Err(e);
        }
        if let (Some(by), What::Card(_)) = (&asker.by, what) {
            self.note_sent(by, &recipient.id, format!("{slug}#{number}"), now);
        }
        Ok(Asked { project: self.publication.project().into(), recipient: recipient.name, computers: devices.len(), online: devices.keys().any(|d| online(d)), again, held: None })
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
        if room.asking_off() {
            out.asking_off.extend(room.publication.repos().map(str::to_lowercase));
        }
        let by = drafts::drafter(board, project);
        for (pr, ask) in room.asked_of(project, &local.me) {
            // A card has its answers with it: a bot asks you what it makes of them itself (pranswers.rs).
            let ask = if ask.card.is_some() { ask } else { room.with_draft(ask, by.as_ref(), now) };
            out.asks.entry(pr).or_default().push(ask);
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
        self.engine.asks_changed();
    }
}

/// Puts questions away (Done on one, in a window): the PR no longer waits on you for them. Nobody
/// is told.
pub fn done(engine: &Handle, ids: Vec<String>) -> Result<()> {
    let s = started(engine)?;
    s.put_away(&mut s.lock(), &ids.into_iter().collect())?;
    look(&s);
    Ok(())
}

/// Lets this computer's agents ask teammates about PRs in `slug`, in each team here that shares it:
/// the switch in Team settings › Sharing, taken from the repo's team file. Everything else shared
/// stays as it is.
pub fn let_ask(engine: &Handle, slug: &str) -> Result<()> {
    let s = started(engine)?;
    {
        let mut state = s.lock();
        let mut local = state.local.clone();
        ensure!(turn_on(&mut local, slug), "No team here shares {slug} from this computer. Share it in Team settings → Sharing first.");
        local.save(&s.path)?;
        state.local = local;
    }
    s.prompt();
    look(&s);
    Ok(())
}

/// Turns asking on wherever `slug` is shared with it off. False where it's shared nowhere.
fn turn_on(local: &mut Local, slug: &str) -> bool {
    let mut shared = false;
    for r in local.rooms.values_mut().filter(|r| r.waiting.is_none() && !r.revoked && r.publication.options.activity) {
        if r.publication.repos().any(|s| s.eq_ignore_ascii_case(slug)) {
            r.publication.options.agent_asks = true;
            shared = true;
        }
    }
    shared
}

/// Has the board show what's asked now.
pub(super) fn look(s: &Service) {
    let now = all(&s.lock().local, &s.engine.board(), now_ms());
    s.show(now);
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
        Asker { id: id.into(), bot: None, by: Some(format!("claude:claude:{id}")), kept: None }
    }

    fn send(r: &mut Room, asker: &Asker, n: u64, text: &str, now: i64) -> Result<Asked> {
        r.ask_about("a", asker, ("test/r", n), "sam", &What::Words(text.into()), now, |_| false)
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
        let bot = Asker { bot: Some("Triage".into()), ..agent("s1") };
        send(&mut r, &bot, 12, "Ship it?", NOW).unwrap();
        assert_eq!(r.outbox[0].post.body, "Triage, a bot, asks about test/r#12: Ship it?");
        let (_, ask) = at_sams(&r).asked_of("P", "b").remove(0);
        assert_eq!((ask.text.as_str(), ask.asker().as_str()), ("Ship it?", "Triage, Alex’s bot"));
        let long = Asker { id: "c".repeat(32), bot: Some("界".repeat(60)), ..agent("s1") };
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
        assert!(r.ask_about("a", &agent("s1"), ("test/r", 12), "Alex", &What::Words("Hi?".into()), NOW, |_| false).is_err(), "nor asks its own user");
        assert!(r.outbox.is_empty());
        assert!(!serde_json::from_str::<PublishOptions>(r#"{"activity":true,"titles":true,"conversations":true,"todos":false,"agentLinks":true}"#).unwrap().agent_asks);
    }

    /// What a repo's team file suggests is offered where this computer shares the repo and has asking
    /// off, and taking it turns that on and nothing else.
    #[test]
    fn a_repos_suggestion_turns_asking_on_where_its_shared() {
        let (_, b, mut r) = room();
        r.publication.options.agent_asks = false;
        let before = r.publication.options.clone();
        let mut l = Local { me: "a".into(), rooms: [("P".to_string(), r)].into(), ..Local::default() };
        let off = |l: &Local| all(l, &b, NOW).asking_off.into_iter().collect::<Vec<_>>();
        assert_eq!(off(&l), ["test/r"]);
        assert!(!turn_on(&mut l, "test/other") && !l.rooms["P"].publication.options.agent_asks);
        assert!(turn_on(&mut l, "Test/R"));
        assert_eq!(l.rooms["P"].publication.options, PublishOptions { agent_asks: true, ..before });
        assert!(off(&l).is_empty());
        // Said beside the switch too, by the file on the repo's default branch alone.
        let file = |repo: &str, default: bool| crate::teamfile::TeamFile {
            repo: repo.into(), branch: "main".into(), default, commit: String::new(), error: None, skipped: vec![], offers: Default::default(), offers_asking: false,
            settings: Some(crate::teamfile::TeamCfg { suggests_asking: true, ..Default::default() }),
        };
        assert_eq!(l.rooms["P"].asking_suggested(&[file("test/r", true), file("test/r", false), file("test/other", true)]), ["test/r"]);
        // Nothing shared, or not in the team yet: there's nobody to ask.
        l.rooms.get_mut("P").unwrap().publication.options = PublishOptions::default();
        assert!(off(&l).is_empty() && !turn_on(&mut l, "test/r"));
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

    /// A card goes with its questions in words, shows as its questions, and its answers come back to
    /// the session that asked, from whichever of the teammate's computers, once.
    #[test]
    fn a_cards_answers_go_back_to_the_session_that_asked() {
        let (_, _, mut r) = room();
        let card = cards::tests::card();
        let what = What::Card(card.clone());
        let ask = |r: &mut Room, now: i64| r.ask_about("a", &agent("s1"), ("test/r", 12), "sam", &what, now, |_| false);
        assert_eq!(ask(&mut r, NOW).unwrap().held, None);
        assert!(ask(&mut r, NOW + 1).unwrap_err().to_string().contains("already"));
        assert!(r.outbox[0].post.body.starts_with("An agent asks about test/r#12: 2 questions: Retry limit, Can the old address go?"), "{}", r.outbox[0].post.body);
        let mut there = at_sams(&r);
        r.direct.append(&mut r.outbox);
        let (_, asked) = there.asked_of("P", "b").remove(0);
        assert_eq!((asked.text.as_str(), asked.card.as_ref().map(|c| c.questions.len())), ("2 questions: Retry limit, Can the old address go?", Some(2)));
        // Answered: Sam's message goes to Alex's computer, and says it in words too.
        let first = card.questions[0].question.question.clone();
        there.answer_card("b", &asked.id, vec![codealong_peer::pr::AskAnswer { question: first, answer: "Three".into() }], NOW + 5).unwrap();
        assert_eq!(there.outbox[0].post.body, "Answered on test/r#12:\n- Retry limit: Three");
        assert!(there.asked_of("P", "b").iter().all(|(_, a)| a.id == asked.id), "an answer asks nothing");
        assert!(r.answered_cards("a").is_empty());
        r.direct.push(TeamMessage { author: "a".into(), ..there.outbox[0].clone() });
        assert!(r.answered_cards("a").is_empty(), "not from the teammate asked");
        r.direct.push(there.outbox[0].clone());
        let (id, by, said) = r.answered_cards("a").remove(0);
        assert_eq!((id, by.as_str()), (asked.id, "claude:claude:s1"));
        assert!(said.contains("Sam Smith answered") && said.contains("- Retry limit: Three"), "{said}");
    }

    #[test]
    fn a_session_asks_only_from_the_project_alone() {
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
        let mut incognito = b.clone();
        incognito.lanes[0].sessions[0].incognito = Some(key.clone());
        assert!(of(&cfg, &incognito, &key).err().unwrap().to_string().contains("incognito"));
        let mut bots = b.clone();
        bots.lanes[0].sessions[0].bot = Some(crate::model::SessionBot { id: "b-1".into(), name: "Triage".into(), ..Default::default() });
        assert_eq!(of(&cfg, &bots, &key).unwrap().bot.as_deref(), Some("Triage"));
        let account = b.lanes[0].sessions[0].account.clone();
        cfg.boundaries = vec![crate::config::BoundaryCfg { name: "kept".into(), accounts: vec![account], ..Default::default() }];
        let kept = of(&cfg, &b, &key).unwrap();
        assert_eq!((kept.kept.as_deref(), kept.by.as_deref()), (Some("kept"), Some(key.as_str())), "its user lets it out");
        cfg.boundaries[0].share_teams = vec!["Other".into()];
        assert_eq!(of(&cfg, &b, &key).unwrap().kept.as_deref(), Some("kept"), "only for the named team");
        cfg.boundaries[0].share_teams = vec!["P".into()];
        assert_eq!(of(&cfg, &b, &key).unwrap().kept, None, "allowed by share_teams");
    }

    #[test]
    fn a_question_is_kept_answered_only_once_the_board_showed_it_and_has_stopped_for_a_while() {
        let ask = TeamAsk { id: "q".into(), project: "P".into(), from: "Alex".into(), bot: None, text: "Hi?".into(), at: NOW, card: None, draft: None, seen_to: false };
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
