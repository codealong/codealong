// @vitest-environment jsdom
import { act, engine, settle } from './testing/dom';
import { useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { prRowOf, scheduleSessions, sessionIndexOf } from './boardLists';
import type { DeviceFilter } from './devices';
import { sessionHomes } from './lanes';
import { selectedRow } from './mainSelection';
import { blankSchedule } from './schedules';
import { board as makeBoard, lane as makeLane, session as makeSession } from './testing/fixtures';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery, DevicesView, PrItem, ScheduleItem } from './types';
import { archivedSectionCount, mergeArchivedItems, neededArchivedKeysOf, useArchivedSessions, useQuickArchived } from './useArchivedSessions';

let root: Root | null = null;
afterEach(() => {
  if (root) act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

function makeEntries(count: number, project = 'Northwind'): ArchivedEntry[] {
  const lane = makeLane({ id: `/p/${project.toLowerCase()}`, project, callsign: 'main', repo: project.toLowerCase(), sessions: [] });
  return Array.from({ length: count }, (_, i) => ({
    lane,
    session: makeSession({
      key: `claude:claude:arch-${i}`,
      title: `Archived task ${i}`,
      archived: true,
      lastActivity: 100_000 - i * 1_000,
    }),
  }));
}

function makePr(key: string, sessionKey: string, laneId: string): PrItem {
  return {
    key,
    repoSlug: 'northwind/app',
    repo: 'app',
    project: 'Northwind',
    number: 42,
    title: 'Archived-only PR',
    url: 'https://github.com/northwind/app/pull/42',
    state: 'open',
    author: 'sam',
    mine: true,
    reviewRequested: false,
    head: 'fix-42',
    base: 'main',
    checks: { passed: 1, failed: 0, pending: 0, skipped: 0, failing: [] },
    merge: 'clean',
    additions: 10,
    deletions: 2,
    changedFiles: 1,
    createdAt: 1,
    updatedAt: 10,
    mergedAt: null,
    closedAt: null,
    lanes: [laneId],
    sessions: [{ key: sessionKey, lane: laneId, pushes: 1 }],
  };
}

function makeDevices(short: string, archivedCounts: Record<string, number>): DevicesView {
  return {
    enabled: true,
    me: { key: 'me', short: 'here', name: 'Book', tailscale: 'running', tailnet: null, address: null, iroh: 'online', remoteControl: false, error: null },
    devices: [
      {
        key: `${short}0000`,
        short,
        name: 'Mini',
        color: 'teal',
        online: true,
        via: null,
        since: 1,
        lastSeen: 10,
        remoteControl: true,
        app: '0.39.0',
        linkedBack: true,
        loading: false,
        usage: [],
        kind: 'mac',
        archivedCounts,
        archivedOnDemand: true,
      },
    ],
    phones: [],
    found: [],
    asks: [],
    lanes: [],
    prSessions: {},
  };
}

describe('useArchivedSessions', () => {
  it('fetches nothing while folded, loads page 1 on expand, paginates with cursor, and preserves range on archivedRev bump', async () => {
    engine.window('main');
    const entries = makeEntries(65);
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      const limit = q.limit ?? 50;
      const start = q.cursor ? entries.findIndex((e) => `${e.session.lastActivity}:${e.session.key}` === q.cursor) + 1 : 0;
      const slice = entries.slice(start, start + limit);
      const last = slice[slice.length - 1];
      const hasMore = start + slice.length < entries.length;
      return { items: slice, total: entries.length, nextCursor: hasMore && last ? `${last.session.lastActivity}:${last.session.key}` : undefined } satisfies ArchivedPage;
    });

    let setOpenExt: (v: boolean) => void = () => {};
    let setRevExt: (v: number) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;

    function Harness() {
      const [open, setOpen] = useState(false);
      const [rev, setRev] = useState(1);
      setOpenExt = setOpen;
      setRevExt = setRev;
      const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 65 }, archivedRev: rev });
      state = useArchivedSessions({ board, project: 'Northwind', open, query: '', said: new Map(), facets: {}, neededKeys: [] });
      return <div data-count={state.items.length} />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // Folded: 0 IPC calls, badge reads board.archivedCounts.
    expect(engine.sent('archived_sessions')).toHaveLength(0);
    const b1 = makeBoard({ lanes: [], archivedCounts: { Northwind: 65 }, archivedRev: 1 });
    expect(archivedSectionCount(b1, 'Northwind', [], state!.items, state!.total, false)).toBe(65);

    // Unfold: fetches page 1 (50 items) with nextCursor.
    act(() => setOpenExt(true));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(1);
    expect(state!.items).toHaveLength(50);
    expect(state!.total).toBe(65);
    expect(state!.hasMore).toBe(true);

    // Click Show more: fetches page 2 (remaining 15 items) via cursor.
    act(() => state!.loadMore());
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(2);
    expect((engine.sent('archived_sessions')[1].query as ArchivedQuery).cursor).toBeTruthy();
    expect(state!.items).toHaveLength(65);
    expect(state!.hasMore).toBe(false);

    // Bumping archivedRev preserves all 65 loaded rows instead of collapsing back to 50.
    act(() => setRevExt(2));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(3);
    expect((engine.sent('archived_sessions')[2].query as ArchivedQuery).limit).toBe(65);
    expect(state!.items).toHaveLength(65);
    expect(state!.hasMore).toBe(false);
  });

  it('hydrates PR row keys (pr:<key>) whose only linked session is archived while Archived is folded', async () => {
    engine.window('main');
    const entries = makeEntries(2);
    const pr = makePr('northwind/app#42', entries[0].session.key, entries[0].lane.id);
    const board = makeBoard({
      lanes: [entries[0].lane],
      prs: [pr],
      archivedCounts: { Northwind: 2 },
      archivedRev: 1,
    });
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const keys = args.query?.keys ?? [];
      const items = entries.filter((e) => keys.includes(e.session.key));
      return { items, total: items.length } satisfies ArchivedPage;
    });

    const needed = neededArchivedKeysOf(board, null, `pr:${pr.key}`);
    expect(needed.keys).toEqual([entries[0].session.key]);

    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      state = useArchivedSessions({ board, project: 'Northwind', open: false, query: '', said: new Map(), facets: {}, neededKeys: needed.keys });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    expect(state!.hydrated.map((r) => r.session.key)).toEqual([entries[0].session.key]);
    const idx = sessionIndexOf(board.lanes);
    for (const r of state!.hydrated) idx.set(`${r.lane.id}::${r.session.key}`, { lane: r.lane, session: r.session });
    const row = prRowOf(pr, new Map([[entries[0].lane.id, entries[0].lane]]), idx);
    expect(row.sessions.map((p) => p.session.key)).toEqual([entries[0].session.key]);
  });

  it('revealing the 51st archived session directly selects it via hydrated fallback without redundant fetch', async () => {
    engine.window('main');
    const entries = makeEntries(65);
    const target = entries[50]; // 51st archived session (past page 1's 50 items)
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      if (q.keys?.length) {
        const items = entries.filter((e) => q.keys!.includes(e.session.key));
        return { items, total: items.length } satisfies ArchivedPage;
      }
      const slice = entries.slice(0, q.limit ?? 50);
      const last = slice[slice.length - 1];
      return { items: slice, total: entries.length, nextCursor: `${last.session.lastActivity}:${last.session.key}` } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [entries[0].lane], archivedCounts: { Northwind: 65 }, archivedRev: 1 });
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    let triggerReveal: () => void = () => {};
    let selectedKeyOut: string | null = null;

    function Harness() {
      const [open, setOpen] = useState(false);
      const [selectedKey, setSelectedKey] = useState<string | null>(null);
      selectedKeyOut = selectedKey;
      const needed = neededArchivedKeysOf(board, null, selectedKey);
      state = useArchivedSessions({ board, project: 'Northwind', open, query: '', said: new Map(), facets: {}, neededKeys: needed.keys });
      triggerReveal = () => {
        setOpen(true);
        state!.seed(target);
        setSelectedKey(`${target.lane.id}::${target.session.key}`);
      };
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => triggerReveal());
    await settle();

    // Only page 1 fetch ran; seed() avoided a redundant explicit-key fetch for target.
    expect(engine.sent('archived_sessions')).toHaveLength(1);
    expect(state!.items).toHaveLength(50);
    expect(state!.items.some((r) => r.session.key === target.session.key)).toBe(false);

    const archivedSelected = state!.byKey.get(target.session.key);
    const picked = selectedRow('sessions', selectedKeyOut, state!.items, {
      todoItems: [],
      prRows: [],
      held: undefined,
      activeSessions: [],
      archivedSelected,
      chosenLane: undefined,
    });
    expect(picked?.kind).toBe('agent');
    expect(picked?.kind === 'agent' ? picked.session.key : null).toBe(target.session.key);
  });

  it('hydrates schedule run heads and archived started children when viewing Schedules', async () => {
    engine.window('main');
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] });
    const head: ArchivedEntry = {
      lane,
      session: makeSession({ key: 'claude:claude:run-head', title: 'Nightly run', archived: true, lastActivity: 5_000 }),
    };
    const child: ArchivedEntry = {
      lane,
      session: makeSession({
        key: 'claude:claude:run-child',
        title: 'Spawned fix',
        archived: true,
        lastActivity: 6_000,
        origin: { key: 'claude:claude:run-head', how: 'started' },
      }),
    };
    const sched: ScheduleItem = {
      ...blankSchedule('/p/northwind'),
      id: 'sched-1',
      name: 'Nightly',
      whenWords: 'daily 09:00',
      asked: 0,
      runs: [{ at: 5_000, why: '9:00', outcome: 'started', said: '', session: 'claude:claude:run-head' }],
    };
    const board = makeBoard({ lanes: [lane], schedules: [sched], archivedCounts: { Northwind: 2 }, archivedRev: 1 });
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      const out: ArchivedEntry[] = [];
      if (q.keys?.includes(head.session.key)) out.push(head);
      if (q.originKeys?.includes(head.session.key)) out.push(child);
      return { items: out, total: out.length } satisfies ArchivedPage;
    });

    const needed = neededArchivedKeysOf(board, null, null, { view: 'schedules' });
    expect(needed.keys).toEqual(['claude:claude:run-head']);
    expect(needed.originKeys).toEqual(['claude:claude:run-head']);

    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      state = useArchivedSessions({
        board,
        project: 'Northwind',
        open: false,
        query: '',
        said: new Map(),
        facets: {},
        neededKeys: needed.keys,
        neededOriginKeys: needed.originKeys,
      });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    const allHomes = sessionHomes(board.lanes);
    for (const r of state!.hydrated) allHomes.set(r.session.key, { lane: r.lane, session: r.session });
    const full = scheduleSessions(sched, allHomes, true);
    expect(full.rows.map((p) => p.session.key)).toEqual(['claude:claude:run-head', 'claude:claude:run-child']);
  });

  it('applies the Devices filter to archived queries, merged rows, and badge totals for remote-only selection', async () => {
    engine.window('main');
    const localEntries = makeEntries(4);
    const remoteLane = makeLane({
      id: '@mini:/p/northwind',
      project: 'Northwind',
      device: { name: 'Mini', short: 'mini', color: 'teal', online: true, lastSeen: 10 },
      sessions: [],
    });
    const remoteEntries: ArchivedEntry[] = [
      { lane: remoteLane, session: makeSession({ key: '@mini:claude:claude:r1', title: 'Remote 1', archived: true, lastActivity: 90_000 }) },
      { lane: remoteLane, session: makeSession({ key: '@mini:claude:claude:r2', title: 'Remote 2', archived: true, lastActivity: 80_000 }) },
    ];
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const devs = args.query?.devices;
      const items = [...localEntries, ...remoteEntries].filter((e) => {
        if (!devs?.length) return true;
        return devs.includes(e.lane.device ? e.lane.device.short : 'local');
      });
      return { items, total: items.length } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 4 }, archivedRev: 1 });
    const devices = makeDevices('mini', { Northwind: 2 });
    const deviceFilter: DeviceFilter = ['mini'];

    // While folded: remote-only badge counts ONLY Mini's 2 archives (excludes local 4).
    expect(archivedSectionCount(board, 'Northwind', [], [], null, false, devices, deviceFilter)).toBe(2);

    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      state = useArchivedSessions({ board, devices, deviceFilter, project: 'Northwind', open: true, query: '', said: new Map(), facets: {}, neededKeys: [] });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    expect((engine.sent('archived_sessions')[0].query as ArchivedQuery).devices).toEqual(['mini']);
    expect(state!.items.map((r) => r.session.key)).toEqual(['@mini:claude:claude:r1', '@mini:claude:claude:r2']);
    // Even if a local item slipped into remote results, mergeArchivedItems enforces deviceFilter.
    const merged = mergeArchivedItems([], [...state!.items, { kind: 'agent', key: 'local::k', lane: localEntries[0].lane, session: localEntries[0].session }], [], deviceFilter);
    expect(merged.map((r) => r.session.key)).toEqual(['@mini:claude:claude:r1', '@mini:claude:claude:r2']);
  });

  it('fetches filtered count with limit 0 while Archived is folded and a facet filter is active', async () => {
    engine.window('main');
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const match = args.query?.agents?.includes('claude') ? 3 : 0;
      return { items: [], total: match } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 10 }, archivedRev: 1 });
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      state = useArchivedSessions({ board, project: 'Northwind', open: false, query: '', said: new Map(), facets: { agents: ['claude'] }, neededKeys: [] });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    expect(engine.sent('archived_sessions')).toHaveLength(1);
    const q = engine.sent('archived_sessions')[0].query as ArchivedQuery;
    expect(q.limit).toBe(0);
    expect(q.agents).toEqual(['claude']);
    expect(state!.total).toBe(3);
    expect(archivedSectionCount(board, 'Northwind', [], state!.items, state!.total, true)).toBe(3);
  });

  it('scopes results to query, clears stale rows/cursor on change, surfaces read errors with retry, and reports hydration errors', async () => {
    engine.window('main');
    const northEntries = makeEntries(60, 'Northwind');
    const atlasEntries = makeEntries(3, 'Atlas');
    let failAtlas = true;
    let failHydrate = true;
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      if (q.keys?.length && failHydrate) throw new Error('archive index busy');
      if (q.project === 'Atlas') {
        if (failAtlas) throw new Error('disk read failed');
        return { items: atlasEntries, total: atlasEntries.length } satisfies ArchivedPage;
      }
      const slice = northEntries.slice(0, q.limit ?? 50);
      const last = slice[slice.length - 1];
      return { items: slice, total: northEntries.length, nextCursor: `${last.session.lastActivity}:${last.session.key}` } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 60, Atlas: 3 }, archivedRev: 1 });
    let setProjectExt: (p: string) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    const hydrateErrors: unknown[] = [];

    function Harness() {
      const [project, setProject] = useState('Northwind');
      setProjectExt = setProject;
      state = useArchivedSessions({
        board,
        project,
        open: true,
        query: '',
        said: new Map(),
        facets: {},
        neededKeys: ['claude:claude:missing'],
        onError: (e) => hydrateErrors.push(e),
      });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    expect(state!.items).toHaveLength(50);
    expect(state!.hasMore).toBe(true);
    expect(hydrateErrors).toHaveLength(1);
    failHydrate = false;

    // Switch project to Atlas while Atlas read fails: previous Northwind rows & cursor must NOT remain.
    act(() => setProjectExt('Atlas'));
    await settle();
    expect(state!.items).toHaveLength(0);
    expect(state!.total).toBeNull();
    expect(state!.hasMore).toBe(false);
    expect(state!.error).toContain('disk read failed');

    // loadMore() is a no-op with no cursor; retry() re-runs the Atlas query and succeeds.
    const callsBefore = engine.sent('archived_sessions').length;
    act(() => state!.loadMore());
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(callsBefore);

    failAtlas = false;
    act(() => state!.retry());
    await settle();
    expect(state!.error).toBeNull();
    expect(state!.items).toHaveLength(3);
    expect(state!.total).toBe(3);
  });

  it('useQuickArchived passes rankProject + saidScores across projects, merges remote device lanes, and surfaces errors', async () => {
    engine.window('quick');
    const localEntries = makeEntries(2, 'Atlas');
    const remoteLane = makeLane({
      id: '@mini:/p/atlas',
      project: 'Atlas',
      device: { name: 'Mini', short: 'mini', color: 'teal', online: true, lastSeen: 10 },
      sessions: [],
    });
    const remoteEntry: ArchivedEntry = {
      lane: remoteLane,
      session: makeSession({ key: '@mini:claude:claude:arch-r', title: 'deploy', archived: true, lastActivity: 50_000 }),
    };
    let shouldFail = false;
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      if (shouldFail) throw new Error('quick archive failed');
      const limit = args.query?.limit ?? 50;
      const all = [...localEntries, remoteEntry];
      return { items: all.slice(0, limit), total: all.length } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] })], archivedCounts: { Northwind: 1, Atlas: 2 }, archivedRev: 1 });
    const said = new Map([['claude:claude:arch-0', { key: 'claude:claude:arch-0', snippet: 'deploy', you: true, at: 1, score: 6 }]]);
    let setWithArchivedExt: (v: boolean) => void = () => {};
    let setQueryExt: (q: string) => void = () => {};
    let res: ReturnType<typeof useQuickArchived> | null = null;
    const errors: unknown[] = [];

    function Harness() {
      const [withArchived, setWithArchived] = useState(false);
      const [q, setQ] = useState('deploy');
      setWithArchivedExt = setWithArchived;
      setQueryExt = setQ;
      res = useQuickArchived(board, 'Northwind', q, said, withArchived, true, null, [], (e) => errors.push(e));
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    const firstReq = engine.sent('archived_sessions')[0].query as ArchivedQuery;
    expect(firstReq.limit).toBe(0);
    expect(firstReq.rankProject).toBe('Northwind');
    expect(firstReq.project).toBeUndefined();
    expect(firstReq.saidScores).toEqual({ 'claude:claude:arch-0': 6 });
    expect(res!.extraCount).toBe(3);

    act(() => setWithArchivedExt(true));
    await settle();
    expect((engine.sent('archived_sessions')[1].query as ArchivedQuery).limit).toBe(100);
    // Local entries merge into board.lanes; remote entries merge into deviceLanes (never board.lanes).
    expect(res!.board?.lanes.some((l) => l.id === '/p/atlas' && l.sessions.length === 2)).toBe(true);
    expect(res!.deviceLanes.some((l) => l.id === '@mini:/p/atlas' && l.sessions.length === 1)).toBe(true);

    shouldFail = true;
    act(() => setQueryExt('broken'));
    await settle();
    expect(res!.error).toContain('quick archive failed');
    expect(errors).toHaveLength(1);
    expect(res!.extraCount).toBe(0);
  });

  it('useQuickArchived queries eligible archived Send to count independently of prompt words and filters inSendTo', async () => {
    const recipient = {
      lane: makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] }),
      session: makeSession({ key: 'claude:claude:arch-recipient', title: 'Refactor auth', archived: true }),
    };
    const helper = {
      lane: makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] }),
      session: makeSession({ key: 'claude:claude:arch-helper', title: 'Helper job', archived: true, helper: { parent: 'boss', yours: false } }),
    };
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      const pool = q.sendable ? [recipient] : [recipient, helper];
      if (q.query) {
        const hit = pool.filter((e) => e.session.title.toLowerCase().includes(q.query!.toLowerCase()));
        return { items: hit.slice(0, q.limit ?? 50), total: hit.length } satisfies ArchivedPage;
      }
      return { items: pool.slice(0, q.limit ?? 50), total: pool.length } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] })], archivedCounts: { Northwind: 2 }, archivedRev: 1 });
    const said = new Map();
    let setInSendToExt: (v: boolean) => void = () => {};
    let res: ReturnType<typeof useQuickArchived> | null = null;

    function Harness() {
      const [inSendTo, setInSendTo] = useState(false);
      setInSendToExt = setInSendTo;
      res = useQuickArchived(board, 'Northwind', inSendTo ? '' : 'fix the flaky checkout test', said, true, true, null, [], undefined, {
        inSendTo,
        wantSendableCount: !inSendTo,
      });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // Even though the prompt doesn't match "Refactor auth", sendableExtra reports the 1 eligible recipient.
    expect(res!.extraCount).toBe(0);
    expect(res!.sendableExtra).toBe(1);
    const sendableReq = engine.sent('archived_sessions').find((c) => (c.query as ArchivedQuery)?.sendable)?.query as ArchivedQuery;
    expect(sendableReq).toEqual({ project: 'Northwind', devices: ['local'], sendable: true, limit: 0 });

    // Entering Send to fetches local sendable archived entries so the picker lists "Refactor auth".
    act(() => setInSendToExt(true));
    await settle();
    const pickerReq = engine.sent('archived_sessions').at(-1)?.query as ArchivedQuery;
    expect(pickerReq).toEqual({ project: 'Northwind', devices: ['local'], sendable: true, limit: 100 });
    expect(res!.board?.lanes[0].sessions.map((s) => s.key)).toEqual(['claude:claude:arch-recipient']);
  });

  it('mergeArchivedItems drops sessions currently live on rawLanes', () => {
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [makeSession({ key: 'k1', archived: false })] });
    const entries = makeEntries(2);
    entries[0].session.key = 'k1';
    const merged = mergeArchivedItems([], entries.map((e) => ({ kind: 'agent', key: `${e.lane.id}::${e.session.key}`, lane: e.lane, session: e.session })), [lane]);
    expect(merged.map((r) => r.session.key)).toEqual(['claude:claude:arch-1']);
  });
});
