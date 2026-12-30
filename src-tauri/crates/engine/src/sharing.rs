//! Project sharing is independent of personal device links. Only this projection, made from the
//! local board, may leave the machine. The same function supplies the publisher's preview and the
//! ids that may be opened. In particular, a visitor or a copied conversation can't confer access
//! to another project. Terminal activity, account names and approval details have no fields in the
//! public view. A file goes only from a conversation shared with its files, by its name (`files_of`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{boundary, config::Config, decisions, model::{Board, Lane, Origin, Session, ELSEWHERE}, peerproto, transcript};
mod history;
mod identity;
mod people;
pub mod contacts;
pub mod account;
mod computers;
pub mod team;
pub mod tasks;
pub mod teambots;
pub mod network;
pub mod teamlanes;
pub mod overlaps;
use codealong_peer::sharing::{ProjectFeed, SharedFiles, SharedWorktree, SharedSession, SharedPull, SharedPage, SharedTurn, SharedTask, SharedWork, ShareChoices, ShareLevel};

/// Whether a room's message is a record of a team todo or a shared bot, which shows where those do
/// and never as something said.
fn record(m: &codealong_peer::sharing::TeamMessage) -> bool {
    tasks::record(m) || teambots::record(m)
}

/// Activity publishes worktrees, branch names, PR status and session status. Titles, conversation
/// text and personal todo titles can be switched off independently.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct PublishOptions {
    pub activity: bool,
    pub titles: bool,
    pub conversations: bool,
    /// With `conversations`: the pictures their prompts and replies show, and the files their agents
    /// handed over. Off until it's chosen, for a team that shared conversations before it too.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub files: bool,
    #[serde(default)]
    pub helpers: bool,
    /// Legacy switch (pre-`bots`/`protected`): carried over as `ShareLevel::Titles` for any of
    /// `bots` or `protected` that hasn't been set explicitly. Never auto-upgrades to `All`.
    #[serde(default, rename = "titlesOnly")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub titles_only: bool,
    /// How much of this computer's bots (their current sessions and work) is shared with the team:
    /// `off`, `titles`, or `all`. When absent, carries over from `titles_only`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub bots: Option<ShareLevel>,
    /// How much of sessions on protected (`[[boundaries]]`) accounts is shared with the team:
    /// `off`, `titles`, or `all` (full sharing only for boundaries listing this project in
    /// `share_teams`; other boundaries stay title-only). When absent, carries over from `titles_only`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub protected: Option<ShareLevel>,
    pub todos: bool,
    // Local permission only. Never inherited by a newly linked computer.
    #[serde(default, rename = "agentLinks")]
    pub agent_links: bool,
    // The same, for asking a teammate about a PR in an agent's own words (network/requests.rs).
    #[serde(default, rename = "agentAsks")]
    pub agent_asks: bool,
}

impl PublishOptions {
    /// Effective bot sharing level, carrying over legacy `titles_only = true` as `Titles` alone.
    pub fn bot_level(&self) -> ShareLevel {
        // Retire once saved project-sharing.json files from builds without explicit bots/protected
        // levels have been re-saved.
        let level = self.bots.unwrap_or(if self.titles_only { ShareLevel::Titles } else { ShareLevel::Off });
        match level {
            ShareLevel::Off => ShareLevel::Off,
            ShareLevel::Titles if self.activity && self.titles => ShareLevel::Titles,
            ShareLevel::Titles => ShareLevel::Off,
            ShareLevel::All if self.activity => ShareLevel::All,
            ShareLevel::All => ShareLevel::Off,
        }
    }

    /// Effective protected-account sharing level, carrying over legacy `titles_only = true` as
    /// `Titles` alone.
    pub fn protected_level(&self) -> ShareLevel {
        // Retire once saved project-sharing.json files from builds without explicit bots/protected
        // levels have been re-saved.
        let level = self.protected.unwrap_or(if self.titles_only { ShareLevel::Titles } else { ShareLevel::Off });
        match level {
            ShareLevel::Off => ShareLevel::Off,
            ShareLevel::Titles if self.activity && self.titles => ShareLevel::Titles,
            ShareLevel::Titles => ShareLevel::Off,
            ShareLevel::All if self.activity => ShareLevel::All,
            ShareLevel::All => ShareLevel::Off,
        }
    }

    /// What teammates are told of these: what each comes to with the ones it goes with, and not
    /// what your own agents may do.
    pub fn choices(&self) -> ShareChoices {
        let (activity, titles, conversations) = (self.activity, self.activity && self.titles, self.activity && self.conversations);
        let (bots, protected) = (self.bot_level(), self.protected_level());
        ShareChoices {
            activity, titles, conversations,
            files: conversations && self.files, helpers: activity && self.helpers,
            titles_only: bots != ShareLevel::Off || protected != ShareLevel::Off,
            bots, protected,
            todos: activity && self.todos,
        }
    }
}

/// A project may keep growing through repo patterns. The publisher confirms concrete repos
/// (and individual folders for lanes without a slug) first. Only new worktrees follow a repo.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Publication {
    salt: String,
    project: String,
    sources: BTreeSet<String>,
    pub options: PublishOptions,
}

fn source(l: &Lane) -> String {
    match &l.repo_slug {
        Some(slug) => format!("repo:{slug}"),
        None => format!("path:{}", l.path),
    }
}

fn local(l: &Lane, project: &str) -> bool {
    l.project == project && l.device.is_none() && !l.hidden && !l.chats && !l.starts_chats
}

fn configured(cfg: &Config, board: &Board, project: &str) -> bool {
    !board.loading && project != ELSEWHERE && !project.is_empty()
        && board.project_rules == cfg.projects && cfg.projects.iter().filter(|p| p.name == project).count() == 1
}

/// Raw session keys and lane paths are kept only here, for the publisher's local actions.
#[derive(Default)]
pub struct Projection {
    pub feed: ProjectFeed,
    pub keys: BTreeMap<String, String>,
}

impl Publication {
    pub fn new(project: &str) -> Self {
        Self { salt: peerproto::nonce(), project: project.to_owned(), sources: BTreeSet::new(), options: Default::default() }
    }

    pub fn project(&self) -> &str {
        &self.project
    }

    /// The repos it shares, as `owner/name`.
    pub fn repos(&self) -> impl Iterator<Item = &str> {
        self.sources.iter().filter_map(|s| s.strip_prefix("repo:"))
    }

    fn sessions(&self, cfg: &Config, board: &Board) -> Result<Self> {
        self.preview(cfg, board, PublishOptions { activity: true, titles: true, conversations: true, helpers: true, ..Default::default() })
    }

    pub fn preview(&self, cfg: &Config, board: &Board, options: PublishOptions) -> Result<Self> {
        ensure!(configured(cfg, board, &self.project), "Wait for a configured project to finish loading.");
        let sources = board.lanes.iter().filter(|l| local(l, &self.project)).map(source).collect();
        Ok(Self { sources, options, ..self.clone() })
    }

    /// Compare with the preview the person actually approved, including a wildcard match that
    /// arrived while the sheet was open.
    pub fn scope(&self) -> String {
        self.id("scope", &serde_json::to_string(&self.sources).expect("source strings"))
    }

    fn id(&self, kind: &str, key: &str) -> String {
        let mut hash = Sha256::new();
        hash.update(self.salt.as_bytes());
        hash.update(kind.as_bytes());
        hash.update(key.as_bytes());
        data_encoding::HEXLOWER.encode(&hash.finalize()[..16])
    }

    /// The id the team knows a bot of this computer's by (network/botasks.rs): this publication's
    /// own, never the bot's.
    pub fn bot_id(&self, bot: &str) -> String {
        self.id("bot", bot)
    }

    fn includes(&self, l: &Lane) -> bool {
        local(l, &self.project) && self.sources.contains(&source(l))
    }

    pub fn project_view(&self, cfg: &Config, board: &Board) -> Projection {
        if !self.options.activity || !configured(cfg, board, &self.project) {
            return Projection::default();
        }
        let mut out = Projection::default();
        let mut outside = BTreeSet::new();
        let mut inside = BTreeSet::new();
        for lane in &board.lanes {
            if self.includes(lane) {
                inside.insert(&lane.id);
            } else {
                outside.extend(lane.sessions.iter().map(|s| &s.key));
            }
        }
        let allowed = self.shared_sessions(cfg, board, &outside);
        let named = self.named_sessions(cfg, board, &outside);
        for lane in board.lanes.iter().filter(|l| inside.contains(&l.id)) {
            let mut sessions = Vec::new();
            for s in &lane.sessions {
                let whole = allowed.contains(s.key.as_str());
                if !whole && !named.contains(s.key.as_str()) {
                    continue;
                }
                let id = self.id("session", &s.key);
                out.keys.insert(id.clone(), s.key.clone());
                sessions.push(SharedSession {
                    id, status: s.status, at: s.last_activity, title: self.options.titles.then(|| {
                        let text = s.bot.as_ref().map(|b| b.name.as_str()).filter(|n| !n.trim().is_empty()).unwrap_or(&s.title);
                        crate::util::clip(text, 180)
                    }),
                    // One listed by its title alone says nothing of the session it works for.
                    parent: s.helper.as_ref().filter(|_| whole).and_then(|h| h.parent.as_ref()).filter(|p| allowed.contains(p.as_str())).map(|k| self.id("session", k)),
                    conversation: whole && self.options.conversations,
                    // Picked from what its title and first prompt say, so it goes where titles do. One
                    // listed by its title alone wears the face of the bot it works for, if any.
                    emblem: s.emblem.clone().filter(|_| whole && self.options.titles),
                });
            }
            // A worktree only an incognito session works in names its work by its branch.
            if sessions.is_empty() && lane.origin != Origin::Main && lane.sessions.iter().any(|s| s.incognito.is_some()) {
                continue;
            }
            out.feed.worktrees.push(SharedWorktree {
                id: self.id("lane", &lane.id),
                repo: lane.repo_slug.clone().unwrap_or_else(|| lane.repo.clone()),
                branch: lane.branch.clone(), sessions,
                pr: lane.pr.as_ref().map(|p| SharedPull {
                    number: p.number, state: p.state, passed: p.checks.passed, failed: p.checks.failed, pending: p.checks.pending,
                }),
            });
        }
        out.feed.prs = Some(self.pull_work(board, &out.keys));
        // A todo assigned directly to the project needs no links. Every link it does have must be shared.
        if self.options.todos {
            let visible: BTreeSet<_> = out.keys.values().filter(|k| allowed.contains(k.as_str())).collect();
            out.feed.todos = board.todos.iter().filter(|t| {
                !t.private_copy && t.project == self.project && t.archived_at.is_none() && t.worktrees.iter().all(|id| inside.contains(id))
                    && t.sessions.iter().all(|k| visible.contains(k)) && t.primary.as_ref().is_none_or(|p| visible.contains(&p.session))
            }).map(|t| SharedTask { id: self.id("todo", &t.id), title: crate::util::clip(&t.title, 180), done: t.done_at.is_some() }).collect();
        }
        out
    }

    /// Which of the sessions listed (`keys`, by their ids) worked on each PR, as the board links them
    /// (board/prs.rs `pr_items`), in the repos shared: a PR elsewhere isn't the team's to hear of.
    /// Not a review of one, which reads its work.
    fn pull_work(&self, board: &Board, keys: &BTreeMap<String, String>) -> Vec<SharedWork> {
        let reviews: BTreeSet<&str> = board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.helper.as_ref().is_some_and(|h| h.pr.is_some())).map(|s| s.key.as_str()).collect();
        let ids: BTreeMap<&str, &String> = keys.iter().filter(|(_, key)| !reviews.contains(key.as_str())).map(|(id, key)| (key.as_str(), id)).collect();
        let mut out: Vec<SharedWork> = board.prs.iter().filter(|p| self.sources.contains(&format!("repo:{}", p.repo_slug))).filter_map(|p| {
            let mut worked: Vec<_> = p.sessions.iter().filter_map(|s| Some((p.primary.as_ref() != Some(&s.key), *ids.get(s.key.as_str())?))).collect();
            worked.sort_by_key(|(later, _)| *later);
            (!worked.is_empty()).then(|| SharedWork { repo: p.repo_slug.clone(), number: p.number, sessions: worked.into_iter().map(|(_, id)| id.clone()).collect() })
        }).collect();
        // By name, since the board has the PRs in the order they last moved, and each new order
        // would be a new feed to sign and send.
        out.sort_by(|a, b| (&a.repo, a.number).cmp(&(&b.repo, b.number)));
        out
    }

    // Only a helper explicitly started by a published session may join it (or, when bots are
    // fully shared, a helper working under a published bot's current session).
    // Walk outwards from eligible roots so a hidden ancestor, orphan or cycle
    // cannot confer access, regardless of lane order.
    fn shared_sessions<'a>(&self, cfg: &Config, board: &'a Board, outside: &BTreeSet<&String>) -> BTreeSet<&'a str> {
        let bots_all = self.options.bot_level() == ShareLevel::All;
        let mut children = BTreeMap::<&str, Vec<&str>>::new();
        let mut ready = Vec::new();
        let mut bot_roots = BTreeSet::new();
        let eligible: Vec<&'a Session> = board.lanes.iter().filter(|l| self.includes(l)).flat_map(|l| &l.sessions)
            .filter(|s| !outside.contains(&s.key) && self.share_session(cfg, board, s))
            .collect();
        for s in &eligible {
            if bots_all && s.bot.as_ref().is_some_and(|b| b.current) && s.helper.is_none()
                && s.origin.as_ref().is_none_or(|o| o.how == crate::model::OriginHow::Started)
            {
                bot_roots.insert(s.key.as_str());
                ready.push(s.key.as_str());
            }
        }
        for s in &eligible {
            if bot_roots.contains(s.key.as_str()) { continue; }
            let review = s.helper.as_ref().is_some_and(|h| h.pr.is_some());
            match (&s.origin, s.helper.as_ref().and_then(|h| h.parent.as_deref())) {
                (None, None) => ready.push(s.key.as_str()),
                (Some(origin), Some(parent)) if self.options.helpers && !review && !s.headless
                    && origin.how == crate::model::OriginHow::Started && origin.key == parent =>
                    children.entry(parent).or_default().push(&s.key),
                (origin, Some(parent)) if bots_all && self.options.helpers && !review && !s.headless
                    && bot_roots.contains(parent) && origin.as_ref().is_none_or(|o| o.how == crate::model::OriginHow::Started) =>
                    children.entry(parent).or_default().push(&s.key),
                (Some(origin), None) if bots_all && self.options.helpers && !s.headless
                    && origin.how == crate::model::OriginHow::Started && bot_roots.contains(origin.key.as_str()) =>
                    children.entry(origin.key.as_str()).or_default().push(&s.key),
                _ => {}
            }
        }
        let mut allowed = BTreeSet::new();
        while let Some(key) = ready.pop() {
            if allowed.insert(key) { ready.extend(children.remove(key).unwrap_or_default()); }
        }
        allowed
    }

    /// The sessions listed by title alone: those on a boundary account that aren't fully shared,
    /// and bots' current sessions or work when bots aren't fully shared. One already shared with
    /// its turns isn't among them, nor a review of a pull request, a run a script reads or a fork.
    fn named_sessions<'a>(&self, cfg: &Config, board: &'a Board, outside: &BTreeSet<&String>) -> BTreeSet<&'a str> {
        let (bots, protected) = (self.options.bot_level(), self.options.protected_level());
        if !self.options.titles || (bots == ShareLevel::Off && protected == ShareLevel::Off) {
            return BTreeSet::new();
        }
        // A bot's helper goes on under the session that took over from the one that started it.
        let started_by = |s: &'a Session| s.helper.as_ref().and_then(|h| h.parent.as_deref())
            .or_else(|| s.origin.as_ref().filter(|o| o.how == crate::model::OriginHow::Started).map(|o| o.key.as_str()));
        let by_key: BTreeMap<&str, &Session> = board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none()).map(|s| (s.key.as_str(), s)).collect();
        // Followed up what started it, each once, so a loop ends.
        let of_a_bot = |s: &'a Session| {
            let mut seen = BTreeSet::new();
            let mut at = started_by(s);
            while let Some(parent) = at.filter(|k| seen.insert(*k)).and_then(|k| by_key.get(k)) {
                if parent.bot.is_some() { return true; }
                at = started_by(parent);
            }
            false
        };
        let list_own_bots = self.options.bots.is_some() && bots != ShareLevel::Off;
        let forked = |s: &Session| s.origin.as_ref().is_some_and(|o| o.how != crate::model::OriginHow::Started);
        board.lanes.iter().filter(|l| self.includes(l)).flat_map(|l| &l.sessions)
            .filter(|s| !outside.contains(&s.key) && !s.headless && !forked(s) && s.helper.as_ref().is_none_or(|h| h.pr.is_none()))
            .filter(|s| {
                let bot_work = s.bot.is_some() || of_a_bot(s);
                let in_boundary = boundary::group_of(cfg, &s.account).is_some();
                (bot_work || in_boundary)
                    && (!bot_work || bots != ShareLevel::Off)
                    && (!in_boundary || protected != ShareLevel::Off)
                    && self.works_here(cfg, board, s, list_own_bots)
            })
            .map(|s| s.key.as_str()).collect()
    }

    fn share_session(&self, cfg: &Config, board: &Board, s: &Session) -> bool {
        let protected_ok = boundary::group_of(cfg, &s.account).is_none()
            || (self.options.protected_level() == ShareLevel::All && boundary::allows_team(cfg, &s.account, &self.project));
        protected_ok && self.works_here(cfg, board, s, self.options.bot_level() == ShareLevel::All)
    }

    /// Whether a session is work of its own in this project alone, and not incognito, which the team
    /// isn't told of at all (incognito.rs).
    fn works_here(&self, cfg: &Config, board: &Board, s: &Session, allow_bots: bool) -> bool {
        let bot_ok = s.bot.as_ref().is_none_or(|b| allow_bots && b.current);
        if s.incognito.is_some() || s.archived || s.visitor.is_some() || !bot_ok || s.orchestrator.is_some()
            || !s.watched.is_empty() || crate::board::started_as_orchestrator(s) {
            return false;
        }
        // Check the actual working folders too. A session can start in one project and move,
        // or visit a repo that a wildcard just added to this same project. A bot's own folder
        // (notes, state files) stays its own and never counts as straying to another project.
        let bot_dir = s.bot.as_ref().map(|b| crate::bots::folder_in(&crate::config::support_dir(), &b.id));
        let own_bot = |p: &str| {
            bot_dir.as_ref().is_some_and(|dir| {
                let path = Path::new(p);
                !path.components().any(|c| matches!(c, std::path::Component::ParentDir)) && path.starts_with(dir)
            })
        };
        let covered = |cwd: &str| {
            board.lanes.iter().filter(|l| !l.path.is_empty() && Path::new(cwd).starts_with(&l.path))
                .max_by_key(|l| l.path.len()).is_some_and(|l| self.includes(l))
        };
        covered(&s.cwd) && s.work.iter().all(|p| covered(p) || own_bot(p))
            && decisions::session_projects(cfg, &board.lanes, &s.key) == Some(vec![Some(self.project.clone())])
    }

    /// Read only the named session's own record. The caller never supplies a local session key,
    /// and no request traverses an origin, the archive, or another machine.
    pub fn conversation(&self, cfg: &Config, board: &Board, id: &str, before: Option<u64>) -> Result<SharedPage> {
        let view = self.project_view(cfg, board);
        if !view.feed.session(id).is_some_and(|s| s.conversation) {
            bail!("Conversation unavailable.");
        }
        let key = view.keys.get(id).ok_or_else(|| anyhow::anyhow!("Conversation unavailable."))?;
        let read = |before| transcript::page(board, cfg, key, before, 50).map_err(|_| anyhow::anyhow!("Conversation unavailable."));
        let page = read(before)?;
        let mut shared = self.words(id, &page);
        if self.options.files {
            // A call whose result starts this page is at the end of the one before.
            let earlier = if starts_in_a_call(&page.items) { page.before.map(|at| read(Some(at))).transpose()?.map(|p| p.items) } else { None };
            shared.files = handed_over(&earlier.unwrap_or_default(), &page.items);
        }
        Ok(shared)
    }

    /// The picture a session shows beside its title, by its id here: the one it has now, whatever
    /// the reader's copy of the feed named. None for a session that isn't shared with its emblem.
    pub fn picture(&self, cfg: &Config, board: &Board, id: &str) -> Option<String> {
        self.project_view(cfg, board).feed.session(id)?.emblem.as_ref()?.picture.clone()
    }

    /// The session here whose files a member may open, by its id: one whose conversation they may
    /// read, while files are shared with those.
    pub fn files_of(&self, cfg: &Config, board: &Board, id: &str) -> Option<String> {
        if !self.options.files { return None; }
        let view = self.project_view(cfg, board);
        view.feed.session(id).filter(|s| s.conversation)?;
        view.keys.get(id).cloned()
    }

    fn words(&self, id: &str, page: &transcript::Page) -> SharedPage {
        let turns = page.items.iter().filter(|i| transcript::said(i))
            .map(|i| SharedTurn {
                id: self.id("turn", &format!("{id}.{}.{}.{}", i.cursor, i.n, i.text)),
                at: i.at, agent: i.kind == "agent", text: crate::util::truncate(&i.text, 16384),
                place: self.options.files.then_some((i.cursor, i.n)),
            }).collect();
        SharedPage { turns, before: page.before, files: Vec::new() }
    }
}

/// Whether a result among `items` is of a call that isn't.
fn starts_in_a_call(items: &[transcript::Item]) -> bool {
    let calls: BTreeSet<&str> = items.iter().filter(|i| i.kind != "result").filter_map(|i| i.id.as_deref()).collect();
    items.iter().any(|i| i.kind == "result" && i.id.as_deref().is_some_and(|id| !calls.contains(id)))
}

/// The files handed over on a page, by the calls that were over on it (presented.rs `finished`), each
/// at the time it was: whoever reads on by time hasn't seen it, however long it waited. `earlier` is
/// the page before, for a call of it whose result is on this one; it's on this one alone.
fn handed_over(earlier: &[transcript::Item], page: &[transcript::Item]) -> Vec<SharedFiles> {
    let outcomes = crate::presented::outcomes(page);
    let calls = earlier.iter().map(|i| (i, false)).chain(page.iter().map(|i| (i, true)));
    calls.filter(|(i, _)| i.kind == "tool" && !i.earlier).filter_map(|(i, here)| {
        let result = i.id.as_ref().and_then(|id| outcomes.get(id));
        let at = crate::presented::finished(i, result).filter(|_| here || result.is_some())?;
        let sent = i.sent.as_ref()?;
        let files: Vec<String> = crate::sentfile::named(&sent.files).into_iter().map(|c| c.written).collect();
        let caption = sent.caption.as_deref().map(|c| crate::util::clip(c, 2000));
        (!files.is_empty()).then(|| SharedFiles { at, place: (i.cursor, i.n), sent: codealong_peer::api::SentFiles { files, caption } })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::todos::Todo;

    pub(super) fn example() -> (Config, Board, Publication) {
        let cfg = Config { projects: vec![serde_json::from_str(r#"{"name":"P","repos":["github.com/test/*"]}"#).unwrap()], ..Config::default() };
        let mut l = lane("/r", vec![session("private-key")]);
        l.repo_slug = Some("test/r".into());
        l.sessions[0].excerpt = Some("customer details".into());
        let b = Board { project_rules: cfg.projects.clone(), lanes: vec![l], ..Board::default() };
        let p = Publication::new("P").preview(&cfg, &b, PublishOptions { activity: true, ..Default::default() }).unwrap();
        (cfg, b, p)
    }

    #[test]
    fn private_copies_never_turn_into_unlinked_team_summaries() {
        let (cfg, mut b, mut p) = example();
        p.options.todos = true;
        let mut t = Todo { id: "t1".into(), title: "Private".into(), project: "P".into(), ..Default::default() };
        b.todos.push(t.clone());
        t.private_copy = true;
        t.id = "t2".into();
        b.todos.push(t);
        assert_eq!(p.project_view(&cfg, &b).feed.todos.len(), 1);
    }

    #[test]
    fn an_incognito_session_isnt_shared() {
        let (mut cfg, mut b, mut p) = example();
        b.lanes[0].origin = Origin::Other;
        let shown = |cfg: &Config, b: &Board, p: &Publication| { let v = p.project_view(cfg, b); (v.keys.len(), v.feed.worktrees.len()) };
        assert_eq!(shown(&cfg, &b, &p), (1, 1));
        b.lanes[0].sessions[0].incognito = Some("private-key".into());
        assert_eq!(shown(&cfg, &b, &p), (0, 0), "nor the worktree, whose branch says what it's at");
        b.lanes[0].origin = Origin::Main;
        assert_eq!(shown(&cfg, &b, &p), (0, 1));
        // Nor by its title alone, as a boundary's sessions can be.
        (p.options.titles, p.options.titles_only) = (true, true);
        cfg.boundaries = vec![crate::config::BoundaryCfg { name: "kept".into(), accounts: vec![b.lanes[0].sessions[0].account.clone()], require_commercial: false, ..Default::default() }];
        assert_eq!(shown(&cfg, &b, &p).0, 0);
        b.lanes[0].sessions[0].incognito = None;
        assert_eq!(shown(&cfg, &b, &p).0, 1, "a boundary's is");
    }

    #[test]
    fn helpers_require_consent_and_a_complete_chain_of_eligible_parents() {
        use crate::model::{Helper, SessionOrigin, OriginHow};
        let (cfg, mut b, mut p) = example();
        let child = |id: &str, parent: &str| {
            let mut s = session(id);
            s.origin = Some(SessionOrigin { key: parent.into(), how: OriginHow::Started });
            s.helper = Some(Helper { parent: Some(parent.into()), ..Default::default() });
            s
        };
        let mut fork = child("fork", "private-key");
        fork.origin.as_mut().unwrap().how = OriginHow::Fork;
        let mut moved = child("moved", "private-key");
        moved.cwd = "/other".into();
        b.lanes[0].sessions.extend([child("grandchild", "child"), child("child", "private-key"),
            child("orphan", "gone"), child("loop", "loop"), fork, moved, child("nested", "moved")]);
        assert_eq!(p.project_view(&cfg, &b).keys.len(), 1);
        p.options.helpers = true;
        let feed = p.project_view(&cfg, &b).feed;
        let sessions = &feed.worktrees[0].sessions;
        assert_eq!(sessions.len(), 3);
        assert_eq!(sessions[1].parent.as_ref(), Some(&sessions[2].id));
        assert_eq!(sessions[2].parent.as_ref(), Some(&sessions[0].id));
        assert!(!serde_json::to_string(&feed).unwrap().contains("private-key"));
        let secret = iroh::SecretKey::generate();
        let me = peerproto::key_hex(&secret.public());
        let mut room = team::Room::create("P", &me, "Alex").unwrap();
        room.history = Some(Default::default());
        room.issue(&secret).unwrap();
        let mut history = room.history.unwrap();
        let mut peer = history.clone();
        history.publish(&room.id, &secret, feed.clone()).unwrap();
        let signed = history.feeds[&me].clone();
        let mut bad = signed.clone();
        bad.feed.worktrees[0].sessions[1].parent = Some("wrong".into());
        assert!(peer.accept_activity(&room.id, bad).is_err());
        // As a replica from before helper links passes it on, which can't read the PRs either.
        let mut flat = signed.clone();
        (flat.helpers, flat.prs, flat.feed.prs) = (None, None, None);
        assert!(peer.accept_activity(&room.id, flat.clone()).is_err());
        for s in &mut flat.feed.worktrees[0].sessions { s.parent = None; }
        assert!(peer.accept_activity(&room.id, flat.clone()).unwrap());
        assert!(peer.accept_activity(&room.id, signed).unwrap());
        assert!(!peer.accept_activity(&room.id, flat).unwrap());
        b.lanes[0].sessions[0].archived = true;
        assert!(p.project_view(&cfg, &b).keys.is_empty());
        assert!(p.conversation(&cfg, &b, &sessions[1].id, None).is_err());
    }

    /// A PR as the board lists it, with what a feed goes by.
    fn pr(repo: &str, number: u64, sessions: &[&str], primary: Option<&str>) -> crate::model::PrItem {
        let sessions: Vec<_> = sessions.iter().map(|k| serde_json::json!({ "key": k, "lane": "/r" })).collect();
        serde_json::from_value(serde_json::json!({
            "key": format!("{repo}#{number}"), "repoSlug": repo, "repo": "r", "project": "P", "number": number, "title": "Add teams", "url": "",
            "state": "open", "author": "sam", "mine": true, "reviewRequested": false, "head": "teams", "base": "main",
            "checks": { "passed": 0, "failed": 0, "pending": 0, "skipped": 0, "failing": [] }, "merge": "unknown", "additions": 0, "deletions": 0, "changedFiles": 0,
            "createdAt": 0, "updatedAt": 0, "mergedAt": null, "closedAt": null, "lanes": [], "sessions": sessions, "primary": primary,
        })).unwrap()
    }

    #[test]
    fn a_feed_says_which_prs_its_own_sessions_worked_on_and_no_others() {
        let (cfg, mut b, mut p) = example();
        let mut review = session("review");
        review.helper = Some(crate::model::Helper { pr: Some("test/r#7".into()), ..Default::default() });
        b.lanes[0].sessions.extend([session("lead"), review, Session { archived: true, ..session("done") }]);
        // Neither on a branch of the PR's nor in a worktree with it: the board's own word is enough.
        b.prs = vec![
            pr("test/r", 9, &["lead"], None),
            pr("test/r", 7, &["private-key", "review", "done", "elsewhere", "lead"], Some("lead")),
            pr("test/r", 8, &["done"], Some("done")),
            pr("secret/r", 1, &["lead"], None),
        ];
        let view = p.project_view(&cfg, &b);
        let said = |view: &Projection| view.feed.prs.clone().unwrap().into_iter()
            .map(|w| (w.repo, w.number, w.sessions.iter().map(|id| view.keys[id].clone()).collect::<Vec<_>>())).collect::<Vec<_>>();
        let is = |number: u64, keys: &[&str]| ("test/r".to_string(), number, keys.iter().map(|k| k.to_string()).collect::<Vec<_>>());
        assert_eq!(said(&view), [is(7, &["lead", "private-key"]), is(9, &["lead"])], "the primary first; none of a review, one that's done or a repo not shared");
        let told = serde_json::to_string(&view.feed).unwrap();
        assert!(!told.contains("secret") && !told.contains("private-key") && !told.contains("done"));
        // The board has them by when they last moved, which alone is nothing new to send.
        b.prs.reverse();
        assert_eq!(p.project_view(&cfg, &b).feed, view.feed);
        p.options.activity = false;
        assert_eq!(p.project_view(&cfg, &b).feed.prs, None);
    }

    /// Each change to a feed has its own proof, so a replica from before it checks and passes on
    /// what it can read. A copy with what that one dropped takes its place.
    #[test]
    fn replicas_from_before_prs_emblems_or_helpers_still_carry_a_feed_with_them() {
        use codealong_peer::sharing::replica::Activity;
        let (_, mut b, _) = example();
        let mut helper = session("child");
        helper.origin = Some(crate::model::SessionOrigin { key: "private-key".into(), how: crate::model::OriginHow::Started });
        helper.helper = Some(crate::model::Helper { parent: Some("private-key".into()), ..Default::default() });
        b.lanes[0].sessions.push(helper);
        b.lanes[0].sessions[0].emblem = Some(crate::model::Emblem { emoji: Some("🦖".into()), picture: None, name: "t rex".into() });
        b.prs = vec![pr("test/r", 7, &["private-key"], None)];
        let (cfg, _, p) = example();
        let p = p.preview(&cfg, &b, PublishOptions { activity: true, titles: true, helpers: true, ..Default::default() }).unwrap();

        let secret = iroh::SecretKey::generate();
        let me = peerproto::key_hex(&secret.public());
        let mut room = team::Room::create("P", &me, "Alex").unwrap();
        room.history = Some(Default::default());
        room.issue(&secret).unwrap();
        let mut history = room.history.unwrap();
        let fresh = history.clone();
        history.publish(&room.id, &secret, p.project_view(&cfg, &b).feed).unwrap();
        let signed = history.feeds[&me].clone();
        assert!(signed.helpers.is_some() && signed.emblems.is_some() && signed.prs.is_some());

        // What a build that never heard of `fields` reads of it, and so passes on.
        let read_without = |fields: &[&str], proofs: &[&str]| -> Activity {
            let mut v = serde_json::to_value(&signed).unwrap();
            for f in proofs { v.as_object_mut().unwrap().remove(*f); }
            v["feed"].as_object_mut().unwrap().remove("prs");
            for s in v["feed"]["worktrees"][0]["sessions"].as_array_mut().unwrap() {
                for f in fields { s.as_object_mut().unwrap().remove(*f); }
            }
            serde_json::from_value(v).unwrap()
        };
        let before_prs = read_without(&[], &["prs"]);
        let before_emblems = read_without(&["emblem"], &["prs", "emblems"]);
        let before_helpers = read_without(&["emblem", "parent"], &["prs", "emblems", "helpers"]);
        // The hash each of those builds checks is of the feed as it reads it.
        let hash = |a: &Activity| codealong_peer::replication::digest(&serde_json::to_vec(&a.feed).unwrap());
        assert_eq!(before_prs.emblems.as_ref().unwrap().hash, hash(&before_prs));
        assert_eq!(before_emblems.helpers.as_ref().unwrap().hash, hash(&before_emblems));
        assert_eq!(before_helpers.proof.hash, hash(&before_helpers));

        let mut peer = fresh.clone();
        for a in [&before_helpers, &before_emblems, &before_prs, &signed] { assert!(peer.accept_activity(&room.id, a.clone()).unwrap()); }
        for a in [&before_helpers, &before_emblems, &before_prs, &signed] { assert!(!peer.accept_activity(&room.id, a.clone()).unwrap()); }
        assert_eq!(peer.feeds[&me].feed, signed.feed);

        // An emblem changed or added on the way is refused, with or without its proof.
        let mut changed = signed.clone();
        changed.feed.worktrees[0].sessions[0].emblem.as_mut().unwrap().name = "other".into();
        assert!(fresh.clone().accept_activity(&room.id, changed.clone()).is_err());
        changed.emblems = None;
        assert!(fresh.clone().accept_activity(&room.id, changed).is_err());
        // Nor are the PRs a session worked on.
        let mut claimed = signed.clone();
        claimed.feed.prs.as_mut().unwrap()[0].number = 8;
        assert!(fresh.clone().accept_activity(&room.id, claimed.clone()).is_err());
        claimed.prs = None;
        assert!(fresh.clone().accept_activity(&room.id, claimed).is_err());
    }

    #[test]
    fn what_teammates_are_told_of_the_choices_is_what_they_come_to() {
        let every = PublishOptions { activity: true, titles: true, conversations: true, files: true, helpers: true, titles_only: true, bots: None, protected: None, todos: true, agent_links: true, agent_asks: true };
        assert_eq!(every.choices(), ShareChoices { activity: true, titles: true, conversations: true, files: true, helpers: true, titles_only: true, bots: ShareLevel::Titles, protected: ShareLevel::Titles, todos: true });
        let some = PublishOptions { titles: false, conversations: false, ..every.clone() }.choices();
        assert_eq!(some, ShareChoices { activity: true, helpers: true, todos: true, ..Default::default() }, "files go with conversations, and title-only bots/protected with titles");
        let full = PublishOptions { bots: Some(ShareLevel::All), protected: Some(ShareLevel::All), ..every.clone() };
        assert_eq!(full.choices(), ShareChoices { activity: true, titles: true, conversations: true, files: true, helpers: true, titles_only: true, bots: ShareLevel::All, protected: ShareLevel::All, todos: true });
        assert_eq!(PublishOptions { activity: false, ..full }.choices(), ShareChoices::default());
        // What your agents may do is between you and them.
        assert!(!serde_json::to_string(&some).unwrap().contains("gent"));
    }

    #[test]
    fn files_go_with_a_conversation_only_once_theyre_shared_too() {
        use crate::transcript::{item, Item, Page};
        let (cfg, b, mut p) = example();
        p.options = PublishOptions { activity: true, titles: true, conversations: true, ..Default::default() };
        let id = p.project_view(&cfg, &b).keys.into_keys().next().unwrap();
        let page = || Page { before: None, after: 0, items: vec![Item { cursor: 20, ..item(6, "you", "Draw it") }, Item { cursor: 60, ..item(9, "agent", "Drawn.") }] };
        let without = p.words(&id, &page());
        assert!(without.turns.iter().all(|t| t.place.is_none()));
        assert_eq!(p.files_of(&cfg, &b, &id), None);

        p.options.files = true;
        assert_eq!(p.words(&id, &page()).turns.iter().map(|t| t.place).collect::<Vec<_>>(), [Some((20, 0)), Some((60, 0))]);
        assert_eq!(p.files_of(&cfg, &b, &id).as_deref(), Some("private-key"));
        // They go with the conversation, and stop with it.
        p.options.conversations = false;
        assert_eq!(p.files_of(&cfg, &b, &id), None);
        // A team that shared conversations before files could be shares none until it's chosen.
        let before: PublishOptions = serde_json::from_str(r#"{"activity":true,"titles":true,"conversations":true,"todos":false}"#).unwrap();
        assert!(!before.files && !Publication::new("P").sessions(&cfg, &b).unwrap().options.files);
    }

    #[test]
    fn a_page_has_the_files_of_the_calls_that_were_over_on_it() {
        use crate::transcript::{item, Item};
        use codealong_peer::api::SentFiles;
        let call = |id: &str, cursor: u64| Item { id: Some(id.into()), sent: Some(SentFiles { files: vec![format!("/w/shop/out/{id}.png")], caption: Some("Look".into()) }), cursor, n: 1, ..item(cursor as i64, "tool", "Bash") };
        let result = |id: &str, at: i64, failed: bool| Item { id: Some(id.into()), failed, ..item(at, "result", "") };
        let shown = |earlier: &[Item], page: &[Item]| handed_over(earlier, page).into_iter().map(|f| (f.sent.files.join(" "), f.place, f.at)).collect::<Vec<_>>();
        let is = |name: &str, cursor: u64, at: i64| (name.to_string(), (cursor, 1), at);

        let page = [call("hero", 40), call("refused", 50), call("waits", 60), result("hero", 70, false), result("refused", 71, true)];
        assert_eq!(shown(&[], &page), [is("hero.png", 40, 70)], "by name, when it was over, and none that waits or was refused");
        // Its result on the next page, it's on that one and not on this.
        let next = [result("waits", 90, false), item(95, "agent", "Drawn.")];
        assert!(starts_in_a_call(&next) && !starts_in_a_call(&page));
        assert_eq!(shown(&page, &next), [is("waits.png", 60, 90)]);
        assert!(shown(&page, &[result("waits", 90, true)]).is_empty());
        // One whose harness keeps the output on the call is over once it's there.
        let own = Item { id: None, ..call("own", 80) };
        assert!(shown(&[], &[own.clone()]).is_empty());
        let over = Item { output: Some("Shown".into()), ..own };
        assert_eq!((shown(&[], &[over.clone()]), shown(&[over.clone()], &[]).len(), shown(&[], &[Item { failed: true, ..over }]).len()), (vec![is("own.png", 80, 80)], 0, 0));
    }

    #[test]
    fn an_emblem_goes_where_its_title_does_and_its_picture_is_found_by_the_session() {
        let (cfg, mut b, mut p) = example();
        let emblem = crate::model::Emblem { emoji: None, picture: Some("0123456789abcdef.png".into()), name: "spool".into() };
        b.lanes[0].sessions[0].emblem = Some(emblem.clone());
        let shown = |p: &Publication, b: &Board| p.project_view(&cfg, b).feed.worktrees[0].sessions[0].clone();
        let id = shown(&p, &b).id;
        assert_eq!((shown(&p, &b).emblem, p.picture(&cfg, &b, &id)), (None, None), "not without titles");
        p.options.titles = true;
        assert_eq!((shown(&p, &b).emblem, p.picture(&cfg, &b, &id)), (Some(emblem), Some("0123456789abcdef.png".into())));
        assert_eq!(p.picture(&cfg, &b, "0123456789abcdef.png"), None, "by the session's id alone");

        // One listed by title alone, on a boundary's account.
        let mut cfg = cfg.clone();
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "protected".into(), accounts: vec![b.lanes[0].sessions[0].account.clone()], ..Default::default() });
        p.options.titles_only = true;
        let listed = p.project_view(&cfg, &b).feed.worktrees[0].sessions[0].clone();
        assert!(listed.title.is_some() && listed.emblem.is_none());
        assert_eq!(p.picture(&cfg, &b, &id), None);
    }

    #[test]
    fn session_setup_shares_conversation_access_but_never_prompt_text_in_activity() {
        let (cfg, b, _) = example();
        let p = Publication::new("P").sessions(&cfg, &b).unwrap();
        let feed = p.project_view(&cfg, &b).feed;
        let session = &feed.worktrees[0].sessions[0];
        assert!(session.title.is_some() && session.conversation);
        assert!(!p.options.todos && !p.options.agent_links);
        assert!(!serde_json::to_string(&feed).unwrap().contains("customer details"));
        let legacy = serde_json::from_str::<team::TeamChange>(r#"{"kind":"create","name":"Sam"}"#).unwrap();
        assert!(matches!(legacy, team::TeamChange::Create {sessions: None, ..}));
    }

    #[test]
    fn session_list_respects_membership_and_hosted_activity_expiry() {
        use codealong_peer::sharing::{ProjectMember, TeamActivity};
        let (cfg, b, p) = example();
        let mut room = team::Room::create("P", "a", "Alex").unwrap();
        let mut live = team::Live::default();
        room.members.push(ProjectMember {id: "b".into(), name: "Sam".into(), comment: false});
        for id in ["a", "b", "former"] {
            live.present.insert(id.into(), (1, TeamActivity {
                member: id.into(), presence: Default::default(), feed: p.project_view(&cfg, &b).feed,
            }));
        }
        let rows = room.sessions("P", "a", &live, 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].owner, "b");
        assert_eq!(rows[0].worktrees[0].sessions.len(), 1);
        let expired = room.sessions("P", "a", &live, 1 + team::LEASE);
        assert!(expired[0].offline && expired[0].worktrees.is_empty());
        room.waiting = Some(Default::default());
        assert!(room.sessions("P", "a", &live, 1).is_empty());
        room.waiting = None;
        room.revoked = true;
        assert!(room.sessions("P", "a", &live, 1).is_empty());
    }

    #[test]
    fn metadata_is_an_allowlist_with_private_project_specific_ids() {
        let (cfg, b, p) = example();
        let v = p.project_view(&cfg, &b);
        let json = serde_json::to_string(&v.feed).unwrap();
        for term in ["private-key", "customer", "account", "title\":\"", "cwd", "path", "terminal"] {
            assert!(!json.contains(term), "{json}");
        }
        assert_eq!(v.keys.len(), 1);
        assert_eq!(p.project_view(&cfg, &b).feed, v.feed);
        let other = Publication::new("P").preview(&cfg, &b, p.options.clone()).unwrap();
        assert_ne!(other.project_view(&cfg, &b).keys, v.keys);
        assert!(p.conversation(&cfg, &b, v.keys.keys().next().unwrap(), None).is_err());
        assert_eq!(Publication::new("P").project_view(&cfg, &b).feed, ProjectFeed::default());
    }

    #[test]
    fn an_approved_repo_grows_worktrees_but_a_wildcard_cannot_grow_the_grant() {
        let (cfg, mut b, p) = example();
        let mut added = lane("/new", vec![]);
        added.repo_slug = Some("test/new".into());
        b.lanes.push(added);
        b.lanes.push(Lane { repo_slug: Some("test/r".into()), ..lane("/second", vec![]) });
        let v = p.project_view(&cfg, &b);
        assert_eq!(v.feed.worktrees.len(), 2);
        assert!(v.feed.worktrees.iter().all(|w| w.repo == "test/r"));
        assert_ne!(p.preview(&cfg, &b, p.options.clone()).unwrap().scope(), p.scope());
        b.lanes[0].sessions[0].work.push("/new/src".into());
        assert!(p.project_view(&cfg, &b).keys.is_empty());
        b.project_rules.clear();
        assert!(p.project_view(&cfg, &b).feed.worktrees.is_empty());
    }

    #[test]
    fn visits_boundary_accounts_and_cross_project_todos_do_not_travel() {
        let (mut cfg, mut b, mut p) = example();
        p.options = PublishOptions { activity: true, titles: true, conversations: true, todos: true, ..Default::default() };
        b.todos.push(Todo { project: "P".into(), ..Todo::default() });
        assert_eq!(p.project_view(&cfg, &b).feed.todos.len(), 1);
        b.todos.clear();
        b.todos.push(Todo { project: "P".into(), sessions: vec!["private-key".into()], ..Todo::default() });
        assert_eq!(p.project_view(&cfg, &b).feed.todos.len(), 1);
        let mut visit = lane("/q", vec![Session { visitor: Some("worked here".into()), ..session("private-key") }]);
        visit.project = "Q".into();
        b.lanes.push(visit);
        assert!(p.project_view(&cfg, &b).keys.is_empty());
        assert!(p.project_view(&cfg, &b).feed.todos.is_empty());
        b.lanes.pop();
        let account = b.lanes[0].sessions[0].account.clone();
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "protected".into(), accounts: vec![account], ..Default::default() });
        assert!(p.project_view(&cfg, &b).keys.is_empty());
    }

    #[test]
    fn work_left_out_for_whose_it_is_is_listed_by_title_alone_once_you_say_so() {
        use crate::model::{Helper, SessionBot, SessionOrigin, OriginHow};
        let (mut cfg, mut b, mut p) = example();
        p.options = PublishOptions { activity: true, titles: true, conversations: true, helpers: true, todos: true, ..Default::default() };
        let titled = |id: &str| Session { title: format!("Work {id}"), ..session(id) };
        let from = |id: &str, parent: &str, how: OriginHow| Session { origin: Some(SessionOrigin { key: parent.into(), how }), helper: Some(Helper { parent: Some(parent.into()), ..Default::default() }), ..titled(id) };
        let bot = Session { bot: Some(SessionBot { id: "b".into(), current: true, ..Default::default() }), ..titled("bot") };
        let mut review = from("review", "bot", OriginHow::Started);
        review.helper = Some(Helper { pr: Some("test/r#7".into()), ..Default::default() });
        let started = Session { helper: None, ..from("started", "bot", OriginHow::Started) };
        let away = Session { cwd: "/other".into(), ..from("away", "bot", OriginHow::Started) };
        // One you put under the bot has no origin of its own.
        let attached = Session { origin: None, ..from("attached", "bot", OriginHow::Started) };
        let mut handed = from("handed", "bot", OriginHow::Started);
        handed.origin.as_mut().unwrap().key = "earlier".into();
        let run = Session { headless: true, ..from("run", "bot", OriginHow::Started) };
        let protected = Session { account: "kept".into(), excerpt: Some("customer details".into()), ..titled("protected") };
        b.lanes[0].sessions.extend([bot, from("child", "bot", OriginHow::Started), from("grandchild", "child", OriginHow::Started), started,
            from("fork", "bot", OriginHow::Fork), from("orphan", "gone", OriginHow::Started), from("loop", "loop", OriginHow::Started), review, away, run, handed, attached, protected]);
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "protected".into(), accounts: vec!["kept".into()], ..Default::default() });
        b.todos.push(Todo { project: "P".into(), title: "Private".into(), sessions: vec!["protected".into()], ..Todo::default() });
        assert_eq!(p.project_view(&cfg, &b).keys.len(), 1);

        p.options.titles_only = true;
        let v = p.project_view(&cfg, &b);
        let mut listed: Vec<&str> = v.keys.values().map(String::as_str).collect();
        listed.sort();
        assert_eq!(listed, ["attached", "child", "grandchild", "handed", "private-key", "protected", "started"]);
        for s in &v.feed.worktrees[0].sessions {
            let yours = v.keys[&s.id] == "private-key";
            assert_eq!((s.conversation, s.parent.is_none(), s.title.is_some()), (yours, true, true));
            assert!(yours || p.conversation(&cfg, &b, &s.id, None).is_err());
        }
        let json = serde_json::to_string(&v.feed).unwrap();
        assert!(!json.contains("customer details") && v.feed.todos.is_empty(), "nor what a protected session's todo says: {json}");
        // It goes by titles, so with them off there's nothing to list.
        p.options.titles = false;
        assert_eq!(p.project_view(&cfg, &b).keys.len(), 1);
        // Nobody who shared before has chosen it, nor does a new team start with it.
        assert!(!serde_json::from_str::<PublishOptions>(r#"{"activity":true,"titles":true,"conversations":true,"todos":false}"#).unwrap().titles_only);
        assert!(!Publication::new("P").sessions(&cfg, &b).unwrap().options.titles_only);
    }

    #[test]
    fn conversations_keep_only_messages_and_anchors_change_if_text_is_rewritten() {
        let p = Publication::new("P");
        let page = |text| transcript::Page {
            items: vec![transcript::item(1, "tool", "private"), transcript::item(2, "agent", text),
                transcript::Item { input: Some("command".into()), ..transcript::item(3, "you", "command output") },
                transcript::Item { withdrawn: true, ..transcript::item(3, "you", "private") },
                transcript::Item { earlier: true, ..transcript::item(4, "agent", "private") }],
            before: Some(1), after: 10,
        };
        let first = p.words("s", &page("a\nb"));
        assert_eq!(first.turns.len(), 1);
        assert_eq!(first.turns[0].text, "a\nb");
        assert_ne!(first.turns[0].id, p.words("s", &page("next")).turns[0].id);
    }

    #[test]
    fn bots_and_protected_accounts_follow_share_levels_and_boundary_share_teams() {
        use crate::model::{Emblem, Helper, OriginHow, SessionBot, SessionOrigin};
        let (mut cfg, mut b, mut p) = example();
        p.options = PublishOptions {
            activity: true, titles: true, conversations: true, helpers: true, todos: true,
            ..Default::default()
        };
        let titled = |id: &str| Session { title: format!("Work {id}"), ..session(id) };
        let from = |id: &str, parent: &str, how: OriginHow| Session {
            origin: Some(SessionOrigin { key: parent.into(), how }),
            helper: Some(Helper { parent: Some(parent.into()), ..Default::default() }),
            ..titled(id)
        };
        let face = Emblem { emoji: Some("🛡️".into()), picture: None, name: "shield".into() };
        let mut bot = Session {
            account: "kept".into(),
            emblem: Some(face.clone()),
            bot: Some(SessionBot { id: "b-1".into(), slug: "triage".into(), name: "Triage".into(), n: 2, current: true, ..Default::default() }),
            ..titled("bot")
        };
        // Bot editing its own notes folder stays inside the project.
        bot.work.push(crate::bots::folder_in(&crate::config::support_dir(), "b-1").join("notes.md").to_string_lossy().into_owned());
        let old_bot = Session {
            account: "kept".into(),
            bot: Some(SessionBot { id: "b-1".into(), slug: "triage".into(), name: "Triage".into(), n: 1, current: false, ..Default::default() }),
            ..titled("old-bot")
        };
        let open_bot = Session {
            bot: Some(SessionBot { id: "b-2".into(), slug: "ops".into(), name: "Ops".into(), n: 1, current: true, ..Default::default() }),
            ..titled("open-bot")
        };
        let mut child = from("child", "bot", OriginHow::Started);
        child.account = "kept".into();
        let mut handed = from("handed", "bot", OriginHow::Started);
        handed.account = "kept".into();
        handed.origin.as_mut().unwrap().key = "old-bot".into();
        let mut attached = Session { origin: None, ..from("attached", "bot", OriginHow::Started) };
        attached.account = "kept".into();
        let mut review = from("review", "bot", OriginHow::Started);
        review.account = "kept".into();
        review.helper.as_mut().unwrap().pr = Some("test/r#7".into());
        let open_child = from("open-child", "open-bot", OriginHow::Started);
        let protected = Session { account: "kept".into(), ..titled("protected") };
        let other_boundary = Session { account: "client-acc".into(), ..titled("client") };
        b.lanes[0].sessions.extend([bot, old_bot, open_bot, child, handed, attached, review, open_child, protected, other_boundary]);
        cfg.boundaries = vec![
            crate::config::BoundaryCfg { name: "work".into(), accounts: vec!["kept".into()], ..Default::default() },
            crate::config::BoundaryCfg { name: "client".into(), accounts: vec!["client-acc".into()], ..Default::default() },
        ];
        b.todos.push(Todo { project: "P".into(), title: "Protected todo".into(), sessions: vec!["protected".into()], ..Todo::default() });

        // Legacy titlesOnly (without explicit `bots`) keeps bots' own sessions off the list so
        // upgrading never publishes more than people approved, while still listing bot helpers
        // and protected accounts by title alone.
        p.options.titles_only = true;
        let v = p.project_view(&cfg, &b);
        fn listed(v: &Projection) -> BTreeMap<&str, (bool, Option<&str>)> {
            let mut m: BTreeMap<&str, (bool, Option<&str>)> = v.feed.worktrees[0].sessions.iter()
                .map(|s| (v.keys[&s.id].as_str(), (s.conversation, s.parent.as_deref().and_then(|pid| v.keys.get(pid).map(String::as_str)))))
                .collect();
            m.remove("private-key");
            m
        }
        let legacy = listed(&v);
        assert!(!legacy.contains_key("bot") && !legacy.contains_key("open-bot") && !legacy.contains_key("old-bot"), "legacy titlesOnly excludes bots' own sessions: {legacy:?}");
        assert!(legacy.contains_key("child") && legacy.contains_key("open-child") && legacy.contains_key("protected") && legacy.contains_key("client") && !legacy.contains_key("review"));
        assert!(legacy.values().all(|(conv, parent)| !conv && parent.is_none()), "legacy titlesOnly never opens conversations");
        assert!(v.feed.todos.is_empty());

        // Explicitly choosing bots=Titles lists current bot sessions too (still never older
        // rotations or conversations).
        p.options.bots = Some(ShareLevel::Titles);
        p.options.protected = Some(ShareLevel::Titles);
        let v = p.project_view(&cfg, &b);
        let explicit_titles = listed(&v);
        assert!(explicit_titles.contains_key("bot") && explicit_titles.contains_key("open-bot") && !explicit_titles.contains_key("old-bot"), "only current bots: {explicit_titles:?}");
        assert!(explicit_titles.contains_key("child") && explicit_titles.contains_key("protected") && explicit_titles.contains_key("client") && !explicit_titles.contains_key("review"));
        assert!(explicit_titles.values().all(|(conv, parent)| !conv && parent.is_none()), "Titles never opens conversations");
        assert!(v.feed.todos.is_empty());

        // Setting bots=All, protected=All without share_teams opens open-bot + open-child, while
        // protected boundaries degrade safely to title-only.
        p.options.bots = Some(ShareLevel::All);
        p.options.protected = Some(ShareLevel::All);
        let v = p.project_view(&cfg, &b);
        let without_grant = listed(&v);
        assert_eq!(without_grant.get("open-bot"), Some(&(true, None)));
        assert_eq!(without_grant.get("open-child"), Some(&(true, Some("open-bot"))));
        assert_eq!(without_grant.get("bot"), Some(&(false, None)));
        assert_eq!(without_grant.get("protected"), Some(&(false, None)));
        assert_eq!(without_grant.get("client"), Some(&(false, None)));
        assert!(v.feed.todos.is_empty());

        // Granting share_teams = ["P"] on `work` unlocks `work`'s bots, helpers, sessions and todos,
        // while keeping `client` title-only and `old-bot` / `review` excluded.
        cfg.boundaries[0].share_teams = vec!["P".into()];
        let v = p.project_view(&cfg, &b);
        let granted = listed(&v);
        assert_eq!(granted.get("bot"), Some(&(true, None)));
        assert_eq!(granted.get("child"), Some(&(true, Some("bot"))));
        assert_eq!(granted.get("handed"), Some(&(true, Some("bot"))));
        assert_eq!(granted.get("attached"), Some(&(true, Some("bot"))));
        assert_eq!(granted.get("protected"), Some(&(true, None)));
        assert_eq!(granted.get("client"), Some(&(false, None)));
        assert!(!granted.contains_key("old-bot") && !granted.contains_key("review"));
        let shared_bot = v.feed.worktrees[0].sessions.iter().find(|s| v.keys[&s.id] == "bot").unwrap();
        assert_eq!(shared_bot.title.as_deref(), Some("Triage"));
        assert_eq!(shared_bot.emblem.as_ref(), Some(&face));
        assert_eq!(v.feed.todos.len(), 1);

        // bots=Off hides bots and bot helpers even when protected=All and share_teams=["P"].
        p.options.bots = Some(ShareLevel::Off);
        let v = p.project_view(&cfg, &b);
        let no_bots = listed(&v);
        assert_eq!(no_bots.get("protected"), Some(&(true, None)));
        assert_eq!(no_bots.get("client"), Some(&(false, None)));
        for hidden in ["bot", "open-bot", "child", "handed", "attached", "open-child"] {
            assert!(!no_bots.contains_key(hidden), "{hidden} should be hidden when bots=Off: {no_bots:?}");
        }

        // protected=Off hides boundary sessions (including boundary bots) even when bots=All.
        p.options.bots = Some(ShareLevel::All);
        p.options.protected = Some(ShareLevel::Off);
        let v = p.project_view(&cfg, &b);
        let no_protected = listed(&v);
        assert_eq!(no_protected.get("open-bot"), Some(&(true, None)));
        assert_eq!(no_protected.get("open-child"), Some(&(true, Some("open-bot"))));
        for hidden in ["bot", "child", "handed", "attached", "protected", "client"] {
            assert!(!no_protected.contains_key(hidden), "{hidden} should be hidden when protected=Off: {no_protected:?}");
        }
    }
}
