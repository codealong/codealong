//! A notification on your phone when a session starts to ask you something (`[notifications]
//! asks_you`): the end of its reply asks for what its work stops for (insights.rs `ENDINGS`), its
//! agent asked with its harness's question tool, or a bot asked with `codealong bot ask`. Just what
//! the windows label *Asks you*: a call to allow, an error and a turn that only ended send nothing.
//! But a session you made Loud (`Session::is_loud`) tells you of those too, each time it stops,
//! with how it did.
//!
//! It goes the way `[notifications] through` names. Through the service `[paging]` names (paging.rs
//! `notify`), what it says goes to that service, so it says only what a page may: that a session
//! asks, with its title and question (or how it stopped) under `include_note` and a link to it under
//! `session_link`
//! (paging.rs `link`). One in a boundary never has its words sent, and its link opens Queue on the
//! phone unless its boundary lets it be named. Through Codealong for iPhone (phonepush.rs), only your
//! phone reads it, so it says all of that of any session, whatever `[paging]` and a boundary say.
//!
//! To stay out of your way, it's sent only once the session has asked for `WAIT_MS` and still does.
//! One you read or answer in that time, as you do at the machine, sends nothing. What's asked is
//! told once: a board that has it again isn't news, nor is one after Codealong's server starts
//! again (phone-asks.json), nor a question already old when it's first seen (`LATE_MS`), as every one
//! waiting is when this is turned on. Each of a bot's open asks is a question of its own, told as
//! it's asked, whatever the bot does since: its session shows the first of them with the time of the
//! last (`board::apply_bot_asks`), which tells two apart from neither.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::automate::{self, WakeTimer};
use crate::config::{Config, NotifyThrough};
use crate::engine::{Handle, Trouble};
use crate::model::{Board, Need, Session, Status};
use crate::paging::{bot_of, keeps_words, link, link_to, may_name, notify, Notification, QUEUE};
use crate::peers::Peers;
use crate::phonepush::About;
use crate::util::{now_ms, one_line};

/// How long a session asks before your phone is told.
const WAIT_MS: i64 = 30_000;
/// How long before its turn ended a bot can have said what the turn came to: it goes on a while with
/// what's left to do after it.
const SAID_BEFORE_MS: i64 = 10 * 60_000;
/// A question older than this when it's first seen isn't told.
const LATE_MS: i64 = 10 * 60_000;

/// A question a session asks you, or a Loud one's stop.
#[derive(Debug, Clone, PartialEq)]
struct Ask {
    /// It stopped, and asks nothing: `question` has how.
    stopped: bool,
    /// The bot whose turn ended, by its id: what it said to you is in its conversation, not in how its
    /// turn ended (`in_its_words`).
    bot: Option<String>,
    /// What it's told once by: the session's key, or a bot's ask's own id.
    id: String,
    /// The session.
    key: String,
    /// A boundary keeps its words (paging.rs `keeps_words`).
    private: bool,
    /// The link may open the session itself (paging.rs `may_name`).
    named: bool,
    title: String,
    question: String,
    project: String,
    since: i64,
}

/// How a session that asks you nothing has stopped, in plain words at `now`, and when. None while it
/// works, or once you've seen that it did.
fn stop_of(s: &Session, now: i64) -> Option<(String, i64)> {
    let says = s.excerpt.as_deref().map(|e| crate::board::excerpt_at(e, now)).filter(|e| !e.is_empty());
    let with = |lead: &str| says.as_deref().map_or(format!("{lead}."), |e| format!("{lead}: {e}"));
    let how = match (s.status, s.need()) {
        (Status::Unread, _) => says.clone().unwrap_or("Its turn ended.".into()),
        (Status::Error, _) if s.limit.is_some() => with("Hit its usage limit"),
        (Status::Error, _) if s.cut_off.is_some() => with("Was cut off"),
        (Status::Error, _) => with("Stopped with an error"),
        (Status::Needs, Some(Need::Approval)) => with("Waits on you to allow a call"),
        (Status::Needs, _) => says.clone().unwrap_or("Needs you.".into()),
        _ => return None,
    };
    // A move to the top, Mark as unread and a snooze's end put a new time on a turn that ended before.
    let since = match s.status {
        Status::Unread => s.turn_ended.unwrap_or(s.status_since.map_or(s.last_activity, |t| t.min(s.last_activity))),
        _ => s.status_since.unwrap_or(s.last_activity),
    };
    Some((one_line(&how, 240), since))
}

/// The questions sessions on this machine ask you, and the stops of Loud ones, where the bar would
/// show them: not of one that's snoozed, archived, set aside for its side conversation, or in a
/// worktree kept out of sight. Another device's are its own to tell.
fn asking(cfg: &Config, board: &Board, now: i64) -> Vec<Ask> {
    let listed = board
        .lanes
        .iter()
        .filter(|l| l.device.is_none() && !l.hidden)
        .flat_map(|l| l.sessions.iter().map(|s| (l.project.as_str(), s)))
        .filter(|(_, s)| s.visitor.is_none() && !s.archived && s.snoozed_until.is_none() && s.aside.is_none());
    let mut out = Vec::new();
    for (project, s) in listed {
        let bot = bot_of(board, s).filter(|_| s.bot.as_ref().is_some_and(|b| b.current));
        let open = bot.map_or(&[][..], |i| &i.asks);
        let private = keeps_words(cfg, board, s);
        let named = may_name(cfg, board, s);
        let its = |stopped: bool| Ask { stopped, bot: bot.filter(|_| s.status == Status::Unread).map(|i| i.bot.id.clone()), id: s.key.clone(), key: s.key.clone(), private, named, title: one_line(bot.filter(|_| stopped).map_or(&s.title, |i| &i.bot.name), 100), question: String::new(), project: project.into(), since: 0 };
        if let Some(i) = bot {
            out.extend(open.iter().map(|a| Ask { id: format!("{}/{}", i.bot.id, a.target_key()), title: one_line(&i.bot.name, 100), question: one_line(a.headline(), 240), since: a.at, ..its(false) }));
        }
        // With asks open, a need its reply would have is theirs, laid over it. Its harness's
        // question tool holds its turn, which nothing is laid over.
        let own = match s.need() {
            Some(Need::Question) => true,
            Some(Need::Reply) => open.is_empty() && s.reading.is_none(),
            _ => false,
        };
        if own {
            let question = s.excerpt.as_deref().and_then(|e| e.split_once(" · ")).map(|(_, q)| one_line(q, 240)).unwrap_or_default();
            out.push(Ask { question, since: s.status_since.unwrap_or(s.last_activity), ..its(false) });
        } else if s.is_loud() && s.reading.is_none() && (open.is_empty() || s.need() != Some(Need::Reply)) {
            out.extend(stop_of(s, now).map(|(question, since)| Ask { question, since, ..its(true) }));
        }
    }
    out
}

/// A Loud bot's stop, with what it said to you where its turn ended on that: its turn's own last
/// words are for its notes, or for whoever woke it.
fn in_its_words(a: Ask, support: &std::path::Path) -> Ask {
    let said = a.bot.as_deref().filter(|_| a.stopped).and_then(|id| crate::bots::voice::last_said(support, id, &a.key));
    match said {
        Some((text, at)) if at >= a.since - SAID_BEFORE_MS => Ask { question: one_line(&text, 240), ..a },
        _ => a,
    }
}

/// Leaves out what you've looked at since it was asked, by when each session was last seen: a
/// question its harness or a bot asks goes on waiting on you while you think it over.
fn unseen(asks: Vec<Ask>, seen_at: impl Fn(&str) -> Option<i64>) -> Vec<Ask> {
    asks.into_iter().filter(|a| seen_at(&a.key).is_none_or(|t| t < a.since)).collect()
}

/// What your phone has been told, and when to look again.
#[derive(Default)]
struct Asks {
    /// When each question (`Ask::id`) was last told, while a question from before it could still be
    /// told (`LATE_MS`). None until phone-asks.json is read.
    told: Option<HashMap<String, i64>>,
    /// When each session that's stuck was first seen so (`see_stuck`).
    stuck: HashMap<String, i64>,
    wake: WakeTimer,
}

impl Asks {
    /// Notes which sessions are stuck, whether you hear of them or not: nothing else says when one
    /// was found to be, long after it went quiet (board/overlays.rs `TURN_STALL_MS`), and that's when
    /// a Loud one stopped as far as you're concerned. One stuck at the first look isn't news.
    fn see_stuck(&mut self, board: &Board, now: i64) {
        let found = if self.told.is_none() { 0 } else { now };
        let stuck = board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.stalled_since.is_some());
        self.stuck = stuck.map(|s| (s.key.clone(), self.stuck.get(&s.key).copied().unwrap_or(found))).collect();
    }

    /// The questions to tell your phone at `now`, noted as told; `kept` is what was told before
    /// this server started. A question told is one asked before it was told, whatever a later board
    /// says of when that was: a harness's record and its hook time the same question a moment apart.
    fn due(&mut self, cfg: &Config, board: &Board, now: i64, kept: impl FnOnce() -> HashMap<String, i64>) -> Vec<Ask> {
        self.wake.observe(board.rev);
        if board.loading {
            return Vec::new();
        }
        self.see_stuck(board, now);
        let told = self.told.get_or_insert_with(kept);
        let (mut due, mut next) = (Vec::new(), None::<i64>);
        let stuck = &self.stuck;
        let asks = asking(cfg, board, now).into_iter().map(|a| match stuck.get(&a.key) {
            Some(&since) if a.stopped => Ask { since, ..a },
            _ => a,
        });
        for a in asks.filter(|a| now - a.since <= LATE_MS && told.get(&a.id).is_none_or(|t| a.since > *t)) {
            let at = a.since + WAIT_MS;
            if now < at {
                next = Some(next.map_or(at, |n| n.min(at)));
            } else {
                due.push(a);
            }
        }
        told.retain(|_, t| now - *t <= LATE_MS);
        told.extend(due.iter().map(|a| (a.id.clone(), now)));
        self.wake.schedule(next);
        due
    }

    /// The look asked for at `at` came: what's due, unless a later board was looked at meanwhile,
    /// and when to look next.
    fn woke(&mut self, at: i64, cfg: &Config, board: &Board, now: i64) -> (Vec<Ask>, Option<i64>) {
        let due = if self.wake.on_woke(at, board.rev) { self.due(cfg, board, now, HashMap::new) } else { Vec::new() };
        (due, self.wake.take_wake())
    }
}

/// What your phone says of `asks`: one with its title and question, several in one notification.
fn words(cfg: &Config, asks: &[Ask]) -> Notification {
    let own = cfg.notifications.through == NotifyThrough::Codealong;
    let note = cfg.paging.as_ref().is_some_and(|p| p.include_note);
    // Whether it may have a session's words, and where a tap goes: the session, or Queue for several.
    let says = |a: &Ask| own || (note && !a.private);
    let opens = |one: Option<&Ask>| match one {
        _ if !own => cfg.paging.as_ref().and_then(|p| link(p, one.filter(|a| a.named).map(|a| a.key.as_str()))),
        one => one.and_then(|a| link_to(&a.key)).or_else(|| Some(QUEUE.to_string())),
    };
    if let [a] = asks {
        let (title, body) = match says(a) {
            true if a.question.is_empty() => (a.title.clone(), "Asks you something.".to_string()),
            true => (a.title.clone(), a.question.clone()),
            false => ("Codealong".into(), crate::phonepush::general(a.stopped).to_string()),
        };
        return Notification { title, body, link: opens(Some(a)) };
    }
    let sessions = asks.iter().map(|a| a.key.as_str()).collect::<HashSet<_>>().len();
    let said = match sessions {
        1 => format!("A session asks you {} things", asks.len()),
        _ if asks.iter().any(|a| a.stopped) => format!("{sessions} sessions wait on you"),
        _ => format!("{sessions} sessions ask you something"),
    };
    let mut titles: Vec<&str> = asks.iter().filter(|a| says(a)).map(|a| a.title.as_str()).collect();
    titles.dedup();
    let body = if titles.is_empty() { format!("{said}.") } else { one_line(&format!("{said}: {}", titles.join(", ")), 240) };
    Notification { title: "Codealong".into(), body, link: opens(None) }
}

fn path() -> PathBuf {
    crate::config::support_dir().join("phone-asks.json")
}

fn about(asks: &[Ask]) -> About<'_> {
    let one = match asks {
        [a] => Some(a.id.as_str()),
        _ => None,
    };
    let project = asks.first().map_or("", |a| a.project.as_str());
    About { one, project: if asks.iter().all(|a| a.project == project) { project } else { "" }, stopped: !asks.is_empty() && asks.iter().all(|a| a.stopped) }
}

/// Sends your phone `asks` the way `[notifications]` names, and no other when that fails.
fn send(cfg: &Config, peers: &Peers, asks: &[Ask]) -> anyhow::Result<()> {
    let n = words(cfg, asks);
    match cfg.notifications.through {
        NotifyThrough::Paging => notify(cfg, &n),
        NotifyThrough::Codealong => crate::phonepush::notify(peers, &n, about(asks)),
    }
}

/// Tells your phone of `due` from a worker. Not tried again when it fails, as it may have arrived:
/// the notice says why, until one goes through.
fn tell(engine: &Handle, peers: &Peers, asks: &Arc<Mutex<Asks>>, due: Vec<Ask>) {
    if due.is_empty() {
        return;
    }
    let told = asks.lock().ok().and_then(|a| a.told.clone()).unwrap_or_default();
    let (engine, peers) = (engine.clone(), peers.clone());
    automate::spawn_worker("codealong-ask-notify", move || {
        // Unsaved, a question told just before the server starts again is only told twice.
        let _ = crate::store::save(&path(), &told);
        // Asked of the engine from here: a board is published on its own thread.
        let due = unseen(due, |key| engine.seen_at(key));
        if due.is_empty() {
            return;
        }
        let due: Vec<Ask> = due.into_iter().map(|a| in_its_words(a, &crate::config::support_dir())).collect();
        let sent = crate::config::current().and_then(|cfg| send(&cfg, &peers, &due));
        engine.went(Trouble::AskNotify, sent.map_err(crate::util::words));
    });
}

/// Looks again at `at`, whether a board comes by then or not.
fn look_at(engine: &Handle, peers: &Peers, asks: &Arc<Mutex<Asks>>, at: i64) {
    let (engine, peers, asks) = (engine.clone(), peers.clone(), asks.clone());
    automate::spawn_wake_loop("codealong-ask-notify-wake", at, move |at| {
        // Looked at even when it's been turned off meanwhile, so that the timer knows it woke.
        let cfg = crate::config::current().unwrap_or_default();
        let board = engine.board();
        let (due, next) = asks.lock().ok()?.woke(at, &cfg, &board, now_ms());
        if cfg.notifications.asks_you {
            tell(&engine, &peers, &asks, due);
        }
        next
    });
}

/// Tells your phone what asks you something, on each board and as each has waited (serve.rs).
pub struct AskNotifyAutomation {
    asks: Arc<Mutex<Asks>>,
    peers: Peers,
}

impl AskNotifyAutomation {
    pub fn new(peers: Peers) -> Self {
        AskNotifyAutomation { asks: Default::default(), peers }
    }
}

impl automate::Automation for AskNotifyAutomation {
    fn name(&self) -> &'static str {
        "ask-notify"
    }

    fn on_board(&mut self, engine: &Handle, board: &Board) -> Result<(), String> {
        let Some(cfg) = crate::config::current().ok().filter(|c| c.notifications.asks_you) else { return Ok(()) };
        let (due, wake) = {
            let mut a = self.asks.lock().map_err(|_| "Your phone isn't told what asks you something after an internal error. Quitting Codealong and its server starts it afresh.".to_string())?;
            (a.due(&cfg, board, now_ms(), || crate::store::read_or_default(&path())), a.wake.take_wake())
        };
        tell(engine, &self.peers, &self.asks, due);
        if let Some(at) = wake {
            look_at(engine, &self.peers, &self.asks, at);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BoundaryCfg, PagingCfg};
    use crate::fixtures::{lane, session};
    use crate::model::{Session, Status};

    const NOW: i64 = 1_800_000_000_000;
    const KEY: &str = "claude:atlas:oak";

    fn asks(key: &str, since: i64) -> Session {
        Session { account: "atlas".into(), title: "Fix the login".into(), status: Status::Needs, asks: true, status_since: Some(since), excerpt: Some(crate::board::asks_you("Shall I land it?")), ..session(key) }
    }

    fn board(sessions: Vec<Session>) -> Board {
        Board { lanes: vec![lane("/r", sessions)], ..Board::default() }
    }

    fn due(a: &mut Asks, b: &Board, now: i64) -> Vec<String> {
        a.due(&Config::default(), b, now, HashMap::new).into_iter().map(|a| a.id).collect()
    }

    #[test]
    fn a_question_still_there_after_its_wait_is_told_once() {
        let mut a = Asks::default();
        let b = board(vec![asks(KEY, NOW)]);
        assert!(due(&mut a, &b, NOW + 1_000).is_empty());
        assert_eq!(a.wake.take_wake(), Some(NOW + WAIT_MS), "looked at again though no board comes");
        let (told, next) = a.woke(NOW + WAIT_MS, &Config::default(), &b, NOW + WAIT_MS);
        assert_eq!((told.len(), told[0].question.as_str(), next), (1, "Shall I land it?", None));
        assert!(due(&mut a, &b, NOW + WAIT_MS + 1_000).is_empty());
        // The same question, timed a moment later by its harness's record.
        assert!(due(&mut a, &board(vec![asks(KEY, NOW + 5_000)]), NOW + 60_000).is_empty());
        // Another one, after you answered that.
        let later = NOW + 120_000;
        assert_eq!(due(&mut a, &board(vec![asks(KEY, later)]), later + WAIT_MS), [KEY]);
    }

    #[test]
    fn one_read_or_answered_in_its_wait_is_not_told() {
        let mut a = Asks::default();
        assert!(due(&mut a, &board(vec![asks(KEY, NOW)]), NOW + 1_000).is_empty());
        let read = Session { status: Status::Idle, asks: false, excerpt: None, ..asks(KEY, NOW) };
        assert!(due(&mut a, &board(vec![read]), NOW + WAIT_MS).is_empty());
        // One its harness holds the turn for goes on asking while you think it over.
        let held = asking(&Config::default(), &board(vec![Session { asks: false, ..asks(KEY, NOW) }]), NOW);
        assert_eq!(unseen(held.clone(), |_| Some(NOW + 5_000)), []);
        assert_eq!(unseen(held.clone(), |_| Some(NOW - 5_000)), held, "seen before it asked");
        assert_eq!(unseen(held.clone(), |_| None), held);
    }

    /// A bot's open asks as the board has them: its session now shows the first with the time of
    /// the last. `from` is the session that asked each.
    fn bot_board(open: &[(&str, &str, i64, &str)]) -> Board {
        let asks_open: Vec<crate::bots::voice::OpenAsk> = open.iter().map(|(id, title, at, from)| crate::bots::voice::OpenAsk { id: id.to_string(), title: title.to_string(), at: *at, session: from.to_string(), ..Default::default() }).collect();
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "night".into(), name: "Night".into(), ..Default::default() };
        let mut s = Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), current: true, ..Default::default() }), ..asks(KEY, NOW) };
        crate::board::apply_bot_asks(&mut s, &asks_open);
        Board { bots: vec![crate::bots::Item { bot, session: Some(KEY.into()), asks: asks_open, ..Default::default() }], ..board(vec![s]) }
    }

    #[test]
    fn each_of_a_bots_open_asks_is_told_once_in_its_own_words() {
        let mut a = Asks::default();
        let first = ("ask-1", "Clear the disk?", NOW, KEY);
        assert_eq!(due(&mut a, &bot_board(&[first]), NOW + WAIT_MS), ["b-1/ask-1"]);
        let later = NOW + 120_000;
        let both = bot_board(&[first, ("ask-2", "Which cap?", later, KEY)]);
        let told = a.due(&Config::default(), &both, later + WAIT_MS, HashMap::new);
        assert_eq!(told.iter().map(|a| (a.id.as_str(), a.title.as_str(), a.question.as_str())).collect::<Vec<_>>(), [("b-1/ask-2", "Night", "Which cap?")]);
        // The first answered, the second is still the one told.
        assert!(due(&mut a, &bot_board(&[("ask-2", "Which cap?", later, KEY)]), later + 60_000).is_empty());
    }

    /// What a bot asked from inside a boundary goes on being carried by its session once that's
    /// outside: only that it asks is said, and the link is Queue's, which names no session.
    #[test]
    fn a_bots_ask_from_inside_a_boundary_stays_private_once_its_session_is_outside() {
        let paging = PagingCfg { enabled: true, include_note: true, session_link: true, ..PagingCfg::default() };
        let cfg = Config { paging: Some(paging), boundaries: vec![BoundaryCfg { name: "work".into(), accounts: vec!["kestrel".into()], ..Default::default() }], ..Config::default() };
        let said = |from: &str| words(&cfg, &asking(&cfg, &bot_board(&[("ask-1", "Clear the disk?", NOW, from)]), NOW));
        let private = Notification { title: "Codealong".into(), body: "A session asks you something.".into(), link: Some("codealong://queue".into()) };
        assert_eq!(said("claude:kestrel:elm"), private);
        assert_eq!(said(KEY), Notification { title: "Night".into(), body: "Clear the disk?".into(), link: Some(format!("codealong://session/{KEY}")) });
        // So is what it asks by its reply, or its harness's question tool, once it has run inside.
        for by_reply in [true, false] {
            let mut b = bot_board(&[]);
            let session = b.lanes[0].sessions[0].clone();
            b.lanes[0].sessions[0] = Session { asks: by_reply, ..session };
            let said = |b: &Board| words(&cfg, &asking(&cfg, b, NOW));
            assert_eq!(said(&b).body, "Shall I land it?");
            b.bots[0].past = vec![crate::schedules::PastSession { key: "claude:kestrel:elm".into(), n: 1, ..Default::default() }];
            assert_eq!(said(&b), private);
        }
        // One boundary lets its sessions be linked, the other the bot has asked in doesn't: Queue
        // still, until both do, and none of its words then either.
        let mut mixed = cfg.clone();
        mixed.boundaries[0].session_link = true;
        mixed.boundaries.push(BoundaryCfg { name: "client".into(), accounts: vec!["wren".into()], ..Default::default() });
        let from_both = bot_board(&[("ask-1", "Clear the disk?", NOW, "claude:kestrel:elm"), ("ask-2", "Which cap?", NOW - 1, "claude:wren:fir")]);
        let first = |cfg: &Config| words(cfg, &asking(cfg, &from_both, NOW)[..1]);
        assert_eq!(first(&mixed), private);
        mixed.boundaries[1].session_link = true;
        assert_eq!(first(&mixed), Notification { link: Some(format!("codealong://session/{KEY}")), ..private });
        let two = asking(&cfg, &bot_board(&[("ask-1", "Clear the disk?", NOW, KEY), ("ask-2", "Which cap?", NOW, KEY)]), NOW);
        assert_eq!(words(&cfg, &two).body, "A session asks you 2 things: Night");
    }

    /// A session you made Loud, asking you nothing.
    fn loud(status: Status, since: i64, excerpt: &str) -> Session {
        Session { asks: false, status, last_activity: since, excerpt: Some(excerpt.into()), loud: Some(crate::model::Raised { at: 1, kind: crate::model::RaisedAs::Loud, ..Default::default() }), ..asks(KEY, since) }
    }

    #[test]
    fn a_loud_session_tells_you_each_time_it_stops() {
        let mut a = Asks::default();
        let ended = board(vec![loud(Status::Unread, NOW, "Tiles load with no signal.")]);
        assert!(due(&mut a, &ended, NOW + 1_000).is_empty());
        let told = a.due(&Config::default(), &ended, NOW + WAIT_MS, HashMap::new);
        assert_eq!(told.iter().map(|a| (a.stopped, a.title.as_str(), a.question.as_str())).collect::<Vec<_>>(), [(true, "Fix the login", "Tiles load with no signal.")]);
        assert!(due(&mut a, &ended, NOW + 60_000).is_empty(), "told once");
        // Its next turn's end is another.
        let later = NOW + 120_000;
        assert_eq!(due(&mut a, &board(vec![loud(Status::Unread, later, "Done.")]), later + WAIT_MS), [KEY]);
        // Marked unread, moved up or back from a snooze, a turn that ended long before isn't one.
        let brought_back = Session { status_since: Some(NOW), last_activity: NOW - LATE_MS - 1, ..loud(Status::Unread, NOW, "Done.") };
        assert!(due(&mut Asks::default(), &board(vec![brought_back.clone()]), NOW + WAIT_MS).is_empty());
        assert!(due(&mut Asks::default(), &board(vec![Session { turn_ended: Some(NOW - LATE_MS - 1), last_activity: NOW, ..brought_back }]), NOW + WAIT_MS).is_empty());
        // At work, seen, or out of sight, it says nothing; nor does a helper of its.
        let s = loud(Status::Unread, NOW, "Done.");
        let helper = Session { loud: s.loud.clone().map(|r| crate::model::Raised { by: Some("claude:atlas:elm".into()), ..r }), ..s.clone() };
        for quiet in [Session { status: Status::Working, ..s.clone() }, Session { status: Status::Idle, ..s.clone() }, Session { snoozed_until: Some(NOW + 3_600_000), ..s.clone() }, Session { archived: true, ..s.clone() }, helper] {
            assert!(due(&mut Asks::default(), &board(vec![quiet.clone()]), NOW + WAIT_MS).is_empty(), "{:?}", quiet.status);
        }
    }

    #[test]
    fn a_loud_session_says_how_it_stopped() {
        let how = |s: Session| stop_of(&s, NOW).map(|(how, _)| how);
        assert_eq!(how(loud(Status::Needs, NOW, "Bash · `rm -rf build`")).as_deref(), Some("Waits on you to allow a call: Bash · `rm -rf build`"));
        assert_eq!(how(loud(Status::Error, NOW, "API Error: overloaded")).as_deref(), Some("Stopped with an error: API Error: overloaded"));
        assert_eq!(how(Session { excerpt: None, ..loud(Status::Unread, NOW, "") }).as_deref(), Some("Its turn ended."));
        let stuck = Session { stalled_since: Some(NOW - 131 * 60_000), ..loud(Status::Needs, NOW, &crate::board::stalled_excerpt(NOW - 131 * 60_000, None)) };
        assert_eq!(how(stuck).as_deref(), Some("No activity for 2h 11m"), "with no mark of the windows'");
        assert_eq!(how(loud(Status::Working, NOW, "`npm test`")), None);
        // Its question is told as any session's is.
        let asked = Session { loud: loud(Status::Needs, NOW, "").loud, ..asks(KEY, NOW) };
        assert!(matches!(&asking(&Config::default(), &board(vec![asked]), NOW)[..], [a] if !a.stopped && a.question == "Shall I land it?"));
    }

    #[test]
    fn a_loud_session_found_stuck_is_told_as_it_is_found() {
        // Its turn began and went quiet hours before anything says so.
        let quiet = NOW - 2 * 3_600_000;
        let works = loud(Status::Working, quiet, "`npm test`");
        let stuck = Session { stalled_since: Some(quiet), ..loud(Status::Needs, quiet, &crate::board::stalled_excerpt(quiet, None)) };
        let mut a = Asks::default();
        assert!(due(&mut a, &board(vec![works.clone()]), NOW - 1_000).is_empty());
        assert!(due(&mut a, &board(vec![stuck.clone()]), NOW).is_empty());
        let told = a.due(&Config::default(), &board(vec![stuck.clone()]), NOW + WAIT_MS, HashMap::new);
        assert!(matches!(&told[..], [a] if a.stopped && a.question.starts_with("No activity for 2h")), "{told:?}");
        // Looked at since its turn began, it hasn't been since it was found so.
        assert_eq!(unseen(told, |_| Some(NOW - 60_000)).len(), 1);
        // Told once, a snooze that ended or not, until it goes on and gets stuck again.
        assert!(due(&mut a, &board(vec![Session { snoozed_until: Some(NOW + 60_000), ..stuck.clone() }]), NOW + 40_000).is_empty());
        assert!(due(&mut a, &board(vec![stuck.clone()]), NOW + 80_000).is_empty());
        assert!(due(&mut a, &board(vec![works]), NOW + 90_000).is_empty());
        assert!(due(&mut a, &board(vec![stuck.clone()]), NOW + 100_000).is_empty());
        assert_eq!(due(&mut a, &board(vec![stuck.clone()]), NOW + 100_000 + WAIT_MS), [KEY]);
        // Stuck already as the server starts, or before you made it Loud, isn't news.
        assert!(due(&mut Asks::default(), &board(vec![stuck.clone()]), NOW + WAIT_MS).is_empty());
        let mut a = Asks { told: Some(HashMap::new()), ..Asks::default() };
        assert!(due(&mut a, &board(vec![Session { loud: None, ..stuck.clone() }]), NOW).is_empty());
        assert!(due(&mut a, &board(vec![stuck]), NOW + LATE_MS + 1).is_empty());
    }

    #[test]
    fn a_loud_bot_tells_you_what_it_said_and_not_how_its_turn_ended() {
        use crate::bots::voice::{append_in, Entry, Kind};
        let dir = crate::fixtures::scratch("loud-bot");
        let mut b = bot_board(&[]);
        b.lanes[0].sessions[0] = Session { bot: b.lanes[0].sessions[0].bot.clone(), ..loud(Status::Unread, NOW, "Notes are up to date.") };
        let stop = asking(&Config::default(), &b, NOW).remove(0);
        assert_eq!((stop.stopped, stop.title.as_str()), (true, "Night"));
        let said = |at: i64, text: &str| Entry { kind: Kind::Post, at, session: KEY.into(), n: 1, text: text.into(), ..Entry::default() };
        append_in(&dir, "b-1", &[said(NOW - LATE_MS - 2, "The deploy is out.")]).unwrap();
        assert_eq!(in_its_words(stop.clone(), &dir).question, "Notes are up to date.", "said long before");
        append_in(&dir, "b-1", &[said(NOW - 5_000, "The nightly build is red.\nIt's the map tiles.")]).unwrap();
        assert_eq!(in_its_words(stop, &dir).question, "The nightly build is red.", "its first line");
        // What it waits on you for, or what stopped it, isn't what it said on its way there.
        for (status, says) in [(Status::Needs, "Waits on you to allow a call: Bash · `make deploy`"), (Status::Error, "Stopped with an error: Bash · `make deploy`")] {
            b.lanes[0].sessions[0] = Session { bot: b.lanes[0].sessions[0].bot.clone(), ..loud(status, NOW, "Bash · `make deploy`") };
            let stop = asking(&Config::default(), &b, NOW).remove(0);
            assert_eq!((in_its_words(stop.clone(), &dir).question.as_str(), stop.title.as_str()), (says, "Night"));
        }
    }

    #[test]
    fn a_loud_sessions_stop_says_no_more_than_paging_lets_it() {
        let cfg = |note| Config { paging: Some(PagingCfg { enabled: true, include_note: note, ..PagingCfg::default() }), ..Config::default() };
        let stop = asking(&Config::default(), &board(vec![loud(Status::Unread, NOW, "Tiles load with no signal.")]), NOW);
        let said = |cfg: &Config, asks: &[Ask]| (words(cfg, asks).title, words(cfg, asks).body);
        assert_eq!(said(&cfg(true), &stop), ("Fix the login".into(), "Tiles load with no signal.".into()));
        assert_eq!(said(&cfg(false), &stop), ("Codealong".into(), "A Loud session stopped.".into()));
        // One in a boundary keeps its words, as its questions do.
        let mut kept = cfg(true);
        kept.boundaries.push(BoundaryCfg { name: "work".into(), accounts: vec!["atlas".into()], ..Default::default() });
        let private = asking(&kept, &board(vec![loud(Status::Unread, NOW, "Tiles load with no signal.")]), NOW);
        assert_eq!(said(&kept, &private).1, "A Loud session stopped.");
        // Through Codealong for iPhone, only the phone reads it.
        kept.notifications.through = NotifyThrough::Codealong;
        assert_eq!(said(&kept, &private).1, "Tiles load with no signal.");
        assert!(about(&private).stopped);
        // With a question beside it, both wait on you.
        let both = asking(&Config::default(), &board(vec![loud(Status::Unread, NOW, "Done."), Session { account: "kestrel".into(), title: "Release notes".into(), ..asks("claude:kestrel:elm", NOW) }]), NOW);
        assert_eq!(said(&cfg(true), &both).1, "2 sessions wait on you: Fix the login, Release notes");
        assert!(!about(&both).stopped);
    }

    #[test]
    fn what_was_told_or_old_as_the_server_starts_is_not_told_again() {
        let b = board(vec![asks(KEY, NOW)]);
        let told = Asks::default().due(&Config::default(), &b, NOW + 60_000, || HashMap::from([(KEY.to_string(), NOW + WAIT_MS)]));
        assert!(told.is_empty(), "told by the server before");
        assert!(due(&mut Asks::default(), &b, NOW + LATE_MS + 1).is_empty(), "already old");
        assert_eq!(due(&mut Asks::default(), &b, NOW + 60_000), [KEY], "asked as the server started again");
        let loading = Board { loading: true, ..b };
        assert!(due(&mut Asks::default(), &loading, NOW + 60_000).is_empty());
    }

    #[test]
    fn only_what_asks_you_here_and_in_sight_is_told() {
        let told = |b: Board| due(&mut Asks::default(), &b, NOW + WAIT_MS).len();
        let s = asks(KEY, NOW);
        assert_eq!(told(board(vec![s.clone()])), 1);
        // Its harness's question tool, which holds its turn, asks as a reply does.
        assert_eq!(told(board(vec![Session { asks: false, ..s.clone() }])), 1);
        for other in [
            Session { asks: false, excerpt: Some("Bash · `rm -rf build`".into()), ..s.clone() },
            Session { status: Status::Unread, asks: false, ..s.clone() },
            Session { status: Status::Error, asks: false, ..s.clone() },
            Session { snoozed_until: Some(NOW + 3_600_000), ..s.clone() },
            Session { archived: true, ..s.clone() },
            Session { aside: Some(NOW), ..s.clone() },
        ] {
            assert_eq!(told(board(vec![other.clone()])), 0, "{:?} {:?}", other.status, other.excerpt);
        }
        let mut hidden = board(vec![s]);
        hidden.lanes[0].hidden = true;
        assert_eq!(told(hidden), 0);
    }

    #[test]
    fn it_says_only_what_paging_lets_it() {
        let cfg = |note, link| Config { paging: Some(PagingCfg { enabled: true, include_note: note, session_link: link, ..PagingCfg::default() }), ..Config::default() };
        let one: Vec<Ask> = asking(&Config::default(), &board(vec![asks(KEY, NOW)]), NOW);
        let said = |cfg: &Config, asks: &[Ask]| {
            let n = words(cfg, asks);
            (n.title, n.body, n.link)
        };
        assert_eq!(said(&cfg(false, false), &one), ("Codealong".into(), "A session asks you something.".into(), None));
        let mut all = cfg(true, true);
        assert_eq!(said(&all, &one), ("Fix the login".into(), "Shall I land it?".into(), Some(format!("codealong://session/{KEY}"))));
        let two: Vec<Ask> = asking(&Config::default(), &board(vec![asks(KEY, NOW), Session { account: "kestrel".into(), title: "Release notes".into(), ..asks("claude:kestrel:elm", NOW) }]), NOW);
        assert_eq!(said(&all, &two), ("Codealong".into(), "2 sessions ask you something: Fix the login, Release notes".into(), Some("codealong://queue".into())));
        assert_eq!(said(&cfg(false, false), &two), ("Codealong".into(), "2 sessions ask you something.".into(), None));
        // A session in a boundary is said to ask, and no more: its link names no session.
        all.boundaries.push(BoundaryCfg { name: "work".into(), accounts: vec!["atlas".into()], ..Default::default() });
        let one = asking(&all, &board(vec![asks(KEY, NOW)]), NOW);
        assert_eq!(said(&all, &one), ("Codealong".into(), "A session asks you something.".into(), Some("codealong://queue".into())));
        // Unless its boundary lets it be linked, which sends its key and still none of its words.
        all.boundaries[0].session_link = true;
        let linked = asking(&all, &board(vec![asks(KEY, NOW)]), NOW);
        assert_eq!(said(&all, &linked), ("Codealong".into(), "A session asks you something.".into(), Some(format!("codealong://session/{KEY}"))));
        let unlinked = Config { paging: cfg(true, false).paging, ..all.clone() };
        assert_eq!(said(&unlinked, &linked), ("Codealong".into(), "A session asks you something.".into(), None));
        let two = asking(&all, &board(vec![asks(KEY, NOW), Session { account: "kestrel".into(), title: "Release notes".into(), ..asks("claude:kestrel:elm", NOW) }]), NOW);
        assert_eq!(said(&all, &two).1, "2 sessions ask you something: Release notes");
        // Through Codealong's own app only your phone reads it, which has all of it in the feed.
        for paging in [None, all.paging.clone()] {
            let own = Config { paging, notifications: through(NotifyThrough::Codealong), ..all.clone() };
            assert_eq!(said(&own, &one), ("Fix the login".into(), "Shall I land it?".into(), Some(format!("codealong://session/{KEY}"))));
            assert_eq!(said(&own, &two), ("Codealong".into(), "2 sessions ask you something: Fix the login, Release notes".into(), Some("codealong://queue".into())));
        }
    }

    /// A Focus on the phone that narrows Queue to some projects goes by the one it's about.
    #[test]
    fn it_names_the_project_of_the_sessions_that_ask_when_its_one() {
        let of = |sessions: Vec<(&str, &str)>| {
            let lanes = sessions.iter().map(|(key, project)| crate::model::Lane { project: project.to_string(), ..lane("/r", vec![asks(key, NOW)]) }).collect();
            asking(&Config::default(), &Board { lanes, ..Board::default() }, NOW)
        };
        let said = |asks: &[Ask]| (about(asks).one.map(String::from), about(asks).project.to_string());
        assert_eq!(said(&of(vec![(KEY, "Northwind")])), (Some(KEY.into()), "Northwind".into()));
        assert_eq!(said(&of(vec![(KEY, "Northwind"), ("claude:atlas:elm", "Northwind")])), (None, "Northwind".into()));
        assert_eq!(said(&of(vec![(KEY, "Northwind"), ("claude:atlas:elm", "Harbor")])), (None, String::new()));
    }

    fn through(through: NotifyThrough) -> crate::config::NotificationsCfg {
        crate::config::NotificationsCfg { asks_you: true, through }
    }

    /// Either way is asked by itself: paging off holds nothing back from Codealong's own app, and
    /// what's set from before there was another goes through the service `[paging]` names.
    #[test]
    fn it_goes_the_way_notifications_names_and_no_other() {
        let asks = asking(&Config::default(), &board(vec![asks(KEY, NOW)]), NOW);
        let went = |cfg: &Config| crate::util::words(send(cfg, &Peers::for_tests(), &asks).unwrap_err());
        let set = crate::config::from_text("[notifications]\nasks_you = true\n").unwrap();
        assert_eq!(set.notifications, through(NotifyThrough::Paging));
        assert!(went(&set).starts_with("[paging] is off"));
        let own = crate::config::from_text("[notifications]\nasks_you = true\nthrough = \"codealong\"\n").unwrap();
        assert!(went(&own).starts_with("No phone takes notifications"));
    }
}
