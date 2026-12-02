// On-demand cursor-paginated loader for archived sessions (`archived.rs`, `archived_sessions`).
//
// Archived sessions stay off the live `Board.lanes` so normal board ticks stay small. While the
// Archived section is folded and no search is active, zero archived sessions are fetched and the
// section badge reads `board.archivedCounts`. Opening the section or searching loads pages of 50
// with keyset cursors; explicit keys (Canvas hand-added cards, open detail panel, PR links) are
// hydrated directly. Also merges smoothly with any `s.archived` entries still in `rawLanes`
// (optimistic local archives before server confirmation, older peers, or mocked boards).

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { archivedSessions } from './api';
import { sessionItemOf, type Facets, type Said } from './boardLists';
import { ALL_PROJECTS } from './quick';
import type { ArchivedEntry, Board, Lane } from './types';
import type { SessionItem } from './ui/SessionsView';

export const ARCHIVED_PAGE_SIZE = 50;

/** Total archived sessions on the server for `project` (or across all projects). */
export function serverArchivedCount(board: Board | null, project: string): number {
  const counts = board?.archivedCounts;
  if (!counts) return 0;
  if (!project || project === ALL_PROJECTS) {
    let total = 0;
    for (const n of Object.values(counts)) total += n;
    return total;
  }
  return counts[project] ?? 0;
}

/** Whether the board has any server-side archived sessions at all. */
export function hasServerArchived(board: Board | null): boolean {
  const counts = board?.archivedCounts;
  if (!counts) return false;
  for (const n of Object.values(counts)) {
    if (n > 0) return true;
  }
  return false;
}

/** Archived session keys needed even while the Archived fold is closed (hand-added Canvas/Kanban
 *  cards, the selected archived session, or archived sessions linked to the selected PR). */
export function neededArchivedKeysOf(board: Board | null, shownBoard: { added: readonly string[] } | null | undefined, selectedKey: string | null): string[] {
  if (!board) return [];
  const live = new Set<string>();
  for (const l of board.lanes) for (const s of l.sessions) if (!s.visitor) live.add(s.key);
  const out: string[] = [];
  const want = (k: string | null | undefined) => {
    if (k && !live.has(k)) out.push(k);
  };
  if (shownBoard) {
    for (const ref of shownBoard.added) if (ref.startsWith('session:')) want(ref.slice('session:'.length));
  }
  if (selectedKey) {
    const idx = selectedKey.indexOf('::');
    if (idx >= 0) want(selectedKey.slice(idx + 2));
    const pr = board.prs.find((p) => p.key === selectedKey);
    if (pr) for (const x of pr.sessions) want(x.key);
  }
  return out;
}

/** Converts an `ArchivedEntry` from the engine into a main-window `SessionItem`. */
export function entryToItem(e: ArchivedEntry): SessionItem {
  return sessionItemOf(e);
}

/** Merges locally present archived items (from `rawLanes`, e.g. optimistic archives or test mocks)
 *  with paginated server items, dropping any session currently live (unarchived) on `rawLanes`,
 *  deduplicated by `session.key`, newest `lastActivity` first. */
export function mergeArchivedItems(local: readonly SessionItem[], remote: readonly SessionItem[], rawLanes: readonly Lane[]): SessionItem[] {
  if (remote.length === 0) return [...local];
  const liveKeys = new Set<string>();
  for (const l of rawLanes) {
    for (const s of l.sessions) {
      if (!s.visitor && !s.archived) liveKeys.add(s.key);
    }
  }
  const byKey = new Map<string, SessionItem>();
  for (const r of remote) {
    if (!liveKeys.has(r.session.key)) byKey.set(r.session.key, r);
  }
  // Local entries (optimistic / mock) win over server snapshots for the same key.
  for (const r of local) {
    byKey.set(r.session.key, r);
  }
  return [...byKey.values()].sort((a, b) => b.session.lastActivity - a.session.lastActivity || a.session.key.localeCompare(b.session.key));
}

/** Computes the badge count for the Archived section header: uses the fetched filtered total when
 *  active, else `board.archivedCounts[project]`, plus any local-only archived rows (optimistic
 *  archives not yet reflected on the server, or test mocks where `archivedCounts` is empty). */
export function archivedSectionCount(
  board: Board | null,
  project: string,
  localArchived: readonly SessionItem[],
  remoteItems: readonly SessionItem[],
  remoteTotal: number | null,
  hasFilter: boolean,
): number {
  const serverBase = remoteTotal ?? (hasFilter ? 0 : serverArchivedCount(board, project));
  if (localArchived.length === 0) return serverBase;
  const remoteKeys = new Set(remoteItems.map((r) => r.session.key));
  let extraLocal = 0;
  for (const r of localArchived) {
    if (!remoteKeys.has(r.session.key)) extraLocal += 1;
  }
  return serverBase + extraLocal;
}

export interface ArchivedSessionsInput {
  board: Board | null;
  project: string;
  /** True when the Archived section is unfolded or a search query is active. */
  open: boolean;
  query: string;
  said: Said;
  facets: Facets;
  /** Explicit session keys that must be hydrated even while Archived is folded (Canvas hand-added
   *  cards, selected archived detail panel, open PR linked sessions missing from `rawLanes`). */
  neededKeys: readonly string[];
}

export interface ArchivedSessionsState {
  items: SessionItem[];
  total: number | null;
  hasMore: boolean;
  loading: boolean;
  loadingMore: boolean;
  loadMore: () => void;
  hydrated: readonly SessionItem[];
  byKey: ReadonlyMap<string, SessionItem>;
  /** Adds or updates a freshly fetched archived entry (e.g. from `useMainReveal`) in `hydrated`
   *  immediately so the panel shows it on the same render without waiting for the `neededKeys` effect. */
  seed: (entry: ArchivedEntry) => void;
}

/** On-demand cursor-paginated archived session loader for the main window. */
export function useArchivedSessions(input: ArchivedSessionsInput): ArchivedSessionsState {
  const { board, project, open, query, said, facets, neededKeys } = input;
  const serverHas = hasServerArchived(board);
  const archivedRev = board?.archivedRev ?? 0;

  const saidKeys = query ? [...said.keys()].sort() : [];
  const agents = facets.agents?.length ? [...facets.agents].sort() : [];
  const labels = facets.sessionLabels?.length ? [...facets.sessionLabels].sort() : [];
  const querySig = JSON.stringify([project, query, saidKeys, agents, labels, archivedRev]);
  const queryParams = useMemo(() => {
    const [p, q, sk, ag, lb] = JSON.parse(querySig) as [string, string, string[], string[], string[], number];
    return {
      project: p,
      query: q || undefined,
      saidKeys: sk.length > 0 ? sk : undefined,
      agents: ag.length > 0 ? ag : undefined,
      labels: lb.length > 0 ? lb : undefined,
    };
  }, [querySig]);

  const [items, setItems] = useState<SessionItem[]>([]);
  const [total, setTotal] = useState<number | null>(null);
  const [nextCursor, setNextCursor] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const reqId = useRef(0);

  // Page 1 fetch: runs only while Archived is open (or searching) and the server has archived sessions.
  useEffect(() => {
    if (!open || !serverHas) {
      reqId.current += 1;
      setItems([]);
      setTotal(null);
      setNextCursor(null);
      setLoading(false);
      setLoadingMore(false);
      return;
    }
    const id = ++reqId.current;
    setLoading(true);
    archivedSessions({
      ...queryParams,
      limit: ARCHIVED_PAGE_SIZE,
    })
      .then((page) => {
        if (reqId.current !== id) return;
        setItems(page.items.map(entryToItem));
        setTotal(page.total);
        setNextCursor(page.nextCursor ?? null);
        setLoading(false);
        setLoadingMore(false);
      })
      .catch(() => {
        if (reqId.current !== id) return;
        setLoading(false);
        setLoadingMore(false);
      });
  }, [open, serverHas, queryParams]);

  const loadMore = useCallback(() => {
    if (!open || !serverHas || !nextCursor || loading || loadingMore) return;
    const id = reqId.current;
    setLoadingMore(true);
    archivedSessions({
      ...queryParams,
      cursor: nextCursor,
      limit: ARCHIVED_PAGE_SIZE,
    })
      .then((page) => {
        if (reqId.current !== id) return;
        setItems((prev) => {
          const seen = new Set(prev.map((r) => r.session.key));
          const added = page.items.map(entryToItem).filter((r) => !seen.has(r.session.key));
          return added.length > 0 ? [...prev, ...added] : prev;
        });
        setTotal(page.total);
        setNextCursor(page.nextCursor ?? null);
        setLoadingMore(false);
      })
      .catch(() => {
        if (reqId.current !== id) return;
        setLoadingMore(false);
      });
  }, [open, serverHas, nextCursor, loading, loadingMore, queryParams]);

  // Explicit key hydration (Canvas hand-added cards, open detail panel, PR linked sessions).
  const neededSig = useMemo(() => [...new Set(neededKeys)].sort().join('\0'), [neededKeys]);
  const [hydrated, setHydrated] = useState<SessionItem[]>([]);
  const hydrateId = useRef(0);

  useEffect(() => {
    if (!serverHas || !neededSig) {
      hydrateId.current += 1;
      setHydrated([]);
      return;
    }
    const keys = neededSig.split('\0').filter(Boolean);
    const id = ++hydrateId.current;
    archivedSessions({ keys })
      .then((page) => {
        if (hydrateId.current !== id) return;
        setHydrated(page.items.map(entryToItem));
      })
      .catch(() => {});
  }, [serverHas, neededSig, archivedRev]);

  const seed = useCallback((entry: ArchivedEntry) => {
    const item = entryToItem(entry);
    setHydrated((prev) => (prev.some((r) => r.session.key === item.session.key) ? prev.map((r) => (r.session.key === item.session.key ? item : r)) : [...prev, item]));
  }, []);

  const byKey = useMemo(() => {
    const m = new Map<string, SessionItem>();
    for (const r of hydrated) m.set(r.session.key, r);
    for (const r of items) m.set(r.session.key, r);
    return m;
  }, [hydrated, items]);

  return {
    items,
    total,
    hasMore: !!nextCursor,
    loading,
    loadingMore,
    loadMore,
    hydrated,
    byKey,
    seed,
  };
}

/** Merges fetched archived entries into a shallow copy of `board` so quick-panel ranking
 *  (`findSessions`, `sendTargets`) ranks archived matches identically without duplicating logic. */
export function boardWithArchivedEntries(board: Board | null, entries: readonly ArchivedEntry[]): Board | null {
  if (!board || entries.length === 0) return board;
  const byLane = new Map<string, ArchivedEntry[]>();
  for (const e of entries) {
    const list = byLane.get(e.lane.id) ?? [];
    list.push(e);
    byLane.set(e.lane.id, list);
  }
  const existingLanes = new Set(board.lanes.map((l) => l.id));
  const lanes = board.lanes.map((l) => {
    const extra = byLane.get(l.id);
    if (!extra) return l;
    const have = new Set(l.sessions.map((s) => s.key));
    const add = extra.map((e) => e.session).filter((s) => !have.has(s.key));
    return add.length > 0 ? { ...l, sessions: [...l.sessions, ...add] } : l;
  });
  for (const [laneId, list] of byLane) {
    if (!existingLanes.has(laneId)) {
      lanes.push({ ...list[0].lane, sessions: list.map((e) => e.session) });
    }
  }
  return { ...board, lanes };
}

/** On-demand archived search for Quick.tsx: fetches count only (`limit: 0`) when Archived is
 *  unchecked, and matching archived entries when checked so `findSessions`/`sendTargets` stay pure. */
export function useQuickArchived(
  board: Board | null,
  project: string,
  query: string,
  said: Said,
  withArchived: boolean,
  active: boolean,
): { board: Board | null; extraCount: number } {
  const serverHas = hasServerArchived(board);
  const archivedRev = board?.archivedRev ?? 0;
  const saidKeys = query ? [...said.keys()].sort() : [];
  const sig = JSON.stringify([project, query, saidKeys, withArchived, archivedRev]);
  const params = useMemo(() => {
    const [p, q, sk, wa] = JSON.parse(sig) as [string, string, string[], boolean, number];
    return {
      project: p,
      query: q || undefined,
      saidKeys: sk.length > 0 ? sk : undefined,
      limit: wa ? 100 : 0,
      hasQueryOrArchived: !!q || wa,
    };
  }, [sig]);
  const [entries, setEntries] = useState<ArchivedEntry[]>([]);
  const [count, setCount] = useState(0);
  const reqId = useRef(0);

  useEffect(() => {
    if (!active || !serverHas || !params.hasQueryOrArchived) {
      reqId.current += 1;
      setEntries([]);
      setCount(0);
      return;
    }
    const id = ++reqId.current;
    archivedSessions({
      project: params.project,
      query: params.query,
      saidKeys: params.saidKeys,
      limit: params.limit,
    })
      .then((page) => {
        if (reqId.current !== id) return;
        setEntries(page.items);
        setCount(page.total);
      })
      .catch(() => {});
  }, [active, serverHas, params]);

  const merged = useMemo(() => boardWithArchivedEntries(board, withArchived ? entries : []), [board, withArchived, entries]);
  return { board: merged, extraCount: count };
}
