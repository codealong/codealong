//! Window-facing view projection and cross-machine project mapping for linked devices (`peers.rs`).
//!
//! Turns `peers::State` (linked devices, live connections, cached replicas, and this machine's
//! project rules) into `DevicesView`, `DeviceView`, `MeView`, `FoundView`, `AskView`,
//! `DeviceFound`, and `shared::Machines`, and maps other machines' worktrees into this machine's
//! projects (`project_here`, `repos_here`, `projects_there`).

use super::*;

/// The label colors a device can have, as the windows name them.
pub const COLORS: [&str; 8] = ["gray", "red", "pink", "purple", "indigo", "blue", "teal", "green"];
/// The ones a key picks from when you haven't chosen: none that reads as a status (red, gray).
const PICKED: [&str; 6] = ["purple", "teal", "indigo", "pink", "blue", "green"];

/// A linked device's color: yours, else one its key picks, the same on every device that has it.
pub(super) fn color_of(l: &Linked) -> String {
    match &l.color {
        Some(c) if COLORS.contains(&c.as_str()) => c.clone(),
        _ => PICKED[u8::from_str_radix(l.key.get(..2).unwrap_or("0"), 16).unwrap_or(0) as usize % PICKED.len()].to_string(),
    }
}

/// A key's short id: the first five bytes of the key, as hex.
pub(super) fn short_of(hex: &str) -> &str {
    &hex[..hex.len().min(10)]
}

/// What the windows show of other devices, and what Settings › Devices shows.
#[derive(Serialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevicesView {
    pub enabled: bool,
    pub me: MeView,
    /// Linked devices with boards of their own (Macs), in the order they were linked.
    pub devices: Vec<DeviceView>,
    /// Cards only. Their home machine keeps settings, notes and conversation history.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub bots: Vec<crate::bots::Item>,
    /// Linked phones and tablets, which only watch: no boards, so they're in none of the views.
    pub phones: Vec<DeviceView>,
    /// Your devices on your tailnet running Codealong that aren't linked yet.
    pub found: Vec<FoundView>,
    /// Devices asking to be linked, waiting for your answer here.
    pub asks: Vec<AskView>,
    /// Every linked device's worktrees, each lane id and session key with `@<short>:` in front.
    pub lanes: Vec<Lane>,
    /// The sessions on your other Macs that worked on each PR they list, by the PR's key in
    /// lowercase, each key and lane id with `@<short>:` in front (`peerfeed::pr_sessions_for_windows`).
    pub pr_sessions: BTreeMap<String, Vec<PrSession>>,
    /// This machine and your others that share automations, for the engine (shared.rs): not
    /// the windows'.
    #[serde(skip)]
    pub machines: crate::shared::Machines,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct MeView {
    pub key: String,
    pub short: String,
    pub name: String,
    /// "off", "missing" (not installed), "stopped" (not connected or signed out), "running".
    pub tailscale: String,
    pub tailnet: Option<String>,
    /// Where this device listens, when it does.
    pub address: Option<String>,
    /// "off", "starting", "online", "offline", or why it didn't start.
    pub iroh: String,
    pub remote_control: bool,
    pub error: Option<String>,
    /// How busy this device is (load.rs), which the server puts in for the command
    /// (`DevicesSummary`); the windows read it from the board.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub load: Option<crate::model::Load>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceView {
    pub key: String,
    pub short: String,
    pub name: String,
    /// One of `COLORS`: the badge and edge its lanes and sessions get in the windows.
    pub color: String,
    pub online: bool,
    pub via: Option<Via>,
    /// When the connection opened.
    pub since: Option<i64>,
    pub last_seen: Option<i64>,
    pub remote_control: bool,
    pub app: String,
    /// It has this device on its list too. A link made from either side is made on both, so this
    /// is false only when the other device forgot this one.
    pub linked_back: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub delegation: bool,
    /// While it's away, that this machine is the one that can't reach any other now, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub cut_off: Option<CutOff>,
    /// Its sessions' terminals of Codealong's own show and take typing here, as on your phone
    /// (`proto::MAC_TERMINALS`, remote_terminals.rs).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub terminals: bool,
    /// Its sessions run commands asked from here (`Run` on a shell block, `!` in the box, and
    /// allowing `Run in your terminal` prompts: `proto::MAC_RUN`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub runs: bool,
    /// Where its screen opens from here, in macOS's Screen Sharing (the app's screens.rs): a Mac
    /// of yours, up on your tailnet now.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub screen: Option<DeviceScreen>,
    pub loading: bool,
    pub usage: Vec<Usage>,
    /// `mac`, `phone` or `tablet` (`peerproto::MAC`…).
    pub kind: String,
    /// Where it stands for the automations your machines share; none from one that shares none.
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub automations: Option<crate::config::AutomationsRank>,
    /// How busy it is, as its feeds last said (load.rs there), once a feed has come on the
    /// connection that's open (`caught_up`): one that's away, or only just back, may be anything
    /// by now. None from a phone, and from a machine before 2026-11-17.
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub load: Option<crate::model::Load>,
    /// Its projects as it names them, from its worktrees as they came (`projects_there`): Settings ›
    /// Devices' Sync projects asks an agent to match this device's to them (src/agentTasks.ts).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub projects: Vec<ProjectThere>,
    /// Per-project archived session counts on this device (mapped into local project names), when
    /// it serves archived sessions on demand (`proto::ARCHIVED`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub archived_counts: BTreeMap<String, usize>,
    /// Whether this device keeps archived sessions off live `lanes` and serves them via
    /// `api::ARCHIVED_SESSIONS`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub archived_on_demand: bool,
    /// Monotonic revision of this device's archived index (`proto::ARCHIVED`), bumped on archive
    /// metadata edits (rename/relabel) even when counts stay unchanged.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub archived_rev: u64,
}

/// Why this machine can't reach any other, whatever they're doing.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum CutOff {
    /// Its devices are reached over its tailnet alone, which it isn't on.
    Tailnet,
    /// iroh reaches nothing from here.
    Internet,
}

/// Whether this machine is the one that's cut off, for a device that isn't connected: only where
/// what it reaches the others by says so, and never while one of them is connected (`any`), or
/// before Tailscale or iroh has said how it is. Otherwise it's the other that's away.
pub(super) fn cut_off(cfg: &DevicesCfg, tailscale: &str, tailnet_read: bool, iroh: &str, any: bool) -> Option<CutOff> {
    if any || !cfg.enabled {
        return None;
    }
    match (cfg.iroh, iroh) {
        // It found no relay as it started, and nothing has come over the tailnet either.
        (true, "offline") => Some(CutOff::Internet),
        (true, "online" | "starting" | "off") => None,
        // iroh is off, or didn't start.
        _ => (cfg.tailscale && (tailscale == "missing" || (tailscale == "stopped" && tailnet_read))).then_some(CutOff::Tailnet),
    }
}

/// A device's name and addresses on your tailnet, for opening its screen.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct DeviceScreen {
    /// Its MagicDNS name, by which Screen Sharing keeps its connections and passwords; its address
    /// where the tailnet names none.
    pub host: String,
    pub addresses: Vec<IpAddr>,
}

/// Where the screen of the device last at `address` on your tailnet is, as Tailscale has it now:
/// none while Tailscale isn't connected here or there, for one that's no Mac, and for an address
/// that's somebody else's by now.
pub(super) fn screen_of(address: Option<IpAddr>, tailnet: Option<&tailnet::Status>) -> Option<DeviceScreen> {
    let (address, status) = (address?, tailnet.filter(|s| s.running)?);
    let node = status.peers.iter().find(|n| n.ips.contains(&address))?;
    if !node.online || !node.os.eq_ignore_ascii_case("macOS") || node.user.is_empty() || node.user != status.me.user {
        return None;
    }
    let host = if node.dns.is_empty() { address.to_string() } else { node.dns.clone() };
    Some(DeviceScreen { host, addresses: node.ips.clone() })
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// A project as another device names it, with its repos as config.toml names them
/// (`github.com/owner/name`), or a checkout's folder there when it has no GitHub remote.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct ProjectThere {
    pub name: String,
    pub repos: Vec<String>,
}

/// Whether what a device's worktrees say is current: it's connected, and a feed has come since the
/// connection opened (its first always comes, with the device's own state). Until then they're as
/// they were when it was last seen, so its worktrees show as away, and the bar doesn't take what
/// changed there meanwhile as news (barfeed.rs).
pub(super) fn caught_up(connected_since: Option<i64>, fed_at: i64) -> bool {
    connected_since.is_some_and(|since| fed_at >= since)
}

/// What a device's own worktrees say of its projects, in the order they come, before
/// `project_here` puts them into this device's: each repo once, by what GitHub calls it now. Its
/// chats and its worktrees in none of its projects (Elsewhere) are left out.
pub(super) fn projects_there(lanes: &[Lane]) -> Vec<ProjectThere> {
    let mut out: Vec<ProjectThere> = Vec::new();
    for l in lanes.iter().filter(|l| !l.starts_chats && l.project != crate::board::ELSEWHERE) {
        let repo = l.repo_slug_now.as_ref().or(l.repo_slug.as_ref()).map(|s| format!("github.com/{s}")).or_else(|| (l.origin == crate::model::Origin::Main).then(|| l.path.clone()));
        let at = match out.iter().position(|p| p.name == l.project) {
            Some(i) => i,
            None => {
                out.push(ProjectThere { name: l.project.clone(), repos: Vec::new() });
                out.len() - 1
            }
        };
        if let Some(repo) = repo.filter(|r| !out[at].repos.contains(r)) {
            out[at].repos.push(repo);
        }
    }
    out
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct FoundView {
    pub key: String,
    pub short: String,
    pub name: String,
    /// The digits both devices show, once you asked it to link and the two have settled them.
    pub code: String,
    /// You asked it to link; it's waiting for an answer there.
    pub asking: bool,
    /// Its Codealong is from before digits were settled as they are now: it's linked once it's updated, or
    /// with a link code.
    pub older: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct AskView {
    pub key: String,
    pub short: String,
    pub name: String,
    pub code: String,
}

/// A linked device's answer to a search, for the quick panel.
#[derive(Serialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeviceFound {
    pub device: String,
    pub name: String,
    pub found: Option<crate::search::Found>,
    pub error: Option<String>,
}

/// Puts another device's worktree into one of this device's projects. Projects line up by repo,
/// not by name: a repo is the same everywhere, while what a device calls its project, and where
/// its folders are, are that device's own. So the worktree goes where this device's own
/// worktrees of that repo are; failing that, by this device's own patterns; failing that, into a
/// project here with the name the other device gave it; failing that, it keeps that name, and
/// shows as a project of its own. A repo goes by the name its remote has and by the one GitHub
/// gives it now, so a checkout from before a repo, or its owner, was renamed still lines up.
pub(super) fn project_here(lane: &mut Lane, projects: &[ProjectCfg], repos_here: &HashMap<String, String>) {
    let slugs: Vec<String> = [&lane.repo_slug, &lane.repo_slug_now].into_iter().flatten().map(|s| s.to_lowercase()).collect();
    let by_worktrees = slugs.iter().find_map(|s| repos_here.get(s)).cloned();
    let by_pattern = || {
        let matches = |p: &&ProjectCfg| slugs.iter().any(|s| p.repos.iter().any(|pat| crate::repos::matches(&format!("github.com/{s}"), pat)));
        projects.iter().find(matches).map(|p| p.name.clone())
    };
    let by_name = || projects.iter().find(|p| p.name.eq_ignore_ascii_case(&lane.project)).map(|p| p.name.clone());
    let project = by_worktrees.or_else(by_pattern).or_else(by_name);
    if let Some(project) = project {
        lane.project = project;
        // Only worktrees in no project stay off the board; this one is in one here.
        lane.hidden = false;
    }
}

/// The project this device's worktrees of each repo are in, by every name the repo goes by
/// (lowercase `owner/name`): its remote's, and the one GitHub gives it now. Elsewhere is no
/// project, so it's left out.
pub(super) fn repos_here(lanes: &[Lane]) -> HashMap<String, String> {
    let mut here = HashMap::new();
    for lane in lanes.iter().filter(|l| l.project != crate::board::ELSEWHERE) {
        for slug in [&lane.repo_slug, &lane.repo_slug_now].into_iter().flatten() {
            here.entry(slug.to_lowercase()).or_insert_with(|| lane.project.clone());
        }
    }
    here
}

/// A session on another device, or a bot of its, as its feed last had it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Found {
    /// The key it has there, a bot's by its id.
    pub(crate) own: String,
    pub(crate) title: String,
    /// The account it's on there; empty for a bot.
    pub(crate) account: String,
    pub(crate) archived: bool,
    /// It isn't running, and takes a message only by being resumed.
    pub(crate) stopped: bool,
}

impl Peers {
    /// The session `own` of the linked device `short`, by the key that device knows it by, or its
    /// bot `bot:<id or slug>`.
    pub(crate) fn find_there(&self, short: &str, own: &str) -> Option<Found> {
        let st = self.0.lock();
        let link = st.linked.iter().find(|l| short_of(&l.key) == short && !l.watches())?;
        let cached = st.replicas.get(&link.key)?;
        if let Some(bot) = own.strip_prefix(crate::bots::PREFIX) {
            let b = cached.replica.bots.iter().find(|b| b.id == bot || b.slug == bot)?;
            return Some(Found { own: format!("{}{}", crate::bots::PREFIX, b.id), title: b.name.clone(), account: String::new(), archived: false, stopped: false });
        }
        let s = cached.display().lanes.iter().flat_map(|l| &l.sessions).find(|s| s.key == own)?;
        Some(Found { own: own.to_string(), title: s.title.clone(), account: s.account.clone(), archived: s.archived, stopped: !s.live && !s.hosted && s.host_app.is_none() })
    }

    /// Whether your other devices may send this one's sessions anything: remote control, here.
    pub(crate) fn takes_messages(&self) -> bool {
        self.0.lock().cfg.remote_control
    }
}

impl Inner {
    pub(super) fn view(&self, st: &State) -> DevicesView {
        let (key, short) = self.me.get().map(|m| (m.hex.clone(), m.short.clone())).unwrap_or_default();
        let tailscale = if !st.cfg.tailscale || !st.cfg.enabled {
            "off"
        } else if tailnet::cli().is_none() {
            "missing"
        } else if st.tailnet.as_ref().is_some_and(|s| s.running) {
            "running"
        } else {
            "stopped"
        };
        let me = MeView {
            key,
            short,
            name: self.my_name(st),
            tailscale: tailscale.into(),
            tailnet: st.tailnet.as_ref().map(|s| s.tailnet.clone()).filter(|t| !t.is_empty()),
            address: st.listening.clone(),
            iroh: st.iroh.clone(),
            remote_control: st.cfg.remote_control,
            error: st.error.clone().or_else(|| st.personal.error.clone()).or_else(|| st.tailnet_error.clone()),
            load: None,
        };
        let cut_off = cut_off(&st.cfg, tailscale, st.tailnet.is_some(), &st.iroh, !st.conns.is_empty());
        let view_of = |l: &Linked| {
            let conn = st.conns.get(&l.key);
            let cached = st.replicas.get(&l.key);
            DeviceView {
                key: l.key.clone(),
                short: short_of(&l.key).to_string(),
                name: self.name_of(st, &l.key),
                color: color_of(l),
                online: conn.is_some(),
                via: conn.map(|c| c.via),
                since: conn.map(|c| c.since),
                last_seen: cached.map(|c| c.last_seen).filter(|t| *t > 0),
                remote_control: cached.is_some_and(|c| c.replica.device.remote_control),
                app: conn.map(|c| c.app.clone()).or_else(|| cached.map(|c| c.replica.device.app.clone())).unwrap_or_default(),
                delegation: conn.is_some_and(|c| c.knows.iter().any(|k| k == peerproto::DELEGATION)),
                cut_off: cut_off.filter(|_| conn.is_none()),
                terminals: conn.is_some_and(|c| c.knows.iter().any(|k| k == peerproto::MAC_TERMINALS)),
                runs: conn.is_some_and(|c| c.knows.iter().any(|k| k == peerproto::MAC_RUN)),
                screen: screen_of(l.tailnet, st.tailnet.as_ref()),
                // Not known until it has said (`Standing`), a moment after it connects.
                linked_back: conn.is_none_or(|c| !c.heard || c.linked_there),
                loading: cached.is_some_and(|c| c.replica.device.loading),
                usage: cached.map(|c| c.display().usage.clone()).unwrap_or_default(),
                kind: l.kind.clone().unwrap_or_else(|| peerproto::MAC.into()),
                automations: cached.and_then(|c| c.replica.device.shares.map(|s| crate::config::AutomationsRank::from_wire(s, c.replica.device.offload_only))),
                load: cached.filter(|c| caught_up(conn.map(|c| c.since), c.fed_at)).and_then(|c| c.replica.device.load.clone()),
                projects: cached.map(|c| projects_there(&c.display().lanes)).unwrap_or_default(),
                // Bot cards and archive indexes belong to the last direct feed. They are
                // outside the signed projection, as are executable schedule definitions.
                archived_counts: cached.map(|c| peerfeed::archived_counts_for_windows(&c.replica, |lane| project_here(lane, &st.projects, &st.repos_here))).unwrap_or_default(),
                archived_on_demand: cached.is_some_and(|c| c.replica.archived_on_demand),
                archived_rev: cached.map(|c| c.replica.archived_rev).unwrap_or(0),
            }
        };
        let devices = st.linked.iter().filter(|l| !l.watches()).map(view_of).collect();
        let phones = st.linked.iter().filter(|l| l.watches()).map(view_of).collect();
        let mut found: Vec<FoundView> = st
            .conns
            .iter()
            .filter(|(k, c)| !Self::is_linked(st, k) && c.peer_user.is_some() && c.peer_user == st.my_user)
            .map(|(k, c)| FoundView {
                key: k.clone(),
                short: short_of(k).to_string(),
                name: c.name.clone(),
                code: st.asking.get(k).cloned().flatten().unwrap_or_default(),
                asking: st.asking.contains_key(k),
                older: !digits::settles(c),
            })
            .collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        let asks = st.asks.iter().map(|a| AskView { key: a.key.clone(), short: short_of(&a.key).to_string(), name: a.name.clone(), code: a.code.clone() }).collect();
        let lanes: Vec<Lane> = if st.cfg.enabled {
            st.linked
                .iter()
                .filter(|l| !l.watches())
                .filter_map(|l| {
                    let c = st.replicas.get(&l.key)?;
                    let online = caught_up(st.conns.get(&l.key).map(|conn| conn.since), c.fed_at);
                    let tag = DeviceTag { name: self.name_of(st, &l.key), short: short_of(&l.key).to_string(), color: color_of(l), online, last_seen: Some(c.last_seen).filter(|t| *t > 0) };
                    Some(peerfeed::for_windows(short_of(&l.key), &tag, c.display()))
                })
                .flatten()
                .map(|mut lane| {
                    project_here(&mut lane, &st.projects, &st.repos_here);
                    lane
                })
                .collect()
        } else {
            Vec::new()
        };
        let mut bots = Vec::new();
        let mut pr_sessions: BTreeMap<String, Vec<PrSession>> = BTreeMap::new();
        for l in st.linked.iter().filter(|l| st.cfg.enabled && !l.watches()) {
            let Some(c) = st.replicas.get(&l.key) else { continue };
            bots.extend(peerfeed::bots_for_windows(short_of(&l.key), &me.short, &c.replica.bots, &lanes));
            for (pr, s) in peerfeed::pr_sessions_for_windows(short_of(&l.key), c.display()) {
                pr_sessions.entry(pr).or_default().push(s);
            }
        }
        DevicesView { enabled: st.cfg.enabled, me, devices, bots, phones, found, asks, lanes, pr_sessions, machines: self.machines(st) }
    }

    /// This machine and your others that share automations, as their feeds last said, a machine
    /// that's away with what it said before it went (`device-feeds.json`).
    fn machines(&self, st: &State) -> crate::shared::Machines {
        use crate::shared::{Machine, Machines, Me};
        let Some(me) = self.me.get().filter(|_| st.cfg.enabled) else { return Machines::default() };
        let others = st
            .linked
            .iter()
            .filter(|l| !l.watches())
            .filter_map(|l| {
                let c = st.replicas.get(&l.key)?;
                let conn = st.conns.get(&l.key);
                let rank = crate::config::AutomationsRank::from_wire(c.replica.device.shares?, c.replica.device.offload_only);
                let load = caught_up(conn.map(|conn| conn.since), c.fed_at).then(|| c.replica.device.load.as_ref().map(|l| l.level)).flatten();
                Some(Machine {
                    key: l.key.clone(),
                    name: self.name_of(st, &l.key),
                    rank,
                    load,
                    online: conn.is_some(),
                    last_seen: Some(c.last_seen).filter(|t| *t > 0),
                    fed_at: Some(c.fed_at).filter(|t| *t > 0),
                    prs: c.replica.prs.clone(),
                    schedules: c.replica.schedules.clone(),
                    prs_loading: conn.is_some() && c.replica.device.prs_loading,
                })
            })
            .collect();
        Machines { me: Some(Me { key: me.hex.clone(), rank: st.cfg.automations, load: None }), others }
    }
}
