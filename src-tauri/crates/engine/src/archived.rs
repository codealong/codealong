//! On-demand, cursor-paginated index of archived sessions.
//!
//! Archived sessions make up the bulk of a busy workspace's session count (~60–80%) while being
//! read only when the user opens the Archived section, searches archived sessions, or views a
//! specific archived session (from a PR link, Canvas card, Schedule run, or detail panel). Keeping
//! them off `Board::lanes` shrinks every board snapshot, hash, delta push, and peer feed; this
//! module holds them beside the live board and serves cursor-paginated, ranked, and explicit-key
//! queries on demand.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hasher;

use serde::{Deserialize, Serialize};

use crate::config::{AccountCfg, Config};
use crate::harness::account_of;
use crate::model::{clone_lane_header, Board, Lane, Session};

const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 200;
const ALL_PROJECTS: &str = "All projects";
/// Same project selector constant as `src/quick.ts` `CHATS`, so General chat matches `lane.chats`
/// while a real project literally named `"Chats"` matches `lane.project == "Chats"`.
pub const CHATS: &str = "codealong:general-chat";

/// Quick ranking constants mirroring `src/quick.ts` (`CLOSENESS`, `SAID_BEST`, `ANOTHER_PROJECT`).
const CLOSENESS_EXACT: f64 = 0.0;
const CLOSENESS_NAMED: f64 = 3.0;
const CLOSENESS_DESCRIBED: f64 = 5.0;
const CLOSENESS_SAID: f64 = 9.0;
const SAID_BEST: f64 = 7.0;
const ANOTHER_PROJECT: f64 = 3.0;
const ANOTHER_MACHINE: f64 = 2.0;
const HOUR_MS: f64 = 3_600_000.0;

/// Ordering mode for non-ranked `ArchivedQuery` queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ArchivedSort {
    LastActivity,
    LastPromptAt,
}

/// One archived session paired with the lightweight metadata of its worktree (`sessions` empty).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchivedEntry {
    pub lane: Lane,
    pub session: Session,
}

/// Filter, search, hydration, Quick ranking, and cursor-pagination inputs for `archived_sessions`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchivedQuery {
    /// Project name to filter to; omitted, empty, or `"All projects"` matches every project,
    /// `"codealong:general-chat"` matches chat lanes (`lane.chats`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub project: Option<String>,
    /// Case-insensitive whitespace-tokenized search matched against title, name, excerpt,
    /// account, labels, orchestrator, callsign, repo, branch, project, and PR (mirroring
    /// `src/boardLists.ts` `sessionDescribed` and `src/quick.ts` `findSessions`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub query: Option<String>,
    /// Session keys matched by full-text transcript search (`search_text`), accepted alongside
    /// metadata matches when `query` is non-empty.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub said_keys: Option<Vec<String>>,
    /// Best match score (0..=7) per transcript hit key, for Quick ranking (`rank_project`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub said_scores: Option<HashMap<String, u8>>,
    /// Account names to narrow to (matching `facets.agents`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub agents: Option<Vec<String>>,
    /// Lowercased session label names to narrow to (matching `facets.sessionLabels`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub labels: Option<Vec<String>>,
    /// Explicit session keys to hydrate directly (Canvas hand-added cards, open detail panel,
    /// PR links, schedule runs, native peek/open). When non-empty, returns matching archived
    /// entries directly without cursor pagination or project filtering.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub keys: Option<Vec<String>>,
    /// Session keys whose started child sessions (`origin.key`, `origin.how == "started"`,
    /// non-helper, non-headless) should also be hydrated (used by Schedules to recover full run
    /// families when a run head or its spawned sessions are archived).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub origin_keys: Option<Vec<String>>,
    /// Local session keys whose archived helper descendants (`helper.parent`, transitively)
    /// should be hydrated directly (used by Delete… to show archived helpers that go with a
    /// session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub helper_parents: Option<Vec<String>>,
    /// Optional lane IDs to restrict non-key queries to (used when forwarding a local project
    /// filter to a linked device whose repo slugs map to that project locally).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub lane_ids: Option<Vec<String>>,
    /// Optional device filter (`"local"` for this machine, or `<short>` for a linked device).
    /// Omitted or empty queries this machine and all linked devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub devices: Option<Vec<String>>,
    /// When set, searches across ALL projects and ranks matches by Quick closeness + project
    /// affinity (`ANOTHER_PROJECT`) + recency before truncating to `limit`.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub rank_project: Option<String>,
    /// Preferred machine (`"local"` or `<short>`) for Quick cross-device ranking (`ANOTHER_MACHINE`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub rank_device: Option<String>,
    /// Optional ordering for non-ranked queries (default: `lastActivity` desc; Quick's empty
    /// Send to picker requests `lastPromptAt` desc so top recipients match `sendTargets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub sort_by: Option<ArchivedSort>,
    /// Local exact-or-prefix session selector mirroring `cli/lookup.rs::named`: matches exact
    /// `key`/`id` first, else all entries whose `key`/`id` starts with it or whose `short_id`
    /// equals it, without paging the full archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub match_key: Option<String>,
    /// Internal peer-RPC hint: peer lane IDs that map to the receiver's preferred `rank_project`,
    /// so the peer applies `ANOTHER_PROJECT` before truncating ranked results to `limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub preferred_lane_ids: Option<Vec<String>>,
    /// Internal peer-RPC hint: per-lane displayed project names on the receiving Mac (when
    /// `map_lane` remapped a peer lane's project), so search words match the receiver's project
    /// name on the peer before truncation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(skip))]
    pub lane_projects: Option<HashMap<String, String>>,
    /// Reference timestamp (epoch ms) for Quick recency decay; defaults to current wall time.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub now: Option<i64>,
    /// When true, returns every archived session that is still live (`session.live`) or owns a
    /// process (`session.pid.is_some()`), bypassing page limits so process hygiene never drops
    /// live archived PIDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub active_pid: Option<bool>,
    /// When true, omits unattended sessions (`Session::unattended`) so Quick's Send to picker and
    /// availability count include only eligible archived recipients before truncation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub sendable: Option<bool>,
    /// Opaque keyset cursor (`"<last_activity>:<session_key>"`) from a previous page's
    /// `nextCursor`. Stable across concurrent archives/unarchives.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub cursor: Option<String>,
    /// Maximum number of entries to return (default 50, capped at 200; 0 returns only `total`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub limit: Option<usize>,
}

impl ArchivedQuery {
    /// Whether this query is served strictly from this machine's local `ArchivedIndex` without
    /// fanning out to linked devices.
    pub fn is_local_only(&self) -> bool {
        self.active_pid == Some(true)
            || self.match_key.as_deref().is_some_and(|k| !k.trim().is_empty())
            || self.helper_parents.as_ref().is_some_and(|k| !k.is_empty())
    }
}

/// One page of archived sessions returned by `archived_sessions`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchivedPage {
    pub items: Vec<ArchivedEntry>,
    /// Total number of archived entries matching the query (across all pages).
    pub total: usize,
    /// Cursor to pass for the next page; `None` when no more matching entries remain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub next_cursor: Option<String>,
}

/// Internal archived session entry referencing deduplicated lane metadata in `ArchivedIndex::lanes`.
#[derive(Clone, Debug)]
struct Entry {
    // A bot put away for later keeps its thread for reads by key and cleanup guards.
    // It belongs to the bot's row, never to the list of sessions you can unarchive.
    kept_by_bot: bool,
    lane_id: String,
    session: Session,
}

/// Immutable snapshot of every archived own session extracted from a composed `Board`.
/// Lane metadata is stored once per lane (never cloned per archived session) and hashed across
/// all served/searched lane and session fields so branch, PR, target, or label-color edits
/// invalidate the index without spurious churn on live-session ticks.
#[derive(Clone, Debug, Default)]
pub struct ArchivedIndex {
    lanes: BTreeMap<String, Lane>,
    entries: Vec<Entry>,
    by_key: HashMap<String, usize>,
    counts: BTreeMap<String, usize>,
    /// Live zero-turn sessions kept off the board and out of archived entries, counted per lane id
    /// so worktree cleanup refuses to delete checkouts occupied by an unprompted terminal.
    unlisted_running: BTreeMap<String, usize>,
    lane_counts: BTreeMap<String, usize>,
    lane_last_activity: BTreeMap<String, i64>,
    hash: u64,
}

impl ArchivedIndex {
    /// Extracts every archived session out of `board.lanes`, populates `board.archived_counts`,
    /// and builds the indexed, newest-first archive snapshot.
    pub fn extract(board: &mut Board) -> Self {
        let mut lanes: BTreeMap<String, Lane> = BTreeMap::new();
        let mut entries = Vec::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for lane in &mut board.lanes {
            if !lane.sessions.iter().any(|s| s.archived) {
                continue;
            }
            let lane_id = lane.id.clone();
            let lane_project = count_key(lane).to_string();
            let mut has_own_archived = false;
            let mut kept = Vec::with_capacity(lane.sessions.len());
            for s in std::mem::take(&mut lane.sessions) {
                if s.archived {
                    if s.visitor.is_none() {
                        has_own_archived = true;
                        let kept_by_bot = codealong_core::board::archived_bot_keeps(&board.bots, &s);
                        if !kept_by_bot {
                            *counts.entry(lane_project.clone()).or_insert(0) += 1;
                        }
                        entries.push(Entry { lane_id: lane_id.clone(), session: s, kept_by_bot });
                    }
                } else {
                    kept.push(s);
                }
            }
            lane.sessions = kept;
            if has_own_archived {
                lanes.insert(lane_id, clone_lane_header(lane));
            }
        }
        board.archived_counts = counts.clone();
        Self::finish(lanes, entries, counts)
    }

    /// Indexes archived sessions already present on `board` without mutating it (for `Handle::over`).
    pub fn from_board(board: &Board) -> Self {
        let mut lanes: BTreeMap<String, Lane> = BTreeMap::new();
        let mut entries = Vec::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for lane in &board.lanes {
            if !lane.sessions.iter().any(|s| s.archived && s.visitor.is_none()) {
                continue;
            }
            let lane_id = lane.id.clone();
            let lane_project = count_key(lane).to_string();
            lanes.insert(lane_id.clone(), clone_lane_header(lane));
            for s in &lane.sessions {
                if s.archived && s.visitor.is_none() {
                    let kept_by_bot = codealong_core::board::archived_bot_keeps(&board.bots, s);
                    if !kept_by_bot {
                        *counts.entry(lane_project.clone()).or_insert(0) += 1;
                    }
                    entries.push(Entry { lane_id: lane_id.clone(), session: s.clone(), kept_by_bot });
                }
            }
        }
        Self::finish(lanes, entries, counts)
    }

    /// Builds a single-entry index from a fetched `ArchivedEntry` (e.g. when the desktop app
    /// resolves an archived session on demand for `engine::open_here_with`).
    pub fn from_entry(entry: ArchivedEntry) -> Self {
        Self::from_entries(std::iter::once(entry))
    }

    /// Builds a deduplicated index from arbitrary `ArchivedEntry` rows (e.g. when reducing
    /// fallback pages returned by a legacy peer into one exact filtered/sorted `ArchivedPage`).
    pub fn from_entries(entries: impl IntoIterator<Item = ArchivedEntry>) -> Self {
        let mut lanes: BTreeMap<String, Lane> = BTreeMap::new();
        let mut out = Vec::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut seen: HashSet<String> = HashSet::new();
        for entry in entries {
            if !seen.insert(entry.session.key.clone()) {
                continue;
            }
            let lane_id = entry.lane.id.clone();
            *counts.entry(count_key(&entry.lane).to_string()).or_insert(0) += 1;
            lanes.entry(lane_id.clone()).or_insert_with(|| clone_lane_header(&entry.lane));
            out.push(Entry { lane_id, session: entry.session, kept_by_bot: false });
        }
        Self::finish(lanes, out, counts)
    }

    fn finish(lanes: BTreeMap<String, Lane>, mut entries: Vec<Entry>, counts: BTreeMap<String, usize>) -> Self {
        entries.sort_by(|a, b| b.session.last_activity.cmp(&a.session.last_activity).then_with(|| a.session.key.cmp(&b.session.key)));
        let mut by_key = HashMap::with_capacity(entries.len());
        let mut lane_counts: BTreeMap<String, usize> = BTreeMap::new();
        let mut lane_last_activity: BTreeMap<String, i64> = BTreeMap::new();
        for (i, e) in entries.iter().enumerate() {
            by_key.insert(e.session.key.clone(), i);
            if e.kept_by_bot { continue; }
            *lane_counts.entry(e.lane_id.clone()).or_insert(0) += 1;
            lane_last_activity
                .entry(e.lane_id.clone())
                .and_modify(|max_at| *max_at = (*max_at).max(e.session.last_activity))
                .or_insert(e.session.last_activity);
        }
        let hash = compute_hash(&lanes, &entries);
        Self { lanes, entries, by_key, counts, unlisted_running: BTreeMap::new(), lane_counts, lane_last_activity, hash }
    }

    /// Attaches per-lane counts of live zero-turn sessions kept off the board so worktree cleanup
    /// guards still refuse to remove occupied worktrees.
    pub fn set_unlisted_running(&mut self, counts: BTreeMap<String, usize>) {
        self.unlisted_running = counts;
    }

    pub fn unlisted_running(&self) -> &BTreeMap<String, usize> {
        &self.unlisted_running
    }

    pub fn unlisted_running_in(&self, lane_id: &str) -> usize {
        self.unlisted_running.get(lane_id).copied().unwrap_or(0)
    }

    pub fn hash(&self) -> u64 {
        self.hash
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn counts(&self) -> &BTreeMap<String, usize> {
        &self.counts
    }

    pub fn lane_counts(&self) -> &BTreeMap<String, usize> {
        &self.lane_counts
    }

    pub fn lane_last_activity(&self) -> &BTreeMap<String, i64> {
        &self.lane_last_activity
    }

    pub fn get(&self, key: &str) -> Option<(&Lane, &Session)> {
        let &idx = self.by_key.get(key)?;
        let e = &self.entries[idx];
        Some((self.lanes.get(&e.lane_id)?, &e.session))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.by_key.contains_key(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.session.key.as_str())
    }

    /// Iterates every `(lane, session)` pair in newest-first order without cloning.
    pub fn iter(&self) -> impl Iterator<Item = (&Lane, &Session)> {
        self.entries.iter().filter_map(|e| self.lanes.get(&e.lane_id).map(|l| (l, &e.session)))
    }

    /// Number of live archived own sessions and live unlisted zero-turn sessions in `lane_id`
    /// (excluding `except`), used by worktree cleanup guards so an occupied worktree is never
    /// removed.
    pub fn running_in(&self, lane_id: &str, except: Option<&str>) -> usize {
        self.entries
            .iter()
            .filter(|e| e.lane_id == lane_id && e.session.visitor.is_none() && e.session.live && except != Some(e.session.key.as_str()))
            .count()
            + self.unlisted_running_in(lane_id)
    }

    fn materialize_for(&self, e: &Entry, cfg: Option<&crate::config::Config>, reader: Option<&crate::boundary::Reader>) -> Option<ArchivedEntry> {
        let session = visible_session(&e.session, cfg, reader).into_owned();
        let mut lane = self.lanes.get(&e.lane_id)?.clone();
        // `lane.detail` can carry an excerpt from a live boundary-protected session in the same
        // lane even when this archived session belongs to another account; clear it for any
        // restricted reader so paged and explicit-key responses sanitize identically.
        if reader.is_some() {
            lane.detail = None;
        }
        Some(ArchivedEntry { lane, session })
    }

    /// Hydrates every archived helper descending from `roots` (`helper.parent`, transitively,
    /// skipping cycles) in newest-first index order.
    fn helpers_of_parents(&self, roots: &[String], cfg: Option<&crate::config::Config>, reader: Option<&crate::boundary::Reader>) -> ArchivedPage {
        let mut seen: HashSet<&str> = roots.iter().map(String::as_str).collect();
        let mut parents: Vec<&str> = roots.iter().map(String::as_str).collect();
        let mut items = Vec::new();
        while let Some(parent) = parents.pop() {
            for e in &self.entries {
                if e.session.helper.as_ref().and_then(|h| h.parent.as_deref()) == Some(parent) && seen.insert(e.session.key.as_str()) {
                    parents.push(e.session.key.as_str());
                    if let Some(entry) = self.materialize_for(e, cfg, reader) {
                        items.push(entry);
                    }
                }
            }
        }
        let total = items.len();
        ArchivedPage { items, total, next_cursor: None }
    }

    /// Queries archived sessions with optional project, text/transcript search, Quick ranking,
    /// facet filters, active-PID filter, explicit key/origin-family hydration, lane ID restriction,
    /// and keyset cursor pagination.
    pub fn query(&self, q: &ArchivedQuery) -> ArchivedPage {
        self.query_for_reader(q, None, None)
    }

    /// Like `query`, but applies boundary-group veiling for `reader` before text/transcript
    /// matching and before materializing entries, so protected excerpts/prompts/replies neither
    /// match search queries nor leave the host for an unauthorized caller or linked device.
    pub fn query_for_reader(&self, q: &ArchivedQuery, cfg: Option<&crate::config::Config>, reader: Option<&crate::boundary::Reader>) -> ArchivedPage {
        let has_keys = q.keys.as_ref().is_some_and(|k| !k.is_empty());
        let has_origins = q.origin_keys.as_ref().is_some_and(|k| !k.is_empty());
        if has_keys || has_origins {
            let keys = q.keys.as_deref().unwrap_or(&[]);
            let origins: HashSet<&str> = q.origin_keys.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
            let mut seen = HashSet::with_capacity(keys.len() + origins.len());
            let mut items = Vec::with_capacity(keys.len());
            for key in keys {
                if seen.insert(key.as_str()) {
                    if let Some(&idx) = self.by_key.get(key) {
                        if let Some(entry) = self.materialize_for(&self.entries[idx], cfg, reader) {
                            items.push(entry);
                        }
                    }
                }
            }
            if !origins.is_empty() {
                for e in &self.entries {
                    let s = &e.session;
                    let is_child = s.origin.as_ref().is_some_and(|o| o.how == crate::model::OriginHow::Started && origins.contains(o.key.as_str()))
                        && s.helper.is_none()
                        && !s.headless;
                    if is_child && seen.insert(s.key.as_str()) {
                        if let Some(entry) = self.materialize_for(e, cfg, reader) {
                            items.push(entry);
                        }
                    }
                }
            }
            let total = items.len();
            return ArchivedPage { items, total, next_cursor: None };
        }

        if let Some(needle) = q.match_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(e) = self.entries.iter().find(|e| e.session.key == needle || e.session.id == needle) {
                let items: Vec<ArchivedEntry> = self.materialize_for(e, cfg, reader).into_iter().collect();
                let total = items.len();
                return ArchivedPage { items, total, next_cursor: None };
            }
            let items: Vec<ArchivedEntry> = self
                .entries
                .iter()
                .filter(|e| e.session.id.starts_with(needle) || e.session.key.starts_with(needle) || e.session.short_id == needle)
                .filter_map(|e| self.materialize_for(e, cfg, reader))
                .collect();
            let total = items.len();
            return ArchivedPage { items, total, next_cursor: None };
        }

        if q.active_pid == Some(true) {
            let items: Vec<ArchivedEntry> = self
                .entries
                .iter()
                .filter(|e| e.session.live || e.session.pid.is_some())
                .filter_map(|e| self.materialize_for(e, cfg, reader))
                .collect();
            let total = items.len();
            return ArchivedPage { items, total, next_cursor: None };
        }

        if let Some(roots) = q.helper_parents.as_deref().filter(|k| !k.is_empty()) {
            return self.helpers_of_parents(roots, cfg, reader);
        }

        let tokens: Vec<String> = q.query.as_deref().unwrap_or("").split_whitespace().map(str::to_lowercase).collect();
        let said: HashSet<&str> = q.said_keys.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
        let agents: HashSet<&str> = q.agents.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
        let labels: Vec<String> = q.labels.as_deref().unwrap_or(&[]).iter().map(|s| s.to_lowercase()).collect();
        let lane_ids: HashSet<&str> = q.lane_ids.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
        let sendable_only = q.sendable == Some(true);
        let limit = q.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
        let lane_projects = q.lane_projects.as_ref();

        // Quick search mode: search across ALL projects and rank by Quick match closeness +
        // project affinity + recency before truncating to `limit`.
        if let Some(rank_project) = q.rank_project.as_deref().map(str::trim) {
            if !tokens.is_empty() {
                return self.query_ranked(
                    rank_project,
                    q.preferred_lane_ids.as_deref(),
                    lane_projects,
                    &tokens,
                    &said,
                    q.said_scores.as_ref(),
                    &agents,
                    &labels,
                    &lane_ids,
                    sendable_only,
                    q.now,
                    limit,
                    cfg,
                    reader,
                );
            }
        }

        let project = q.project.as_deref().map(str::trim).filter(|p| !p.is_empty() && *p != ALL_PROJECTS);
        let after = q.cursor.as_deref().and_then(parse_cursor);
        let sort_by_prompt = q.sort_by == Some(ArchivedSort::LastPromptAt);

        let matches_entry = |e: &Entry| -> bool {
            if e.kept_by_bot || (sendable_only && e.session.unattended()) {
                return false;
            }
            if !lane_ids.is_empty() && !lane_ids.contains(e.lane_id.as_str()) {
                return false;
            }
            let Some(lane) = self.lanes.get(&e.lane_id) else { return false };
            if !matches_project(lane, project) {
                return false;
            }
            if !agents.is_empty() && !agents.contains(e.session.account.as_str()) {
                return false;
            }
            if !labels.is_empty() && !e.session.labels.iter().any(|l| labels.iter().any(|want| want == &l.name.to_lowercase())) {
                return false;
            }
            if !tokens.is_empty() {
                let veiled = is_veiled(&e.session, cfg, reader);
                let visible = visible_session(&e.session, cfg, reader);
                if (veiled || !said.contains(e.session.key.as_str())) && !matches_tokens(lane, &visible, &tokens, true, lane_projects) {
                    return false;
                }
            }
            true
        };

        if sort_by_prompt {
            let mut matched: Vec<usize> = self.entries.iter().enumerate().filter_map(|(i, e)| matches_entry(e).then_some(i)).collect();
            let total = matched.len();
            if limit == 0 {
                return ArchivedPage { items: Vec::new(), total, next_cursor: None };
            }
            matched.sort_by(|&ai, &bi| {
                let (a, b) = (&self.entries[ai].session, &self.entries[bi].session);
                b.last_prompt_at.cmp(&a.last_prompt_at).then_with(|| a.key.cmp(&b.key))
            });
            let mut items = Vec::with_capacity(limit.min(matched.len()));
            let mut has_more = false;
            for idx in matched {
                let e = &self.entries[idx];
                if let Some((at, ref key)) = after {
                    let cmp = at.cmp(&e.session.last_prompt_at).then_with(|| e.session.key.as_str().cmp(key.as_str()));
                    if cmp != std::cmp::Ordering::Greater {
                        continue;
                    }
                }
                if items.len() < limit {
                    if let Some(entry) = self.materialize_for(e, cfg, reader) {
                        items.push(entry);
                    }
                } else {
                    has_more = true;
                    break;
                }
            }
            let next_cursor = if has_more {
                items.last().map(|last| format_cursor(last.session.last_prompt_at, &last.session.key))
            } else {
                None
            };
            return ArchivedPage { items, total, next_cursor };
        }

        let mut total = 0usize;
        let mut items = Vec::with_capacity(limit.min(self.entries.len()));
        let mut has_more = false;

        for e in &self.entries {
            if !matches_entry(e) {
                continue;
            }
            total += 1;
            if let Some((at, ref key)) = after {
                // Entries are ordered by (Reverse(last_activity), key asc). Skip everything at or
                // before the cursor position.
                let cmp = at.cmp(&e.session.last_activity).then_with(|| e.session.key.as_str().cmp(key.as_str()));
                if cmp != std::cmp::Ordering::Greater {
                    continue;
                }
            }
            if items.len() < limit {
                if let Some(entry) = self.materialize_for(e, cfg, reader) {
                    items.push(entry);
                }
            } else {
                has_more = true;
            }
        }

        let next_cursor = if has_more {
            items.last().map(|last| format_cursor(last.session.last_activity, &last.session.key))
        } else {
            None
        };

        ArchivedPage { items, total, next_cursor }
    }

    #[allow(clippy::too_many_arguments)]
    fn query_ranked(
        &self,
        rank_project: &str,
        preferred_lane_ids: Option<&[String]>,
        lane_projects: Option<&HashMap<String, String>>,
        tokens: &[String],
        said: &HashSet<&str>,
        said_scores: Option<&HashMap<String, u8>>,
        agents: &HashSet<&str>,
        labels: &[String],
        lane_ids: &HashSet<&str>,
        sendable_only: bool,
        now: Option<i64>,
        limit: usize,
        cfg: Option<&crate::config::Config>,
        reader: Option<&crate::boundary::Reader>,
    ) -> ArchivedPage {
        let now = now.unwrap_or_else(crate::util::now_ms);
        let asked = tokens.join(" ");
        let preferred = (!rank_project.is_empty() && rank_project != ALL_PROJECTS).then_some(rank_project);
        let preferred_lanes: Option<HashSet<&str>> = preferred_lane_ids.map(|ids| ids.iter().map(String::as_str).collect());
        let mut scored: Vec<(f64, usize)> = Vec::new();

        for (idx, e) in self.entries.iter().enumerate() {
            if e.kept_by_bot || (sendable_only && e.session.unattended()) {
                continue;
            }
            if !lane_ids.is_empty() && !lane_ids.contains(e.lane_id.as_str()) {
                continue;
            }
            let Some(lane) = self.lanes.get(&e.lane_id) else { continue };
            if !agents.is_empty() && !agents.contains(e.session.account.as_str()) {
                continue;
            }
            if !labels.is_empty() && !e.session.labels.iter().any(|l| labels.iter().any(|want| want == &l.name.to_lowercase())) {
                continue;
            }
            let veiled = is_veiled(&e.session, cfg, reader);
            let visible = visible_session(&e.session, cfg, reader);
            let Some(closeness) = quick_closeness(lane, &visible, tokens, &asked, said, said_scores, lane_projects, veiled) else {
                continue;
            };
            let away = match &preferred_lanes {
                Some(pref) => {
                    if pref.contains(e.lane_id.as_str()) { 0.0 } else { ANOTHER_PROJECT }
                }
                None => {
                    if preferred.is_none() || matches_project(lane, preferred) { 0.0 } else { ANOTHER_PROJECT }
                }
            };
            let age = (1.0 + (now - e.session.last_activity).max(0) as f64 / HOUR_MS).log2();
            // Archived sessions carry +1.0 age doubling in `quick.ts::searchCost`.
            let cost = away + closeness + 1.0 + age;
            scored.push((cost, idx));
        }

        let total = scored.len();
        if limit == 0 {
            return ArchivedPage { items: Vec::new(), total, next_cursor: None };
        }
        scored.sort_by(|&(ca, ia), &(cb, ib)| {
            let (sa, sb) = (&self.entries[ia].session, &self.entries[ib].session);
            ca.total_cmp(&cb)
                .then_with(|| sb.last_activity.cmp(&sa.last_activity))
                .then_with(|| sa.key.cmp(&sb.key))
        });
        let items = scored
            .into_iter()
            .take(limit)
            .filter_map(|(_, idx)| self.materialize_for(&self.entries[idx], cfg, reader))
            .collect();
        ArchivedPage { items, total, next_cursor: None }
    }
}

/// Hashes every served/searched worktree metadata field and every serialized archived session
/// field without allocating a JSON string. Live-session summary fields on a lane (`bay`, `glyph`,
/// `headline`, `detail`, `last_activity`, `looks_finished`) are zeroed before hashing so live
/// session ticks in a shared worktree don't spuriously bump `archived_rev`, while branch, PR,
/// target, git, or label-color changes always invalidate the index.
fn compute_hash(lanes: &BTreeMap<String, Lane>, entries: &[Entry]) -> u64 {
    struct Hashed(std::collections::hash_map::DefaultHasher);
    impl std::io::Write for Hashed {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.write(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = std::io::BufWriter::new(Hashed(std::collections::hash_map::DefaultHasher::new()));
    for (id, lane) in lanes {
        let stable = Lane {
            bay: crate::model::Bay::Idle,
            glyph: crate::model::Status::Idle,
            headline: String::new(),
            detail: None,
            last_activity: 0,
            looks_finished: false,
            ..clone_lane_header(lane)
        };
        let _ = serde_json::to_writer(&mut out, &(id, &stable));
    }
    for e in entries {
        let _ = serde_json::to_writer(&mut out, &(&e.lane_id, &e.session, e.kept_by_bot));
    }
    match out.into_inner() {
        Ok(h) => h.0.finish(),
        Err(_) => std::collections::hash_map::DefaultHasher::new().finish(),
    }
}

/// Project key used in `Board::archived_counts` and `DeviceView::archived_counts`.
/// Disjoint per lane (chat lanes go exclusively under `CHATS`) so summing values for `"All projects"`
/// never double-counts.
pub fn count_key(lane: &Lane) -> &str {
    if lane.chats { CHATS } else { &lane.project }
}

/// Archived count for `project` from a disjoint `archived_counts` map, matching `matches_project`:
/// - `""` or `"All projects"` sums every bucket once.
/// - `"Elsewhere"` includes both `"Elsewhere"` and `CHATS` (chat lanes have `project == "Elsewhere"`).
/// - Any other project (including `CHATS` or a real project named `"Chats"`) reads its own bucket.
pub fn count_for_project(counts: &BTreeMap<String, usize>, project: &str) -> usize {
    let p = project.trim();
    if p.is_empty() || p == ALL_PROJECTS {
        counts.values().copied().sum()
    } else if p == crate::board::ELSEWHERE {
        counts.get(crate::board::ELSEWHERE).copied().unwrap_or(0) + counts.get(CHATS).copied().unwrap_or(0)
    } else {
        counts.get(p).copied().unwrap_or(0)
    }
}

/// Translates a multi-device `ArchivedQuery` into the local-only query for this machine's
/// `ArchivedIndex`, or `None` when the query targets only linked devices.
pub fn local_query(q: &ArchivedQuery) -> Option<ArchivedQuery> {
    if q.active_pid == Some(true) {
        return Some(q.clone());
    }
    if q.match_key.as_deref().is_some_and(|k| !k.trim().is_empty()) {
        return Some(ArchivedQuery { match_key: q.match_key.clone(), ..Default::default() });
    }
    let has_keys = q.keys.as_ref().is_some_and(|k| !k.is_empty());
    let has_origins = q.origin_keys.as_ref().is_some_and(|k| !k.is_empty());
    if has_keys || has_origins {
        let keys: Vec<String> = q.keys.as_deref().unwrap_or(&[]).iter().filter(|k| crate::peerfeed::split_remote(k).is_none()).cloned().collect();
        let origins: Vec<String> = q.origin_keys.as_deref().unwrap_or(&[]).iter().filter(|k| crate::peerfeed::split_remote(k).is_none()).cloned().collect();
        if keys.is_empty() && origins.is_empty() {
            return None;
        }
        return Some(ArchivedQuery {
            keys: (!keys.is_empty()).then_some(keys),
            origin_keys: (!origins.is_empty()).then_some(origins),
            ..Default::default()
        });
    }
    if let Some(devs) = q.devices.as_ref().filter(|d| !d.is_empty()) {
        if !devs.iter().any(|d| d == "local") {
            return None;
        }
    }
    let said_keys = q.said_keys.as_ref().map(|ks| ks.iter().filter(|k| crate::peerfeed::split_remote(k).is_none()).cloned().collect::<Vec<_>>()).filter(|v| !v.is_empty());
    let said_scores = q.said_scores.as_ref().map(|m| m.iter().filter(|(k, _)| crate::peerfeed::split_remote(k).is_none()).map(|(k, &v)| (k.clone(), v)).collect::<HashMap<_, _>>()).filter(|m| !m.is_empty());
    Some(ArchivedQuery {
        said_keys,
        said_scores,
        devices: None,
        rank_device: None,
        preferred_lane_ids: None,
        lane_projects: None,
        cursor: cursor_for_source(q.cursor.as_deref(), None),
        ..q.clone()
    })
}

/// Translates a merged multi-device keyset cursor (`"<last_activity>:<key>"`) into the exact
/// source-local cursor for either this machine (`remote_short == None`) or a linked device
/// (`remote_short == Some(short)`), preserving exact tie-breaking across identical timestamps.
pub fn cursor_for_source(cursor: Option<&str>, remote_short: Option<&str>) -> Option<String> {
    let (at, after_key) = parse_cursor(cursor?)?;
    match remote_short {
        None => {
            if crate::peerfeed::split_remote(&after_key).is_some() {
                // Remote keys (`@<short>:...`) sort before local keys (`claude:...`), so at the
                // same timestamp every local key is still strictly after `after_key`.
                Some(format_cursor(at, ""))
            } else {
                Some(format_cursor(at, &after_key))
            }
        }
        Some(short) => {
            let prefix = format!("@{short}:");
            if let Some(own) = after_key.strip_prefix(&prefix) {
                Some(format_cursor(at, own))
            } else if prefix.as_str() < after_key.as_str() {
                // Every key from `short` at `at` sorted before `after_key`; skip timestamp `at`.
                Some(format_cursor(at, "\u{10FFFF}"))
            } else {
                // Every key from `short` at `at` sorts after `after_key`; include timestamp `at`.
                Some(format_cursor(at, ""))
            }
        }
    }
}

/// Merges `ArchivedPage` responses from this machine and linked devices into one consistent page
/// for `q` (preserving explicit key order, Quick cross-project ranking, or keyset pagination).
pub fn merge_query_pages(q: &ArchivedQuery, sources: Vec<ArchivedPage>) -> ArchivedPage {
    let has_keys = q.keys.as_ref().is_some_and(|k| !k.is_empty());
    let has_origins = q.origin_keys.as_ref().is_some_and(|k| !k.is_empty());
    if has_keys || has_origins {
        let mut by_key: HashMap<String, ArchivedEntry> = HashMap::new();
        for page in sources {
            for entry in page.items {
                by_key.entry(entry.session.key.clone()).or_insert(entry);
            }
        }
        let mut items = Vec::with_capacity(by_key.len());
        let mut taken = HashSet::new();
        for k in q.keys.as_deref().unwrap_or(&[]) {
            if taken.insert(k.clone()) {
                if let Some(entry) = by_key.remove(k) {
                    items.push(entry);
                }
            }
        }
        let mut rest: Vec<ArchivedEntry> = by_key.into_values().collect();
        rest.sort_by(|a, b| b.session.last_activity.cmp(&a.session.last_activity).then_with(|| a.session.key.cmp(&b.session.key)));
        items.extend(rest);
        let total = items.len();
        return ArchivedPage { items, total, next_cursor: None };
    }

    let limit = q.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
    let tokens: Vec<String> = q.query.as_deref().unwrap_or("").split_whitespace().map(str::to_lowercase).collect();
    let total: usize = sources.iter().map(|p| p.total).sum();

    if let Some(rank_project) = q.rank_project.as_deref().map(str::trim) {
        if !tokens.is_empty() {
            if limit == 0 {
                return ArchivedPage { items: Vec::new(), total, next_cursor: None };
            }
            let now = q.now.unwrap_or_else(crate::util::now_ms);
            let asked = tokens.join(" ");
            let said: HashSet<&str> = q.said_keys.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
            let preferred = (!rank_project.is_empty() && rank_project != ALL_PROJECTS).then_some(rank_project);
            let preferred_device = q.rank_device.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let mut seen = HashSet::new();
            let mut scored: Vec<(f64, ArchivedEntry)> = Vec::new();
            for page in sources {
                for entry in page.items {
                    if !seen.insert(entry.session.key.clone()) {
                        continue;
                    }
                    let closeness = quick_closeness(&entry.lane, &entry.session, &tokens, &asked, &said, q.said_scores.as_ref(), None, false)
                        .unwrap_or(CLOSENESS_SAID);
                    let mut away = if preferred.is_none() || matches_project(&entry.lane, preferred) { 0.0 } else { ANOTHER_PROJECT };
                    if let Some(want_dev) = preferred_device {
                        let entry_dev = crate::peerfeed::split_remote(&entry.session.key).map(|(s, _)| s).unwrap_or("local");
                        if entry_dev != want_dev {
                            away += ANOTHER_MACHINE;
                        }
                    }
                    let age = (1.0 + (now - entry.session.last_activity).max(0) as f64 / HOUR_MS).log2();
                    scored.push((away + closeness + 1.0 + age, entry));
                }
            }
            scored.sort_by(|(ca, a), (cb, b)| {
                ca.total_cmp(cb)
                    .then_with(|| b.session.last_activity.cmp(&a.session.last_activity))
                    .then_with(|| a.session.key.cmp(&b.session.key))
            });
            let items = scored.into_iter().take(limit).map(|(_, e)| e).collect();
            return ArchivedPage { items, total, next_cursor: None };
        }
    }

    let sort_by_prompt = q.sort_by == Some(ArchivedSort::LastPromptAt);
    let key_at = |s: &Session| if sort_by_prompt { s.last_prompt_at } else { s.last_activity };
    let any_source_more = sources.iter().any(|p| p.next_cursor.is_some());
    let after = q.cursor.as_deref().and_then(parse_cursor);
    let mut seen = HashSet::new();
    let mut all: Vec<ArchivedEntry> = Vec::new();
    for page in sources {
        for entry in page.items {
            if let Some((at, ref key)) = after {
                let cmp = at.cmp(&key_at(&entry.session)).then_with(|| entry.session.key.as_str().cmp(key.as_str()));
                if cmp != std::cmp::Ordering::Greater {
                    continue;
                }
            }
            if seen.insert(entry.session.key.clone()) {
                all.push(entry);
            }
        }
    }
    all.sort_by(|a, b| key_at(&b.session).cmp(&key_at(&a.session)).then_with(|| a.session.key.cmp(&b.session.key)));
    let has_more = all.len() > limit || (all.len() == limit && any_source_more);
    all.truncate(limit);
    let next_cursor = if has_more {
        all.last().map(|last| format_cursor(key_at(&last.session), &last.session.key))
    } else {
        None
    };
    ArchivedPage { items: all, total, next_cursor }
}

pub fn matches_project(lane: &Lane, project: Option<&str>) -> bool {
    match project {
        None => true,
        Some(p) if p == CHATS => lane.chats,
        Some(p) => lane.project == p,
    }
}

fn has_all_words(text_lower: &str, tokens: &[String]) -> bool {
    tokens.iter().all(|tok| crate::search::has_word(text_lower, tok, tokens.len()))
}

fn is_veiled(s: &Session, cfg: Option<&crate::config::Config>, reader: Option<&crate::boundary::Reader>) -> bool {
    cfg.is_some_and(|c| !crate::boundary::may_read(c, reader, &s.account))
}

fn visible_session<'a>(s: &'a Session, cfg: Option<&crate::config::Config>, reader: Option<&crate::boundary::Reader>) -> Cow<'a, Session> {
    if is_veiled(s, cfg, reader) {
        let mut veiled = s.clone();
        crate::boundary::veil(&mut veiled);
        Cow::Owned(veiled)
    } else {
        Cow::Borrowed(s)
    }
}

fn build_haystack(lane: &Lane, s: &Session, include_excerpt: bool, lane_projects: Option<&HashMap<String, String>>) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(12 + s.labels.len());
    parts.push(s.title.clone());
    if let Some(name) = &s.name {
        parts.push(name.clone());
    }
    parts.push(s.account.clone());
    if include_excerpt {
        if let Some(excerpt) = &s.excerpt {
            parts.push(excerpt.clone());
        }
    }
    if let Some(branch) = &s.branch {
        parts.push(branch.clone());
    }
    parts.push(lane.callsign.clone());
    parts.push(lane.repo.clone());
    if let Some(branch) = &lane.branch {
        parts.push(branch.clone());
    }
    parts.push(lane_projects.and_then(|m| m.get(&lane.id)).unwrap_or(&lane.project).clone());
    if let Some(pr) = &lane.pr {
        parts.push(format!("#{} {}", pr.number, pr.title));
    }
    if let Some(orch) = &s.orchestrator {
        parts.push(format!("{} orchestrator", orch.project.as_deref().unwrap_or(ALL_PROJECTS)));
    }
    for l in &s.labels {
        parts.push(l.name.clone());
    }
    parts.join("\n").to_lowercase()
}

fn matches_tokens(lane: &Lane, s: &Session, tokens: &[String], include_excerpt: bool, lane_projects: Option<&HashMap<String, String>>) -> bool {
    let hay = build_haystack(lane, s, include_excerpt, lane_projects);
    has_all_words(&hay, tokens)
}

fn normalized_words(text: &str) -> String {
    text.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

#[allow(clippy::too_many_arguments)]
fn quick_closeness(
    lane: &Lane,
    s: &Session,
    tokens: &[String],
    asked: &str,
    said: &HashSet<&str>,
    said_scores: Option<&HashMap<String, u8>>,
    lane_projects: Option<&HashMap<String, String>>,
    veiled: bool,
) -> Option<f64> {
    let mut names = vec![s.title.as_str()];
    if let Some(name) = s.name.as_deref() {
        names.push(name);
    }
    let named: Vec<&str> = names.into_iter().filter(|n| has_all_words(&n.to_lowercase(), tokens)).collect();
    if !named.is_empty() {
        let exact = named.iter().any(|n| normalized_words(n) == asked);
        return Some(if exact { CLOSENESS_EXACT } else { CLOSENESS_NAMED });
    }
    // Quick's `findSessions` (`src/quick.ts`) omits `s.excerpt` from metadata matching, so omit
    // it here too to avoid crowding out real Quick matches before truncation.
    if matches_tokens(lane, s, tokens, false, lane_projects) {
        return Some(CLOSENESS_DESCRIBED);
    }
    if !veiled && (said.contains(s.key.as_str()) || said_scores.is_some_and(|m| m.contains_key(&s.key))) {
        let score = said_scores.and_then(|m| m.get(&s.key).copied()).unwrap_or(0) as f64;
        return Some(CLOSENESS_SAID + (SAID_BEST - score.min(SAID_BEST)) / 4.0);
    }
    None
}

fn format_cursor(last_activity: i64, key: &str) -> String {
    format!("{last_activity}:{key}")
}

fn parse_cursor(cursor: &str) -> Option<(i64, String)> {
    let (at, key) = cursor.split_once(':')?;
    Some((at.parse().ok()?, key.to_string()))
}

/// Like `harness::find`, falling back to the on-demand archived session index when `key` is archived.
pub fn find_with<'a>(board: &'a Board, archived: &'a ArchivedIndex, cfg: &'a Config, key: &str) -> anyhow::Result<(&'a Session, Cow<'a, AccountCfg>)> {
    let (_, s) = board.session(key).or_else(|| archived.get(key)).ok_or_else(|| anyhow::anyhow!("That session isn't on the board any more."))?;
    let account = account_of(cfg, s).ok_or_else(|| anyhow::anyhow!("There's no account named {} in config.toml.", s.account))?;
    Ok((s, account))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::{Label, Pr};

    fn archived_session(key: &str, title: &str, account: &str, at: i64) -> Session {
        Session {
            title: title.into(),
            account: account.into(),
            archived: true,
            last_activity: at,
            ..session(key)
        }
    }

    fn sample_board() -> Board {
        let mut l1 = lane("/p/north", vec![
            session("live:1"),
            archived_session("arch:old", "Fix billing export", "claude", 1_000),
            archived_session("arch:mid", "Add search pagination", "codex", 2_000),
            Session {
                labels: vec![Label { id: "l1".into(), name: "Backend".into(), color: "blue".into() }],
                ..archived_session("arch:new", "Refactor engine", "claude", 3_000)
            },
        ]);
        l1.project = "Northwind".into();
        l1.callsign = "main".into();
        l1.repo = "north".into();

        let mut l2 = lane("/p/atlas", vec![
            archived_session("arch:atlas", "Fix login redirect", "claude", 2_500),
        ]);
        l2.project = "Atlas".into();
        l2.callsign = "atlas".into();
        l2.repo = "atlas".into();

        Board { lanes: vec![l1, l2], ..Board::default() }
    }

    #[test]
    fn a_thread_kept_by_an_archived_bot_is_addressable_but_not_listed_twice() {
        let mut b = sample_board();
        let before = ArchivedIndex::from_board(&b);
        b.bots.push(crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), archived_at: Some(5_000), ..Default::default() },
            kept: Some("arch:mid".into()), ..Default::default()
        });
        for idx in [ArchivedIndex::from_board(&b), ArchivedIndex::extract(&mut b)] {
            assert_ne!(idx.hash(), before.hash());
            assert_eq!(idx.counts()["Northwind"], 2);
            assert_eq!(idx.lane_counts()["/p/north"], 2);
            assert_eq!(idx.query(&ArchivedQuery::default()).total, 3);
            assert!(idx.get("arch:mid").is_some());
            assert_eq!(idx.query(&ArchivedQuery { keys: Some(vec!["arch:mid".into()]), ..Default::default() }).total, 1);
        }
        assert_eq!(b.archived_counts["Northwind"], 2);
    }

    #[test]
    fn extract_strips_archived_sessions_and_records_per_project_counts() {
        let mut b = sample_board();
        let idx = ArchivedIndex::extract(&mut b);

        assert_eq!(b.lanes[0].sessions.len(), 1);
        assert_eq!(b.lanes[0].sessions[0].key, "live:1");
        assert!(b.lanes[1].sessions.is_empty());
        assert_eq!(b.archived_counts.get("Northwind"), Some(&3));
        assert_eq!(b.archived_counts.get("Atlas"), Some(&1));
        assert_eq!(idx.len(), 4);
        assert!(idx.get("arch:mid").is_some());
        assert!(idx.get("live:1").is_none());
        // Lane metadata attached to archived entries carries no nested sessions and is deduplicated per lane.
        assert!(idx.get("arch:mid").unwrap().0.sessions.is_empty());
        assert_eq!(idx.lanes.len(), 2);
    }

    #[test]
    fn keyset_cursor_pagination_walks_newest_first_and_survives_concurrent_changes() {
        let mut b = sample_board();
        let idx = ArchivedIndex::extract(&mut b);

        let p1 = idx.query(&ArchivedQuery { limit: Some(2), ..Default::default() });
        assert_eq!(p1.total, 4);
        let k1: Vec<&str> = p1.items.iter().map(|e| e.session.key.as_str()).collect();
        assert_eq!(k1, vec!["arch:new", "arch:atlas"]);
        assert!(p1.next_cursor.is_some());

        // Simulate a brand-new session being archived while paginating: cursor still resumes
        // strictly after `arch:atlas` without duplicating or skipping entries.
        let mut b2 = sample_board();
        b2.lanes[0].sessions.push(archived_session("arch:newest", "Just archived", "claude", 9_000));
        let idx2 = ArchivedIndex::extract(&mut b2);

        let p2 = idx2.query(&ArchivedQuery { cursor: p1.next_cursor, limit: Some(2), ..Default::default() });
        assert_eq!(p2.total, 5);
        let k2: Vec<&str> = p2.items.iter().map(|e| e.session.key.as_str()).collect();
        assert_eq!(k2, vec!["arch:mid", "arch:old"]);
        assert_eq!(p2.next_cursor, None);
    }

    #[test]
    fn filters_by_project_query_said_keys_facets_and_hydrates_explicit_keys() {
        let mut b = sample_board();
        let idx = ArchivedIndex::extract(&mut b);

        let north = idx.query(&ArchivedQuery { project: Some("Northwind".into()), ..Default::default() });
        assert_eq!(north.total, 3);

        let searched = idx.query(&ArchivedQuery {
            query: Some("billing".into()),
            said_keys: Some(vec!["arch:atlas".into()]),
            ..Default::default()
        });
        let keys: Vec<&str> = searched.items.iter().map(|e| e.session.key.as_str()).collect();
        assert_eq!(keys, vec!["arch:atlas", "arch:old"]);

        let by_agent = idx.query(&ArchivedQuery { agents: Some(vec!["codex".into()]), ..Default::default() });
        assert_eq!(by_agent.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["arch:mid"]);

        let by_label = idx.query(&ArchivedQuery { labels: Some(vec!["backend".into()]), ..Default::default() });
        assert_eq!(by_label.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["arch:new"]);

        let hydrated = idx.query(&ArchivedQuery {
            project: Some("Atlas".into()), // ignored when explicit keys are requested
            keys: Some(vec!["arch:old".into(), "missing:1".into(), "arch:old".into()]),
            ..Default::default()
        });
        assert_eq!(hydrated.total, 1);
        assert_eq!(hydrated.items[0].session.key, "arch:old");
        assert_eq!(hydrated.next_cursor, None);
    }

    #[test]
    fn hash_invalidates_on_branch_and_label_color_changes_but_not_live_headline_ticks() {
        let mut b1 = sample_board();
        b1.lanes[0].branch = Some("feat/one".into());
        let h1 = ArchivedIndex::extract(&mut b1).hash();

        // Branch-only change invalidates the index hash.
        let mut b2 = sample_board();
        b2.lanes[0].branch = Some("feat/two".into());
        let h2 = ArchivedIndex::extract(&mut b2).hash();
        assert_ne!(h1, h2, "worktree branch change must invalidate ArchivedIndex::hash");

        // Label color change invalidates the index hash.
        let mut b3 = sample_board();
        b3.lanes[0].branch = Some("feat/one".into());
        b3.lanes[0].sessions[3].labels[0].color = "red".into();
        let h3 = ArchivedIndex::extract(&mut b3).hash();
        assert_ne!(h1, h3, "label color change must invalidate ArchivedIndex::hash");

        // Live-only summary changes (lane headline / last_activity) keep the archive hash stable.
        let mut b4 = sample_board();
        b4.lanes[0].branch = Some("feat/one".into());
        b4.lanes[0].headline = "Working on something live".into();
        b4.lanes[0].last_activity = 999_999;
        let h4 = ArchivedIndex::extract(&mut b4).hash();
        assert_eq!(h1, h4, "live headline/timestamp tick should not churn archived_rev");
    }

    #[test]
    fn search_matches_excerpts_prs_labels_and_uses_whole_word_matching_for_short_tokens() {
        let mut l1 = lane("/p/north", vec![
            Session {
                excerpt: Some("Investigated class c subnet routing".into()),
                labels: vec![Label { id: "l1".into(), name: "Infra".into(), color: "green".into() }],
                name: Some("subnet-debug".into()),
                branch: Some("fix/subnet".into()),
                ..archived_session("arch:net", "Network investigation", "claude", 1_000)
            },
            archived_session("arch:other", "Class notes for team", "claude", 2_000),
        ]);
        l1.project = "Northwind".into();
        l1.pr = Some(Pr {
            number: 412,
            title: "Fix OAuth callback".into(),
            url: "https://github.com/org/repo/pull/412".into(),
            state: crate::model::PrState::Open,
            checks: crate::model::Checks::default(),
            merge: crate::model::Merge::Unknown,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            stale_approval: None,
        });
        let mut b = Board { lanes: vec![l1], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        // Excerpt + whole-word short token ("class c" must not match "claude" account in arch:other).
        let q = idx.query(&ArchivedQuery { query: Some("class c".into()), ..Default::default() });
        assert_eq!(q.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["arch:net"]);

        // PR number + title, label name, session name, and session branch all match.
        for term in ["#412 oauth", "infra", "subnet-debug", "fix/subnet"] {
            let r = idx.query(&ArchivedQuery { query: Some(term.into()), ..Default::default() });
            assert!(r.items.iter().any(|e| e.session.key == "arch:net"), "expected {term:?} to match");
        }
    }

    #[test]
    fn chats_selector_distinguishes_general_chat_from_project_named_chats() {
        let mut general = lane("/chats/1", vec![archived_session("arch:chat", "Quick question", "claude", 2_000)]);
        general.project = "Elsewhere".into();
        general.chats = true;

        let mut named = lane("/p/chats-repo", vec![archived_session("arch:real", "Build chat UI", "claude", 1_000)]);
        named.project = "Chats".into();
        named.chats = false;

        let mut b = Board { lanes: vec![general, named], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        let general_res = idx.query(&ArchivedQuery { project: Some(CHATS.into()), ..Default::default() });
        assert_eq!(general_res.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["arch:chat"]);

        let project_res = idx.query(&ArchivedQuery { project: Some("Chats".into()), ..Default::default() });
        assert_eq!(project_res.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["arch:real"]);
        assert_eq!(b.archived_counts.get(CHATS), Some(&1));
        assert_eq!(b.archived_counts.get("Chats"), Some(&1));
    }

    #[test]
    fn origin_keys_hydrates_archived_schedule_run_families() {
        let mut child = archived_session("arch:child", "Follow-up fix", "claude", 2_000);
        child.origin = Some(crate::model::SessionOrigin { key: "arch:head".into(), how: crate::model::OriginHow::Started });
        let mut helper = archived_session("arch:helper", "Helper", "claude", 2_500);
        helper.origin = Some(crate::model::SessionOrigin { key: "arch:head".into(), how: crate::model::OriginHow::Started });
        helper.helper = Some(crate::model::Helper { parent: Some("arch:head".into()), pr: None, yours: false, report: false });

        let l = lane("/p/north", vec![archived_session("arch:head", "Schedule run", "claude", 1_000), child, helper]);
        let mut b = Board { lanes: vec![l], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        let page = idx.query(&ArchivedQuery {
            keys: Some(vec!["arch:head".into()]),
            origin_keys: Some(vec!["arch:head".into()]),
            ..Default::default()
        });
        let keys: Vec<&str> = page.items.iter().map(|e| e.session.key.as_str()).collect();
        assert_eq!(keys, vec!["arch:head", "arch:child"]);
    }

    #[test]
    fn merge_query_pages_paginates_across_local_and_remote_without_gaps_on_equal_timestamps() {
        let l_local = lane("/p/north", vec![
            archived_session("claude:a:l1", "Local 1", "claude", 5_000),
            archived_session("claude:a:l2", "Local 2", "claude", 4_000),
        ]);
        let mut b_local = Board { lanes: vec![l_local], ..Board::default() };
        let idx_local = ArchivedIndex::extract(&mut b_local);

        let l_remote = lane("/p/north", vec![
            archived_session("claude:b:r1", "Remote 1", "claude", 5_000),
            archived_session("claude:b:r2", "Remote 2", "claude", 4_000),
        ]);
        let mut b_remote = Board { lanes: vec![l_remote], ..Board::default() };
        let idx_remote = ArchivedIndex::extract(&mut b_remote);

        let query_merged = |cursor: Option<String>| {
            let q = ArchivedQuery { limit: Some(2), cursor: cursor.clone(), ..Default::default() };
            let local_p = idx_local.query(&ArchivedQuery { cursor: cursor_for_source(cursor.as_deref(), None), ..q.clone() });
            let mut remote_p = idx_remote.query(&ArchivedQuery { cursor: cursor_for_source(cursor.as_deref(), Some("mini")), ..q.clone() });
            for e in &mut remote_p.items {
                e.lane.id = format!("@mini:{}", e.lane.id);
                e.session.key = format!("@mini:{}", e.session.key);
            }
            merge_query_pages(&q, vec![local_p, remote_p])
        };

        let p1 = query_merged(None);
        assert_eq!(p1.total, 4);
        assert_eq!(p1.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["@mini:claude:b:r1", "claude:a:l1"]);
        assert!(p1.next_cursor.is_some());

        let p2 = query_merged(p1.next_cursor);
        assert_eq!(p2.total, 4);
        assert_eq!(p2.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["@mini:claude:b:r2", "claude:a:l2"]);
        assert!(p2.next_cursor.is_none());
    }

    #[test]
    fn quick_ranked_query_ranks_exact_and_cross_project_matches_ahead_of_recent_weaker_hits() {
        let mut north_sessions = Vec::new();
        for i in 0..120 {
            north_sessions.push(archived_session(
                &format!("arch:weak-{i}"),
                &format!("Routine work {i}"),
                "claude",
                100_000 + i * 1_000,
            ));
        }
        let mut north = lane("/p/north", north_sessions);
        north.project = "Northwind".into();
        north.repo = "deploy".into(); // weak metadata match for every one of the 120 recent sessions

        let mut atlas = lane("/p/atlas", vec![
            archived_session("arch:exact-other", "deploy", "claude", 50_000),
        ]);
        atlas.project = "Atlas".into();
        atlas.repo = "atlas".into();

        let mut b = Board { lanes: vec![north, atlas], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        let page = idx.query(&ArchivedQuery {
            query: Some("deploy".into()),
            rank_project: Some("Northwind".into()),
            now: Some(250_000),
            limit: Some(10),
            ..Default::default()
        });
        assert_eq!(page.total, 121);
        assert_eq!(page.items[0].session.key, "arch:exact-other", "cross-project exact title beats 120 newer repo-only hits");
    }

    #[test]
    fn sendable_filter_omits_unattended_archived_sessions() {
        let normal = archived_session("arch:normal", "Refactor auth", "claude", 1_000);
        let helper = Session {
            helper: Some(crate::model::Helper { parent: Some("boss".into()), ..Default::default() }),
            status: crate::model::Status::Idle,
            ..archived_session("arch:helper", "Refactor auth helper", "claude", 2_000)
        };
        let headless = Session {
            headless: true,
            status: crate::model::Status::Idle,
            ..archived_session("arch:headless", "Refactor auth judge", "claude", 3_000)
        };
        let yours_helper = Session {
            helper: Some(crate::model::Helper { parent: Some("boss".into()), yours: true, ..Default::default() }),
            status: crate::model::Status::Idle,
            ..archived_session("arch:yours", "Refactor auth yours", "claude", 4_000)
        };
        let mut l = lane("/p/north", vec![normal, helper, headless, yours_helper]);
        l.project = "Northwind".into();
        let mut b = Board { lanes: vec![l], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        let all = idx.query(&ArchivedQuery { project: Some("Northwind".into()), limit: Some(0), ..Default::default() });
        assert_eq!(all.total, 4);

        let sendable = idx.query(&ArchivedQuery {
            project: Some("Northwind".into()),
            sendable: Some(true),
            limit: Some(10),
            ..Default::default()
        });
        assert_eq!(sendable.total, 2);
        assert_eq!(
            sendable.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(),
            vec!["arch:yours", "arch:normal"]
        );

        let ranked = idx.query(&ArchivedQuery {
            query: Some("refactor".into()),
            rank_project: Some("Northwind".into()),
            sendable: Some(true),
            now: Some(10_000),
            limit: Some(10),
            ..Default::default()
        });
        assert_eq!(ranked.total, 2);
        assert_eq!(ranked.items.len(), 2);
    }

    #[test]
    fn count_for_project_and_lane_metadata_stay_consistent_without_double_counting() {
        let mut chat_lane = lane("/p/chats", vec![archived_session("arch:chat1", "Chat one", "claude", 2_000)]);
        chat_lane.project = crate::board::ELSEWHERE.into();
        chat_lane.chats = true;

        let mut else_lane = lane("/p/misc", vec![
            archived_session("arch:misc1", "Misc old", "claude", 1_000),
            archived_session("arch:misc2", "Misc new", "claude", 5_000),
        ]);
        else_lane.project = crate::board::ELSEWHERE.into();

        let mut literal_chats = lane("/p/real-chats", vec![archived_session("arch:realchat", "Real chats repo", "claude", 3_000)]);
        literal_chats.project = "Chats".into();

        let mut b = Board { lanes: vec![chat_lane, else_lane, literal_chats], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        assert_eq!(idx.lane_counts().get("/p/misc"), Some(&2));
        assert_eq!(idx.lane_last_activity().get("/p/misc"), Some(&5_000));
        assert_eq!(count_for_project(&b.archived_counts, ALL_PROJECTS), 4);
        assert_eq!(count_for_project(&b.archived_counts, crate::board::ELSEWHERE), 3);
        assert_eq!(count_for_project(&b.archived_counts, CHATS), 1);
        assert_eq!(count_for_project(&b.archived_counts, "Chats"), 1);
        for p in [ALL_PROJECTS, crate::board::ELSEWHERE, CHATS, "Chats"] {
            let total = idx.query(&ArchivedQuery { project: Some(p.into()), limit: Some(0), ..Default::default() }).total;
            assert_eq!(count_for_project(&b.archived_counts, p), total, "badge vs query mismatch for {p}");
        }
    }

    #[test]
    fn quick_ranking_omits_excerpt_only_hits_and_honors_preferred_lanes_projects_and_device() {
        let excerpt_only = Session {
            excerpt: Some("xylophone secret phrase".into()),
            ..archived_session("arch:excerpt", "Unrelated title", "claude", 9_000)
        };
        let said_hit = archived_session("arch:said", "Other work", "claude", 8_000);
        let mut l1 = lane("/p/one", vec![excerpt_only, said_hit]);
        l1.project = "WorkOnMini".into();

        let mut l2 = lane("/p/two", vec![archived_session("arch:other", "Deploy checklist", "claude", 9_500)]);
        l2.project = "SideProject".into();

        let mut l3 = lane("/p/three", vec![archived_session("arch:pref", "Deploy checklist", "claude", 8_000)]);
        l3.project = "WorkOnMini".into();

        let mut b = Board { lanes: vec![l1, l2, l3], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        // Quick ranked search ignores excerpt-only hits so they cannot crowd out real transcript hits.
        let ranked_excerpt = idx.query(&ArchivedQuery {
            query: Some("xylophone".into()),
            rank_project: Some(ALL_PROJECTS.into()),
            said_keys: Some(vec!["arch:said".into()]),
            said_scores: Some(HashMap::from([("arch:said".into(), 5)])),
            now: Some(10_000),
            limit: Some(1),
            ..Default::default()
        });
        assert_eq!(ranked_excerpt.total, 1);
        assert_eq!(ranked_excerpt.items[0].session.key, "arch:said");

        // Sessions view (non-ranked) still matches excerpt.
        let sessions_excerpt = idx.query(&ArchivedQuery { query: Some("xylophone".into()), limit: Some(10), ..Default::default() });
        assert_eq!(sessions_excerpt.total, 1);
        assert_eq!(sessions_excerpt.items[0].session.key, "arch:excerpt");

        // Peer preferred_lane_ids lets an older preferred-project match beat a newer out-of-project match before limit=1 truncation.
        let ranked_pref = idx.query(&ArchivedQuery {
            query: Some("deploy".into()),
            rank_project: Some(ALL_PROJECTS.into()),
            preferred_lane_ids: Some(vec!["/p/three".into()]),
            now: Some(10_000),
            limit: Some(1),
            ..Default::default()
        });
        assert_eq!(ranked_pref.items[0].session.key, "arch:pref");

        // Peer lane_projects lets search words match the receiving Mac's displayed project name.
        let remapped = idx.query(&ArchivedQuery {
            query: Some("Acme deploy".into()),
            lane_projects: Some(HashMap::from([("/p/three".into(), "Acme".into())])),
            limit: Some(10),
            ..Default::default()
        });
        assert_eq!(remapped.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["arch:pref"]);

        // merge_query_pages applies ANOTHER_MACHINE for rank_device before truncating.
        let local_entry = ArchivedEntry { lane: lane("/local/a", vec![]), session: archived_session("claude:a:local1", "Deploy fix", "claude", 8_000) };
        let remote_entry = ArchivedEntry { lane: lane("@mini:/mini/a", vec![]), session: archived_session("@mini:claude:a:rem1", "Deploy fix", "claude", 9_900) };
        let merged = merge_query_pages(
            &ArchivedQuery {
                query: Some("deploy".into()),
                rank_project: Some(ALL_PROJECTS.into()),
                rank_device: Some("local".into()),
                now: Some(10_000),
                limit: Some(1),
                ..Default::default()
            },
            vec![
                ArchivedPage { items: vec![local_entry], total: 1, next_cursor: None },
                ArchivedPage { items: vec![remote_entry], total: 1, next_cursor: None },
            ],
        );
        assert_eq!(merged.items[0].session.key, "claude:a:local1");
    }

    #[test]
    fn sort_by_last_prompt_at_and_match_key_work_as_specified() {
        let s1 = Session { id: "abc12345".into(), short_id: "abc12345".into(), last_prompt_at: 9_000, ..archived_session("claude:a:abc12345", "Prompted newest", "claude", 1_000) };
        let s2 = Session { id: "abc99999".into(), short_id: "abc99999".into(), last_prompt_at: 2_000, ..archived_session("claude:a:abc99999", "Active newest", "claude", 9_500) };
        let mut b = Board { lanes: vec![lane("/p/a", vec![s1, s2])], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        let by_prompt = idx.query(&ArchivedQuery { sort_by: Some(ArchivedSort::LastPromptAt), limit: Some(1), ..Default::default() });
        assert_eq!(by_prompt.total, 2);
        assert_eq!(by_prompt.items[0].session.key, "claude:a:abc12345");
        assert!(by_prompt.next_cursor.is_some());

        // Count-only LastPromptAt returns total with zero materialized items.
        let count_only = idx.query(&ArchivedQuery { sort_by: Some(ArchivedSort::LastPromptAt), limit: Some(0), ..Default::default() });
        assert_eq!(count_only.total, 2);
        assert!(count_only.items.is_empty());

        // Two-page LastPromptAt cursor pagination with tied timestamps.
        let t1 = Session { last_prompt_at: 5_000, ..archived_session("claude:a:tie1", "Tie 1", "claude", 1_000) };
        let t2 = Session { last_prompt_at: 5_000, ..archived_session("claude:a:tie2", "Tie 2", "claude", 2_000) };
        let t3 = Session { last_prompt_at: 3_000, ..archived_session("claude:a:tie3", "Tie 3", "claude", 9_000) };
        let mut tb = Board { lanes: vec![lane("/p/t", vec![t1, t2, t3])], ..Board::default() };
        let tidx = ArchivedIndex::extract(&mut tb);
        let p1 = tidx.query(&ArchivedQuery { sort_by: Some(ArchivedSort::LastPromptAt), limit: Some(1), ..Default::default() });
        assert_eq!(p1.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["claude:a:tie1"]);
        let p2 = tidx.query(&ArchivedQuery { sort_by: Some(ArchivedSort::LastPromptAt), cursor: p1.next_cursor.clone(), limit: Some(2), ..Default::default() });
        assert_eq!(p2.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["claude:a:tie2", "claude:a:tie3"]);
        assert!(p2.next_cursor.is_none());

        let exact = idx.query(&ArchivedQuery { match_key: Some("abc12345".into()), ..Default::default() });
        assert_eq!(exact.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["claude:a:abc12345"]);

        let prefix = idx.query(&ArchivedQuery { match_key: Some("abc".into()), ..Default::default() });
        assert_eq!(prefix.items.len(), 2);
    }

    #[test]
    fn restricted_reader_sanitizes_lane_detail_and_running_command_across_paged_and_explicit_queries() {
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        let outsider = crate::boundary::Reader { account: String::new(), qualifies: false };

        let mut protected_arch = archived_session("claude:work:secret", "Secret task", "work", 5_000);
        protected_arch.running = Some(crate::model::RunningIn { terminal: "Ghostty".into(), command: "secret-cmd --token xyz".into(), yours: false });
        let public_arch = archived_session("claude:personal:pub", "Public task", "personal", 4_000);
        let mut l = lane("/p/shared", vec![protected_arch, public_arch]);
        l.detail = Some("secret excerpt from live work session".into());
        let mut b = Board { lanes: vec![l], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        // Both paged and explicit-key queries strip `lane.detail` and `running.command` for restricted readers.
        let paged = idx.query_for_reader(&ArchivedQuery::default(), Some(&cfg), Some(&outsider));
        assert_eq!(paged.items.len(), 2);
        for item in &paged.items {
            assert_eq!(item.lane.detail, None, "lane.detail must be stripped for restricted reader");
        }
        let sec = paged.items.iter().find(|e| e.session.key == "claude:work:secret").unwrap();
        assert_eq!(sec.session.running.as_ref().map(|r| r.command.as_str()), Some(""));

        let by_key = idx.query_for_reader(
            &ArchivedQuery { keys: Some(vec!["claude:work:secret".into(), "claude:personal:pub".into()]), ..Default::default() },
            Some(&cfg),
            Some(&outsider),
        );
        assert_eq!(by_key.items.len(), 2);
        for item in &by_key.items {
            assert_eq!(item.lane.detail, None);
        }
        let sec_k = by_key.items.iter().find(|e| e.session.key == "claude:work:secret").unwrap();
        assert_eq!(sec_k.session.running.as_ref().map(|r| r.command.as_str()), Some(""));
    }

    #[test]
    fn helper_parents_hydrates_direct_and_nested_archived_helpers_without_cycling() {
        use crate::model::Helper;
        let helper = |key: &str, parent: &str, at: i64| Session {
            helper: Some(Helper { parent: Some(parent.into()), ..Default::default() }),
            ..archived_session(key, key, "claude", at)
        };
        let direct = helper("claude:a:h1", "claude:a:boss", 9_000);
        let nested = helper("claude:a:h2", "claude:a:h1", 8_000);
        let cyc_a = helper("claude:a:ca", "claude:a:cb", 7_000);
        let cyc_b = helper("claude:a:cb", "claude:a:ca", 6_000);
        let pr_only = Session {
            helper: Some(Helper { parent: None, pr: Some("acme/app#1".into()), ..Default::default() }),
            ..archived_session("claude:a:pr", "PR review", "claude", 5_000)
        };
        let other = archived_session("claude:a:other", "Other", "claude", 4_000);
        let mut b = Board { lanes: vec![lane("/p/a", vec![direct, nested, cyc_a, cyc_b, pr_only, other])], ..Board::default() };
        let idx = ArchivedIndex::extract(&mut b);

        let page = idx.query(&ArchivedQuery { helper_parents: Some(vec!["claude:a:boss".into()]), ..Default::default() });
        let keys: Vec<&str> = page.items.iter().map(|e| e.session.key.as_str()).collect();
        assert_eq!(keys, vec!["claude:a:h1", "claude:a:h2"]);
        assert_eq!(page.total, 2);

        // Cycles terminate without repeating the root.
        let cyc = idx.query(&ArchivedQuery { helper_parents: Some(vec!["claude:a:ca".into()]), ..Default::default() });
        assert_eq!(cyc.items.iter().map(|e| e.session.key.as_str()).collect::<Vec<_>>(), vec!["claude:a:cb"]);
    }
}
