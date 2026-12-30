//! Project connections. One endpoint separate from personal links, one authenticated peer per
//! wire. The server starts it only for someone who joins or creates a project. The creator
//! manages membership. In opt-in offline teams (mesh.rs) everyone can carry public posts.
//! Transcripts and DMs always travel directly between participants.

pub mod botasks;
pub mod cards;
pub mod copies;
pub mod dashboards;
pub mod drafts;
pub mod files;
pub mod links;
mod mesh;
mod people;
pub mod requests;
mod computers;
pub(crate) use computers::computer_link;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use anyhow::{anyhow, bail, ensure, Result};
use serde::{de::DeserializeOwned, Serialize};
use codealong_peer::sharing::*;
use codealong_peer::wire::Wire;
use crate::{config, devicekey, engine::Handle, irohnet::Iroh, peerproto, store, util::now_ms};
use super::{team::*, PublishOptions};

const BATCH: usize = 32;
const MAX: usize = 8 * 1024 * 1024;
/// The biggest picture sent or taken for a session: an emblem's is 64 pixels square, a bot's face 256.
const PICTURE_MAX: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(12);
static SERVER: OnceLock<Arc<Service>> = OnceLock::new();
static START: Mutex<Option<(i64, String)>> = Mutex::new(None);

#[derive(Default)]
struct State {
    local: Local,
    live: BTreeMap<String, Live>,
    /// What this computer's bots have been asked by their teams (botasks.rs), once read.
    asks: Option<botasks::Asks>,
    /// The teammates' questions the board has shown on their PRs (requests.rs `answered_since`).
    shown: requests::Shown,
    /// The dashboards shared with these teams, from here and by teammates (dashboards.rs).
    dashboards: dashboards::Shares,
    /// The questions your reply to is on its way to GitHub (drafts.rs `reply`).
    posting: BTreeSet<String>,
}

struct Service {
    engine: Handle,
    net: Iroh,
    secret: iroh::SecretKey,
    worker: OnceLock<std::thread::Thread>,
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

pub fn resume(engine: Handle, peers: crate::peers::Peers) {
    if !crate::os::in_tests() { computers::start(engine.clone(), peers); }
    if path().exists() && !crate::os::in_tests() {
        std::thread::spawn(move || {
            if let Err(e) = service(&engine, false) {
                eprintln!("Project sharing: {e:#}");
            }
        });
    }
}

fn service(engine: &Handle, create: bool) -> Result<Option<Arc<Service>>> {
    if let Some(s) = SERVER.get() { return Ok(Some(s.clone())); }
    if !create && !path().exists() { return Ok(None); }
    // A slow or unavailable login keychain must not serialize every open window.
    let mut last = START.try_lock().map_err(|_| anyhow!("Project sharing is starting."))?;
    if let Some(s) = SERVER.get() { return Ok(Some(s.clone())); }
    if let Some((until, error)) = &*last {
        if now_ms() < *until { bail!("{error}"); }
    }
    match start_service(engine, create) {
        Ok(s) => {
            *last = None;
            if let Some(server) = &s { let _ = SERVER.set(server.clone()); }
            Ok(s)
        }
        Err(err) => {
            *last = Some((now_ms() + 30_000, err.to_string()));
            Err(err)
        }
    }
}

fn start_service(engine: &Handle, create: bool) -> Result<Option<Arc<Service>>> {
    let path = path();
    let mut local = store::read::<Local>(&path, "shared projects")?.unwrap_or_default();
    if !create && local.rooms.is_empty() && local.departures.is_empty() { return Ok(None); }
    ensure!(!crate::os::in_tests(), "Project networking is disabled in tests.");
    let key = devicekey::project_key(local.me.is_empty())?;
    let me = peerproto::key_hex(&key.public());
    ensure!(local.me.is_empty() || local.me == me, "The project key changed.");
    local.me = me;
    // Recover the admission ids of pre-identity teams without changing their
    // signed policy. The original host assigns ids to hosted teams at first sync.
    for r in local.rooms.values_mut() { r.grant_admissions(); }
    let shares = dashboards::Shares::load(&path);
    let s = Arc::new(Service {
        engine: engine.clone(), path, secret: key.clone(), worker: OnceLock::new(), net: Iroh::for_projects(key)?,
        state: Mutex::new(State { local, dashboards: shares, ..State::default() }),
    });
    let accept = s.clone();
    std::thread::Builder::new().name("project-listener".into()).spawn(move || accept.listen())?;
    let send = s.clone();
    std::thread::Builder::new().name("project-sync".into()).spawn(move || send.tick())?;
    Ok(Some(s))
}

fn started(engine: &Handle) -> Result<Arc<Service>> {
    service(engine, false)?.ok_or_else(|| anyhow!("Choose a shared project."))
}

// Called with the identity cache locked. A new room cannot enroll with
// the old seed between this check and installation of the replacement.
pub(super) fn has_memberships() -> Result<bool> {
    let active = |local: &Local| local.rooms.values().any(|r| r.computers.parent.is_none() && !r.revoked);
    if let Some(s) = SERVER.get() { return Ok(active(&s.lock().local)); }
    let _start = START.lock().unwrap();
    if let Some(s) = SERVER.get() { return Ok(active(&s.lock().local)); }
    Ok(store::read::<Local>(&path(), "shared projects")?.as_ref().is_some_and(active))
}

pub fn counts(engine: &Handle) -> Result<BTreeMap<String, usize>> {
    let Some(s) = service(engine, false)? else { return Ok(BTreeMap::new()) };
    let st = s.lock();
    let now = now_ms();
    Ok(st.local.rooms.iter().map(|(name, room)| {
        (name.clone(), room.badge(&st.local.me, st.live.get(&room.id), now))
    }).collect())
}

// No message history, local board projection or presence updates for the Sessions list.
pub fn sessions(engine: &Handle, project: Option<&str>) -> Result<Vec<TeamSessions>> {
    Ok(service(engine, false)?.map(|s| listed(&s, project)).unwrap_or_default())
}

/// `sessions` of the service already running, and none without one: for what looks by itself
/// again and again, which starting it would have wait on the login keychain each time, or run
/// beside the server (a snapshot), where two would answer to one key.
pub fn running_sessions() -> Vec<TeamSessions> {
    SERVER.get().map(|s| listed(s, None)).unwrap_or_default()
}

fn listed(s: &Service, project: Option<&str>) -> Vec<TeamSessions> {
    let st = s.lock();
    let now = now_ms();
    let empty = Live::default();
    st.local.rooms.iter().filter(|(name, _)| project.is_none_or(|p| p == *name))
        .flat_map(|(name, r)| r.sessions(name, &st.local.me, st.live.get(&r.id).unwrap_or(&empty), now)).collect()
}

pub fn view(engine: &Handle, project: &str, expected: Option<&str>, presence: Option<TeamPresence>) -> Result<Option<TeamView>> {
    let Some(s) = service(engine, false)? else { return Ok(None) };
    let now = now_ms();
    let mut state = s.lock();
    let State { local, live, .. } = &mut *state;
    let Some(r) = local.rooms.get(project) else { return Ok(None) };
    let l = live.entry(r.id.clone()).or_default();
    // A project can be rejoined to another team while a window is still on
    // the old conversation. Refresh that window without announcing the old topic.
    if let Some(p) = presence.filter(|_| local.check_room(project, expected).is_ok()) { l.focus = Some((now, p)); }
    let mut view = r.view(&local.me, l, now);
    if r.member(&local.me).is_ok() {
        view.contacts = local.contacts(r);
        let cfg = config::current()?;
        let board = engine.board();
        view.asking_suggested = r.asking_suggested(&board.team_files);
        view.boundaries = cfg.boundaries.iter().map(|b| TeamBoundary {
            name: b.name.trim().to_string(),
            shared: b.share_teams.iter().any(|p| p.trim() == project),
        }).collect();
        let own = r.publication.project_view(&cfg, &board);
        view.local_keys = own.keys;
        view.active.retain(|a| a.member != local.me);
        view.active.push(TeamActivity { member: local.me.clone(), feed: own.feed, presence: r.presence(l, now) });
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

pub fn change(engine: &Handle, project: &str, expected: Option<String>, change: TeamChange) -> Result<Option<String>> {
    let cfg = config::current()?;
    let creating = matches!(change, TeamChange::Create { .. } | TeamChange::CreateReplicated { .. } | TeamChange::Join { .. });
    if creating {
        ensure!(super::configured(&cfg, &engine.board(), project), "Pick a configured project first.");
    }
    let targeted = matches!(&change, TeamChange::Join { code, .. } if code.trim().split('.').count() == 5);
    let keys = targeted.then(|| super::account::keys(false)).transpose()?;
    let s = service(engine, creating)?.ok_or_else(|| anyhow!("No shared projects."))?;
    let mut state = s.lock();
    if !creating { state.local.check_room(project, expected.as_deref())?; }
    let mut local = state.local.clone();
    let me = local.me.clone();
    let now = now_ms();
    let mut result = None;
    let mut departure = None;
    let setup = |r: &mut Room, computers: Option<bool>, sessions: Option<bool>| -> Result<()> {
        r.computers.include = computers.unwrap_or(false);
        // An older client or a linked computer never consents by omission.
        if sessions == Some(true) {
            r.publication = r.publication.sessions(&cfg, &engine.board())?;
        }
        Ok(())
    };
    match change {
        TeamChange::Create { name, computers, sessions } => {
            let mut r = Room::create(project, &me, &name)?;
            setup(&mut r, computers, sessions)?;
            r.issue(&s.secret)?;
            local.add(project, r)?;
        }
        TeamChange::CreateReplicated { name, computers, sessions } => {
            let mut r = Room::create(project, &me, &name)?;
            setup(&mut r, computers, sessions)?;
            r.history = Some(Default::default());
            r.issue(&s.secret)?;
            local.add(project, r)?;
        }
        TeamChange::Join { name, code, computers, sessions } => {
            let mut r = local.join_team(project, &name, &code, keys.as_ref())?;
            setup(&mut r, computers, sessions)?;
            local.add(project, r)?;
        }
        TeamChange::Leave => {
            if let Some(r) = local.rooms.get(project) { state.live.remove(&r.id); }
            departure = local.leave(project, &s.secret)?;
        }
        action => {
            let r = local.rooms.get_mut(project).ok_or_else(|| anyhow!("Unknown project."))?;
            r.member(&me)?;
            let mut live = state.live.get(&r.id).cloned().unwrap_or_default();
            match action {
                TeamChange::IncludeComputers { enabled } => {
                    ensure!(r.computers.parent.is_none() && r.person_id(&me) == me, "Use your original computer.");
                    if r.host == me && r.history.is_none() { r.host_admissions(); }
                    r.computers.set_enabled(enabled);
                    if !enabled { live.desktop_names.clear(); }
                    live.computer_error = None;
                }
                TeamChange::Todo { id, edit, mention } => {
                    result = Some(r.edit_todo(&me, &s.secret, id, edit, mention.unwrap_or_default(), now)?);
                }
                TeamChange::Seen { ids } => r.mark_seen(ids),
                TeamChange::Dashboard { id, shared } => {
                    if shared { r.share_dashboard(&cfg, project, crate::dashboards::get(&id)?)?; } else { r.dashboards.remove(&id); }
                    // Read again by the next tick, which says what's shared from now on.
                    state.dashboards.again();
                }
                TeamChange::Publish { options, scope } => {
                    if options.activity {
                        let p = r.publication.preview(&cfg, &engine.board(), options)?;
                        ensure!(p.scope() == scope, "The list of repos changed. Check the preview again.");
                        r.publication = p;
                    } else {
                        r.share_nothing();
                        state.dashboards.again();
                    }
                    // Invalidate the previous selection in the same durable write. A racing
                    // sync must not republish it after the user has withdrawn consent.
                    if let Some(h) = &mut r.history { h.publish(&r.id, &s.secret, ProjectFeed::default())?; }
                }
                TeamChange::Post { post } => r.write(&me, &s.secret, post, now)?,
                TeamChange::InvitePerson { comment, source, alias } => {
                    result = Some(state.local.invite_contact(r, &mut live, now, source, alias, comment)?);
                }
                TeamChange::DirectAll { person, recipients, post } => r.direct_all(&me, &person, &recipients, post, now)?,
                TeamChange::Direct { person, post } => r.direct_to(&me, &person, post, now)?,
                link @ (TeamChange::RequestIdentity { .. } | TeamChange::ConfirmIdentity { .. } | TeamChange::UnlinkIdentity { .. }) => {
                    result = r.link_identity(&s.secret, link)?;
                }
                admin => {
                    ensure!(r.host == me, "Only the project creator can make that change.");
                    result = r.manage(&mut live, admin, now)?;
                    r.issue(&s.secret)?;
                }
            }
            r.guard_recipients(&state.local.rooms[project], &mut live, now);
            if r.history.is_some() { live.synced.clear(); }
            let id = r.id.clone();
            local.save(&s.path)?;
            state.local = local;
            state.live.insert(id, live);
            s.prompt();
            return Ok(result);
        }
    }
    local.save(&s.path)?;
    state.local = local;
    drop(state);
    s.prompt();
    if let Some(r) = departure {
        std::thread::spawn(move || { let _ = s.ask(&r.host, ProjectRequest::Leave { room: r.id }); });
    }
    Ok(result)
}

/// A teammate's session's conversation by the key a window lists it by (teamlanes.rs), in the
/// project whose team has that room.
pub fn page_by_key(engine: &Handle, key: &super::teamlanes::Key, before: Option<u64>) -> Result<SharedPage> {
    let project = {
        let s = started(engine)?;
        let state = s.lock();
        state.local.rooms.iter().find(|(_, r)| r.id == key.room).map(|(name, _)| name.clone()).ok_or_else(|| anyhow!("No shared project."))?
    };
    page(engine, &project, &key.owner, &key.id, before)
}

fn page(engine: &Handle, project: &str, member: &str, session: &str, before: Option<u64>) -> Result<SharedPage> {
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

/// The service, to ask the computer that shares a teammate's session for what it shows. One that
/// isn't connected isn't tried: a list or a conversation would wait on it, a picture at a time.
fn online(engine: &Handle, key: &super::teamlanes::Key) -> Result<Arc<Service>> {
    let s = started(engine)?;
    ensure!(listed(&s, None).iter().any(|f| f.room == key.room && f.owner == key.owner && !f.offline), "Their computer is offline.");
    Ok(s)
}

/// The picture beside a teammate's session.
pub fn picture(engine: &Handle, key: &super::teamlanes::Key) -> Result<codealong_peer::api::Image> {
    match online(engine, key)?.ask(&key.owner, ProjectRequest::Picture { room: key.room.clone(), session: key.id.clone() })? {
        ProjectReply::Picture(image) if image.data.len() <= PICTURE_MAX * 4 / 3 + 4 => Ok(image),
        _ => bail!("Picture unavailable."),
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

    /// A session's picture for a member (`Publication::picture`): the name it's kept under comes from
    /// the board here, never from who asks.
    fn picture(&self, actor: &str, id: &str, session: &str) -> Result<codealong_peer::api::Image> {
        let p = {
            let mut state = self.lock();
            let (_, r, _) = state.lookup(id, actor)?;
            r.publication.clone()
        };
        let name = p.picture(config::current()?.as_ref(), &self.engine.board(), session).ok_or_else(|| anyhow!("Picture unavailable."))?;
        crate::actions::kept_picture(&format!("{}{name}", crate::attachments::IMAGES), PICTURE_MAX).map_err(|e| anyhow!(e))
    }

    fn answer(&self, actor: &str, request: ProjectRequest) -> Result<ProjectReply> {
        if let Err(e) = self.witness_claim(actor, &request) {
            // Identity is optional. A bad or stale claim must never prevent
            // a membership refresh, withdrawal or unrelated public message.
            eprintln!("Project identity: {e}");
        }
        if let ProjectRequest::Join { room, computers: Some(list), .. } = request {
            return self.set_computers(&room, actor, list).map(ProjectReply::Computers);
        }
        if let ProjectRequest::Exchange { room, update } = request {
            return Ok(self.lock().answer_exchange(actor, &room, *update, &self.path).unwrap_or(ProjectReply::Retry));
        }
        if let ProjectRequest::Depart { room, stream, clear } = request {
            let answer = self.lock().withdraw(actor, &room, &stream, *clear, &self.secret, &self.path);
            self.prompt();
            return Ok(answer.unwrap_or(ProjectReply::Retry));
        }
        if let ProjectRequest::Read { room, session, before } = request {
            return Ok(ProjectReply::Page(self.read(actor, &room, &session, before)?));
        }
        if let ProjectRequest::Dashboard { room, id } = request {
            return self.lock().dashboard_page(actor, &room, &id).map(ProjectReply::Dashboard);
        }
        if let ProjectRequest::Picture { room, session } = request {
            return Ok(ProjectReply::Picture(self.picture(actor, &room, &session)?));
        }
        if let ProjectRequest::Files { room, session, ask } = request {
            return Ok(ProjectReply::Files(Box::new(self.files(actor, &room, &session, ask)?)));
        }
        let mut state = self.lock();
        // Only an actual refusal can end membership. A retryable error (for instance,
        // failing to save a batch) must never revoke access or discard queued messages.
        let admitted = match &request {
            ProjectRequest::Sync { room, .. } => state.local.rooms.values().any(|r| {
                r.id == *room && r.host == state.local.me && r.member(actor).is_ok()
            }),
            _ => false,
        };
        match state.handle(actor, request, now_ms(), &self.path) {
            Err(_) if admitted => Ok(ProjectReply::Retry),
            answer => answer,
        }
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
            ProjectRequest::Enroll { room, .. } | ProjectRequest::Join { room, .. } | ProjectRequest::Sync { room, .. } | ProjectRequest::Leave { room }
                | ProjectRequest::Deliver { room, .. } => room.clone(),
            ProjectRequest::Exchange { .. } | ProjectRequest::Depart { .. } | ProjectRequest::Read { .. } | ProjectRequest::Dashboard { .. } | ProjectRequest::Picture { .. } | ProjectRequest::Files { .. } => bail!("Not a hosted request."),
        };
        let mut next = self.local.clone();
        let me = &next.me;
        let (project, r) = next.rooms.iter_mut().find(|(_, r)| r.id == id).ok_or_else(|| anyhow!("Unknown project."))?;
        ensure!(me != actor, "Wrong identity.");
        let l = self.live.entry(id).or_default();
        l.pending.retain(|(_, until)| now < *until);
        let replicated = matches!(request, ProjectRequest::Enroll { .. });
        if let ProjectRequest::Join { secret, name, .. } | ProjectRequest::Enroll { secret, name, .. } = request {
            ensure!(r.history.is_some() == replicated, "Incompatible team protocol.");
            ensure!(r.host == *me, "Only the creator handles invitations.");
            if r.member(actor).is_err() {
                return Ok(match l.knock(actor, &secret, &name, now) {
                    Ok(()) => ProjectReply::Waiting,
                    Err(_) if l.declined.get(actor).is_some_and(|until| now < *until) => ProjectReply::Denied,
                    Err(_) => ProjectReply::Expired,
                });
            }
            if let Some(h) = &r.history {
                return Ok(ProjectReply::Approved(Box::new(h.policy.clone().ok_or_else(|| anyhow!("No policy."))?)));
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
            ProjectRequest::Leave { .. } if r.host == *me && r.history.is_none() => {
                r.remove(l, actor)?;
                changed = true;
                ProjectReply::Delivered
            }
            ProjectRequest::Sync { presence, feed, known, posts, after, identity, accepts_identities, people, .. } if r.host == *me && r.history.is_none() => {
                changed |= r.host_admissions();
                if let Some(profile) = identity {
                    ensure!(profile.proof.author == actor, "Wrong computer.");
                    changed |= r.install_identity(profile)?;
                }
                ensure!(posts.len() <= BATCH && after <= r.log.len(), "Invalid update.");
                ensure!(!matches!(presence.looking, Some(TeamTopic::Direct { .. })), "Private conversation.");
                let mut presence = presence;
                botasks::tidy(&mut presence);
                let mut rejected = vec![];
                for m in posts {
                    let id = m.id.clone();
                    match r.receive(actor, m, None, now) {
                        Ok(new) => changed |= new,
                        Err(_) => rejected.push(id),
                    }
                }
                if let Some(feed) = &feed {
                    ensure!(serde_json::to_vec(feed)?.len() <= 384 * 1024, "Project too large.");
                }
                let old = l.present.remove(actor);
                let need_feed = old.is_none() && feed.is_none();
                let feed = feed.or_else(|| old.map(|(_, a)| a.feed)).unwrap_or_default();
                l.present.insert(actor.into(), (now, TeamActivity { member: actor.into(), presence, feed }));
                let all = l.activity(now);
                let version = digest(&all);
                ProjectReply::Synced {
                    people: r.people_after(people),
                    identities: accepts_identities.then(|| r.identities.clone()),
                    members: r.members.clone(), channels: r.channels.clone(), active: (version != known).then_some(all), version,
                    messages: r.log.iter().skip(after).take(BATCH).cloned().collect(), rejected, need_feed,
                }
            }
            _ => bail!("Not a project request."),
        };
        if changed {
            r.guard_recipients(&self.local.rooms[project], l, now);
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
            ProjectReply::Approved(p) if r.waiting.is_some() => {
                changed = r.accept_policy(&next.me, *p)?;
                ensure!(!r.revoked, "Missing project membership.");
            }
            ProjectReply::Expired if r.waiting.is_some() => l.expired = true,
            ProjectReply::Delivered if r.waiting.is_some() && r.history.is_none() => {
                r.waiting = None;
                changed = true;
            }
            ProjectReply::Retry => bail!("The host couldn't sync this project. Retrying."),
            ProjectReply::Denied => {
                r.revoked = true;
                r.waiting = None;
                r.outbox.clear();
                l.present.clear();
                changed = true;
            }
            ProjectReply::Synced { members, channels, active, version, messages, rejected, need_feed, identities, people } if r.history.is_none() => {
                ensure!(members.iter().any(|m| m.id == next.me) && members.iter().any(|m| m.id == r.host), "Invalid membership.");
                changed = r.members != members || r.channels != channels || !messages.is_empty();
                r.members = members;
                changed |= r.hosted_identities(identities)?;
                if let Some(directory) = people {
                    l.supports_people = true;
                    changed |= r.accept_people(directory)?;
                }
                r.channels = channels;
                r.log.extend(messages);
                if !rejected.is_empty() { l.refused_until = now + 60_000; }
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
            r.guard_recipients(&self.local.rooms[project], l, now);
            next.save(path)?;
            self.local = next;
        }
        l.error = None;
        Ok(())
    }
}

impl Service {
    fn tick(self: Arc<Self>) {
        let _ = self.worker.set(std::thread::current());
        let busy = Arc::new(Mutex::new(BTreeSet::new()));
        let mut next_departure = BTreeMap::new();
        loop {
            self.retry_departures(&mut next_departure);
            let projects = {
                let state = self.lock();
                let now = now_ms();
                state.local.rooms.iter().filter(|(_, r)| !r.revoked &&
                    !state.live.get(&r.id).is_some_and(|l| l.expired || l.retry.is_waiting(now)))
                    .map(|(p, r)| (p.clone(), r.id.clone())).collect::<Vec<_>>()
            };
            for (project, room) in projects {
                if !busy.lock().unwrap().insert(room.clone()) { continue; }
                let (s, busy) = (self.clone(), busy.clone());
                std::thread::spawn(move || {
                    let result = s.sync(&project, &room);
                    if let Some(live) = s.lock().live.get_mut(&room) {
                        match result {
                            Ok(()) => live.retry.reset(),
                            Err(e) => live.retry_after(now_ms(), e.to_string()),
                        }
                    }
                    busy.lock().unwrap().remove(&room);
                });
            }
            self.keep_copies();
            self.bot_asks();
            self.team_asks();
            self.team_answers();
            self.team_dashboards();
            std::thread::park_timeout(Duration::from_secs(2));
        }
    }

    fn activity(&self, publication: &super::Publication) -> Result<(ProjectFeed, bool)> {
        let feed = publication.project_view(config::current()?.as_ref(), &self.engine.board()).feed;
        // Clear any previous feed when it grows too big. Keep discussion working.
        let oversized = serde_json::to_vec(&feed)?.len() > 384 * 1024;
        Ok((if oversized { ProjectFeed::default() } else { feed }, oversized))
    }

    fn sync(self: &Arc<Self>, project: &str, room: &str) -> Result<()> {
        self.sync_after_identity(project, room, self.prepare_person(project, room))
    }

    fn sync_after_identity(self: &Arc<Self>, project: &str, room: &str, identity: Result<()>) -> Result<()> {
        let (me, r, presence, known, sent) = {
            let mut state = self.lock();
            let State { local, live, .. } = &mut *state;
            let r = local.rooms.get(project).filter(|r| r.id == room).ok_or_else(|| anyhow!("Project closed."))?;
            let l = live.entry(r.id.clone()).or_default();
            l.person_result(identity);
            if r.history.is_some() && r.waiting.is_none() {
                let publication = r.publication.clone();
                drop(state);
                let (feed, oversized) = self.activity(&publication)?;
                return self.sync_replicated(project, room, &publication, feed, oversized);
            }
            (local.me.clone(), r.clone(), r.presence(l, now_ms()), l.version.clone(), l.sent.clone())
        };
        if let Some((name, secret)) = r.waiting {
            let req = if r.history.is_some() { ProjectRequest::Enroll { room: room.into(), name, secret } }
                else { ProjectRequest::Join { room: room.into(), name, secret, computers: None } };
            let answer = self.ask(&r.host, req)?;
            return self.lock().update(project, room, answer, &[], String::new(), &self.path);
        }
        let (feed, oversized) = self.activity(&r.publication)?;
        if r.host == me {
            let mut state = self.lock();
            let live = state.live.entry(room.into()).or_default();
            live.present.insert(me.clone(), (now_ms(), TeamActivity { member: me.clone(), presence, feed }));
            live.error = None;
        } else {
            let hash = digest(&feed);
            let posts: Vec<_> = r.outbox.iter().filter(|m| !matches!(m.post.topic, TeamTopic::Direct { .. })).take(BATCH).cloned().collect();
            let claim = self.lock().live.get(room).filter(|l| l.supports_people || r.people.is_some()).and_then(|l| l.claim.clone());
            let req = ProjectRequest::Sync { room: room.into(), people: Some(r.people_version()), claim, presence, feed: (sent != hash).then_some(feed), known, posts: posts.clone(),
                after: r.log.len(), identity: r.identities.profiles.get(&me).cloned(), accepts_identities: true };
            let answer = self.ask(&r.host, req)?;
            self.lock().update(project, room, answer, &posts, hash, &self.path)?;
        }
        self.deliver(project, room)?;
        if oversized {
            if let Some(l) = self.lock().live.get_mut(room) {
                l.error = Some("Activity is too large to share. Try hiding titles or todos.".into());
            }
        }
        Ok(())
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
            for delivered in messages {
                if let Some(i) = r.outbox.iter().position(|m| m == &delivered) {
                    r.outbox.remove(i);
                    r.direct.push(delivered);
                }
            }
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

    pub(super) fn post(actor: &str, topic: TeamTopic) -> TeamMessage {
        TeamMessage { id: peerproto::nonce(), author: actor.into(), at: 1, post: TeamPost {
            topic, body: "Please check the plan".into(), anchor: None, reply: None, mention: vec![], link: None, action: PostAction::Discuss, carries: None,
        } }
    }

    fn sync(room: &str, posts: Vec<TeamMessage>) -> ProjectRequest {
        ProjectRequest::Sync { room: room.into(), people: None, claim: None, presence: Default::default(), feed: Some(Default::default()), known: String::new(), posts, after: 0, identity: None, accepts_identities: true }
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
        let join = || ProjectRequest::Join { computers: None, room: id.clone(), secret: secret.clone(), name: "Two".into() };
        state.local.me = a.clone();
        state.local.add("Local name", r).unwrap();
        assert!(state.local.check_room("Local name", Some(&id)).is_ok());
        assert!(state.local.check_room("Local name", Some("previous team")).is_err());
        assert!(state.local.check_room("Local name", None).is_err());
        let dir = scratch("team");
        let path = dir.join("sharing.json");
        assert!(matches!(state.handle(&b, join(), 1, &path).unwrap(), ProjectReply::Waiting));
        assert!(matches!(state.handle(&c, join(), 2, &path).unwrap(), ProjectReply::Expired));
        assert!(state.handle(&b, sync(&id, vec![]), 2, &path).is_err());
        let live = state.live.get_mut(&id).unwrap();
        let r = state.local.rooms.get_mut("Local name").unwrap();
        r.manage(live, TeamChange::Admit { id: b.clone(), allow: true, computers: None }, 3).unwrap();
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
        live.focus = Some((1, TeamPresence { looking: Some(TeamTopic::Direct { to: b }), typing: true, ..Default::default() }));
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
    #[test]
    fn temporary_host_errors_do_not_erase_a_membership_or_outbox() {
        let (a, b) = (key(), key());
        let mut r = Room::create("Alpha", &a, "One").unwrap();
        let id = r.id.clone();
        r.members.push(ProjectMember { id: b.clone(), name: "Two".into(), comment: true });
        let mut client = State::default();
        client.local.me = b.clone();
        r.post(&b, post(&b, TeamTopic::Channel { name: "general".into() }).post, 0).unwrap();
        client.local.add("Beta", r).unwrap();
        let path = scratch("retry").join("sharing.json");
        assert!(client.update("Beta", &id, ProjectReply::Retry, &[], String::new(), &path).is_err());
        assert!(!client.local.rooms["Beta"].revoked);
        assert_eq!(client.local.rooms["Beta"].outbox.len(), 1);
        client.update("Beta", &id, ProjectReply::Denied, &[], String::new(), &path).unwrap();
        assert!(client.local.rooms["Beta"].revoked);
        assert!(client.local.rooms["Beta"].outbox.is_empty());
    }

    #[test]
    fn pending_guest_has_a_full_approval_window_and_can_retry_after_a_host_restart() {
        let (a, b) = (key(), key());
        let mut host = State::default();
        host.local.me = a.clone();
        let mut room = Room::create("Home", &a, "Alex").unwrap();
        let id = room.id.clone();
        let l = host.live.entry(id.clone()).or_default();
        let code = room.manage(l, TeamChange::Invite { comment: true }, 0).unwrap().unwrap();
        let mut guest = State::default();
        guest.local.me = b.clone();
        guest.local.add("Work", Room::join("Work", &b, "Sam", &code).unwrap()).unwrap();
        let secret = guest.local.rooms["Work"].waiting.as_ref().unwrap().1.clone();
        let join = || ProjectRequest::Join { computers: None, room: id.clone(), name: "Sam".into(), secret: secret.clone() };
        host.local.add("Home", room).unwrap();
        let path = scratch("join-again").join("test.json");
        assert!(matches!(host.handle(&b, join(), 599_999, &path).unwrap(), ProjectReply::Waiting));
        assert!(matches!(host.handle(&b, join(), 800_000, &path).unwrap(), ProjectReply::Waiting));
        assert_eq!(host.live[&id].pending.len(), 1);
        host.live.clear();
        let answer = host.handle(&b, join(), 800_001, &path).unwrap();
        assert!(matches!(answer, ProjectReply::Expired));
        guest.update("Work", &id, answer, &[], String::new(), &path).unwrap();
        let r = &guest.local.rooms["Work"];
        assert!(r.waiting.is_some() && !r.revoked);
        let v = r.view(&b, &guest.live[&id], 800_002);
        assert!(v.waiting && v.error.unwrap().contains("new code"));
    }

    #[test]
    fn read_receipts_need_a_message_and_an_old_refusal_cannot_hide_a_connection_error() {
        let a = key();
        let mut r = Room::create("P", &a, "One").unwrap();
        r.post(&a, post(&a, TeamTopic::Channel { name: "general".into() }).post, 0).unwrap();
        let id = r.log[0].id.clone();
        r.mark_seen(vec!["junk".into(), id.clone()]);
        assert_eq!(r.seen, BTreeSet::from([id]));
        let mut live = Live { refused_until: 60_000, ..Default::default() };
        assert!(r.view(&a, &live, 0).error.unwrap().contains("refused"));
        assert!(r.view(&a, &live, 60_000).error.is_none());
        live.retry_after(1, "Waiting for host".into());
        assert!(live.retry.is_waiting(3_000));
        assert_eq!(r.view(&a, &live, 3_000).error.as_deref(), Some("Waiting for host"));
        live.retry_after(5_000, "Waiting".into());
        assert!(live.retry.is_waiting(12_000));
        for _ in 0..20 { live.retry_after(50_000, "Waiting".into()); }
        assert!(!live.retry.is_waiting(110_000));
    }


    // Three fresh project identities, no user keychain or real shared work. Requires the
    // public iroh discovery service. Run by hand with project_three_members -- --ignored.
    #[test]
    #[ignore]
    fn project_three_members() {
        fn service(label: &str) -> Arc<Service> {
            let key = SecretKey::generate();
            let mut state = State::default();
            state.local.me = peerproto::key_hex(&key.public());
            let s = Arc::new(Service {
                engine: Handle::over(crate::model::Board::default()),
                path: scratch(label).join("sharing.json"), secret: key.clone(), worker: OnceLock::new(), net: Iroh::for_projects(key).unwrap(),
                state: Mutex::new(state),
            });
            assert!(s.net.online(Duration::from_secs(30)));
            let listener = s.clone();
            std::thread::spawn(move || listener.listen());
            s
        }

        let (a, b, c) = (service("a"), service("b"), service("c"));
        let (host, sender, recipient) = (a.lock().local.me.clone(), b.lock().local.me.clone(), c.lock().local.me.clone());
        let project = Room::create("Host", &host, "Alex").unwrap();
        let room = project.id.clone();
        a.lock().local.add("Host", project).unwrap();
        a.apply_person("Host", &room, &crate::sharing::account::Keys::new([25;32])).unwrap();
        a.sync("Host", &room).unwrap();
        // Production ticks the host independently. Drive its presence here
        // too, so discovery of an extra network endpoint can take longer
        // than a lease without simulating a host that went to sleep.
        let sync = |guest: &Arc<Service>, name: &str| {
            a.sync("Host", &room).unwrap();
            guest.sync(name, &room).unwrap();
        };
        for (guest, person, id) in [(&b, "Sam", &sender), (&c, "Lee", &recipient)] {
            let invite = {
                let mut state = a.lock();
                let State { local, live, .. } = &mut *state;
                local.rooms.get_mut("Host").unwrap().manage(live.get_mut(&room).unwrap(), TeamChange::Invite { comment: true }, now_ms()).unwrap().unwrap()
            };
            let r = Room::join(person, id, person, &invite).unwrap();
            guest.lock().local.add(person, r).unwrap();
            sync(guest, person);
            {
                let mut state = a.lock();
                let State { local, live, .. } = &mut *state;
                local.rooms.get_mut("Host").unwrap().manage(live.get_mut(&room).unwrap(), TeamChange::Admit { id: id.clone(), allow: true, computers: Some(true) }, now_ms()).unwrap();
            }
            sync(guest, person);
            sync(guest, person);
            assert!(guest.lock().local.rooms[person].member(id).is_ok());
            let seed = if person == "Sam" { [9;32] } else { [10;32] };
            let keys = crate::sharing::account::Keys::new(seed);
            guest.apply_person(person, &room, &keys).unwrap();
            sync(guest, person);
            let alias = peerproto::key_hex(&keys.authority(&host, &room).public());
            assert_eq!(guest.lock().local.rooms[person].alias(id), Some(alias.as_str()));
            assert_eq!(a.lock().local.rooms["Host"].alias(id), Some(alias.as_str()));
            let mut original = guest.lock().local.rooms[person].clone();
            original.people = None;
            let wrong = original.claim(id, &crate::sharing::account::Keys::new([13;32])).unwrap();
            guest.lock().live.get_mut(&room).unwrap().claim = Some(wrong.clone());
            sync(guest, person);
            assert_eq!(a.lock().local.rooms["Host"].alias(id), Some(alias.as_str()));
            guest.lock().live.get_mut(&room).unwrap().claim = Some(wrong);
            a.sync("Host", &room).unwrap();
            guest.sync_after_identity(person, &room, Err(anyhow!("Locked keychain"))).unwrap();
            let st = guest.lock();
            assert!(st.live[&room].claim.is_none());
            let v = st.local.rooms[person].view(id, &st.live[&room], now_ms());
            assert!(v.online && v.error.unwrap().contains("Locked keychain"));
        }
        let code = c.lock().local.rooms.get_mut("Lee").unwrap()
            .link_identity(&c.secret, TeamChange::RequestIdentity { owner: host.clone() }).unwrap().unwrap();
        sync(&c, "Lee");
        a.lock().local.rooms.get_mut("Host").unwrap()
            .link_identity(&a.secret, TeamChange::ConfirmIdentity { device: recipient.clone(), code }).unwrap();
        {
            let mut state = b.lock();
            let r = state.local.rooms.get_mut("Sam").unwrap();
            r.post(&sender, post(&sender, TeamTopic::Channel { name: "general".into() }).post, now_ms()).unwrap();
        }
        sync(&b, "Sam");
        sync(&c, "Lee");
        {
            let mut state = b.lock();
            let r = state.local.rooms.get_mut("Sam").unwrap();
            assert_eq!(r.person_id(&recipient), host);
            r.direct_to(&sender, &host, post(&sender, TeamTopic::Direct { to: recipient }).post, now_ms()).unwrap();
        }
        sync(&b, "Sam");
        assert_eq!(a.lock().local.rooms["Host"].log.len(), 1);
        assert!(a.lock().local.rooms["Host"].direct.is_empty());
        assert!(b.lock().local.rooms["Sam"].outbox.is_empty());
        assert_eq!(b.lock().local.rooms["Sam"].direct.len(), 1);
        assert_eq!(c.lock().local.rooms["Lee"].direct.len(), 1);
        assert_eq!(c.lock().local.rooms["Lee"].log.len(), 1);
        // A member-approved computer joins this same hosted room without a
        // second invite or inheriting any of its sponsor's private messages.
        let d = service("extra");
        let extra = d.lock().local.me.clone();
        let proof = crate::sharing::computers::claim(&d.secret, &host, &room, &sender);
        {
            let mut st = b.lock();
            let r = st.local.rooms.get_mut("Sam").unwrap();
            r.computers.include = true;
            r.add_desktop(&b.secret, "desktop", proof.clone(), None).unwrap();
        }
        b.offer_project(&crate::peers::Peers::for_tests(), Some(&[("desktop".into(), "Desk".into(), false)]), "Sam").unwrap();
        sync(&b, "Sam");
        let admission = b.lock().local.rooms["Sam"].identities.admissions[&extra].clone();
        d.lock().local.accept_offer(&d.secret, "original", "Sam", &host, &room, &sender, false, Some((extra.clone(), admission))).unwrap();
        sync(&d, "Sam");
        sync(&d, "Sam");
        let (request, _) = d.lock().local.rooms.get_mut("Sam").unwrap().request_link(&d.secret).unwrap();
        b.lock().local.rooms.get_mut("Sam").unwrap().add_desktop(&b.secret, "desktop", proof, request).unwrap();
        sync(&d, "Sam");
        sync(&b, "Sam");
        sync(&d, "Sam");
        assert_eq!(a.lock().local.rooms["Host"].person_id(&extra), sender);
        assert_eq!(d.lock().local.rooms["Sam"].log.len(), 1);
        assert!(d.lock().local.rooms["Sam"].direct.is_empty());
        for s in [&a, &b, &c, &d] { s.net.close(); }
    }

}
