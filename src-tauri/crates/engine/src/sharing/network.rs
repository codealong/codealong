//! Project connections. One endpoint separate from personal links, one authenticated peer per
//! wire. The server starts it only for someone who joins or creates a project. The creator's Mac
//! keeps membership and public posts. Other members poll that Mac while the app is closed too.
//! Transcripts and DMs always travel directly between participants.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use anyhow::{anyhow, bail, ensure, Result};
use serde::{de::DeserializeOwned, Serialize};
use codealong_peer::sharing::*;
use codealong_peer::wire::Wire;
use crate::{config, devicekey, engine::Handle, irohnet::Iroh, peerproto, store, util::now_ms};
use super::{team::*, PublishOptions};

const BATCH: usize = 32;
const MAX: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(12);
static SERVER: Mutex<Option<Arc<Service>>> = Mutex::new(None);

#[derive(Default)]
struct State {
    local: Local,
    live: BTreeMap<String, Live>,
}

struct Service {
    engine: Handle,
    net: Iroh,
    path: PathBuf,
    state: Mutex<State>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SharePreview {
    pub scope: String,
    pub feed: ProjectFeed,
}

fn path() -> PathBuf {
    config::support_dir().join("project-sharing.json")
}

pub fn resume(engine: Handle) {
    if path().exists() && !crate::os::in_tests() {
        std::thread::spawn(move || {
            if let Err(e) = service(&engine, false) {
                eprintln!("Project sharing: {e:#}");
            }
        });
    }
}

fn service(engine: &Handle, create: bool) -> Result<Option<Arc<Service>>> {
    let mut server = SERVER.lock().map_err(|_| anyhow!("Project sharing stopped."))?;
    if server.is_none() {
        let path = path();
        let mut local = store::read::<Local>(&path, "shared projects")?.unwrap_or_default();
        if !create && local.rooms.is_empty() { return Ok(None); }
        ensure!(!crate::os::in_tests(), "Project networking is disabled in tests.");
        let key = devicekey::project_key(local.me.is_empty())?;
        let me = peerproto::key_hex(&key.public());
        ensure!(local.me.is_empty() || local.me == me, "The project key changed.");
        local.me = me;
        let s = Arc::new(Service {
            engine: engine.clone(), path, net: Iroh::for_projects(key)?,
            state: Mutex::new(State { local, ..State::default() }),
        });
        let accept = s.clone();
        std::thread::Builder::new().name("project-listener".into()).spawn(move || accept.listen())?;
        let send = s.clone();
        std::thread::Builder::new().name("project-sync".into()).spawn(move || send.tick())?;
        *server = Some(s);
    }
    Ok(server.clone())
}

fn started(engine: &Handle) -> Result<Arc<Service>> {
    service(engine, false)?.ok_or_else(|| anyhow!("Choose a shared project."))
}

pub fn view(engine: &Handle, project: &str, presence: Option<TeamPresence>) -> Result<Option<TeamView>> {
    let Some(s) = service(engine, false)? else { return Ok(None) };
    let now = now_ms();
    let mut state = s.lock();
    let State { local, live } = &mut *state;
    let Some(r) = local.rooms.get(project) else { return Ok(None) };
    let l = live.entry(r.id.clone()).or_default();
    if let Some(p) = presence { l.focus = Some((now, p)); }
    let mut view = r.view(&local.me, l, now);
    if r.member(&local.me).is_ok() {
        let cfg = config::current()?;
        let own = r.publication.project_view(&cfg, &engine.board());
        view.local_keys = own.keys;
        view.active.retain(|a| a.member != local.me);
        view.active.push(TeamActivity { member: local.me.clone(), feed: own.feed, presence: l.presence(now) });
    }
    Ok(Some(view))
}

pub fn preview(engine: &Handle, project: &str, options: PublishOptions) -> Result<SharePreview> {
    let s = started(engine)?;
    let publication = s.lock().local.rooms.get(project).ok_or_else(|| anyhow!("Unknown project."))?.publication.clone();
    let cfg = config::current()?;
    let b = engine.board();
    let p = publication.preview(&cfg, &b, options)?;
    Ok(SharePreview { scope: p.scope(), feed: p.project_view(&cfg, &b).feed })
}

pub fn change(engine: &Handle, project: &str, change: TeamChange) -> Result<Option<String>> {
    let cfg = config::current()?;
    let creating = matches!(change, TeamChange::Create { .. } | TeamChange::Join { .. });
    if creating {
        ensure!(super::configured(&cfg, &engine.board(), project), "Pick a configured project first.");
    }
    let s = service(engine, creating)?.ok_or_else(|| anyhow!("No shared projects."))?;
    let mut state = s.lock();
    let mut local = state.local.clone();
    let me = local.me.clone();
    let now = now_ms();
    let mut result = None;
    let mut departure = None;
    match change {
        TeamChange::Create { name } => local.add(project, Room::create(project, &me, &name)?)?,
        TeamChange::Join { name, code } => local.add(project, Room::join(project, &me, &name, &code)?)?,
        TeamChange::Leave => {
            if let Some(r) = local.rooms.remove(project) {
                state.live.remove(&r.id);
                if r.host != me { departure = Some(r); }
            }
        }
        action => {
            let r = local.rooms.get_mut(project).ok_or_else(|| anyhow!("Unknown project."))?;
            r.member(&me)?;
            let mut live = state.live.get(&r.id).cloned().unwrap_or_default();
            match action {
                TeamChange::Seen { ids } => r.seen.extend(ids),
                TeamChange::Publish { options, scope } => {
                    let p = r.publication.preview(&cfg, &engine.board(), options)?;
                    ensure!(!p.options.activity || p.scope() == scope, "The list of repos changed. Check the preview again.");
                    r.publication = p;
                }
                TeamChange::Post { post } => r.post(&me, post, now)?,
                admin => {
                    ensure!(r.host == me, "Only the project creator can make that change.");
                    result = r.manage(&mut live, admin, now)?;
                }
            }
            let id = r.id.clone();
            local.save(&s.path)?;
            state.local = local;
            state.live.insert(id, live);
            return Ok(result);
        }
    }
    local.save(&s.path)?;
    state.local = local;
    drop(state);
    if let Some(r) = departure {
        std::thread::spawn(move || { let _ = s.ask(&r.host, ProjectRequest::Leave { room: r.id }); });
    }
    Ok(result)
}

pub fn page(engine: &Handle, project: &str, member: &str, session: &str, before: Option<u64>) -> Result<SharedPage> {
    let s = started(engine)?;
    let (id, mine) = {
        let state = s.lock();
        let r = state.local.rooms.get(project).ok_or_else(|| anyhow!("No shared project."))?;
        r.member(&state.local.me)?;
        r.member(member)?;
        (r.id.clone(), member == state.local.me)
    };
    if mine { return s.read(member, &id, session, before); }
    let got = s.ask(member, ProjectRequest::Read { room: id.clone(), session: session.to_owned(), before })?;
    let state = s.lock();
    let r = state.local.rooms.get(project).filter(|r| r.id == id).ok_or_else(|| anyhow!("Project closed."))?;
    r.member(member)?;
    match got {
        ProjectReply::Page(p) => Ok(p),
        _ => bail!("Conversation unavailable."),
    }
}

fn digest(value: &impl Serialize) -> String {
    use sha2::{Digest, Sha256};
    data_encoding::HEXLOWER.encode(&Sha256::digest(serde_json::to_vec(value).expect("serializable feed")))
}

fn send(w: &mut impl Write, data: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(data)?;
    ensure!(bytes.len() <= MAX, "Shared project update too large.");
    w.write_all(&bytes)?;
    w.write_all(b"\n")?;
    w.flush()?;
    Ok(())
}

fn receive<T: DeserializeOwned>(r: &mut impl std::io::BufRead) -> Result<T> {
    let line = peerproto::read_line(r, MAX)?.ok_or_else(|| anyhow!("Connection ended."))?;
    Ok(serde_json::from_str(&line)?)
}

impl Service {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ask(&self, peer: &str, request: ProjectRequest) -> Result<ProjectReply> {
        let mut wire = self.net.connect(peerproto::parse_key(peer)?)?;
        (wire.set_timeout)(Some(TIMEOUT));
        send(&mut wire.writer, &request)?;
        let reply = receive(&mut BufReader::new(wire.reader))?;
        (wire.close)();
        Ok(reply)
    }

    fn listen(self: Arc<Self>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(24);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..6 {
            let (s, rx) = (self.clone(), rx.clone());
            std::thread::spawn(move || loop {
                let incoming = rx.lock().unwrap().recv();
                let Ok(incoming) = incoming else { break };
                if let Ok((key, wire)) = s.net.finish(incoming) {
                    let _ = serve_wire(wire, |req| s.answer(&peerproto::key_hex(&key), req));
                }
            });
        }
        while let Some(incoming) = self.net.accept() {
            let _ = tx.try_send(incoming);
        }
    }

    fn read(&self, actor: &str, id: &str, session: &str, before: Option<u64>) -> Result<SharedPage> {
        let p = {
            let mut state = self.lock();
            let (_, r, _) = state.lookup(id, actor)?;
            r.publication.clone()
        };
        let cfg = config::current()?;
        let b = self.engine.board();
        let page = p.conversation(&cfg, &b, session, before)?;
        let mut state = self.lock();
        let (_, r, _) = state.lookup(id, actor)?;
        let current = config::current()?;
        ensure!(cfg == current && r.publication.scope() == p.scope() && r.publication.options.conversations
            && r.publication.project_view(&cfg, &self.engine.board()).feed.session(session).is_some_and(|s| s.conversation), "Sharing changed.");
        Ok(page)
    }

    fn answer(&self, actor: &str, request: ProjectRequest) -> Result<ProjectReply> {
        if let ProjectRequest::Read { room, session, before } = request {
            return Ok(ProjectReply::Page(self.read(actor, &room, &session, before)?));
        }
        let mut state = self.lock();
        state.handle(actor, request, now_ms(), &self.path)
    }
}

/// Keep the wire alive until the caller has read the reply and closed. Dropping the final iroh
/// handle immediately after write_all can lose the last packet.
fn serve_wire(mut wire: Wire, answer: impl FnOnce(ProjectRequest) -> Result<ProjectReply>) -> Result<()> {
    (wire.set_timeout)(Some(TIMEOUT));
    let mut reader = BufReader::new(wire.reader);
    let req = receive(&mut reader)?;
    let reply = answer(req).unwrap_or(ProjectReply::Denied);
    send(&mut wire.writer, &reply)?;
    let _ = peerproto::read_line(&mut reader, 1);
    Ok(())
}

impl State {
    fn lookup(&mut self, id: &str, actor: &str) -> Result<(&str, &Room, &mut Live)> {
        let r = self.local.rooms.values().find(|r| r.id == id).ok_or_else(|| anyhow!("Unknown project."))?;
        let live = self.live.entry(id.into()).or_default();
        ensure!(r.authorized(&self.local.me, actor, live, now_ms()), "Not connected.");
        Ok((&self.local.me, r, live))
    }

    /// Authentication is by the wire's public key, never the id that a client gives itself.
    fn handle(&mut self, actor: &str, request: ProjectRequest, now: i64, path: &std::path::Path) -> Result<ProjectReply> {
        let id = match &request {
            ProjectRequest::Join { room, .. } | ProjectRequest::Sync { room, .. } | ProjectRequest::Leave { room }
                | ProjectRequest::Deliver { room, .. } => room.clone(),
            ProjectRequest::Read { .. } => bail!("No transcript here."),
        };
        let mut next = self.local.clone();
        let me = &next.me;
        let r = next.rooms.values_mut().find(|r| r.id == id).ok_or_else(|| anyhow!("Unknown project."))?;
        ensure!(me != actor, "Wrong identity.");
        let l = self.live.entry(id).or_default();
        l.pending.retain(|(_, until)| now < *until);
        if let ProjectRequest::Join { secret, name, .. } = request {
            ensure!(r.host == *me, "Only the creator handles invitations.");
            if r.member(actor).is_err() {
                l.knock(actor, &secret, &name, now)?;
                return Ok(ProjectReply::Waiting);
            }
            return Ok(ProjectReply::Delivered);
        }
        ensure!(r.authorized(me, actor, l, now), "Not a member.");
        let mut changed = false;
        let reply = match request {
            ProjectRequest::Deliver { messages, .. } => {
                ensure!(messages.len() <= BATCH, "Too many messages.");
                for m in messages { changed |= r.receive(actor, m, Some(me), now)?; }
                ProjectReply::Delivered
            }
            ProjectRequest::Leave { .. } if r.host == *me => {
                r.remove(l, actor)?;
                changed = true;
                ProjectReply::Delivered
            }
            ProjectRequest::Sync { presence, feed, known, posts, after, .. } if r.host == *me => {
                ensure!(posts.len() <= BATCH && after <= r.log.len(), "Invalid update.");
                ensure!(!matches!(presence.looking, Some(TeamTopic::Direct { .. })), "Private conversation.");
                let mut rejected = vec![];
                for m in posts {
                    let id = m.id.clone();
                    match r.receive(actor, m, None, now) {
                        Ok(new) => changed |= new,
                        Err(_) => rejected.push(id),
                    }
                }
                let old = l.present.remove(actor);
                let need_feed = old.is_none() && feed.is_none();
                let feed = feed.or_else(|| old.map(|(_, a)| a.feed)).unwrap_or_default();
                ensure!(serde_json::to_vec(&feed)?.len() <= 384 * 1024, "Project too large.");
                l.present.insert(actor.into(), (now, TeamActivity { member: actor.into(), presence, feed }));
                let all = l.activity(now);
                let version = digest(&all);
                ProjectReply::Synced {
                    members: r.members.clone(), channels: r.channels.clone(), active: (version != known).then_some(all), version,
                    messages: r.log.iter().skip(after).take(BATCH).cloned().collect(), rejected, need_feed,
                }
            }
            _ => bail!("Not a project request."),
        };
        if changed {
            next.save(path)?;
            self.local = next;
        }
        Ok(reply)
    }

    fn update(&mut self, project: &str, room: &str, reply: ProjectReply, sent: &[TeamMessage], hash: String, path: &std::path::Path) -> Result<()> {
        let now = now_ms();
        let mut next = self.local.clone();
        let r = next.rooms.get_mut(project).filter(|r| r.id == room).ok_or_else(|| anyhow!("Project closed."))?;
        let l = self.live.entry(room.into()).or_default();
        let mut changed = false;
        match reply {
            ProjectReply::Waiting => {}
            ProjectReply::Delivered if r.waiting.is_some() => {
                r.waiting = None;
                changed = true;
            }
            ProjectReply::Denied => {
                r.revoked = true;
                r.waiting = None;
                r.outbox.clear();
                l.present.clear();
                changed = true;
            }
            ProjectReply::Synced { members, channels, active, version, messages, rejected, need_feed } => {
                ensure!(members.iter().any(|m| m.id == next.me) && members.iter().any(|m| m.id == r.host), "Invalid membership.");
                changed = r.members != members || r.channels != channels || !messages.is_empty();
                r.members = members;
                r.channels = channels;
                r.log.extend(messages);
                r.failed.extend(rejected);
                let n = r.outbox.len();
                r.outbox.retain(|m| !sent.iter().any(|e| e.id == m.id) && match &m.post.topic {
                    TeamTopic::Direct { to } => r.members.iter().any(|a| &a.id == to),
                    _ => true,
                });
                changed |= n != r.outbox.len();
                l.version = version;
                l.sent = if need_feed { String::new() } else { hash };
                if let Some(active) = active {
                    l.present = active.into_iter().filter(|a| a.member != next.me && r.member(&a.member).is_ok())
                        .map(|a| (a.member.clone(), (now, a))).collect();
                } else {
                    for (at, _) in l.present.values_mut() { *at = now; }
                }
            }
            _ => bail!("Unexpected project response."),
        }
        if changed {
            next.save(path)?;
            self.local = next;
        }
        l.error = None;
        Ok(())
    }
}

impl Service {
    fn tick(self: Arc<Self>) {
        let busy = Arc::new(Mutex::new(BTreeSet::new()));
        loop {
            let projects: Vec<_> = self.lock().local.rooms.iter().filter(|(_, r)| !r.revoked).map(|(p, r)| (p.clone(), r.id.clone())).collect();
            for (project, room) in projects {
                if !busy.lock().unwrap().insert(room.clone()) { continue; }
                let (s, busy) = (self.clone(), busy.clone());
                std::thread::spawn(move || {
                    if let Err(e) = s.sync(&project, &room) {
                        s.lock().live.entry(room.clone()).or_default().error = Some(e.to_string());
                    }
                    busy.lock().unwrap().remove(&room);
                });
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    fn sync(&self, project: &str, room: &str) -> Result<()> {
        let (me, r, presence, known, sent) = {
            let mut state = self.lock();
            let State { local, live } = &mut *state;
            let r = local.rooms.get(project).filter(|r| r.id == room).ok_or_else(|| anyhow!("Project closed."))?;
            let l = live.entry(r.id.clone()).or_default();
            (local.me.clone(), r.clone(), l.presence(now_ms()), l.version.clone(), l.sent.clone())
        };
        if let Some((name, secret)) = r.waiting {
            let answer = self.ask(&r.host, ProjectRequest::Join { room: room.into(), name, secret })?;
            return self.lock().update(project, room, answer, &[], String::new(), &self.path);
        }
        let cfg = config::current()?;
        let feed = r.publication.project_view(&cfg, &self.engine.board()).feed;
        if r.host == me {
            let mut state = self.lock();
            let live = state.live.entry(room.into()).or_default();
            live.present.insert(me.clone(), (now_ms(), TeamActivity { member: me.clone(), presence, feed }));
            live.error = None;
        } else {
            let hash = digest(&feed);
            let posts: Vec<_> = r.outbox.iter().filter(|m| !matches!(m.post.topic, TeamTopic::Direct { .. })).take(BATCH).cloned().collect();
            let req = ProjectRequest::Sync { room: room.into(), presence, feed: (sent != hash).then_some(feed), known, posts: posts.clone(), after: r.log.len() };
            let answer = self.ask(&r.host, req)?;
            self.lock().update(project, room, answer, &posts, hash, &self.path)?;
        }
        self.deliver(project, room)
    }

    fn deliver(&self, project: &str, room: &str) -> Result<()> {
        let groups = {
            let mut state = self.lock();
            let me = state.local.me.clone();
            let (_, r, l) = state.lookup(room, &me)?;
            let mut groups: BTreeMap<String, Vec<TeamMessage>> = BTreeMap::new();
            for m in &r.outbox {
                if let TeamTopic::Direct { to } = &m.post.topic {
                    if r.member(to).is_ok() && l.online(to, now_ms()) {
                        let batch = groups.entry(to.clone()).or_default();
                        if batch.len() < BATCH { batch.push(m.clone()); }
                    }
                }
            }
            groups
        };
        for (to, messages) in groups {
            let req = ProjectRequest::Deliver { room: room.into(), messages: messages.clone() };
            ensure!(matches!(self.ask(&to, req)?, ProjectReply::Delivered), "Private message waiting for delivery.");
            let mut state = self.lock();
            let mut next = state.local.clone();
            let Some(r) = next.rooms.get_mut(project).filter(|r| r.id == room) else { return Ok(()) };
            r.outbox.retain(|m| !messages.iter().any(|sent| sent.id == m.id));
            r.direct.extend(messages);
            next.save(&self.path)?;
            state.local = next;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::scratch;
    use iroh::SecretKey;

    fn key() -> String {
        peerproto::key_hex(&SecretKey::generate().public())
    }

    fn post(actor: &str, topic: TeamTopic) -> TeamMessage {
        TeamMessage { id: peerproto::nonce(), author: actor.into(), at: 1, post: TeamPost {
            topic, body: "Please check the plan".into(), anchor: None, reply: None, mention: vec![], link: None, action: PostAction::Discuss,
        } }
    }

    fn sync(room: &str, posts: Vec<TeamMessage>) -> ProjectRequest {
        ProjectRequest::Sync { room: room.into(), presence: Default::default(), feed: Some(Default::default()), known: String::new(), posts, after: 0 }
    }

    #[test]
    fn only_a_confirmed_member_can_subscribe_and_revocation_takes_effect_on_the_next_request() {
        let (a, b, c) = (key(), key(), key());
        let mut r = Room::create("Local name", &a, "One").unwrap();
        let id = r.id.clone();
        let mut state = State::default();
        let live = state.live.entry(id.clone()).or_default();
        let code = r.manage(live, TeamChange::Invite { comment: false }, 0).unwrap().unwrap();
        let guest = Room::join("Different local name", &b, "Two", &code).unwrap();
        assert_eq!(guest.id, id);
        assert!(!guest.publication.options.activity);
        assert!(crate::irohnet::Ticket::decode(&code).is_err());
        assert!(Room::join("Another", &a, "One", &code).is_err());
        let secret = guest.waiting.unwrap().1;
        let join = || ProjectRequest::Join { room: id.clone(), secret: secret.clone(), name: "Two".into() };
        state.local.me = a.clone();
        state.local.add("Local name", r).unwrap();
        let dir = scratch("team");
        let path = dir.join("sharing.json");
        assert!(matches!(state.handle(&b, join(), 1, &path).unwrap(), ProjectReply::Waiting));
        assert!(state.handle(&c, join(), 2, &path).is_err());
        assert!(state.handle(&b, sync(&id, vec![]), 2, &path).is_err());
        let live = state.live.get_mut(&id).unwrap();
        let r = state.local.rooms.get_mut("Local name").unwrap();
        r.manage(live, TeamChange::Admit { id: b.clone(), allow: true }, 3).unwrap();
        let scope = r.publication.scope();
        let topic = TeamTopic::Channel { name: "general".into() };
        let msg = post(&b, topic.clone());
        let comment = post(&b, TeamTopic::Session { owner: a.clone(), id: "a".repeat(32) });
        let forged = post(&a, topic);
        let dm = post(&b, TeamTopic::Direct { to: a.clone() });
        let req = sync(&id, vec![msg.clone(), msg.clone(), comment.clone(), forged, dm.clone()]);
        let ProjectReply::Synced { messages, rejected, .. } = state.handle(&b, req, 4, &path).unwrap() else { panic!() };
        assert_eq!((messages.len(), messages[0].at, rejected.len()), (1, 4, 3));
        let deliver = || ProjectRequest::Deliver { room: id.clone(), messages: vec![dm.clone()] };
        state.handle(&b, deliver(), 5, &path).unwrap();
        state.handle(&b, deliver(), 6, &path).unwrap();
        let saved = store::read::<Local>(&path, "projects").unwrap().unwrap();
        assert_eq!(saved.rooms["Local name"].publication.scope(), scope);
        assert_eq!(saved.rooms["Local name"].direct.len(), 1);
        assert_eq!(saved.rooms["Local name"].log.len(), 1);
        let live = state.live.get_mut(&id).unwrap();
        let r = state.local.rooms.get_mut("Local name").unwrap();
        r.manage(live, TeamChange::Role { id: b.clone(), comment: true }, 7).unwrap();
        assert!(r.receive(&b, comment, None, 8).unwrap());
        assert!(live.online(&b, 8));
        r.remove(live, &b).unwrap();
        assert!(!live.online(&b, 8));
        assert!(state.handle(&b, sync(&id, vec![]), 9, &path).is_err());
        assert!(state.handle(&b, deliver(), 9, &path).is_err());
    }

    #[test]
    fn invitations_expire_and_private_activity_does_not_show_in_presence() {
        let (a, b) = (key(), key());
        let mut host = Room::create("P", &a, "Alpha").unwrap();
        let mut live = Live::default();
        let code = host.manage(&mut live, TeamChange::Invite { comment: true }, 0).unwrap().unwrap();
        let (_, secret) = Room::join("P", &b, "Beta", &code).unwrap().waiting.unwrap();
        assert!(live.knock(&b, &secret, "Beta", 600_001).is_err());
        live.focus = Some((1, TeamPresence { looking: Some(TeamTopic::Direct { to: b }), typing: true }));
        assert_eq!(live.presence(2), TeamPresence::default());
    }

    #[test]
    fn loopback_only_speaks_project_messages() {
        use std::net::{TcpListener, TcpStream};
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let wire = Wire::tcp(socket.accept().unwrap().0).unwrap();
            serve_wire(wire, |req| {
                assert!(matches!(req, ProjectRequest::Sync { .. }));
                Ok(ProjectReply::Waiting)
            }).unwrap();
        });
        let mut client = TcpStream::connect(addr).unwrap();
        send(&mut client, &sync("sample", vec![])).unwrap();
        assert!(matches!(receive::<ProjectReply>(&mut BufReader::new(client)).unwrap(), ProjectReply::Waiting));
        handle.join().unwrap();
        assert!(receive::<ProjectRequest>(&mut std::io::Cursor::new(b"{\"Request\":{\"method\":\"session-send\"}}\n")).is_err());
    }
}
