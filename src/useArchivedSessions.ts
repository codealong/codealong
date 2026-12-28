// On-demand cursor-paginated loader for archived sessions (`archived.rs`, `archived_sessions`).
//
// Archived sessions stay off the live `Board.lanes` so normal board ticks stay small. While the
// Archived section is folded and no filter is active, zero archived sessions are fetched and the
// section badge reads `board.archivedCounts` + linked devices' `archivedCounts` (respecting the
// Devices filter). With an active agent/label facet while folded, a lightweight `limit: 0` query
// keeps the header count accurate. Opening the section or searching loads pages of 50 with keyset
// cursors (preserving loaded pages across `archivedRev` refreshes); explicit keys and schedule
// run-family origins hydrate directly. Results are strictly scoped to the query that produced them
// and read failures surface with retry rather than leaving stale rows or silent catches.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { archivedSessions } from './api';
import { sessionItemOf, type Facets, type Said } from './boardLists';
import { shortOf, type DeviceFilter } from './devices';
import { useLatest } from './latest';
import { ALL_PROJECTS, CHATS } from './quick';
import type { SelectionBatch } from './canvas/selection';
import { errorText } from './report';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery, Board, DevicesView, Lane } from './types';
import type { SessionItem } from './ui/SessionsView';

export const ARCHIVED_PAGE_SIZE = 50;
const MAX_SERVER_PAGE = 200;

/** Translates the sidebar's `DeviceFilter` (`'here'` or `<short>`) into `ArchivedQuery.devices`
 *  (`'local'` or `<short>`, or `undefined` when all devices are shown). */
export function archivedDevicesOf(deviceFilter?: DeviceFilter): string[] | undefined {
  if (!deviceFilter || deviceFilter.length === 0) return undefined;
  return deviceFilter.map((d) => (d === 'here' ? 'local' : d)).sort();
}

/** Whether a session or lane key belongs to a device included by `deviceFilter`. */
export function matchesDeviceFilter(key: string, deviceFilter?: DeviceFilter): boolean {
  if (!deviceFilter || deviceFilter.length === 0) return true;
  const short = shortOf(key);
  return short ? deviceFilter.includes(short) : deviceFilter.includes('here');
}

function countInMap(counts: Record<string, number> | undefined, project: string): number {
  if (!counts) return 0;
  if (!project || project === ALL_PROJECTS) {
    let total = 0;
    for (const n of Object.values(counts)) total += n;
    return total;
  }
  if (project === 'Elsewhere') return (counts.Elsewhere ?? 0) + (counts[CHATS] ?? 0);
  return counts[project] ?? 0;
}

function hasAnyInMap(counts: Record<string, number> | undefined): boolean {
  if (!counts) return false;
  for (const n of Object.values(counts)) {
    if (n > 0) return true;
  }
  return false;
}

/** Total archived sessions on the server (this Mac and linked on-demand Macs) for `project`
 *  (or across all projects), narrowed by `deviceFilter`. */
export function serverArchivedCount(board: Board | null, project: string, devices?: DevicesView | null, deviceFilter?: DeviceFilter): number {
  const includeLocal = !deviceFilter || deviceFilter.length === 0 || deviceFilter.includes('here');
  let total = includeLocal ? countInMap(board?.archivedCounts, project) : 0;
  if (devices?.enabled) {
    for (const d of devices.devices) {
      if (!d.archivedOnDemand) continue;
      if (deviceFilter && deviceFilter.length > 0 && !deviceFilter.includes(d.short)) continue;
      total += countInMap(d.archivedCounts, project);
    }
  }
  return total;
}

/** Whether any server included by `deviceFilter` has on-demand archived sessions. */
export function hasServerArchived(board: Board | null, devices?: DevicesView | null, deviceFilter?: DeviceFilter): boolean {
  const includeLocal = !deviceFilter || deviceFilter.length === 0 || deviceFilter.includes('here');
  if (includeLocal && hasAnyInMap(board?.archivedCounts)) return true;
  if (devices?.enabled) {
    for (const d of devices.devices) {
      if (!d.archivedOnDemand) continue;
      if (deviceFilter && deviceFilter.length > 0 && !deviceFilter.includes(d.short)) continue;
      if (hasAnyInMap(d.archivedCounts)) return true;
    }
  }
  return false;
}

function remoteArchivedSignature(devices?: DevicesView | null, deviceFilter?: DeviceFilter): string {
  if (!devices?.enabled) return '';
  // Retire legacy inline signature after v0.40 once linked Macs advertise `proto::ARCHIVED`.
  const legacyByShort = new Map<string, string[]>();
  for (const lane of devices.lanes) {
    for (const s of lane.sessions) {
      if (!s.archived || s.visitor) continue;
      const short = shortOf(s.key);
      if (!short) continue;
      let list = legacyByShort.get(short);
      if (!list) {
        list = [];
        legacyByShort.set(short, list);
      }
      const labels = (s.labels ?? []).map((l) => l.name).sort();
      list.push(
        JSON.stringify([
          s.key,
          s.lastActivity,
          s.lastPromptAt,
          s.title,
          s.name ?? '',
          s.account,
          s.excerpt ?? '',
          s.branch ?? '',
          labels,
          s.orchestrator ? [true, s.orchestrator.project ?? null] : null,
          lane.project,
          !!lane.chats,
          lane.repo,
          lane.callsign,
          lane.branch ?? '',
          lane.pr?.number ?? null,
          lane.pr?.title ?? '',
        ]),
      );
    }
  }
  const parts: string[] = [];
  for (const d of devices.devices) {
    if (deviceFilter && deviceFilter.length > 0 && !deviceFilter.includes(d.short)) continue;
    if (d.archivedOnDemand) {
      const entries = Object.entries(d.archivedCounts ?? {}).sort(([a], [b]) => a.localeCompare(b));
      parts.push(`${d.short}:${d.online ? 1 : 0}:${d.archivedRev ?? 0}:${entries.map(([k, v]) => `${k}=${v}`).join(',')}`);
    } else {
      const inline = legacyByShort.get(d.short)?.sort().join(',') ?? '';
      parts.push(`${d.short}:legacy:${d.online ? 1 : 0}:${inline}`);
    }
  }
  return parts.join('|');
}

export interface NeededArchived {
  keys: string[];
  originKeys: string[];
}

export interface NeededArchivedContext {
  drill?: { kind: string; key: string } | null;
  devices?: DevicesView | null;
  deviceFilter?: DeviceFilter;
  view?: string;
  /** Additional PR keys displayed in the right panel (e.g. default first PR on view switch, or Canvas PR selection). */
  prKeys?: readonly string[];
  /** Additional schedule IDs displayed in the right panel (e.g. Canvas schedule selection). */
  scheduleIds?: readonly string[];
  /** Additional session keys selected on Canvas that may be archived. */
  sessionKeys?: readonly string[];
}

/** Extracts active PR keys, schedule IDs, and session keys from the displayed PR and Canvas selection. */
export function panelArchivedTargets(
  view: string,
  canvasSelection: SelectionBatch,
  displayedPrKey: string | null,
  history: readonly string[] = [],
): Pick<NeededArchivedContext, 'prKeys' | 'scheduleIds' | 'sessionKeys'> {
  const prKeys: string[] = [];
  const scheduleIds: string[] = [];
  const sessionKeys = [...history];
  if (view === 'prs' && displayedPrKey) prKeys.push(displayedPrKey);
  if (view === 'canvas' && canvasSelection) {
    if (canvasSelection.kind === 'one') {
      if (canvasSelection.item.ref === 'pr') prKeys.push(canvasSelection.item.key);
      else if (canvasSelection.item.ref === 'session') sessionKeys.push(canvasSelection.item.key);
    } else if (canvasSelection.kind === 'prs') {
      prKeys.push(...canvasSelection.keys);
    } else if (canvasSelection.kind === 'schedule') {
      scheduleIds.push(canvasSelection.id);
    } else if (canvasSelection.kind === 'sessions') {
      sessionKeys.push(...canvasSelection.keys);
    }
  }
  return { prKeys, scheduleIds, sessionKeys };
}

/** Archived session keys (and schedule run-family origins) needed even while the Archived fold is
 *  closed: hand-added Canvas/Kanban cards, the selected archived session, archived sessions linked
 *  to the selected, default-displayed, Canvas-selected, or drilled PR (respecting `deviceFilter`),
 *  and schedule direct refs (`createdBy`, `thread`, target `run.session`) + run families. */
export function neededArchivedKeysOf(
  board: Board | null,
  shownBoard: { added: readonly string[] } | null | undefined,
  selectedKey: string | null,
  ctx?: NeededArchivedContext,
): NeededArchived {
  if (!board) return { keys: [], originKeys: [] };
  const live = new Set<string>();
  for (const l of board.lanes) for (const s of l.sessions) if (!s.visitor) live.add(s.key);
  if (ctx?.devices?.enabled) {
    for (const l of ctx.devices.lanes) for (const s of l.sessions) if (!s.visitor) live.add(s.key);
  }
  const keys: string[] = [];
  const originKeys: string[] = [];
  const seenKey = new Set<string>();
  const seenOrigin = new Set<string>();
  const want = (k: string | null | undefined) => {
    if (k && !live.has(k) && !seenKey.has(k)) {
      seenKey.add(k);
      keys.push(k);
    }
  };
  const wantPr = (rawPrKey: string | null | undefined) => {
    if (!rawPrKey) return;
    const prKey = rawPrKey.startsWith('pr:') ? rawPrKey.slice(3) : rawPrKey;
    const pr = board.prs.find((p) => p.key === prKey);
    if (pr) {
      for (const x of pr.sessions) if (matchesDeviceFilter(x.key, ctx?.deviceFilter)) want(x.key);
      const remotePr = ctx?.devices?.enabled ? ctx.devices.prSessions[pr.key.toLowerCase()] : undefined;
      if (remotePr) for (const x of remotePr) if (matchesDeviceFilter(x.key, ctx?.deviceFilter)) want(x.key);
    }
  };
  const wantSchedule = (sched: NonNullable<Board['schedules']>[number]) => {
    want(sched.createdBy);
    want(sched.thread);
    if (sched.run.to === 'session') want(sched.run.session);
    for (const run of sched.runs) {
      if (!run.session) continue;
      want(run.session);
      if (!seenOrigin.has(run.session)) {
        seenOrigin.add(run.session);
        originKeys.push(run.session);
      }
    }
  };

  if (shownBoard) {
    for (const ref of shownBoard.added) if (ref.startsWith('session:')) want(ref.slice('session:'.length));
  }
  if (selectedKey) {
    const idx = selectedKey.indexOf('::');
    if (idx >= 0) want(selectedKey.slice(idx + 2));
    wantPr(selectedKey);
  }
  if (ctx?.drill?.kind === 'pr') {
    wantPr(ctx.drill.key);
  }
  for (const prKey of ctx?.prKeys ?? []) wantPr(prKey);
  for (const sKey of ctx?.sessionKeys ?? []) want(sKey);
  if (board.schedules) {
    if (ctx?.view === 'schedules') {
      for (const sched of board.schedules) wantSchedule(sched);
    } else if (ctx?.scheduleIds && ctx.scheduleIds.length > 0) {
      const wantIds = new Set(ctx.scheduleIds);
      for (const sched of board.schedules) if (wantIds.has(sched.id)) wantSchedule(sched);
    }
  }
  return { keys, originKeys };
}

/** Converts an `ArchivedEntry` from the engine into a main-window `SessionItem`. */
export function entryToItem(e: ArchivedEntry): SessionItem {
  return sessionItemOf(e);
}

/** Merges locally present archived items (from `rawLanes`, e.g. optimistic archives or test mocks)
 *  with paginated server items, applying `deviceFilter`, dropping any session currently live
 *  (unarchived) on `rawLanes`, deduplicated by `session.key`, newest `lastActivity` first. */
export function mergeArchivedItems(
  local: readonly SessionItem[],
  remote: readonly SessionItem[],
  rawLanes: readonly Lane[],
  deviceFilter?: DeviceFilter,
): SessionItem[] {
  if (remote.length === 0) return [...local];
  const liveKeys = new Set<string>();
  for (const l of rawLanes) {
    for (const s of l.sessions) {
      if (!s.visitor && !s.archived) liveKeys.add(s.key);
    }
  }
  const byKey = new Map<string, SessionItem>();
  for (const r of remote) {
    if (!matchesDeviceFilter(r.session.key, deviceFilter)) continue;
    if (!liveKeys.has(r.session.key)) byKey.set(r.session.key, r);
  }
  // Local entries (optimistic / mock) win over server snapshots for the same key.
  for (const r of local) {
    byKey.set(r.session.key, r);
  }
  return [...byKey.values()].sort((a, b) => b.session.lastActivity - a.session.lastActivity || a.session.key.localeCompare(b.session.key));
}

/** Computes the badge count for the Archived section header: uses the fetched filtered total when
 *  available, else `serverArchivedCount` (when unfiltered, or while a folded facet count is still
 *  loading so the fold doesn't vanish prematurely), plus any local-only archived rows. */
export function archivedSectionCount(
  board: Board | null,
  project: string,
  localArchived: readonly SessionItem[],
  remoteItems: readonly SessionItem[],
  remoteTotal: number | null,
  hasFilter: boolean,
  devices?: DevicesView | null,
  deviceFilter?: DeviceFilter,
  loadingCount = false,
): number {
  const serverBase = remoteTotal ?? (!hasFilter || loadingCount ? serverArchivedCount(board, project, devices, deviceFilter) : 0);
  if (localArchived.length === 0) return serverBase;
  const remoteKeys = new Set(remoteItems.map((r) => r.session.key));
  let extraLocal = 0;
  for (const r of localArchived) {
    // When `remoteTotal !== null`, `archived_sessions` already counted all matching legacy/cached
    // peer rows on the server, so skip remote-keyed inline rows here to avoid double-counting.
    if (remoteTotal !== null && shortOf(r.session.key) !== null) continue;
    if (!remoteKeys.has(r.session.key)) extraLocal += 1;
  }
  return serverBase + extraLocal;
}

export interface ArchivedSessionsInput {
  board: Board | null;
  devices?: DevicesView | null;
  deviceFilter?: DeviceFilter;
  project: string;
  /** True when the Archived section is unfolded or a search query is active. */
  open: boolean;
  query: string;
  said: Said;
  facets: Facets;
  /** Explicit session keys that must be hydrated even while Archived is folded (Canvas hand-added
   *  cards, selected archived detail panel, open PR linked sessions, schedule run heads). */
  neededKeys: readonly string[];
  /** Session keys whose archived started children must also be hydrated (Schedules view). */
  neededOriginKeys?: readonly string[];
  /** Reported when an explicit-key hydration request fails. */
  onError?: (e: unknown) => void;
}

export interface ArchivedSessionsState {
  items: SessionItem[];
  total: number | null;
  hasMore: boolean;
  loading: boolean;
  loadingMore: boolean;
  error: string | null;
  loadMore: () => void;
  retry: () => void;
  hydrated: readonly SessionItem[];
  byKey: ReadonlyMap<string, SessionItem>;
  /** Adds or updates a freshly fetched archived entry (e.g. from `useMainReveal`) in `hydrated`
   *  immediately so the panel shows it on the same render without waiting for the `neededKeys` effect. */
  seed: (entry: ArchivedEntry) => void;
}

/** Fetches up to `targetCount` archived rows sequentially using keyset cursors (one RPC when
 *  `targetCount <= 200`, chained pages beyond that) so an `archivedRev` refresh preserves the
 *  loaded range instead of collapsing page 2+ back to 50 rows. */
async function fetchArchivedRange(base: ArchivedQuery, targetCount: number, isCurrent: () => boolean): Promise<ArchivedPage | null> {
  const items: ArchivedEntry[] = [];
  const seen = new Set<string>();
  let cursor: string | undefined;
  let total = 0;
  let nextCursor: string | undefined;
  let remaining = Math.max(targetCount, 0);

  if (remaining === 0) {
    const page = await archivedSessions({ ...base, limit: 0 });
    return isCurrent() ? page : null;
  }

  while (remaining > 0) {
    const limit = Math.min(remaining, MAX_SERVER_PAGE);
    const page = await archivedSessions({ ...base, cursor, limit });
    if (!isCurrent()) return null;
    total = page.total;
    for (const e of page.items) {
      if (!seen.has(e.session.key)) {
        seen.add(e.session.key);
        items.push(e);
      }
    }
    nextCursor = page.nextCursor;
    remaining -= limit;
    if (!nextCursor || page.items.length === 0) break;
    cursor = nextCursor;
  }

  return { items, total, nextCursor };
}

/** On-demand cursor-paginated archived session loader for the main window. */
export function useArchivedSessions(input: ArchivedSessionsInput): ArchivedSessionsState {
  const { board, devices, deviceFilter, project, open, query, said, facets, neededKeys, neededOriginKeys, onError } = input;
  const onErrorNow = useLatest(onError);
  const serverHas = hasServerArchived(board, devices, deviceFilter);
  const anyServerHas = hasServerArchived(board, devices);
  const archivedRev = board?.archivedRev ?? 0;
  const remoteSig = useMemo(() => remoteArchivedSignature(devices, deviceFilter), [devices, deviceFilter]);
  const refreshSig = `${archivedRev}|${remoteSig}`;

  const saidKeys = query ? [...said.keys()].sort() : [];
  const agents = facets.agents?.length ? [...facets.agents].sort() : [];
  const labels = facets.sessionLabels?.length ? [...facets.sessionLabels].sort() : [];
  const queryDevices = archivedDevicesOf(deviceFilter);
  const hasFacetFilter = agents.length > 0 || labels.length > 0;

  // Query identity (without revision): changing this clears stale rows/cursor and resets page count.
  const filterSig = JSON.stringify([project, query, saidKeys, agents, labels, queryDevices ?? null]);
  const queryParams = useMemo<ArchivedQuery>(() => {
    const [p, q, sk, ag, lb, dv] = JSON.parse(filterSig) as [string, string, string[], string[], string[], string[] | null];
    return {
      project: p,
      query: q || undefined,
      saidKeys: sk.length > 0 ? sk : undefined,
      agents: ag.length > 0 ? ag : undefined,
      labels: lb.length > 0 ? lb : undefined,
      devices: dv ?? undefined,
    };
  }, [filterSig]);

  const [result, setResult] = useState<{
    sig: string;
    items: SessionItem[];
    total: number | null;
    nextCursor: string | null;
    error: string | null;
    failedOp: 'range' | 'more' | null;
  }>({ sig: '', items: [], total: null, nextCursor: null, error: null, failedOp: null });
  const [loading, setLoading] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const reqId = useRef(0);
  const loadedCountRef = useRef(ARCHIVED_PAGE_SIZE);
  const lastFilterSig = useRef(filterSig);

  // Reset loaded range synchronously when the query/project/filter changes or the fold closes.
  if (lastFilterSig.current !== filterSig) {
    lastFilterSig.current = filterSig;
    loadedCountRef.current = ARCHIVED_PAGE_SIZE;
  }

  const wantsFoldedCount = !open && serverHas && hasFacetFilter;
  const wantsRows = open && serverHas;

  useEffect(() => {
    if (!wantsRows && !wantsFoldedCount) {
      reqId.current += 1;
      loadedCountRef.current = ARCHIVED_PAGE_SIZE;
      setResult({ sig: filterSig, items: [], total: null, nextCursor: null, error: null, failedOp: null });
      setLoading(false);
      setLoadingMore(false);
      return;
    }

    const id = ++reqId.current;
    const targetCount = wantsRows ? Math.max(ARCHIVED_PAGE_SIZE, loadedCountRef.current) : 0;
    // Clear stale data immediately when switching queries/projects; preserve current items on
    // background revision refreshes of the same query so the list doesn't flash empty.
    setResult((prev) =>
      prev.sig === filterSig
        ? { ...prev, error: null, failedOp: null }
        : { sig: filterSig, items: [], total: null, nextCursor: null, error: null, failedOp: null },
    );
    setLoading(true);
    setLoadingMore(false);

    fetchArchivedRange(queryParams, targetCount, () => reqId.current === id)
      .then((page) => {
        if (!page || reqId.current !== id) return;
        setResult({
          sig: filterSig,
          items: wantsRows ? page.items.map(entryToItem) : [],
          total: page.total,
          nextCursor: wantsRows ? (page.nextCursor ?? null) : null,
          error: null,
          failedOp: null,
        });
        setLoading(false);
        setLoadingMore(false);
      })
      .catch((e: unknown) => {
        if (reqId.current !== id) return;
        setResult((prev) =>
          prev.sig === filterSig
            ? { ...prev, error: errorText(e), failedOp: 'range' }
            : { sig: filterSig, items: [], total: null, nextCursor: null, error: errorText(e), failedOp: 'range' },
        );
        setLoading(false);
        setLoadingMore(false);
      });
  }, [wantsRows, wantsFoldedCount, filterSig, queryParams, refreshSig, attempt]);

  // Only expose results produced for the current `filterSig` so stale rows/cursor never leak across
  // project or query switches before effects settle.
  const currentResult = result.sig === filterSig ? result : { sig: filterSig, items: [], total: null, nextCursor: null, error: null, failedOp: null };

  const loadMore = useCallback(() => {
    if (!open || !serverHas || !currentResult.nextCursor || loading || loadingMore) return;
    const id = reqId.current;
    const expectedSig = filterSig;
    const cursor = currentResult.nextCursor;
    setLoadingMore(true);
    setResult((prev) => (prev.sig === expectedSig ? { ...prev, error: null, failedOp: null } : prev));
    archivedSessions({
      ...queryParams,
      cursor,
      limit: ARCHIVED_PAGE_SIZE,
    })
      .then((page) => {
        if (reqId.current !== id) return;
        setResult((prev) => {
          if (prev.sig !== expectedSig) return prev;
          const seen = new Set(prev.items.map((r) => r.session.key));
          const added = page.items.map(entryToItem).filter((r) => !seen.has(r.session.key));
          const items = added.length > 0 ? [...prev.items, ...added] : prev.items;
          loadedCountRef.current = Math.max(loadedCountRef.current, items.length);
          return {
            sig: expectedSig,
            items,
            total: page.total,
            nextCursor: page.nextCursor ?? null,
            error: null,
            failedOp: null,
          };
        });
        setLoadingMore(false);
      })
      .catch((e: unknown) => {
        if (reqId.current !== id) return;
        setResult((prev) => (prev.sig === expectedSig ? { ...prev, error: errorText(e), failedOp: 'more' } : prev));
        setLoadingMore(false);
      });
  }, [open, serverHas, currentResult.nextCursor, loading, loadingMore, filterSig, queryParams]);

  const retry = useCallback(() => {
    if (currentResult.failedOp === 'more' && currentResult.nextCursor) {
      loadMore();
    } else {
      setAttempt((n) => n + 1);
    }
  }, [currentResult.failedOp, currentResult.nextCursor, loadMore]);

  // Explicit key & schedule-origin hydration (Canvas hand-added cards, open detail panel, PR
  // linked sessions, schedule run families). Tracks freshly seeded entries at the current revision
  // so `useMainReveal` doesn't trigger a redundant second IPC round-trip.
  const neededSig = useMemo(() => [...new Set(neededKeys)].sort().join('\0'), [neededKeys]);
  const originSig = useMemo(() => [...new Set(neededOriginKeys ?? [])].sort().join('\0'), [neededOriginKeys]);
  const [hydrated, setHydrated] = useState<SessionItem[]>([]);
  const seededRef = useRef<{ rev: string; items: Map<string, SessionItem> }>({ rev: '', items: new Map() });
  const hydrateId = useRef(0);

  useEffect(() => {
    if (seededRef.current.rev !== refreshSig) {
      seededRef.current = { rev: refreshSig, items: new Map() };
    }
    if (!anyServerHas || (!neededSig && !originSig)) {
      hydrateId.current += 1;
      setHydrated([]);
      return;
    }
    const keys = neededSig ? neededSig.split('\0').filter(Boolean) : [];
    const originKeys = originSig ? originSig.split('\0').filter(Boolean) : [];
    const seededMap = seededRef.current.items;
    const missingKeys = keys.filter((k) => !seededMap.has(k));
    if (missingKeys.length === 0 && originKeys.length === 0) {
      hydrateId.current += 1;
      const fromSeed = keys.map((k) => seededMap.get(k)!).filter(Boolean);
      setHydrated(fromSeed);
      return;
    }
    const id = ++hydrateId.current;
    archivedSessions({
      keys: missingKeys.length > 0 ? missingKeys : undefined,
      originKeys: originKeys.length > 0 ? originKeys : undefined,
    })
      .then((page) => {
        if (hydrateId.current !== id) return;
        const by = new Map<string, SessionItem>();
        for (const k of keys) {
          const s = seededRef.current.items.get(k);
          if (s) by.set(k, s);
        }
        for (const e of page.items) {
          const item = entryToItem(e);
          by.set(item.session.key, item);
        }
        setHydrated([...by.values()]);
      })
      .catch((e: unknown) => {
        if (hydrateId.current !== id) return;
        onErrorNow.current?.(e);
      });
  }, [anyServerHas, neededSig, originSig, refreshSig, onErrorNow]);

  const seed = useCallback(
    (entry: ArchivedEntry) => {
      const item = entryToItem(entry);
      if (seededRef.current.rev !== refreshSig) {
        seededRef.current = { rev: refreshSig, items: new Map() };
      }
      seededRef.current.items.set(item.session.key, item);
      setHydrated((prev) => (prev.some((r) => r.session.key === item.session.key) ? prev.map((r) => (r.session.key === item.session.key ? item : r)) : [...prev, item]));
    },
    [refreshSig],
  );

  const byKey = useMemo(() => {
    const m = new Map<string, SessionItem>();
    for (const r of hydrated) m.set(r.session.key, r);
    for (const r of currentResult.items) m.set(r.session.key, r);
    return m;
  }, [hydrated, currentResult.items]);

  return {
    items: currentResult.items,
    total: currentResult.total,
    hasMore: !!currentResult.nextCursor,
    loading,
    loadingMore,
    error: currentResult.error,
    loadMore,
    retry,
    hydrated,
    byKey,
    seed,
  };
}

function mergeEntriesIntoLanes(lanes: readonly Lane[], entries: readonly ArchivedEntry[]): Lane[] {
  if (entries.length === 0) return lanes as Lane[];
  const byLane = new Map<string, ArchivedEntry[]>();
  for (const e of entries) {
    const list = byLane.get(e.lane.id) ?? [];
    list.push(e);
    byLane.set(e.lane.id, list);
  }
  const existingLanes = new Set(lanes.map((l) => l.id));
  const out = lanes.map((l) => {
    const extra = byLane.get(l.id);
    if (!extra) return l;
    const have = new Set(l.sessions.map((s) => s.key));
    const add = extra.map((e) => e.session).filter((s) => !have.has(s.key));
    return add.length > 0 ? { ...l, sessions: [...l.sessions, ...add] } : l;
  });
  for (const [laneId, list] of byLane) {
    if (!existingLanes.has(laneId)) {
      out.push({ ...list[0].lane, sessions: list.map((e) => e.session) });
    }
  }
  return out;
}

/** Merges fetched local archived entries into a shallow copy of `board` so quick-panel ranking
 *  (`findSessions`, `sendTargets`) ranks archived matches identically without duplicating logic. */
export function boardWithArchivedEntries(board: Board | null, entries: readonly ArchivedEntry[]): Board | null {
  if (!board || entries.length === 0) return board;
  const local = entries.filter((e) => !e.lane.device);
  if (local.length === 0) return board;
  return { ...board, lanes: mergeEntriesIntoLanes(board.lanes, local) };
}

/** Merges fetched remote archived entries into `deviceLanes` for Quick cross-machine search. */
export function deviceLanesWithArchivedEntries(deviceLanes: readonly Lane[], entries: readonly ArchivedEntry[]): Lane[] {
  const remote = entries.filter((e) => !!e.lane.device);
  if (remote.length === 0) return deviceLanes as Lane[];
  return mergeEntriesIntoLanes(deviceLanes, remote);
}

/** On-demand archived search for Quick.tsx: ranks across all projects using Quick closeness +
 *  project affinity + recency (`rankProject`, `saidScores`, `now`) before truncating to `limit`,
 *  fetches count only (`limit: 0`) when Archived is unchecked, clears stale entries across query
 *  changes, tracks eligible Send to recipient counts (`sendableExtra`) independent of the prompt
 *  words, and surfaces errors instead of silently swallowing them. */
export function useQuickArchived(
  board: Board | null,
  project: string,
  query: string,
  said: Said,
  withArchived: boolean,
  active: boolean,
  devices?: DevicesView | null,
  deviceLanes: readonly Lane[] = [],
  onError?: (e: unknown) => void,
  opts?: { inSendTo?: boolean; wantSendableCount?: boolean; rankDevice?: string },
): { board: Board | null; deviceLanes: Lane[]; extraCount: number; sendableExtra: number; error: string | null } {
  const inSendTo = !!opts?.inSendTo;
  const wantSendableCount = !!opts?.wantSendableCount;
  const rankDevice = opts?.rankDevice ?? 'local';
  const onErrorNow = useLatest(onError);
  const localHasAny = hasAnyInMap(board?.archivedCounts);
  const localProjectHas = countInMap(board?.archivedCounts, project) > 0;
  const serverHas = inSendTo ? localHasAny : hasServerArchived(board, devices);
  const archivedRev = board?.archivedRev ?? 0;
  const remoteSig = useMemo(() => (inSendTo ? '' : remoteArchivedSignature(devices)), [inSendTo, devices]);
  const trimmedQuery = query.trim();
  const saidEntries = trimmedQuery ? [...said.entries()].sort(([a], [b]) => a.localeCompare(b)) : [];
  const saidKeys = saidEntries.map(([k]) => k);
  const saidScoresSig = saidEntries.map(([k, h]) => `${k}=${h.score ?? 0}`).join(',');
  const filterSig = JSON.stringify([project, trimmedQuery, saidKeys, saidScoresSig, withArchived, inSendTo, inSendTo ? '' : rankDevice]);
  const params = useMemo(() => {
    const [p, q, sk, scoresStr, wa, sendToMode, rd] = JSON.parse(filterSig) as [string, string, string[], string, boolean, boolean, string];
    const saidScores: Record<string, number> = {};
    if (scoresStr) {
      for (const pair of scoresStr.split(',')) {
        const eq = pair.lastIndexOf('=');
        if (eq > 0) saidScores[pair.slice(0, eq)] = Number(pair.slice(eq + 1));
      }
    }
    return {
      project: p,
      query: q || undefined,
      saidKeys: sk.length > 0 ? sk : undefined,
      saidScores: Object.keys(saidScores).length > 0 ? saidScores : undefined,
      limit: wa ? 100 : 0,
      sendToMode,
      rankDevice: rd || undefined,
      hasQueryOrArchived: !!q || wa || sendToMode,
    };
  }, [filterSig]);

  const [state, setState] = useState<{ sig: string; entries: ArchivedEntry[]; count: number; error: string | null }>({
    sig: '',
    entries: [],
    count: 0,
    error: null,
  });
  const reqId = useRef(0);

  useEffect(() => {
    if (!active || !serverHas || !params.hasQueryOrArchived) {
      reqId.current += 1;
      setState({ sig: filterSig, entries: [], count: 0, error: null });
      return;
    }
    const id = ++reqId.current;
    setState((prev) => (prev.sig === filterSig ? { ...prev, error: null } : { sig: filterSig, entries: [], count: 0, error: null }));
    const sendToFilter: Pick<ArchivedQuery, 'devices' | 'sendable'> = params.sendToMode ? { devices: ['local'], sendable: true } : {};
    const req: ArchivedQuery = params.query
      ? {
          // Cross-project Quick ranking: omit hard `project` filter so exact matches in other
          // projects reach `findSessions` ahead of 100 recent weaker matches.
          rankProject: params.project,
          rankDevice: params.sendToMode ? undefined : params.rankDevice,
          query: params.query,
          saidKeys: params.saidKeys,
          saidScores: params.saidScores,
          now: Date.now(),
          limit: params.limit,
          ...sendToFilter,
        }
      : {
          project: params.project,
          sortBy: params.sendToMode ? 'lastPromptAt' : undefined,
          limit: params.limit,
          ...sendToFilter,
        };
    archivedSessions(req)
      .then((page) => {
        if (reqId.current !== id) return;
        setState({ sig: filterSig, entries: page.items, count: page.total, error: null });
      })
      .catch((e: unknown) => {
        if (reqId.current !== id) return;
        setState({ sig: filterSig, entries: [], count: 0, error: errorText(e) });
        onErrorNow.current?.(e);
      });
  }, [active, serverHas, filterSig, params, archivedRev, remoteSig, onErrorNow]);

  // Independent count of eligible (non-unattended) local archived Send to recipients in `project`
  // so `Send to` and Cmd+F stay available when archived results are enabled even if the prompt
  // doesn't match the archived recipient's title.
  const sendableSig = JSON.stringify([project, archivedRev]);
  const [sendableState, setSendableState] = useState<{ sig: string; count: number }>({ sig: '', count: 0 });
  const sendableReqId = useRef(0);

  useEffect(() => {
    if (!wantSendableCount || !localProjectHas) {
      sendableReqId.current += 1;
      setSendableState({ sig: sendableSig, count: 0 });
      return;
    }
    const id = ++sendableReqId.current;
    archivedSessions({ project, devices: ['local'], sendable: true, limit: 0 })
      .then((page) => {
        if (sendableReqId.current !== id) return;
        setSendableState({ sig: sendableSig, count: page.total });
      })
      .catch((e: unknown) => {
        if (sendableReqId.current !== id) return;
        setSendableState({ sig: sendableSig, count: 0 });
        onErrorNow.current?.(e);
      });
  }, [wantSendableCount, localProjectHas, project, sendableSig, onErrorNow]);

  const current = state.sig === filterSig ? state : { sig: filterSig, entries: [], count: 0, error: null };
  const sendableExtra = wantSendableCount && localProjectHas && sendableState.sig === sendableSig ? sendableState.count : 0;
  const merged = useMemo(() => boardWithArchivedEntries(board, withArchived ? current.entries : []), [board, withArchived, current.entries]);
  const mergedDeviceLanes = useMemo(() => deviceLanesWithArchivedEntries(deviceLanes, withArchived ? current.entries : []), [deviceLanes, withArchived, current.entries]);
  return { board: merged, deviceLanes: mergedDeviceLanes, extraCount: current.count, sendableExtra, error: current.error };
}

/** Ensures Send to's total count reflects server-side archived `page.total` even when more than
 *  100 archived recipients exist, so the group heading and "… more" note match `Send to a session…`. */
export function withArchivedSendCount<T extends { count: number }>(
  base: T,
  liveCount: number,
  archivedTotal: number,
  withArchived: boolean,
): T {
  if (!withArchived || archivedTotal <= 0) return base;
  const total = Math.max(base.count, liveCount + archivedTotal);
  return total === base.count ? base : { ...base, count: total };
}
