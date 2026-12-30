//! Helpers running on another linked machine. The worker keeps the origin in origins.json,
//! including the launch id while waiting for a harness that chooses its own key. The home keeps
//! receipts for its own reporting starts. Only those starts can wake a local session. A fresh
//! feed after a disconnect is enough to reconcile a turn even if it finished while we slept.
use std::collections::BTreeMap;
use std::sync::mpsc::{self, Sender, Receiver, RecvTimeoutError};
use std::time::Duration;
use serde::{Deserialize, Serialize};
use crate::engine::Handle;
use crate::helpers::{self, Job, News, Note};
use crate::model::{Board, Session};
use crate::peerfeed::{remote_key, split_remote};
use crate::{config, store, util};

/// The suffix travels through pending starts and moves, but is never part of a session key
/// shown in a window, returned by the CLI or used to address a message.
pub fn identify<'a>(s: &mut Session, from: &'a str) -> &'a str {
    if split_remote(from).is_none() { return from }
    let Some((key, ticket)) = from.rsplit_once('#') else { return from };
    s.delegation = Some(ticket.to_string());
    if let Some(origin) = s.origin.as_mut().filter(|o| o.key == from) {
        origin.key = key.into();
    }
    key
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
struct Receipt {
    device: String,
    owner: String,
    session: String,
    at: i64,
    last: BTreeMap<String, Event>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
enum Event {
    Active(String, bool, i64),
    Ended(String, i64),
    Waiting(String, i64),
}

type Receipts = BTreeMap<String, Receipt>;
const WHAT: &str = "helpers started on linked machines";

fn change(f: impl FnOnce(&mut Receipts) -> bool) -> Result<Receipts, String> {
    change_in(&config::support_dir(), f)
}

fn change_in(support: &std::path::Path, f: impl FnOnce(&mut Receipts) -> bool) -> Result<Receipts, String> {
    store::change(&support.join("remote-helpers.json"), WHAT, f).map_err(util::words)
}

fn load() -> Result<Receipts, String> {
    Ok(store::read(&config::support_dir().join("remote-helpers.json"), WHAT).map_err(util::words)?.unwrap_or_default())
}

pub(crate) fn confirms(ticket: &str, device: &str, parent: &str) -> Result<bool, String> {
    if ticket.is_empty() { return Ok(false) }
    Ok(load()?.get(ticket).is_some_and(|r| r.device == device && r.owner == parent && r.session == parent))
}

pub fn register(ticket: &str, device: &str, owner: &str, session: &str) -> Result<(), String> {
    register_in(&config::support_dir(), ticket, device, owner, session)
}

pub(crate) fn register_in(support: &std::path::Path, ticket: &str, device: &str, owner: &str, session: &str) -> Result<(), String> {
    let at = util::now_ms();
    change_in(support, |all| {
        all.retain(|_, r| at - r.at < 90 * util::DAY_MS);
        all.insert(ticket.into(), Receipt { device: device.into(), owner: owner.into(), session: session.into(), at, last: BTreeMap::new() });
        true
    }).map(|_| ())
}

#[derive(Clone, Debug, PartialEq)]
struct Observation {
    ticket: String,
    device: String,
    owner: String,
    event: Event,
    activity: i64,
    /// Its provider's safety filter ended that turn.
    blocked: bool,
}

/// Only a caught-up machine may announce a turn. Never trust a title or excerpt supplied by
/// another device in a message sent as Codealong itself.
fn observe(me: &str, device: &str, s: &Session) -> Option<Observation> {
    let ticket = s.delegation.clone()?;
    let h = s.helper.as_ref().filter(|h| h.report && !h.yours)?;
    let (home, owner) = split_remote(h.parent.as_deref()?)?;
    if home != me || s.archived || s.visitor.is_some() { return None }
    let event = if let Some((waiting, since)) = crate::board::reporting_helper_state(s) {
        if s.waits_on_its_user() { Event::Waiting(s.key.clone(), since) }
        else { Event::Active(s.key.clone(), waiting, since) }
    } else if s.last_prompt_at > 0 {
        Event::Ended(s.key.clone(), s.last_prompt_at)
    } else { return None };
    Some(Observation { ticket, device: device.into(), owner: owner.into(), event, activity: s.last_activity, blocked: s.blocked.is_some() })
}

impl Event {
    fn key(&self) -> &str {
        match self { Self::Active(k, _, _) | Self::Ended(k, _) | Self::Waiting(k, _) => k }
    }
}

impl Receipt {
    fn matches(&self, o: &Observation) -> bool {
        self.device == o.device && self.owner == o.owner
    }

    fn job(&self, board: &Board, o: &Observation) -> Option<Job> {
        if !self.matches(o) || matches!(o.event, Event::Active(..)) || self.last.get(o.event.key()) == Some(&o.event) { return None }
        let bot = self.owner.strip_prefix("bot:");
        let session = match bot {
            Some(id) => {
                let b = board.bots.iter().find(|b| b.bot.id == id)?;
                b.session.as_ref().or(b.kept.as_ref()).unwrap_or(&self.session).clone()
            }
            None => crate::origins::current().follow_move(&self.session, |k| board.session(k).is_some()),
        };
        if board.session(&session).is_some_and(|(_, s)| s.waits_on_its_user()) { return None }
        let (helper, news) = match &o.event {
            Event::Active(..) => return None,
            Event::Waiting(key, _) => (key, News::OnUser(None)),
            // Whose filter, and whether messages still reach it, are that machine's to say.
            Event::Ended(key, _) if o.blocked => (key, News::Blocked { by: None, reachable: None }),
            Event::Ended(key, _) => (key, News::Ended),
        };
        let key = helper.strip_prefix(&remote_key(&self.device, ""))?;
        if !crate::actions::linked::safe_key(key) || board.automation_blocked(&session) { return None }
        Some(Job { session, notes: vec![Note { helper: helper.clone(), title: "Remote helper".into(), news }], stopped: false })
    }
}

/// The feed callback never waits for file access or a session. The worker retains just the
/// latest snapshot and checks again after a failed delivery or while a parent waits on its user.
pub struct Reports {
    tx: Sender<(Handle, Vec<Observation>)>,
}

impl Reports {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        crate::automate::spawn_worker("codealong-linked-helpers", move || run(rx));
        Self { tx }
    }

    pub fn on_devices(&self, engine: &Handle, view: &crate::peers::DevicesView) {
        let seen: Vec<_> = view.lanes.iter().filter_map(|lane| {
            let d = lane.device.as_ref().filter(|d| d.online)?;
            Some(lane.sessions.iter().filter_map(|s| observe(&view.me.short, &d.short, s)))
        }).flatten().collect();
        let _ = self.tx.send((engine.clone(), seen));
    }
}

fn run(rx: Receiver<(Handle, Vec<Observation>)>) {
    let mut current = None;
    let mut fault = None;
    let mut cached = None;
    loop {
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(update) => current = Some(rx.try_iter().last().unwrap_or(update)),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let Some((engine, seen)) = &current else { continue };
        let next = reconcile(engine, seen, &mut cached).err();
        if next != fault {
            engine.automation_fault("linked-helpers", next.clone());
            fault = next;
        }
    }
}

fn active(seen: &[Observation], receipts: &Receipts) -> Vec<(String, bool, i64)> {
    seen.iter().filter_map(|o| {
        let receipt = receipts.get(&o.ticket)?;
        if !receipt.matches(o) { return None }
        let owner = &receipt.owner;
        match o.event {
            Event::Active(_, waiting, at) => Some((owner.clone(), waiting, at)),
            Event::Waiting(_, at) => Some((owner.clone(), true, at)),
            Event::Ended(..) => None,
        }
    }).collect()
}

/// Registration happens before dispatch. A new ticket always changes the observations. Keep
/// receipts in memory between changes, including across retries while the parent waits.
fn reconcile(engine: &Handle, seen: &[Observation], cached: &mut Option<(Vec<Observation>, Receipts)>) -> Result<(), String> {
    if cached.as_ref().is_none_or(|(prior, _)| prior != seen) {
        let receipts = if seen.is_empty() { Receipts::new() } else { load()? };
        engine.linked_helpers(active(seen, &receipts));
        *cached = Some((seen.to_vec(), receipts));
    }
    let Some((_, receipts)) = cached else { return Ok(()) };
    if seen.is_empty() { return Ok(()) }
    let board = engine.board();
    if board.loading { return Ok(()) }
    let mut failure = None;
    for o in seen {
        let Some(r) = receipts.get_mut(&o.ticket) else { continue };
        let Some(job) = r.job(&board, o) else { continue };
        let already_sent = match &o.event {
            Event::Ended(..) if o.blocked => false,
            Event::Ended(key, prompt) => crate::chatter::last_sent(key, &r.owner).is_some_and(|at| helpers::reported_at(at, *prompt, o.activity)),
            Event::Active(..) | Event::Waiting(_, _) => false,
        };
        let delivered = match r.owner.strip_prefix("bot:") {
            _ if already_sent => Ok(true),
            Some(id) => helpers::tell_bot(id, &job.notes, util::now_ms()).map(|_| true),
            None => helpers::deliver_remote(engine, &job),
        };
        match delivered {
            Ok(true) => {
                // A fork can share its starter's origin. Track each session's turn separately.
                r.last.insert(o.event.key().into(), o.event.clone());
                change(|all| {
                    let Some(saved) = all.get_mut(&o.ticket) else { return false };
                    saved.last = r.last.clone();
                    saved.at = util::now_ms();
                    true
                })?;
            }
            Ok(false) => {}
            Err(why) => failure = Some(why),
        }
    }
    failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixtures::session, model::{Helper, Status}};

    fn helper() -> Session {
        Session {
            helper: Some(Helper { parent: Some("@home:bot:b".into()), report: true, ..Default::default() }),
            delegation: Some("ticket".into()), last_prompt_at: 42, ..session("@worker:claude:acct:task")
        }
    }

    #[test]
    fn only_reports_current_work_for_this_home() {
        let mut h = helper();
        let read = |s: &Session| observe("home", "worker", s);
        assert!(observe("elsewhere", "worker", &h).is_none());
        assert!(read(&Session { archived: true, ..h.clone() }).is_none());
        let work = read(&Session { status: Status::Working, status_since: Some(8), ..h.clone() }).unwrap();
        assert!(active(&[work.clone()], &Receipts::default()).is_empty());
        let r = Receipt { owner: "bot:b".into(), device: "worker".into(), ..Default::default() };
        assert!(r.job(&Board::default(), &work).is_none());
        let receipts = Receipts::from([("ticket".into(), r)]);
        assert_eq!(active(&[work], &receipts), [("bot:b".into(), false, 8)]);
        assert!(read(&Session { last_prompt_at: 0, ..h.clone() }).is_none());
        assert!(read(&Session { delegation: None, ..h.clone() }).is_none());
        assert!(matches!(read(&Session { status: Status::Needs, status_since: Some(12), ..h.clone() }).unwrap().event, Event::Waiting(_, 12)));
        h.helper.as_mut().unwrap().yours = true;
        assert!(read(&h).is_none());
        h.helper.as_mut().unwrap().yours = false;
        h.helper.as_mut().unwrap().report = false;
        assert!(read(&h).is_none());
    }

    #[test]
    fn reconnect_matches_the_launch_and_follows_a_bot_once_per_turn_even_after_restart() {
        let mut b = crate::bots::Item::default();
        b.bot.id = "b".into();
        b.session = Some("new".into());
        let mut board = Board { bots: vec![b], ..Default::default() };
        let mut r = Receipt { owner: "bot:b".into(), device: "worker".into(), session: "old".into(), ..Default::default() };
        let h = helper();
        let o = observe("home", "worker", &h).unwrap();
        assert_eq!(o.ticket, "ticket");
        assert!(r.job(&board, &Observation { device: "other".into(), ..o.clone() }).is_none());
        assert!(r.job(&board, &Observation { owner: "bot:other".into(), ..o.clone() }).is_none());
        assert!(r.job(&board, &Observation { event: Event::Ended("@worker:claude:acct:$(other)".into(), 42), ..o.clone() }).is_none());
        let job = r.job(&board, &o).unwrap();
        assert_eq!(job.session, "new");
        assert!(helpers::words(&job.notes).contains(&h.key));
        // One its provider's filter stopped is told of as that, whatever it last showed as.
        let blocked = Session { status: Status::Error, blocked: Some(crate::model::Blocked { at: 50, by: Some("$(other)".into()), said: "No.".into() }), ..h.clone() };
        let told = r.job(&board, &observe("home", "worker", &blocked).unwrap()).unwrap();
        assert_eq!(told.notes[0].news, News::Blocked { by: None, reachable: None });
        assert!(helpers::words(&told.notes).contains("Messages to it may be blocked now, so do that part yourself"));
        r.last.insert(o.event.key().into(), o.event.clone());
        let fork = Event::Ended("@worker:claude:acct:fork".into(), 42);
        assert!(r.job(&board, &Observation { event: fork.clone(), ..o.clone() }).is_some());
        r.last.insert(fork.key().into(), fork);
        let restored: Receipt = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert!(restored.job(&board, &o).is_none());
        let next = observe("home", "worker", &Session { last_prompt_at: 43, ..h }).unwrap();
        assert!(restored.job(&board, &next).is_some());
        board.bots.clear();
        assert!(restored.job(&board, &next).is_none());
    }
}
