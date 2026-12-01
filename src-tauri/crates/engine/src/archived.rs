//! On-demand, cursor-paginated index of archived sessions.
//!
//! Archived sessions make up the bulk of a busy workspace's session count (~60–80%) while being
//! read only when the user opens the Archived section, searches archived sessions, or views a
//! specific archived session (from a PR link, Canvas card, or detail panel). Keeping them off
//! `Board::lanes` shrinks every board snapshot, hash, delta push, and peer feed; this module
//! holds them beside the live board and serves cursor-paginated queries on demand.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::model::{Board, Lane, Session};

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;
const ALL_PROJECTS: &str = "All projects";
const CHATS: &str = "Chats";

/// One archived session paired with the lightweight metadata of its worktree (`sessions` empty).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchivedEntry {
    pub lane: Lane,
    pub session: Session,
}

/// Filter, search, hydration, and cursor-pagination inputs for `archived_sessions`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchivedQuery {
    /// Project name to filter to; omitted, empty, or `"All projects"` matches every project,
    /// `"Chats"` matches chat lanes (`lane.chats || lane.starts_chats`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub project: Option<String>,
    /// Case-insensitive whitespace-tokenized search matched against title, account, callsign,
    /// repo, branch, and project (mirroring `src/boardLists.ts` `sessionInQuery`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub query: Option<String>,
    /// Session keys matched by full-text transcript search (`search_text`), accepted alongside
    /// metadata matches when `query` is non-empty.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub said_keys: Option<Vec<String>>,
    /// Account names to narrow to (matching `facets.agents`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub agents: Option<Vec<String>>,
    /// Lowercased session label names to narrow to (matching `facets.sessionLabels`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub labels: Option<Vec<String>>,
    /// Explicit session keys to hydrate directly (Canvas hand-added cards, open detail panel,
    /// PR links). When non-empty, returns matching archived entries directly without cursor
    /// pagination or project filtering.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub keys: Option<Vec<String>>,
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

/// Immutable snapshot of every archived own session extracted from a composed `Board`.
#[derive(Clone, Debug, Default)]
pub struct ArchivedIndex {
    entries: Vec<ArchivedEntry>,
    by_key: HashMap<String, usize>,
    counts: BTreeMap<String, usize>,
    hash: u64,
}

impl ArchivedIndex {
    /// Extracts every archived session out of `board.lanes`, populates `board.archived_counts`,
    /// and builds the indexed, newest-first archive snapshot.
    pub fn extract(board: &mut Board) -> Self {
        let mut entries = Vec::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for lane in &mut board.lanes {
            if !lane.sessions.iter().any(|s| s.archived) {
                continue;
            }
            let lane_meta = Lane { sessions: Vec::new(), ..lane.clone() };
            let mut kept = Vec::with_capacity(lane.sessions.len());
            for s in std::mem::take(&mut lane.sessions) {
                if s.archived {
                    if s.visitor.is_none() {
                        *counts.entry(lane_meta.project.clone()).or_insert(0) += 1;
                        entries.push(ArchivedEntry { lane: lane_meta.clone(), session: s });
                    }
                } else {
                    kept.push(s);
                }
            }
            lane.sessions = kept;
        }
        board.archived_counts = counts.clone();
        Self::finish(entries, counts)
    }

    /// Indexes archived sessions already present on `board` without mutating it (for `Handle::over`).
    pub fn from_board(board: &Board) -> Self {
        let mut entries = Vec::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for lane in &board.lanes {
            if !lane.sessions.iter().any(|s| s.archived && s.visitor.is_none()) {
                continue;
            }
            let lane_meta = Lane { sessions: Vec::new(), ..lane.clone() };
            for s in &lane.sessions {
                if s.archived && s.visitor.is_none() {
                    *counts.entry(lane_meta.project.clone()).or_insert(0) += 1;
                    entries.push(ArchivedEntry { lane: lane_meta.clone(), session: s.clone() });
                }
            }
        }
        Self::finish(entries, counts)
    }

    fn finish(mut entries: Vec<ArchivedEntry>, counts: BTreeMap<String, usize>) -> Self {
        entries.sort_by(|a, b| b.session.last_activity.cmp(&a.session.last_activity).then_with(|| a.session.key.cmp(&b.session.key)));
        let mut by_key = HashMap::with_capacity(entries.len());
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (i, e) in entries.iter().enumerate() {
            by_key.insert(e.session.key.clone(), i);
            e.session.key.hash(&mut hasher);
            e.session.last_activity.hash(&mut hasher);
            e.session.title.hash(&mut hasher);
            e.session.account.hash(&mut hasher);
            e.lane.id.hash(&mut hasher);
            e.lane.project.hash(&mut hasher);
            for l in &e.session.labels {
                l.id.hash(&mut hasher);
                l.name.hash(&mut hasher);
            }
        }
        let hash = hasher.finish();
        Self { entries, by_key, counts, hash }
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

    pub fn get(&self, key: &str) -> Option<(&Lane, &Session)> {
        self.by_key.get(key).map(|&i| (&self.entries[i].lane, &self.entries[i].session))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.by_key.contains_key(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.session.key.as_str())
    }

    /// Queries archived sessions with optional project, text/transcript search, facet filters,
    /// explicit key hydration, and keyset cursor pagination.
    pub fn query(&self, q: &ArchivedQuery) -> ArchivedPage {
        if let Some(keys) = q.keys.as_ref().filter(|k| !k.is_empty()) {
            let mut seen = HashSet::with_capacity(keys.len());
            let mut items = Vec::with_capacity(keys.len());
            for key in keys {
                if seen.insert(key.as_str()) {
                    if let Some(&idx) = self.by_key.get(key) {
                        items.push(self.entries[idx].clone());
                    }
                }
            }
            let total = items.len();
            return ArchivedPage { items, total, next_cursor: None };
        }

        let project = q.project.as_deref().map(str::trim).filter(|p| !p.is_empty() && *p != ALL_PROJECTS);
        let tokens: Vec<String> = q.query.as_deref().unwrap_or("").split_whitespace().map(str::to_lowercase).collect();
        let said: HashSet<&str> = q.said_keys.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
        let agents: HashSet<&str> = q.agents.as_deref().unwrap_or(&[]).iter().map(String::as_str).collect();
        let labels: Vec<String> = q.labels.as_deref().unwrap_or(&[]).iter().map(|s| s.to_lowercase()).collect();
        let after = q.cursor.as_deref().and_then(parse_cursor);
        let limit = q.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);

        let mut total = 0usize;
        let mut items = Vec::with_capacity(limit.min(self.entries.len()));
        let mut has_more = false;

        for e in &self.entries {
            if !matches_project(&e.lane, project) {
                continue;
            }
            if !agents.is_empty() && !agents.contains(e.session.account.as_str()) {
                continue;
            }
            if !labels.is_empty() && !e.session.labels.iter().any(|l| labels.iter().any(|want| want == &l.name.to_lowercase())) {
                continue;
            }
            if !tokens.is_empty() && !said.contains(e.session.key.as_str()) && !matches_tokens(e, &tokens) {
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
                items.push(e.clone());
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
}

fn matches_project(lane: &Lane, project: Option<&str>) -> bool {
    match project {
        None => true,
        Some(p) if p == CHATS => lane.chats || lane.starts_chats,
        Some(p) => lane.project == p,
    }
}

fn matches_tokens(e: &ArchivedEntry, tokens: &[String]) -> bool {
    let hay = [
        e.session.title.as_str(),
        e.session.account.as_str(),
        e.lane.callsign.as_str(),
        e.lane.repo.as_str(),
        e.lane.branch.as_deref().unwrap_or(""),
        e.lane.project.as_str(),
    ];
    let lowered: Vec<String> = hay.iter().map(|s| s.to_lowercase()).collect();
    tokens.iter().all(|tok| lowered.iter().any(|h| h.contains(tok.as_str())))
}

fn format_cursor(last_activity: i64, key: &str) -> String {
    format!("{last_activity}:{key}")
}

fn parse_cursor(cursor: &str) -> Option<(i64, String)> {
    let (at, key) = cursor.split_once(':')?;
    Some((at.parse().ok()?, key.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::Label;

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
        // Lane metadata attached to archived entries carries no nested sessions.
        assert!(idx.get("arch:mid").unwrap().0.sessions.is_empty());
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
}
