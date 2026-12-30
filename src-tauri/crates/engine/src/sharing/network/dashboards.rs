//! Dashboards shared with a project's team, for teammates to read. You share one from its own menu
//! (`TeamChange::Dashboard`), and from then on the team has it as it is, until you stop, move it to
//! another project or delete it. It stays yours: a teammate's copy has nothing to change, is asked of
//! nobody's bot, and says nothing of who wrote it here or what it said before (`page`). What can't be
//! read elsewhere or isn't theirs to read isn't in the copy at all: live sections, pages a writer
//! draws, and what was written in a boundary group (`stays`), which the dialog that shares it says.
//!
//! Only the dashboard's own computer hands it out. It says in its presence which it shares, each by
//! an id of this publication's and the digest of its page (`TeamPresence::dashboards`), and a
//! teammate's computer asks it for the ones it hasn't as they are now (`State::wanted`). So nothing
//! of them is in the team's kept history, which can't be taken back: a dashboard no longer shared is
//! let go by each computer as soon as it hears so (`State::let_go`). Until then, and while its
//! computer is away, the last copy is there to read, from team-dashboards.json beside the config.
//!
//! Your own other computers aren't teammates: they have your dashboards by the devices' sync
//! (peers/dashboards.rs), and aren't sent what the team is.

use std::path::Path;

use codealong_peer::replication;
use serde::{Deserialize, Serialize};

use super::*;
use crate::automate::RetryBackoff;
use crate::boundary;
use crate::config::Config;
use crate::dashboards::{self as dash, portable::portable, Applied, Content, Dashboard, InTeam, Listed, Section, Writer};
use crate::sharing::Publication;

/// How a teammate's dashboard's id starts here: then its room, its computer and its id there. No
/// dashboard of this computer's, nor of another of yours, has such an id.
const PREFIX: &str = "@team:";
/// The most dashboards one computer shares with a team, and how long the page of one may be.
const MOST: usize = 16;
const MOST_LEN: usize = 1024 * 1024;
/// How long this computer goes by one read of the dashboards it shares: a write through the server
/// is seen at once (`dash::REVISION`), one made straight to a file by then.
const READ_EVERY_MS: i64 = 60_000;

/// Teammates' dashboards here, by room, computer and id.
type Copies = BTreeMap<String, BTreeMap<String, BTreeMap<String, Held>>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Held {
    hash: String,
    page: Dashboard,
}

/// A dashboard shared from here, as it was last read: its page as teammates get it, and why that
/// isn't as the dashboard is now when it isn't.
#[derive(Clone, Debug, PartialEq)]
struct Ours {
    local: String,
    page: Option<(String, String)>,
    trouble: Option<String>,
}

/// What this computer shares of its dashboards, and what it has of teammates'.
#[derive(Default)]
pub(super) struct Shares {
    /// What each room shares, by the id its team knows each by.
    ours: BTreeMap<String, BTreeMap<String, Ours>>,
    /// The dashboards' revision when they were last read, whether they were on, and when that was.
    read: Option<(u64, bool, i64)>,
    copies: Copies,
    /// The computers being asked for one now, each by its room; and the dashboards that didn't come.
    asking: BTreeSet<(String, String)>,
    retry: BTreeMap<(String, String, String), RetryBackoff>,
    /// The projects with a team, by room, as the windows were last told of them.
    teams: Vec<(String, String)>,
}

/// One dashboard to ask its computer for.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Want {
    room: String,
    owner: String,
    id: String,
    hash: String,
}

/// Why a section isn't in what the team gets.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashStaysWhy"))]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// The sessions on a board of this computer's.
    Live,
    /// A page its writer draws, which runs code of its own.
    Custom,
    /// Written by a session on a boundary group's account, which keeps what its sessions say.
    Boundary,
    /// Written by an incognito session, which the team isn't told of (incognito.rs).
    Incognito,
}

/// A section that isn't in what the team gets, or `some` of its headline numbers or entries.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashStays"))]
pub struct Stays {
    pub title: String,
    pub why: Why,
    pub some: bool,
}

/// Who would have a dashboard and what of it, for the dialog that shares it or stops.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "DashSharing"))]
pub struct Sharing {
    pub project: String,
    /// The team as it is now, which the change then names (`team_change`): a team that's another
    /// one since is told nothing.
    pub room: String,
    /// Your teammates, by name.
    pub people: Vec<String>,
    pub shared: bool,
    /// The titles of the sections they get, in order, and what stays here.
    pub goes: Vec<String>,
    pub stays: Vec<Stays>,
}

impl Publication {
    /// The id the team knows a dashboard of this computer's by: this publication's own.
    fn dashboard_id(&self, local: &str) -> String {
        self.id("dashboard", local)
    }
}

/// Why what `by` wrote is kept from `project`'s team, where it is: `incognito` says whether a
/// session is. One whose account can't be told is kept while any boundary doesn't allow
/// `project`'s team.
fn why_kept(cfg: &Config, project: &str, by: &Writer, incognito: impl Fn(&str) -> bool) -> Option<Why> {
    let Writer::Session { key, .. } = by else { return None };
    let bound = match boundary::account_of_key(key) {
        Some(account) => !boundary::allows_team(cfg, account, project),
        None => !boundary::all_allow_team(cfg, project),
    };
    if bound { Some(Why::Boundary) } else { incognito(key).then_some(Why::Incognito) }
}

fn kept_inside(cfg: &Config, project: &str, by: &Writer) -> Option<Why> {
    why_kept(cfg, project, by, crate::incognito::noted)
}

/// Why each of the headline numbers or entries section `s` holds is kept, or none, in order:
/// several writers can add to one section, so each goes by its own.
fn kept_parts(cfg: &Config, project: &str, s: &Section) -> Vec<Option<Why>> {
    match &s.body.content {
        Content::Stats { stats } => stats.iter().map(|x| kept_inside(cfg, project, s.stat_by(x))).collect(),
        Content::Feed { entries } => entries.iter().map(|x| kept_inside(cfg, project, s.entry_by(x))).collect(),
        _ => vec![],
    }
}

/// Why the team doesn't get section `s`, and whether that's only some of what it holds; none when
/// they get it whole.
fn stays(cfg: &Config, project: &str, s: &Section) -> Option<(Why, bool)> {
    let parts = kept_parts(cfg, project, s);
    match &s.body.content {
        Content::Live { .. } => Some((Why::Live, false)),
        Content::Custom { .. } => Some((Why::Custom, false)),
        _ if parts.is_empty() => kept_inside(cfg, project, &s.written.by).map(|why| (why, false)),
        _ => parts.iter().flatten().next().map(|why| (*why, parts.contains(&None))),
    }
}

/// A page with nothing in it but what's to be read, as its own computer sends it and as another
/// takes it. A flag is for whoever the dashboard is written for, so it isn't the team's.
fn plain(d: Dashboard) -> Result<Dashboard> {
    let mut d = portable(d)?;
    for s in &mut d.sections {
        if let Content::Items { items, .. } = &mut s.body.content {
            items.iter_mut().for_each(|i| i.flag = false);
        }
    }
    Ok(d)
}

/// What the team gets of dashboard `d`, which it knows as `id`: its digest and its text. The
/// project is called what each teammate calls theirs, so its name here isn't said.
fn page(cfg: &Config, mut d: Dashboard, id: &str) -> Result<(String, String)> {
    let project = std::mem::take(&mut d.project);
    d.id = id.into();
    d.sections.retain(|s| !matches!(stays(cfg, &project, s), Some((_, false))));
    for s in &mut d.sections {
        let mut kept = kept_parts(cfg, &project, s).into_iter();
        let mut goes = || matches!(kept.next(), Some(None));
        match &mut s.body.content {
            Content::Stats { stats } => stats.retain(|_| goes()),
            Content::Feed { entries } => entries.retain(|_| goes()),
            _ => {}
        }
    }
    let text = serde_json::to_string(&plain(d)?)?;
    ensure!(text.len() <= MOST_LEN, "It’s over {} MB, the most a shared dashboard can be.", MOST_LEN / 1024 / 1024);
    Ok((replication::digest(text.as_bytes()), text))
}

/// A page a teammate's computer sent, once it's what was asked for.
fn read(w: &Want, text: &str) -> Result<Dashboard> {
    ensure!(text.len() <= MOST_LEN && replication::digest(text.as_bytes()) == w.hash, "The dashboard changed on its way.");
    let d = plain(serde_json::from_str(text)?)?;
    ensure!(d.id == w.id, "That’s another dashboard.");
    Ok(d)
}

/// What a room of project `project` shares, each dashboard as `find` has it now, and the ones that
/// are gone: deleted, or moved out of the project, whose team isn't where it was shared.
fn read_ours(cfg: &Config, project: &str, publication: &Publication, ids: &BTreeSet<String>, find: impl Fn(&str) -> Result<Option<Dashboard>>) -> (BTreeMap<String, Ours>, Vec<String>) {
    let (mut ours, mut gone) = (BTreeMap::new(), vec![]);
    for local in ids {
        let id = publication.dashboard_id(local);
        let got = match find(local) {
            Ok(Some(d)) if d.project == project => page(cfg, d, &id),
            Ok(_) => {
                gone.push(local.clone());
                continue;
            }
            Err(e) => Err(e),
        };
        let trouble = got.as_ref().err().map(|e| format!("{e:#}"));
        ours.insert(id, Ours { local: local.clone(), page: got.ok(), trouble });
    }
    (ours, gone)
}

/// The dashboards computer `owner` says it shares, while it's online; none from one that doesn't
/// say. Kept to a few, each of the shape this computer gives its own.
fn said(l: &Live, owner: &str, now: i64) -> Option<Vec<SharedDashboard>> {
    if !l.online(owner, now) { return None; }
    let hex = |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit());
    let said = l.present.get(owner)?.1.presence.dashboards.as_ref()?;
    Some(said.iter().filter(|d| hex(&d.id, 32) && hex(&d.hash, 64)).take(MOST).cloned().collect())
}

impl Room {
    /// Shares dashboard `d` of project `project` with this room's team.
    pub(super) fn share_dashboard(&mut self, cfg: &Config, project: &str, d: Dashboard) -> Result<()> {
        ensure!(self.waiting.is_none(), "Wait for team approval.");
        ensure!(cfg.experimental.dashboards, "Dashboards are off. Turn them on in Settings › Experimental first.");
        ensure!(d.project == project, "{} isn’t in {project} any more. Open its menu again.", d.name);
        ensure!(self.dashboards.contains(&d.id) || self.dashboards.len() < MOST, "This computer shares {MOST} dashboards with the {project} team already, the most it can. Stop sharing one first.");
        let local = d.id.clone();
        page(cfg, d, &self.publication.dashboard_id(&local))?;
        self.dashboards.insert(local);
        Ok(())
    }

    /// Whether computer `owner` is a teammate's: on the team, and not one of yours.
    fn teammate(&self, me: &str, owner: &str) -> bool {
        self.member(owner).is_ok() && self.person_id(owner) != self.person_id(me)
    }

    fn named(&self, computer: &str) -> String {
        self.member(self.person_id(computer)).map_or_else(|_| "a teammate".into(), |p| p.name.clone())
    }
}

/// Whether room `r` is a team you're on now.
fn joined(r: &Room, me: &str) -> bool {
    !r.revoked && r.waiting.is_none() && r.member(me).is_ok()
}

/// Whether an id names a teammate's dashboard.
pub fn is_copy(id: &str) -> bool {
    id.starts_with(PREFIX)
}

fn copy_id(room: &str, owner: &str, id: &str) -> String {
    format!("{PREFIX}{room}:{owner}:{id}")
}

fn copies_file(path: &Path) -> PathBuf {
    path.with_file_name("team-dashboards.json")
}

impl Shares {
    /// As they were kept beside `path`, the shared projects' file.
    pub(super) fn load(path: &Path) -> Shares {
        Shares { copies: store::load_whole(&copies_file(path), "teammates' dashboards"), ..Shares::default() }
    }

    /// Has the next tick read what's shared again.
    pub(super) fn again(&mut self) {
        self.read = None;
    }

    /// Whether it's time to read what's shared again, noting that it's read now.
    fn due(&mut self, revision: u64, on: bool, now: i64) -> bool {
        if self.read.is_some_and(|(r, o, at)| r == revision && o == on && (0..READ_EVERY_MS).contains(&(now - at))) { return false; }
        self.read = Some((revision, on, now));
        true
    }

    /// Kept only by you, as the shared projects are; a file that didn't read is left as it is.
    fn save(&self, path: &Path) {
        let file = copies_file(path);
        if store::unread(&file) { return; }
        let _ = store::noted(&file, serde_json::to_vec(&self.copies).map_err(anyhow::Error::from).and_then(|json| store::write_private(&file, json)));
    }
}

impl State {
    /// Takes what this computer's rooms share as it was just read: says it in each room's presence,
    /// and stops sharing what's gone. Whether how a dashboard stands with its team changed.
    fn publish(&mut self, read: Vec<(String, BTreeMap<String, Ours>, Vec<String>)>, path: &Path) -> Result<bool> {
        let mut changed = false;
        if read.iter().any(|(_, _, gone)| !gone.is_empty()) {
            let mut next = self.local.clone();
            for (room, _, gone) in &read {
                let Some(r) = next.rooms.values_mut().find(|r| r.id == *room) else { continue };
                r.dashboards.retain(|d| !gone.contains(d));
            }
            next.save(path)?;
            self.local = next;
            changed = true;
        }
        for (room, mut now, _) in read {
            let Some(r) = self.local.rooms.values().find(|r| r.id == room) else { continue };
            // One no longer shared since it was read isn't.
            now.retain(|_, o| r.dashboards.contains(&o.local));
            let was = self.dashboards.ours.remove(&room).unwrap_or_default();
            for (id, o) in now.iter_mut().filter(|(_, o)| o.page.is_none()) {
                o.page = was.get(id).and_then(|w| w.page.clone());
            }
            // As the windows say it of each: that it's shared, however that came to be, and its trouble.
            let stands = |of: &BTreeMap<String, Ours>| of.values().map(|o| (o.local.clone(), o.trouble.clone())).collect::<Vec<_>>();
            changed |= stands(&was) != stands(&now);
            let says = now.iter().filter_map(|(id, o)| Some(SharedDashboard { id: id.clone(), hash: o.page.as_ref()?.0.clone() })).collect::<Vec<_>>();
            let l = self.live.entry(room.clone()).or_default();
            if l.dashboards.as_ref() != Some(&says) {
                l.dashboards = Some(says);
                // An offline team's computers are told now rather than at the next heartbeat.
                l.synced.clear();
            }
            self.dashboards.ours.insert(room, now);
        }
        Ok(changed)
    }

    /// The page of a dashboard shared from here, for a computer on its team.
    pub(super) fn dashboard_page(&mut self, actor: &str, room: &str, id: &str) -> Result<String> {
        let (_, r, _) = self.lookup(room, actor)?;
        let shared = r.dashboards.clone();
        let ours = self.dashboards.ours.get(room).and_then(|o| o.get(id)).filter(|o| shared.contains(&o.local));
        ours.and_then(|o| o.page.as_ref()).map(|(_, text)| text.clone()).ok_or_else(|| anyhow!("Not shared."))
    }

    /// Lets go of the copies that aren't this computer's to have any more: of a team it's left, of a
    /// computer that's no longer a teammate's, and of a dashboard its own computer says it doesn't
    /// share. Whether there were any.
    fn let_go(&mut self, now: i64, path: &Path) -> bool {
        let (local, live) = (&self.local, &self.live);
        let count = |c: &Copies| c.values().flat_map(|o| o.values()).map(BTreeMap::len).sum::<usize>();
        let had = count(&self.dashboards.copies);
        self.dashboards.copies.retain(|room, owners| {
            let Some(r) = local.rooms.values().find(|r| r.id == *room && joined(r, &local.me)) else { return false };
            owners.retain(|owner, copies| {
                if !r.teammate(&local.me, owner) { return false; }
                if let Some(shares) = live.get(room).and_then(|l| said(l, owner, now)) {
                    copies.retain(|id, _| shares.iter().any(|s| s.id == *id));
                }
                !copies.is_empty()
            });
            !owners.is_empty()
        });
        let gone = count(&self.dashboards.copies) != had;
        if gone { self.dashboards.save(path); }
        gone
    }

    /// The dashboards to ask teammates' computers for now: those they say they share that this one
    /// hasn't as they are, one at a time of each computer, which is marked as asked.
    fn wanted(&mut self, now: i64) -> Vec<Want> {
        let mut out = vec![];
        for r in self.local.rooms.values().filter(|r| joined(r, &self.local.me)) {
            let Some(l) = self.live.get(&r.id) else { continue };
            for owner in r.members.iter().map(|m| &m.id).filter(|id| r.teammate(&self.local.me, id)) {
                let by = (r.id.clone(), owner.clone());
                if self.dashboards.asking.contains(&by) { continue; }
                let have = self.dashboards.copies.get(&r.id).and_then(|o| o.get(owner));
                // One that didn't come waits its turn again without holding up the others.
                let waits = |id: &str| self.dashboards.retry.get(&(r.id.clone(), owner.clone(), id.to_string())).is_some_and(|b| b.is_waiting(now));
                let Some(s) = said(l, owner, now).into_iter().flatten().find(|s| have.and_then(|h| h.get(&s.id)).is_none_or(|c| c.hash != s.hash) && !waits(&s.id)) else { continue };
                self.dashboards.asking.insert(by);
                out.push(Want { room: r.id.clone(), owner: owner.clone(), id: s.id, hash: s.hash });
            }
        }
        out
    }

    /// Takes what a teammate's computer answered. Whether there's a new copy to show.
    fn got(&mut self, w: Want, answer: Result<Dashboard>, now: i64, path: &Path) -> bool {
        self.dashboards.asking.remove(&(w.room.clone(), w.owner.clone()));
        let by = (w.room.clone(), w.owner.clone(), w.id.clone());
        let page = match answer {
            Ok(page) => page,
            Err(_) => {
                // Its computer went, or wrote it again meanwhile, and says so within seconds.
                self.dashboards.retry.entry(by).or_default().fail(now, 4_000, Some(600_000), u32::MAX);
                return false;
            }
        };
        self.dashboards.retry.remove(&by);
        self.dashboards.copies.entry(w.room).or_default().entry(w.owner).or_default().insert(w.id, Held { hash: w.hash, page });
        // A team left, or a dashboard no longer shared, while it was on its way.
        self.let_go(now, path);
        self.dashboards.save(path);
        true
    }

    /// Whether the projects with a team are others than the windows were last told.
    fn teams_changed(&mut self) -> bool {
        let teams: Vec<_> = self.local.rooms.iter().filter(|(_, r)| joined(r, &self.local.me)).map(|(p, r)| (p.clone(), r.id.clone())).collect();
        let changed = teams != self.dashboards.teams;
        self.dashboards.teams = teams;
        changed
    }

    /// How a dashboard of this computer's stands with its project's team.
    fn stands(&self, project: &str, local: &str) -> Option<InTeam> {
        let r = self.local.rooms.get(project).filter(|r| joined(r, &self.local.me))?;
        if !r.dashboards.contains(local) { return Some(InTeam::Yours); }
        let ours = self.dashboards.ours.get(&r.id).and_then(|o| o.get(&r.publication.dashboard_id(local)));
        Some(InTeam::Shared { trouble: ours.and_then(|o| o.trouble.clone()) })
    }

    /// A teammate's dashboard as it's shown here: in the project as it's called here, by their name.
    fn shown(&self, project: &str, r: &Room, owner: &str, id: &str, page: &Dashboard) -> (Dashboard, String) {
        let by = r.named(owner);
        let mut d = Dashboard { id: copy_id(&r.id, owner, id), name: format!("{} · {by}", page.name), project: project.into(), ..page.clone() };
        d.sections.iter_mut().for_each(|s| s.written.by = Writer::Teammate { name: by.clone() });
        (d, by)
    }

    /// Teammates' dashboards in `project`, or in every project under All projects.
    fn copied(&self, project: &str, now: i64) -> Vec<Listed> {
        let mut out = vec![];
        for (name, r) in self.local.rooms.iter().filter(|(name, r)| (project == crate::route::ALL_PROJECTS || project == *name) && joined(r, &self.local.me)) {
            for (owner, copies) in self.dashboards.copies.get(&r.id).into_iter().flatten().filter(|(owner, _)| r.teammate(&self.local.me, owner)) {
                out.extend(copies.iter().map(|(id, c)| {
                    let (d, by) = self.shown(name, r, owner, id, &c.page);
                    Listed { team: Some(InTeam::Theirs { by }), ..d.listed(now) }
                }));
            }
        }
        out.sort_by(|a, b| (&a.project, &a.name, &a.id).cmp(&(&b.project, &b.name, &b.id)));
        out
    }

    fn copy(&self, id: &str) -> Option<Dashboard> {
        let mut parts = id.strip_prefix(PREFIX)?.splitn(3, ':');
        let (room, owner, id) = (parts.next()?, parts.next()?, parts.next()?);
        let (project, r) = self.local.rooms.iter().find(|(_, r)| r.id == room && joined(r, &self.local.me) && r.teammate(&self.local.me, owner))?;
        let c = self.dashboards.copies.get(room)?.get(owner)?.get(id)?;
        Some(self.shown(project, r, owner, id, &c.page).0)
    }

    /// Stops sharing a dashboard with whatever team has it. Whether one did.
    fn unshare(&mut self, local: &str, path: &Path) -> Result<bool> {
        if !self.local.rooms.values().any(|r| r.dashboards.contains(local)) { return Ok(false); }
        let mut next = self.local.clone();
        next.rooms.values_mut().for_each(|r| { r.dashboards.remove(local); });
        next.save(path)?;
        self.local = next;
        self.dashboards.again();
        Ok(true)
    }
}

impl Service {
    /// Says what this computer shares, and asks teammates' for what they do: each tick. While
    /// dashboards are off none are shared nor asked for, and what's chosen to be shared stays so.
    pub(super) fn team_dashboards(self: &Arc<Self>) {
        let Ok(cfg) = config::current() else { return };
        let (on, now) = (cfg.experimental.dashboards, now_ms());
        let mut changed = self.publish_dashboards(&cfg, now);
        let wants = {
            let mut state = self.lock();
            changed |= state.teams_changed();
            changed |= state.let_go(now, &self.path);
            if on { state.wanted(now) } else { vec![] }
        };
        if changed { dash::copies_changed(); }
        for w in wants {
            let (work, done, asked) = (self.clone(), self.clone(), w.clone());
            crate::throttle::background("codealong-team-dashboard", move || work.fetch(&asked), move |answer| {
                let answer = answer.unwrap_or_else(|| Err(anyhow!("Couldn’t ask for it.")));
                let new = done.lock().got(w, answer, now_ms(), &done.path);
                if new {
                    dash::copies_changed();
                    // The computer may have another to ask for.
                    done.prompt();
                }
            });
        }
    }

    fn publish_dashboards(&self, cfg: &Config, now: i64) -> bool {
        let on = cfg.experimental.dashboards;
        let rooms: Vec<_> = {
            let mut state = self.lock();
            if !state.dashboards.due(dash::REVISION.load(std::sync::atomic::Ordering::Relaxed), on, now) { return false; }
            state.local.rooms.iter().filter(|(_, r)| joined(r, &state.local.me)).map(|(project, r)| (project.clone(), r.id.clone(), r.publication.clone(), r.dashboards.clone())).collect()
        };
        // Read with nothing held: a dashboard is a file.
        let dir = dash::folder();
        let read = rooms.into_iter().map(|(project, room, publication, ids)| {
            let (ours, gone) = if on { read_ours(cfg, &project, &publication, &ids, |id| dash::find_in(&dir, id)) } else { Default::default() };
            (room, ours, gone)
        }).collect();
        let mut state = self.lock();
        state.publish(read, &self.path).unwrap_or_else(|e| {
            eprintln!("Shared dashboards: {e:#}");
            state.dashboards.again();
            false
        })
    }

    fn fetch(&self, w: &Want) -> Result<Dashboard> {
        match self.ask(&w.owner, ProjectRequest::Dashboard { room: w.room.clone(), id: w.id.clone() })? {
            ProjectReply::Dashboard(text) => read(w, &text),
            _ => bail!("Not shared any more."),
        }
    }
}

/// Says of each of `own`, this computer's dashboards, how it stands with its project's team; and,
/// for a `person`, adds teammates' of `project` after them. Goes by the service that's running: a
/// list never waits on its start.
pub fn list(project: &str, own: &mut Vec<Listed>, person: bool, now: i64) {
    let Some(s) = SERVER.get() else { return };
    let state = s.lock();
    for d in own.iter_mut() { d.team = state.stands(&d.project, &d.id); }
    if person { own.extend(state.copied(project, now)); }
}

/// A teammate's dashboard, whole.
pub fn get(id: &str) -> Result<Dashboard> {
    SERVER.get().and_then(|s| s.lock().copy(id)).ok_or_else(|| anyhow!("This dashboard is no longer shared with you."))
}

/// After a change to a dashboard of this computer's: one that's gone, or in another project now, is
/// shared no longer, wherever it's moved to next; and of one that is, whose team has it too.
pub fn settle(done: &mut Applied) {
    let Some(s) = SERVER.get() else { return };
    let mut state = s.lock();
    let shared = if done.dashboard.is_none() || done.left.is_some() {
        // One that couldn't be written down is stopped by the next read, which finds it gone.
        state.unshare(&done.id, &s.path).unwrap_or_else(|e| { eprintln!("Shared dashboards: {e:#}"); true })
    } else {
        matches!(state.stands(&done.project, &done.id), Some(InTeam::Shared { .. })) && { done.team = Some(done.project.clone()); true }
    };
    drop(state);
    // The team has it now rather than at the next tick.
    if shared { s.prompt(); }
}

/// Who would have dashboard `id`, and what of it.
pub fn sharing(engine: &Handle, id: &str) -> Result<Sharing> {
    let d = dash::get(id)?;
    let s = started(engine)?;
    let cfg = config::current()?;
    let state = s.lock();
    let r = state.local.rooms.get(&d.project).filter(|r| joined(r, &state.local.me)).ok_or_else(|| anyhow!("{} has no team to share it with.", d.project))?;
    Ok(sharing_in(&cfg, r, &state.local.me, &d))
}

fn sharing_in(cfg: &Config, r: &Room, me: &str, d: &Dashboard) -> Sharing {
    let (mut goes, mut here) = (vec![], vec![]);
    for s in &d.sections {
        let title = s.body.title.clone();
        let back = stays(cfg, &d.project, s);
        if !matches!(back, Some((_, false))) { goes.push(title.clone()); }
        here.extend(back.map(|(why, some)| Stays { title, why, some }));
    }
    let people = r.members.iter().filter(|m| r.person_id(&m.id) == m.id && r.teammate(me, &m.id)).map(|m| m.name.clone()).collect();
    Sharing { project: d.project.clone(), room: r.id.clone(), people, shared: r.dashboards.contains(&d.id), goes, stays: here }
}

#[cfg(test)]
mod tests;
