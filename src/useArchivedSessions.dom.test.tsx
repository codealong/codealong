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
import { board as makeBoard, deviceView, devicesView, lane as makeLane, session as makeSession } from './testing/fixtures';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery, DevicesView, PrItem, ScheduleItem } from './types';
import { archivedSectionCount, mergeArchivedItems, neededArchivedKeysOf, panelArchivedTargets, serverArchivedCount, useArchivedSessions, useQuickArchived, withArchivedSendCount } from './useArchivedSessions';
import { useBoardLists } from './useBoardLists';
import { entitiesOf } from './canvas/model';
import { canvasPicked } from './ui/MainPanel';
import { ALL_PROJECTS, CHATS } from './quick';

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

    // Entering Send to fetches local sendable archived entries ordered by lastPromptAt so the picker lists "Refactor auth".
    act(() => setInSendToExt(true));
    await settle();
    const pickerReq = engine.sent('archived_sessions').at(-1)?.query as ArchivedQuery;
    expect(pickerReq).toEqual({ project: 'Northwind', devices: ['local'], sendable: true, sortBy: 'lastPromptAt', limit: 100 });
    expect(res!.board?.lanes[0].sessions.map((s) => s.key)).toEqual(['claude:claude:arch-recipient']);
  });

  it('retry re-fetches page 1 after a failed archivedRev refresh instead of calling loadMore', async () => {
    const entries = makeEntries(60);
    let failOnce = false;
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      if (failOnce) {
        failOnce = false;
        throw new Error('temporary refresh failure');
      }
      const q = args.query ?? {};
      const start = q.cursor ? 50 : 0;
      const limit = q.limit ?? 50;
      const items = entries.slice(start, start + limit);
      return {
        items,
        total: entries.length,
        nextCursor: start + items.length < entries.length ? `c:${start + items.length}` : undefined,
      } satisfies ArchivedPage;
    });

    let setRev: (n: number) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      const [rev, setR] = useState(1);
      setRev = setR;
      const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 60 }, archivedRev: rev });
      state = useArchivedSessions({ board, project: 'Northwind', open: true, query: '', said: new Map(), facets: {}, neededKeys: [] });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();
    expect(state!.items).toHaveLength(50);
    expect(state!.hasMore).toBe(true);

    // Mutate newest entry and trigger a failing refresh on archivedRev=2.
    entries[0] = { ...entries[0], session: { ...entries[0].session, title: 'Renamed newest' } };
    failOnce = true;
    act(() => setRev(2));
    await settle();
    expect(state!.error).toContain('temporary refresh failure');
    expect(state!.items[0].session.title).toBe('Archived task 0');

    // Retry must re-fetch from page 1 (no cursor) and pick up "Renamed newest".
    act(() => state!.retry());
    await settle();
    const lastReq = engine.sent('archived_sessions').at(-1)?.query as ArchivedQuery;
    expect(lastReq.cursor).toBeUndefined();
    expect(state!.error).toBeNull();
    expect(state!.items[0].session.title).toBe('Renamed newest');
  });

  it('all-seeded early return invalidates any earlier in-flight hydration request', async () => {
    let resolveFirst!: (p: ArchivedPage) => void;
    engine.answer('archived_sessions', () => new Promise<ArchivedPage>((r) => { resolveFirst = r; }));

    const entryA: ArchivedEntry = {
      lane: makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] }),
      session: makeSession({ key: 'claude:claude:a', title: 'Stale A', archived: true }),
    };
    const entryB: ArchivedEntry = {
      lane: makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] }),
      session: makeSession({ key: 'claude:claude:b', title: 'Fresh B', archived: true }),
    };
    const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 2 }, archivedRev: 1 });

    let setNeeded: (ks: string[]) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      const [needed, setN] = useState<string[]>(['claude:claude:a']);
      setNeeded = setN;
      state = useArchivedSessions({ board, project: 'Northwind', open: false, query: '', said: new Map(), facets: {}, neededKeys: needed });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // Seed B and switch neededKeys to [B] while A is still in flight.
    act(() => {
      state!.seed(entryB);
      setNeeded(['claude:claude:b']);
    });
    await settle();
    expect(state!.hydrated.map((h) => h.session.key)).toEqual(['claude:claude:b']);

    // Resolving the earlier in-flight request for A must not overwrite hydrated B.
    act(() => resolveFirst({ items: [entryA], total: 1 }));
    await settle();
    expect(state!.hydrated.map((h) => h.session.key)).toEqual(['claude:claude:b']);
  });

  it('hydrates displayed PRs, Canvas selections, visited PR worktrees, deviceFilter, and direct SchedulePanel refs', () => {
    const pr1 = makePr('acme/app#1', 'claude:claude:visited-arch', '/p/visited');
    const baseSched = blankSchedule('/p/home');
    const sched: ScheduleItem = {
      ...baseSched,
      id: 'sched-1',
      createdBy: 'claude:claude:creator-arch',
      thread: 'claude:claude:thread-arch',
      run: { ...baseSched.run, to: 'session', session: 'claude:claude:target-arch' },
      runs: [],
      whenWords: 'daily',
      asked: 0,
    };
    const devices: DevicesView = {
      enabled: true,
      me: { key: 'me', short: 'me', name: 'Book', tailscale: 'off', tailnet: null, address: null, iroh: 'off', remoteControl: false, error: null },
      devices: [{ key: 'mini-key', short: 'mini', name: 'Mini', color: 'blue', online: true, via: null, since: null, lastSeen: null, remoteControl: true, app: '0.39.0', linkedBack: true, loading: false, usage: [], kind: 'mac', archivedOnDemand: true, archivedCounts: { Northwind: 1 }, archivedRev: 1 }],
      phones: [],
      found: [],
      asks: [],
      lanes: [],
      prSessions: { 'acme/app#1': [{ key: '@mini:claude:claude:remote-arch', lane: '@mini:/m/app', pushes: 0 }] },
    };
    const board = makeBoard({ lanes: [makeLane({ id: '/p/home', project: 'Northwind', sessions: [] }), makeLane({ id: '/p/visited', project: 'Northwind', sessions: [] })], prs: [pr1], schedules: [sched] });

    // 1. Default first PR on PRs view switch + deviceFilter=['here'] omits @mini: remote session.
    const targetsPr = panelArchivedTargets('prs', null, 'acme/app#1');
    const hereOnly = neededArchivedKeysOf(board, null, '/p/home::live-sess', { devices, deviceFilter: ['here'] as DeviceFilter, view: 'prs', ...targetsPr });
    expect(hereOnly.keys).toContain('claude:claude:visited-arch');
    expect(hereOnly.keys).not.toContain('@mini:claude:claude:remote-arch');

    // 2. Canvas schedule selection hydrates SchedulePanel's direct refs (createdBy, thread, run.session) even with runs=[].
    const targetsCanvasSched = panelArchivedTargets('canvas', { kind: 'schedule', id: 'sched-1' }, null);
    const schedKeys = neededArchivedKeysOf(board, null, null, { devices, view: 'canvas', ...targetsCanvasSched });
    expect(schedKeys.keys).toEqual(expect.arrayContaining(['claude:claude:creator-arch', 'claude:claude:thread-arch', 'claude:claude:target-arch']));

    // 3. prRowOf pairs a hydrated archived session (from home lane) with its visited PR worktree lane.
    const laneById = new Map(board.lanes.map((l) => [l.id, l]));
    const archivedSession = makeSession({ key: 'claude:claude:visited-arch', title: 'Worked in visited', archived: true });
    const archivedByKey = new Map([[archivedSession.key, { lane: board.lanes[0], session: archivedSession }]]);
    const row = prRowOf(pr1, laneById, sessionIndexOf(board.lanes), {}, archivedByKey);
    expect(row.sessions).toHaveLength(1);
    expect(row.sessions[0].lane.id).toBe('/p/visited');
  });

  it('refetches remote archive lists on peer archivedRev bump, avoids legacy inline double-counting, and handles Elsewhere CHATS + rankDevice + sendList total', async () => {
    // 1. Elsewhere counts include CHATS without double-counting All projects.
    const chatBoard = makeBoard({ lanes: [], archivedCounts: { [CHATS]: 2, Elsewhere: 1 }, archivedRev: 1 });
    expect(serverArchivedCount(chatBoard, 'Elsewhere')).toBe(3);
    expect(serverArchivedCount(chatBoard, CHATS)).toBe(2);
    expect(serverArchivedCount(chatBoard, ALL_PROJECTS)).toBe(3);

    // 2. Legacy peer inline archived rows are not double-counted when remoteTotal !== null.
    const legacyInline = [{
      kind: 'agent' as const,
      key: '@old:/old/a::@old:claude:claude:legacy',
      lane: makeLane({ id: '@old:/old/a', project: 'Northwind', sessions: [] }),
      session: makeSession({ key: '@old:claude:claude:legacy', archived: true }),
    }];
    const localOnlyBoard = makeBoard({ lanes: [], archivedCounts: { Northwind: 1 }, archivedRev: 1 });
    expect(archivedSectionCount(localOnlyBoard, 'Northwind', legacyInline, [], null, false)).toBe(2);
    expect(archivedSectionCount(localOnlyBoard, 'Northwind', legacyInline, [], 2, true)).toBe(2);

    // 3. withArchivedSendCount lifts truncated Send to count to live + server total.
    expect(withArchivedSendCount({ rows: [], count: 102 }, 2, 140, true).count).toBe(142);

    // 4. Peer archivedRev bump with identical archivedCounts triggers refetch, and remote-only error surfaces for Retry.
    let remoteTitle = 'Original remote title';
    let failRemote = false;
    engine.answer('archived_sessions', () => {
      if (failRemote) throw new Error('Mini timed out');
      return {
        items: [{
          lane: makeLane({ id: '@mini:/m/a', project: 'Northwind', sessions: [] }),
          session: makeSession({ key: '@mini:claude:claude:r1', title: remoteTitle, archived: true }),
        }],
        total: 1,
      } satisfies ArchivedPage;
    });
    const mkDevices = (archivedRev: number): DevicesView => ({
      enabled: true,
      me: { key: 'me', short: 'me', name: 'Book', tailscale: 'off', tailnet: null, address: null, iroh: 'off', remoteControl: false, error: null },
      devices: [{ key: 'mini-key', short: 'mini', name: 'Mini', color: 'blue', online: true, via: null, since: null, lastSeen: null, remoteControl: true, app: '0.39.0', linkedBack: true, loading: false, usage: [], kind: 'mac', archivedOnDemand: true, archivedCounts: { Northwind: 1 }, archivedRev }],
      phones: [],
      found: [],
      asks: [],
      lanes: [],
      prSessions: {},
    });

    let setPeerRev: (n: number) => void = () => {};
    let setRankDev: (d: string) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    let quickRes: ReturnType<typeof useQuickArchived> | null = null;
    function Harness() {
      const [peerRev, setPR] = useState(1);
      const [rankDev, setRD] = useState('local');
      setPeerRev = setPR;
      setRankDev = setRD;
      const devs = mkDevices(peerRev);
      state = useArchivedSessions({ board: makeBoard({ lanes: [], archivedCounts: {}, archivedRev: 1 }), devices: devs, deviceFilter: ['mini'], project: 'Northwind', open: true, query: '', said: new Map(), facets: {}, neededKeys: [] });
      quickRes = useQuickArchived(chatBoard, 'Elsewhere', 'deploy', new Map(), true, true, devs, [], undefined, { rankDevice: rankDev, wantSendableCount: true });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();
    expect(state!.items[0]?.session.title).toBe('Original remote title');
    expect(engine.sent('archived_sessions').some((c) => (c.query as ArchivedQuery)?.rankDevice === 'local')).toBe(true);
    expect(quickRes!.sendableExtra).toBe(1);

    // Bump peer archivedRev with identical counts -> refetches renamed title.
    remoteTitle = 'Renamed on Mini';
    act(() => setPeerRev(2));
    await settle();
    expect(state!.items[0]?.session.title).toBe('Renamed on Mini');

    // Switching rankDevice re-queries Quick with the newly chosen machine.
    act(() => setRankDev('mini'));
    await settle();
    expect(engine.sent('archived_sessions').some((c) => (c.query as ArchivedQuery)?.rankDevice === 'mini')).toBe(true);

    // Remote-only error surfaces on state.error so Retry UI is shown and retries cleanly.
    failRemote = true;
    act(() => setPeerRev(3));
    await settle();
    expect(state!.error).toContain('Mini timed out');
    failRemote = false;
    act(() => state!.retry());
    await settle();
    expect(state!.error).toBeNull();
  });

  it('mergeArchivedItems drops sessions currently live on rawLanes', () => {
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [makeSession({ key: 'k1', archived: false })] });
    const entries = makeEntries(2);
    entries[0].session.key = 'k1';
    const merged = mergeArchivedItems([], entries.map((e) => ({ kind: 'agent', key: `${e.lane.id}::${e.session.key}`, lane: e.lane, session: e.session })), [lane]);
    expect(merged.map((r) => r.session.key)).toEqual(['claude:claude:arch-1']);
  });

  it('retry after a failed loadMore resends the same cursor and appends page 2 once', async () => {
    const entries = makeEntries(60);
    let failMore = true;
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      if (q.cursor && failMore) {
        failMore = false;
        throw new Error('page 2 failed');
      }
      const start = q.cursor ? 50 : 0;
      const limit = q.limit ?? 50;
      const items = entries.slice(start, start + limit);
      return {
        items,
        total: entries.length,
        nextCursor: start + items.length < entries.length ? `c:${start + items.length}` : undefined,
      } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 60 }, archivedRev: 1 });
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      state = useArchivedSessions({ board, project: 'Northwind', open: true, query: '', said: new Map(), facets: {}, neededKeys: [] });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();
    expect(state!.items).toHaveLength(50);
    expect(state!.hasMore).toBe(true);

    act(() => state!.loadMore());
    await settle();
    expect(state!.error).toContain('page 2 failed');
    expect(state!.items).toHaveLength(50);

    // Retry must resend the same page-2 cursor and append page 2 exactly once.
    act(() => state!.retry());
    await settle();
    const sent = engine.sent('archived_sessions').map((c) => c.query as ArchivedQuery);
    expect(sent.at(-2)?.cursor).toBe('c:50');
    expect(sent.at(-1)?.cursor).toBe('c:50');
    expect(state!.error).toBeNull();
    expect(state!.items).toHaveLength(60);
    expect(state!.hasMore).toBe(false);
  });

  it('whitespace-only Send to query sends the same project-scoped lastPromptAt request as empty Send to', async () => {
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] });
    const recipient = makeSession({ key: 'claude:claude:arch-ws', title: 'Whitespace test', archived: true, lastPromptAt: 5000 });
    engine.answer('archived_sessions', () => ({ items: [{ lane, session: recipient }], total: 1 }) satisfies ArchivedPage);

    const board = makeBoard({ lanes: [lane], archivedCounts: { Northwind: 1 }, archivedRev: 1 });
    function Harness() {
      useQuickArchived(board, 'Northwind', '   ', new Map(), true, true, null, [], undefined, { inSendTo: true, wantSendableCount: true });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();
    const pickerReq = engine.sent('archived_sessions').find((c) => ((c.query as ArchivedQuery)?.limit ?? 0) > 0)?.query as ArchivedQuery;
    expect(pickerReq).toEqual({ project: 'Northwind', devices: ['local'], sendable: true, sortBy: 'lastPromptAt', limit: 100 });
  });

  it('refreshes remoteTotal when a legacy peer pushes an inline archived session or edits its label without changing lastActivity', async () => {
    const legacyLaneEmpty = makeLane({ id: '@old:/p/northwind', project: 'Northwind', sessions: [] });
    const legacyArch = makeSession({ key: '@old:claude:claude:legacy-1', title: 'Legacy archived', archived: true, lastActivity: 8000, labels: [] });
    const legacyArchLabeled = makeSession({
      key: '@old:claude:claude:legacy-1',
      title: 'Legacy archived',
      archived: true,
      lastActivity: 8000,
      labels: [{ id: 'l1', name: 'urgent', color: 'red' }],
    });
    const legacyLaneWithArch = makeLane({ id: '@old:/p/northwind', project: 'Northwind', sessions: [legacyArch] });
    const legacyLaneLabeled = makeLane({ id: '@old:/p/northwind', project: 'Northwind', sessions: [legacyArchLabeled] });
    const mkLegacyDevices = (lane: ReturnType<typeof makeLane>): DevicesView =>
      devicesView({
        devices: [
          deviceView({
            key: 'old-key',
            short: 'old',
            name: 'OldMac',
            color: 'green',
            online: true,
            remoteControl: true,
            app: '0.38.0',
            archivedOnDemand: false,
          }),
        ],
        lanes: [lane],
      });

    let stage: 'empty' | 'unlabeled' | 'labeled' = 'empty';
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const wantUrgent = args.query?.labels?.includes('urgent') ?? false;
      if (stage === 'empty') return { items: [], total: 0 } satisfies ArchivedPage;
      if (stage === 'unlabeled') {
        return wantUrgent
          ? ({ items: [], total: 0 } satisfies ArchivedPage)
          : ({ items: [{ lane: legacyLaneWithArch, session: legacyArch }], total: 1 } satisfies ArchivedPage);
      }
      return { items: [{ lane: legacyLaneLabeled, session: legacyArchLabeled }], total: 1 } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [], archivedCounts: { Atlas: 1 }, archivedRev: 1 });
    let setStage: (v: 'empty' | 'unlabeled' | 'labeled') => void = () => {};
    let setLabelFilter: (v: string[]) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    let devsNow: DevicesView = mkLegacyDevices(legacyLaneEmpty);
    function Harness() {
      const [s, setS] = useState<'empty' | 'unlabeled' | 'labeled'>('empty');
      const [sessionLabels, setL] = useState<string[]>([]);
      setStage = setS;
      setLabelFilter = setL;
      devsNow = mkLegacyDevices(s === 'empty' ? legacyLaneEmpty : s === 'unlabeled' ? legacyLaneWithArch : legacyLaneLabeled);
      state = useArchivedSessions({ board, devices: devsNow, project: 'Northwind', open: true, query: '', said: new Map(), facets: sessionLabels.length ? { sessionLabels } : {}, neededKeys: [] });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();
    expect(state!.total).toBe(0);

    // Legacy peer pushes an inline archived session: signature changes, refreshing total to 1.
    stage = 'unlabeled';
    act(() => setStage('unlabeled'));
    await settle();
    expect(state!.total).toBe(1);
    const localInline = [{ kind: 'agent' as const, key: `${legacyLaneWithArch.id}::${legacyArch.key}`, lane: legacyLaneWithArch, session: legacyArch }];
    expect(archivedSectionCount(board, 'Northwind', localInline, state!.items, state!.total, false, devsNow)).toBe(1);

    // Filter by label 'urgent' (0 matches), then edit the legacy archived session's label without changing lastActivity.
    act(() => setLabelFilter(['urgent']));
    await settle();
    expect(state!.total).toBe(0);

    stage = 'labeled';
    act(() => setStage('labeled'));
    await settle();
    expect(state!.total).toBe(1);
  });

  it('useBoardLists indexes legacy inline archived sessions in archivedByKey for canvasPicked', async () => {
    const legacyArch = makeSession({ key: '@old:claude:claude:auto-placed', title: 'Legacy auto-placed', archived: true });
    const legacyLane = makeLane({ id: '@old:/p/northwind', project: 'Northwind', sessions: [legacyArch] });
    const board = makeBoard({ lanes: [] });
    const devices = devicesView({
      devices: [deviceView({ short: 'old', name: 'OldMac', online: true, archivedOnDemand: false })],
      lanes: [legacyLane],
    });
    const emptyPins = {
      keys: [] as string[],
      set: new Set<string>(),
      toggle: () => {},
      move: () => {},
      place: () => {},
      remove: () => {},
      pinAll: () => {},
    };
    let lists: ReturnType<typeof useBoardLists> | null = null;
    function Harness() {
      lists = useBoardLists({
        board,
        deviceLanes: [legacyLane],
        devices,
        deviceFilter: [],
        project: 'Northwind',
        loading: false,
        cutoff: 0,
        since: '',
        now: 100_000,
        query: '',
        said: new Map(),
        filter: [],
        sessionPins: emptyPins,
        helpersShown: new Set(),
        lanePins: emptyPins,
        prPins: emptyPins,
        sessionSort: 'status',
        sessionStarted: 'apart',
        sessionGroup: 'none',
        groupOrders: { project: [], repo: [], worktree: [], bot: [] },
        botListing: { order: [], shown: 'active' },
        openGroups: new Set(),
        prGroup: 'none',
        openPrGroups: new Set(),
        todoGroup: 'none',
        openTodoGroups: new Set(),
        prSort: 'status',
        prTab: 'all',
        todoSort: 'status',
        showArchived: false,
        sectionFolded: () => false,
        showDonePrs: false,
        todos: [],
        labels: [],
        facets: {},
        showDoneTodos: false,
        showArchivedTodos: false,
        shownBoard: null,
        columnOpen: () => true,
        archived: { items: [], total: 0, hydrated: [] },
      });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // `entitiesOf` has no `boardArchived` (auto-placed while live, not in `shownBoard.added`),
    // yet `useBoardLists().archivedByKey` indexes the legacy peer's inline archived session.
    const entities = entitiesOf(board, lists!.boardLanes, [], () => true, []);
    expect(entities.sessions.has(legacyArch.key)).toBe(false);
    const picked = canvasPicked(
      { kind: 'one', item: { kind: 'ref', ref: 'session', key: legacyArch.key, x: 0, y: 0 } },
      entities,
      [],
      () => {
        throw new Error('unused');
      },
      [],
      lists!.archivedByKey,
    );
    expect(picked).toEqual({ kind: 'session', lane: legacyLane, session: legacyArch });
  });

  it('refreshes legacy peer counts on comma-label distinction, orchestrator project change, and lane.chats toggle', async () => {
    const mkArch = (over: Partial<ReturnType<typeof makeSession>>) =>
      makeSession({ key: '@old:claude:claude:meta-1', title: 'Legacy meta', archived: true, lastActivity: 8000, ...over });
    const mkLane = (s: ReturnType<typeof makeSession>, chats = false) =>
      makeLane({ id: '@old:/p/else', project: 'Elsewhere', chats, sessions: [s] });
    const mkDevs = (lane: ReturnType<typeof makeLane>): DevicesView =>
      devicesView({
        devices: [deviceView({ key: 'old-key', short: 'old', name: 'OldMac', online: true, archivedOnDemand: false })],
        lanes: [lane],
      });

    type Step = 'comma-one' | 'comma-two' | 'orch-atlas' | 'orch-northwind' | 'chats-on';
    let stepNow: Step = 'comma-one';
    const laneFor = (st: Step) => {
      switch (st) {
        case 'comma-one':
          return mkLane(mkArch({ labels: [{ id: 'l1', name: 'a,b', color: 'red' }] }));
        case 'comma-two':
          return mkLane(
            mkArch({
              labels: [
                { id: 'l1', name: 'a', color: 'red' },
                { id: 'l2', name: 'b', color: 'blue' },
              ],
            }),
          );
        case 'orch-atlas':
          return mkLane(mkArch({ orchestrator: { schedule: 's1', project: 'Atlas' } }));
        case 'orch-northwind':
          return mkLane(mkArch({ orchestrator: { schedule: 's1', project: 'Northwind' } }));
        case 'chats-on':
          return mkLane(mkArch({ orchestrator: { schedule: 's1', project: 'Northwind' } }), true);
      }
    };
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query;
      if (q?.labels?.includes('a')) {
        return stepNow === 'comma-two' ? ({ items: [{ lane: laneFor(stepNow), session: laneFor(stepNow).sessions[0] }], total: 1 } satisfies ArchivedPage) : ({ items: [], total: 0 } satisfies ArchivedPage);
      }
      if (q?.query === 'Northwind') {
        return stepNow === 'orch-northwind' || stepNow === 'chats-on'
          ? ({ items: [{ lane: laneFor(stepNow), session: laneFor(stepNow).sessions[0] }], total: 1 } satisfies ArchivedPage)
          : ({ items: [], total: 0 } satisfies ArchivedPage);
      }
      if (q?.project === CHATS) {
        return stepNow === 'chats-on' ? ({ items: [{ lane: laneFor(stepNow), session: laneFor(stepNow).sessions[0] }], total: 1 } satisfies ArchivedPage) : ({ items: [], total: 0 } satisfies ArchivedPage);
      }
      return { items: [], total: 0 } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [], archivedCounts: { Atlas: 1 }, archivedRev: 1 });
    let setStep: (s: Step) => void = () => {};
    let setQuery: (q: string) => void = () => {};
    let setProject: (p: string) => void = () => {};
    let setLabels: (l: string[]) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;
    function Harness() {
      const [st, setS] = useState<Step>('comma-one');
      const [q, setQ] = useState('');
      const [p, setP] = useState(ALL_PROJECTS);
      const [lb, setL] = useState<string[]>(['a']);
      setStep = setS;
      setQuery = setQ;
      setProject = setP;
      setLabels = setL;
      state = useArchivedSessions({ board, devices: mkDevs(laneFor(st)), project: p, open: true, query: q, said: new Map(), facets: lb.length ? { sessionLabels: lb } : {}, neededKeys: [] });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();
    expect(state!.total).toBe(0);

    // 1. Switching from single label 'a,b' to two labels ['a', 'b'] must NOT collide in signature.
    stepNow = 'comma-two';
    act(() => setStep('comma-two'));
    await settle();
    expect(state!.total).toBe(1);

    // 2. Changing orchestrator.project while a query stays open refreshes count without changing lastActivity.
    stepNow = 'orch-atlas';
    act(() => {
      setLabels([]);
      setQuery('Northwind');
      setStep('orch-atlas');
    });
    await settle();
    expect(state!.total).toBe(0);

    stepNow = 'orch-northwind';
    act(() => setStep('orch-northwind'));
    await settle();
    expect(state!.total).toBe(1);

    // 3. Toggling lane.chats on refreshes General chat (CHATS) membership without changing lastActivity.
    act(() => {
      setQuery('');
      setProject(CHATS);
    });
    await settle();
    expect(state!.total).toBe(0);

    stepNow = 'chats-on';
    act(() => setStep('chats-on'));
    await settle();
    expect(state!.total).toBe(1);
  });
});
