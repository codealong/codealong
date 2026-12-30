//! One shared project can sit over differently named local projects. The creator holds the
//! roster and orders posts for hosted teams. Private mail is delivered peer to peer.
//! Only members can publish work. Joining alone never publishes the joiner's local work.
//! Offline teams can also persist explicitly shared activity. Never persist a transcript.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use codealong_peer::sharing::*;
use crate::{peerproto, store};
use super::{Publication, PublishOptions};

pub(super) const LEASE: i64 = 15_000;
const INVITE: i64 = 600_000;
const APPROVAL: i64 = 30 * 60_000;
pub(super) const LIMIT: usize = 16;

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamChange {
    Todo { id: Option<String>, edit: super::tasks::TeamTodoEdit, #[cfg_attr(feature = "ts-bindings", ts(optional))] mention: Option<Vec<String>> },
    Create { name: String, #[cfg_attr(feature = "ts-bindings", ts(optional))] computers: Option<bool>, #[cfg_attr(feature = "ts-bindings", ts(optional))] sessions: Option<bool> },
    CreateReplicated { name: String, #[cfg_attr(feature = "ts-bindings", ts(optional))] computers: Option<bool>, #[cfg_attr(feature = "ts-bindings", ts(optional))] sessions: Option<bool> },
    Join { name: String, code: String, #[cfg_attr(feature = "ts-bindings", ts(optional))] computers: Option<bool>, #[cfg_attr(feature = "ts-bindings", ts(optional))] sessions: Option<bool> },
    IncludeComputers { enabled: bool },
    AllowComputers { id: String },
    Invite { comment: bool },
    InvitePerson { comment: bool, source: String, alias: String },
    DirectAll { person: String, recipients: BTreeMap<String, String>, post: TeamPost },
    RequestIdentity { owner: String },
    ConfirmIdentity { device: String, code: String },
    UnlinkIdentity { device: String },
    Direct { person: String, post: TeamPost },
    Admit { id: String, allow: bool, #[cfg_attr(feature = "ts-bindings", ts(optional))] computers: Option<bool> },
    Remove { id: String },
    Role { id: String, comment: bool },
    Publish { options: PublishOptions, scope: String },
    Channel { name: String },
    Post { post: TeamPost },
    Seen { ids: Vec<String> },
    /// Shares a dashboard of the project's with the team, by its own id, or no longer does
    /// (network/dashboards.rs).
    Dashboard { id: String, shared: bool },
    Leave,
}

/// One publisher on the Sessions page. Keep the device for opening a
/// discussion and the person for filtering all of their machines together.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamSessions {
    pub project: String,
    pub room: String,
    pub owner: String,
    pub person: String,
    pub name: String,
    pub offline: bool,
    pub worktrees: Vec<SharedWorktree>,
    /// The PRs its sessions worked on, as it says (`ProjectFeed::prs`).
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub prs: Option<Vec<SharedWork>>,
}

/// Only this projection may go to an agent. Leave out membership keys,
/// machine ids, resource handles, discussion, presence and conversation access.
/// Its `id` tells one row from another between two looks (changes.rs) and opens nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamSessionSummary {
    pub id: String,
    pub project: String,
    pub person: String,
    pub repo: String,
    pub branch: Option<String>,
    pub pr: Option<u64>,
    pub title: Option<String>,
    pub status: crate::model::Status,
    pub last_activity: i64,
    pub offline: bool,
}

pub fn summaries(feeds: Vec<TeamSessions>) -> Vec<TeamSessionSummary> {
    let mut rows = vec![];
    for publisher in feeds {
        let mut seen = BTreeSet::new();
        for lane in publisher.worktrees {
            for session in lane.sessions {
                let id = super::teamlanes::Key { room: publisher.room.clone(), owner: publisher.owner.clone(), id: session.id.clone() }.told();
                if !seen.insert(session.id) { continue; }
                rows.push(TeamSessionSummary {
                    id,
                    project: publisher.project.clone(), person: publisher.name.clone(),
                    repo: lane.repo.clone(), branch: lane.branch.clone(), pr: lane.pr.as_ref().map(|p| p.number),
                    title: session.title, status: session.status, last_activity: session.at, offline: publisher.offline,
                });
            }
        }
    }
    rows
}

/// A configured boundary on this computer, and whether its `share_teams` allows this project's team.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamBoundary {
    pub name: String,
    pub shared: bool,
}

#[derive(Clone, Default, Debug, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamView {
    pub me: String,
    pub host: String,
    pub room: String,
    pub waiting: bool,
    pub online: bool,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub replicated: bool,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub cached: Vec<TeamActivity>,
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub identity: Option<super::identity::IdentityView>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub include_computers: bool,
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub joined_from: Option<String>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub automatic: BTreeMap<String, String>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub sponsors: Vec<String>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub contacts: Vec<super::contacts::TeamContact>,
    pub pending: Vec<ProjectMember>,
    pub members: Vec<ProjectMember>,
    pub channels: Vec<String>,
    pub active: Vec<TeamActivity>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub todos: Vec<super::tasks::TeamTodo>,
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub todo_people: BTreeMap<String, String>,
    pub messages: Vec<TeamMessage>,
    pub queued: Vec<String>,
    pub unread: Vec<String>,
    pub options: PublishOptions,
    /// The repos shared here whose team file suggests letting agents ask teammates about their pull
    /// requests (`[team] agents_ask`).
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub asking_suggested: Vec<String>,
    /// How many dashboards this computer shares with the team, whether or not it shares its work.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub dashboards: usize,
    /// Boundaries configured on this computer, and whether each allows sharing with this project's
    /// team (`share_teams`), so Sharing can say which protected accounts open.
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub boundaries: Vec<TeamBoundary>,
    pub local_keys: BTreeMap<String, String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Room {
    pub id: String,
    pub host: String,
    pub publication: Publication,
    pub members: Vec<ProjectMember>,
    #[serde(default)]
    pub identities: replica::Directory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people: Option<Box<replica::People>>,
    #[serde(default)]
    pub computers: super::computers::Links,
    pub channels: Vec<String>,
    pub log: Vec<TeamMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<super::history::History>,
    pub direct: Vec<TeamMessage>,
    pub outbox: Vec<TeamMessage>,
    pub seen: BTreeSet<String>,
    /// The questions of teammates' agents you've answered or put away (network/requests.rs), by
    /// message: apart from `seen`, as reading one isn't answering it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub answered: BTreeSet<String>,
    /// The cards agents here sent teammates (network/cards.rs), by message, till they're answered
    /// and the session that asked is told.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent_cards: BTreeMap<String, super::network::cards::Sent>,
    /// The dashboards of the project you share with the team (network/dashboards.rs), by their own
    /// ids. Here rather than in the dashboards: leaving the team ends it, and joining again shares none.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub dashboards: BTreeSet<String>,
    /// What your bot was given of them and wrote (network/drafts.rs), by message.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub drafts: BTreeMap<String, super::network::drafts::Kept>,
    pub waiting: Option<(String, String)>,
    pub revoked: bool,
}

#[derive(Clone, Default)]
pub(super) struct Live {
    pub invitee: Option<(String, String)>,
    pub invite: Option<(String, i64, bool)>,
    pub pending: Vec<(ProjectMember, i64)>,
    pub declined: BTreeMap<String, i64>,
    pub refused_until: i64,
    pub expired: bool,
    pub retry: crate::automate::RetryBackoff,
    pub present: BTreeMap<String, (i64, TeamActivity)>,
    pub focus: Option<(i64, TeamPresence)>,
    pub version: String,
    pub sent: String,
    pub heads: BTreeMap<String, replica::Heads>,
    pub synced: BTreeMap<String, i64>,
    pub syncing: BTreeSet<String>,
    pub error: Option<String>,
    pub computer_error: Option<String>,
    pub person_error: Option<String>,
    pub removed_computer: bool,
    pub supports_people: bool,
    pub claim: Option<Box<replica::PersonClaim>>,
    pub desktop_names: BTreeMap<String, String>,
    /// This computer's bots the team may ask (network/botasks.rs `offered`), said in its presence.
    pub bots: Vec<SharedBot>,
    /// The dashboards this computer shares with the team, said there too; none until they're read
    /// (network/dashboards.rs `Service::publish_dashboards`).
    pub dashboards: Option<Vec<SharedDashboard>>,
}

impl Live {
    pub fn person_result(&mut self, result: Result<()>) {
        self.person_error = result.err().map(|e| {
            self.claim = None;
            format!("Couldn’t verify your identity. {e} Team sync is still enabled.")
        });
    }

    pub fn retry_after(&mut self, now: i64, error: String) {
        self.retry.fail(now, 4_000, Some(60_000), u32::MAX);
        self.error = Some(error);
    }

    pub fn online(&self, id: &str, now: i64) -> bool {
        self.present.get(id).is_some_and(|(at, _)| (0..LEASE).contains(&(now - at)))
    }

    /// What this computer says of itself to the team: where a window of it is looking and whether
    /// it's typing, while it is, and always the bots the team may ask here and the dashboards shared.
    pub fn presence(&self, now: i64) -> TeamPresence {
        let always = TeamPresence { bots: self.bots.clone(), dashboards: self.dashboards.clone(), ..TeamPresence::default() };
        let Some((at, focus)) = &self.focus else { return always };
        if !(0..6_000).contains(&(now - at)) || matches!(focus.looking, Some(TeamTopic::Direct { .. })) {
            return always;
        }
        TeamPresence { looking: focus.looking.clone(), typing: focus.typing, ..always }
    }

    pub fn activity(&self, now: i64) -> Vec<TeamActivity> {
        self.present.iter().filter(|(key, _)| self.online(key, now)).map(|(_, (_, a))| a.clone()).collect()
    }

    pub fn knock(&mut self, id: &str, secret: &str, name: &str, now: i64) -> Result<()> {
        if self.pending.iter().any(|(p, until)| p.id == id && now < *until) {
            return Ok(());
        }
        let (expected, until, comment) = self.invite.as_ref().ok_or_else(|| anyhow::anyhow!("Invite required."))?;
        ensure!(self.accepts_invite(expected, id, secret) && now < *until && self.pending.len() < LIMIT, "Invalid invitation.");
        // Redeeming a code near its deadline leaves a full approval window.
        self.pending.push((person(id, name, *comment)?, now + APPROVAL));
        self.declined.remove(id);
        self.invitee = None;
        self.invite = None;
        Ok(())
    }
}

/// What remains after leaving. Keep no messages, activity or invitation, only the
/// signed withdrawal and its intended recipients until membership is closed.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Departure {
    pub host: String,
    pub targets: BTreeSet<String>,
    pub stream: String,
    pub clear: replica::Activity,
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Local {
    pub me: String,
    pub rooms: BTreeMap<String, Room>,
    #[serde(default)]
    pub declined_links: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub departures: BTreeMap<String, Departure>,
}

impl Local {
    /// A second window could have left and joined a different team under this name
    /// while a message was being drafted. Never redirect that draft.
    pub fn check_room(&self, project: &str, expected: Option<&str>) -> Result<()> {
        ensure!(self.rooms.get(project).is_some_and(|r| Some(r.id.as_str()) == expected),
            "The team changed. Open the project again.");
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        store::write_private_synced(path, serde_json::to_vec(self)?)
    }

    pub fn add(&mut self, project: &str, room: Room) -> Result<()> {
        ensure!(!self.rooms.contains_key(project) && self.rooms.values().all(|r| r.id != room.id), "Already sharing this project.");
        ensure!(!self.departures.contains_key(&room.id), "Waiting for the host to confirm you left this team.");
        self.rooms.insert(project.into(), room);
        Ok(())
    }
}

fn person(id: &str, name: &str, comment: bool) -> Result<ProjectMember> {
    let name = name.trim();
    ensure!(!name.is_empty() && name.len() <= 60 && name.chars().all(|c| c.is_alphanumeric() || " -_.".contains(c)), "Use letters, numbers, spaces, dots, underscores or dashes in your name.");
    Ok(ProjectMember { id: id.into(), name: name.into(), comment })
}

pub(super) fn token(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What a team's log carries and its windows don't show or count as unread: the records todos and
/// shared bots are made of, and comments on a PR, which only a build before 2026-12-23 writes. PRs
/// are discussed on GitHub, where everyone reviewing one reads it.
fn unshown(m: &TeamMessage) -> bool {
    super::record(m) || matches!(m.post.topic, TeamTopic::Pull { .. })
}

impl Room {
    pub fn create(project: &str, me: &str, name: &str) -> Result<Self> {
        Ok(Self {
            id: peerproto::nonce(), host: me.into(), publication: Publication::new(project), members: vec![person(me, name, true)?],
            identities: Default::default(), people: None, computers: Default::default(), channels: vec!["general".into()], log: vec![], direct: vec![], outbox: vec![], answered: BTreeSet::new(), sent_cards: BTreeMap::new(), dashboards: BTreeSet::new(), drafts: BTreeMap::new(), seen: BTreeSet::new(),
            waiting: None, revoked: false, history: None,
        })
    }

    pub fn join(project: &str, me: &str, name: &str, code: &str) -> Result<Self> {
        let parts = code.trim().split('.').collect::<Vec<_>>();
        ensure!(parts.len() == 4 && matches!(parts[0], "cap1" | "cap2") && parts[1..].iter().all(|p| token(p)), "Paste a project invitation.");
        Self::connecting(project, me, name, parts[1], parts[2], parts[0] == "cap2", parts[3])
    }

    pub fn connecting(project: &str, me: &str, name: &str, host: &str, id: &str, replicated: bool, secret: &str) -> Result<Self> {
        let mut r = Self::create(project, me, name)?;
        r.host = peerproto::key_hex(&peerproto::parse_key(host)?);
        ensure!(r.host != me, "That's your own project.");
        r.id = id.into();
        r.members.clear();
        if replicated { r.history = Some(Default::default()); }
        r.waiting = Some((name.trim().into(), secret.into()));
        Ok(r)
    }

    pub fn member(&self, id: &str) -> Result<&ProjectMember> {
        self.members.iter().find(|m| m.id == id && !self.revoked).ok_or_else(|| anyhow::anyhow!("Project membership required."))
    }

    pub fn authorized(&self, me: &str, id: &str, live: &Live, now: i64) -> bool {
        self.member(me).is_ok() && self.member(id).is_ok() && (self.history.is_some() || self.host == me || live.online(&self.host, now))
    }

    pub fn remove(&mut self, live: &mut Live, id: &str) -> Result<()> {
        ensure!(id != self.host, "The creator can't be removed.");
        self.member(id)?;
        if self.computers.children.remove(id).is_some() {
            self.computers.blocked.insert(id.into());
        }
        self.computers.sponsors.remove(id);
        for child in self.computers.children_of(id) {
            self.computers.children.remove(&child);
            self.remove(live, &child)?;
        }
        self.members.retain(|m| m.id != id);
        self.identities.profiles.remove(id);
        self.identities.admissions.remove(id);
        live.present.remove(id);
        live.heads.remove(id);
        live.synced.remove(id);
        self.outbox.retain(|m| !matches!(&m.post.topic, TeamTopic::Direct { to } if to == id));
        Ok(())
    }

    pub fn manage(&mut self, live: &mut Live, change: TeamChange, now: i64) -> Result<Option<String>> {
        live.pending.retain(|(_, until)| now < *until);
        match change {
            TeamChange::Invite { comment } => {
                let secret = peerproto::nonce();
                let version = if self.history.is_some() { "cap2" } else { "cap1" };
                let code = format!("{version}.{}.{}.{secret}", self.host, self.id);
                live.invitee = None;
                live.invite = Some((secret, now + INVITE, comment));
                return Ok(Some(code));
            }
            TeamChange::Admit { id, allow, computers } => {
                let index = live.pending.iter().position(|(p, _)| p.id == id).ok_or_else(|| anyhow::anyhow!("Invitation expired."))?;
                if allow {
                    let p = &live.pending[index].0;
                    ensure!(self.members.len() < LIMIT && self.members.iter().all(|m| !m.name.eq_ignore_ascii_case(&p.name) && m.id != p.id), "Choose a different name or remove a member first.");
                    self.members.push(p.clone());
                    if computers == Some(true) { self.computers.sponsors.insert(id.clone(), Default::default()); }
                } else {
                    live.declined.retain(|_, until| *until > now);
                    live.declined.insert(id, now + APPROVAL);
                }
                live.pending.remove(index);
            }
            TeamChange::AllowComputers { id } => {
                self.member(&id)?;
                ensure!(!self.computers.children.contains_key(&id) && self.person_id(&id) == id, "Choose the person's main computer.");
                self.computers.sponsors.entry(id).or_default();
            }
            TeamChange::Role { id, comment } => {
                ensure!(id != self.host, "The creator can always comment.");
                let p = self.members.iter_mut().find(|m| m.id == id).ok_or_else(|| anyhow::anyhow!("Unknown member."))?;
                ensure!(!self.computers.children.contains_key(&id), "Change access on the person's main computer.");
                p.comment = comment;
                for computer in &mut self.members {
                    if self.computers.children.get(&computer.id) == Some(&id) { computer.comment = comment; }
                }
            }
            TeamChange::Remove { id } => self.remove(live, &id)?,
            TeamChange::Channel { name } => {
                let name = name.trim().trim_start_matches('#').to_lowercase();
                ensure!(!name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_alphanumeric() || "-_".contains(c)), "Choose a short channel name without spaces.");
                ensure!(!self.channels.contains(&name), "That channel already exists.");
                self.channels.push(name);
            }
            _ => bail!("Unknown project change."),
        }
        Ok(None)
    }

    /// Stop sharing: what this computer publishes, and its dashboards.
    pub fn share_nothing(&mut self) {
        self.publication.options = PublishOptions::default();
        self.dashboards.clear();
    }

    pub fn mark_seen(&mut self, ids: Vec<String>) {
        let ids: BTreeSet<_> = ids.into_iter().collect();
        if let Some(h) = &self.history {
            self.seen.extend(h.logs.values().flatten().map(|r| &r.message.id).filter(|k| ids.contains(*k)).cloned());
        }
        self.seen.extend(self.log.iter().chain(&self.direct)
            .filter(|m| ids.contains(&m.id)).map(|m| m.id.clone()));
    }

    // Pin the exact audience visible when the draft was composed, including
    // each admission. A new computer must never inherit an unsent draft.
    pub fn direct_all(&mut self, me: &str, person: &str, recipients: &BTreeMap<String, String>, post: TeamPost, now: i64) -> Result<()> {
        let devices = self.destinations(person);
        ensure!(!devices.is_empty() && &devices == recipients && self.person_id(me) != person &&
            matches!(&post.topic, TeamTopic::Direct { to } if to == person) && post.reply.is_none(),
            "The recipient’s computers changed. Choose them again.");
        let id = peerproto::nonce();
        let mut copies = vec![];
        for to in devices.into_keys() {
            let mut post = post.clone();
            post.topic = TeamTopic::Direct { to };
            let m = TeamMessage { id: id.clone(), at: now, author: me.into(), post };
            self.validate(me, &m, true)?;
            copies.push(m);
        }
        self.outbox.extend(copies);
        Ok(())
    }

    pub(super) fn destinations(&self, person: &str) -> BTreeMap<String, String> {
        self.members.iter().filter(|m| self.person_id(&m.id) == person)
            .filter_map(|m| Some((m.id.clone(), self.admission_key(&m.id)?))).collect()
    }

    pub fn direct_to(&mut self, me: &str, person: &str, post: TeamPost, now: i64) -> Result<()> {
        ensure!(matches!(&post.topic, TeamTopic::Direct { to } if self.person_id(to) == person && self.person_id(me) != person),
            "That computer changed. Choose the recipient again.");
        self.post(me, post, now)
    }

    pub fn post(&mut self, me: &str, post: TeamPost, now: i64) -> Result<()> {
        let m = TeamMessage { id: peerproto::nonce(), at: now, author: me.into(), post };
        let dm = matches!(m.post.topic, TeamTopic::Direct { .. });
        self.validate(me, &m, dm)?;
        if dm || self.host != me {
            self.outbox.push(m);
        } else {
            self.log.push(m);
        }
        Ok(())
    }

    pub fn write(&mut self, me: &str, key: &iroh::SecretKey, post: TeamPost, now: i64) -> Result<()> {
        ensure!(!matches!(post.topic, TeamTopic::Pull { .. }), "Comment on the PR on GitHub.");
        if self.history.is_none() || matches!(post.topic, TeamTopic::Direct { .. }) {
            return self.post(me, post, now);
        }
        // Order our own rapid posts, including across a clock correction. Another
        // writer's signed wall clock is never a clock for our subsequent posts.
        let latest = self.history.as_ref().unwrap().logs.values().filter_map(|l| l.last())
            .filter(|r| r.message.author == me || r.message.at <= now).map(|r| r.message.at).max();
        let at = latest.map_or(now, |t| now.max(t.saturating_add(1)));
        let m = TeamMessage { id: peerproto::nonce(), at, author: me.into(), post };
        self.validate(me, &m, false)?;
        self.history.as_mut().unwrap().post(&self.id, key, m)
    }

    /// The id of what this computer just wrote (`write`) in the public log.
    pub(super) fn latest_own(&self, me: &str) -> Result<String> {
        let latest = if let Some(h) = &self.history {
            h.logs.get(&h.grant(me)?.stream).and_then(|log| log.last()).map(|r| &r.message)
        } else if me == self.host { self.log.last() } else { self.outbox.last() };
        Ok(latest.ok_or_else(|| anyhow::anyhow!("Could not find what was just written."))?.id.clone())
    }

    pub fn validate_public(&self, from: &str, m: &TeamMessage) -> Result<()> {
        // A mention or session owner can have left since authorship. References
        // confer no read access. Validate against current membership at compose time.
        ensure!(m.post.mention.len() <= LIMIT && m.post.mention.iter().all(|k| token(k)), "Invalid mention.");
        let mut copy = m.clone();
        copy.post.mention.clear();
        if let TeamTopic::Session { owner, .. } = &mut copy.post.topic {
            ensure!(token(owner), "Invalid session owner.");
            *owner = from.to_string();
        }
        self.validate(from, &copy, false)
    }

    fn validate(&self, from: &str, m: &TeamMessage, dm: bool) -> Result<()> {
        let person = self.member(from)?;
        let p = &m.post;
        ensure!(token(&m.id) && m.author == from && !p.body.trim().is_empty() && p.body.len() <= 16384, "Write a message of up to 16 KB.");
        ensure!(p.mention.len() <= LIMIT && p.mention.iter().all(|k| self.member(k).is_ok()), "Mention a project member.");
        ensure!(m.post.reply.as_ref().is_none_or(|x| token(x)) && p.anchor.as_ref().is_none_or(|x| x.len() <= 128), "Invalid comment.");
        ensure!(p.action != PostAction::Resolve || p.reply.is_some(), "Choose a comment to resolve.");
        ensure!(matches!(p.topic, TeamTopic::Direct { .. }) == dm, "Wrong destination.");
        match &p.topic {
            TeamTopic::Channel { name } => ensure!(self.channels.contains(name), "Unknown channel."),
            TeamTopic::Direct { to } => ensure!(to != from && self.member(to).is_ok(), "Choose another member."),
            TeamTopic::Session { owner, id } => ensure!(person.comment && self.member(owner).is_ok() && id.len() == 32, "Comment access required."),
            TeamTopic::Pull { repo, .. } => ensure!(person.comment && !repo.is_empty() && repo.len() <= 256, "Comment access required."),
        }
        Ok(())
    }

    /// Retry after a lost acknowledgement stores each message once. Sender and receipt time
    /// come from this machine. Human-readable claims in the post never identify its author.
    pub fn receive(&mut self, from: &str, mut m: TeamMessage, recipient: Option<&str>, now: i64) -> Result<bool> {
        self.validate(from, &m, recipient.is_some())?;
        let target = if let Some(me) = recipient {
            ensure!(matches!(&m.post.topic, TeamTopic::Direct { to } if to == me), "Wrong recipient.");
            &mut self.direct
        } else {
            &mut self.log
        };
        if let Some(old) = target.iter().find(|e| e.id == m.id) {
            ensure!(old.author == from && old.post == m.post, "Message already exists.");
            return Ok(false);
        }
        m.at = now;
        target.push(m);
        Ok(true)
    }

    fn unread(&self, me: &str, identity: Option<&super::identity::IdentityView>, message: &TeamMessage) -> bool {
        if self.seen.contains(&message.id) || unshown(message) { return false; }
        // Resolve once per roster, including the user's previous computers.
        // Never hash the directory again for every post on a badge refresh.
        let Some(view) = identity else { return message.author != me };
        let mine = view.owners.get(me).map_or(me, String::as_str);
        view.owners.get(&message.author).or_else(|| view.previous.get(&message.author)).unwrap_or(&message.author) != mine
    }

    // All projects needs the same count as the room, without building its
    // activity feed, sorting messages or sending any message text to the window.
    pub fn badge(&self, me: &str, live: Option<&Live>, now: i64) -> usize {
        if self.waiting.is_some() { return 0; }
        let identity = self.identity_view(me);
        let history = self.history.iter().flat_map(|h| h.logs.values().flatten().map(|r| &r.message));
        let unread = self.log.iter().chain(history).chain(&self.direct).chain(&self.outbox)
            .filter(|m| self.unread(me, identity.as_ref(), m)).count();
        unread + live.iter().flat_map(|l| &l.pending).filter(|(_, until)| now < *until).count()
            + identity.map_or(0, |v| v.requests.len())
    }

    /// What this computer says of itself to the team (`Live::presence`), with what it shares.
    pub fn presence(&self, live: &Live, now: i64) -> TeamPresence {
        TeamPresence { shares: Some(self.publication.options.choices()), ..live.presence(now) }
    }

    fn activity(&self, me: &str, live: &Live, now: i64) -> (Vec<TeamActivity>, Vec<TeamActivity>, bool) {
        let mut cached = vec![];
        let mut active = live.activity(now);
        let mut online = self.authorized(me, me, live, now);
        if let Some(h) = &self.history {
            active.retain(|a| self.member(&a.member).is_ok());
            online = active.iter().any(|a| a.member != me);
            for (k, a) in h.feeds.iter().filter(|(k, _)| k.as_str() != me && self.member(k).is_ok()) {
                if let Some(current) = active.iter_mut().find(|p| p.member == *k) {
                    current.feed = a.feed.clone();
                } else {
                    // What it chose to share, and its dashboards, are as it last said, as its work
                    // is: one that shares nothing said so, though the work it published is none.
                    let said = live.present.get(k).map(|(_, a)| &a.presence);
                    if said.is_none() && a.feed == ProjectFeed::default() { continue; }
                    let presence = said.map(|p| TeamPresence { shares: p.shares, dashboards: p.dashboards.clone(), ..Default::default() });
                    let mut feed = a.feed.clone();
                    for s in feed.worktrees.iter_mut().flat_map(|w| &mut w.sessions) { s.conversation = false; }
                    cached.push(TeamActivity { member: k.clone(), feed, presence: presence.unwrap_or_default() });
                }
            }
        } else if !online { active.clear(); }
        (active, cached, online)
    }

    pub fn sessions(&self, project: &str, me: &str, live: &Live, now: i64) -> Vec<TeamSessions> {
        if self.waiting.is_some() || self.member(me).is_err() { return vec![]; }
        let (active, cached, _) = self.activity(me, live, now);
        let mine = self.person_id(me);
        self.members.iter().filter_map(|m| {
            let person = self.person_id(&m.id);
            if person == mine { return None; }
            let name = &self.member(person).ok()?.name;
            let current = active.iter().find(|a| a.member == m.id);
            let publisher = current.or_else(|| cached.iter().find(|a| a.member == m.id));
            let worktrees = publisher.into_iter().flat_map(|a| &a.feed.worktrees)
                .filter(|w| !w.sessions.is_empty()).cloned().collect();
            Some(TeamSessions {
                project: project.into(), room: self.id.clone(), owner: m.id.clone(),
                person: person.into(), name: name.clone(), offline: current.is_none(), worktrees,
                prs: publisher.and_then(|a| a.feed.prs.clone()),
            })
        }).collect()
    }

    pub fn view(&self, me: &str, live: &Live, now: i64) -> TeamView {
        let (active, cached, online) = self.activity(me, live, now);
        let mut messages = self.log.clone();
        if let Some(h) = &self.history {
            messages.extend(h.logs.values().flatten().map(|r| r.message.clone()));
        }
        // Each private recipient acknowledges independently. A group send
        // has one message id, so it appears only once on the sender's side.
        let mut sent = BTreeSet::new();
        messages.extend(self.direct.iter().chain(&self.outbox).filter(|m|
            m.author != me || !matches!(m.post.topic, TeamTopic::Direct { .. }) || sent.insert(&m.id)).cloned());
        let mut todos = super::tasks::collect(messages.iter());
        self.resolve_todos(&mut todos);
        messages.retain(|m| !unshown(m));
        messages.sort_by(|a,b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        let identity = self.identity_view(me);
        let unread = messages.iter().filter(|m| self.unread(me, identity.as_ref(), m)).map(|m| m.id.clone()).collect();
        TeamView {
            me: me.into(), room: self.id.clone(), host: self.host.clone(), channels: self.channels.clone(),
            members: self.members.iter().cloned().map(|mut m| {
                if let Some(name) = live.desktop_names.get(&m.id) { m.name = name.clone(); }
                m
            }).collect(),
            sponsors: self.computers.sponsors.keys().cloned().collect(),
            include_computers: self.computers.include,
            joined_from: self.computers.parent.as_ref().map(|p| p.owner.clone()),
            automatic: self.computers.automatic(me),
            contacts: vec![],
            pending: live.pending.iter().filter(|(_, until)| now < *until).map(|(p, _)| p.clone()).collect(),
            todos, todo_people: self.todo_people(me),
            identity, online, waiting: self.waiting.is_some(), messages, unread, queued: self.outbox.iter().map(|m| m.id.clone()).collect(),
            active, replicated: self.history.is_some(), cached, options: self.publication.options.clone(), asking_suggested: vec![], dashboards: self.dashboards.len(),
            boundaries: vec![], local_keys: BTreeMap::new(), error: if self.revoked { Some("Access ended. Leave this project to join again.".into()) }
                else if live.expired { Some("Invitation expired. Cancel this request and ask the host for a new code.".into()) }
                else if let Some(error) = live.error.as_ref().or(live.computer_error.as_ref()).or(live.person_error.as_ref()) { Some(error.clone()) }
                else if live.refused_until > now { Some("A message was refused after access changed.".into()) }
                else if self.history.as_ref().is_some_and(|h| !h.withheld.is_empty()) { Some("Access changed. Some unsynced posts were kept privately.".into()) }
                else if live.removed_computer && self.computers.desktops.values().any(|p| self.member(&p.author).is_err()) {
                    Some("A removed computer needs its own invitation to rejoin.".into())
                } else { None },
        }
    }
}
