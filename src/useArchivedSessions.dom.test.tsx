// @vitest-environment jsdom
import { useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from './testing/dom';
import { board as makeBoard, lane as makeLane, session as makeSession } from './testing/fixtures';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery, Board } from './types';
import { archivedSectionCount, mergeArchivedItems, useArchivedSessions, useQuickArchived } from './useArchivedSessions';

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

describe('useArchivedSessions', () => {
  it('fetches nothing while folded, loads page 1 on expand, and paginates with cursor', async () => {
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

    const board = makeBoard({ lanes: [], archivedCounts: { Northwind: 65 }, archivedRev: 1 });
    let setOpenExt: (v: boolean) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;

    function Harness() {
      const [open, setOpen] = useState(false);
      setOpenExt = setOpen;
      state = useArchivedSessions({ board, project: 'Northwind', open, query: '', said: new Map(), facets: {}, neededKeys: [] });
      return <div data-count={state.items.length} />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // Folded: 0 IPC calls, badge reads board.archivedCounts.
    expect(engine.sent('archived_sessions')).toHaveLength(0);
    expect(archivedSectionCount(board, 'Northwind', [], state!.items, state!.total, false)).toBe(65);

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
  });

  it('hydrates explicit neededKeys while folded and skips re-querying on live board ticks', async () => {
    engine.window('main');
    const entries = makeEntries(5);
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      const items = q.keys ? entries.filter((e) => q.keys!.includes(e.session.key)) : entries;
      return { items, total: items.length } satisfies ArchivedPage;
    });

    let setBoardExt: (b: Board) => void = () => {};
    let state: ReturnType<typeof useArchivedSessions> | null = null;

    function Harness() {
      const [b, setB] = useState(() => makeBoard({ rev: 1, lanes: [], archivedCounts: { Northwind: 5 }, archivedRev: 2 }));
      setBoardExt = setB;
      state = useArchivedSessions({ board: b, project: 'Northwind', open: false, query: '', said: new Map(), facets: {}, neededKeys: ['claude:claude:arch-3'] });
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(1);
    expect(state!.hydrated.map((r) => r.session.key)).toEqual(['claude:claude:arch-3']);

    // Live board tick (rev bumps, archivedRev unchanged) must NOT re-fetch.
    act(() => setBoardExt(makeBoard({ rev: 2, lanes: [], archivedCounts: { Northwind: 5 }, archivedRev: 2 })));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(1);

    // archivedRev bump refreshes hydrated entries.
    act(() => setBoardExt(makeBoard({ rev: 3, lanes: [], archivedCounts: { Northwind: 5 }, archivedRev: 3 })));
    await settle();
    expect(engine.sent('archived_sessions')).toHaveLength(2);

    // seed() populates byKey immediately without waiting for another IPC round-trip.
    act(() => state!.seed(entries[1]));
    expect(state!.byKey.get(entries[1].session.key)?.session.key).toBe(entries[1].session.key);
    expect(engine.sent('archived_sessions')).toHaveLength(2);
  });

  it('useQuickArchived requests limit 0 when Archived is unchecked and merges entries when checked', async () => {
    engine.window('quick');
    const entries = makeEntries(3);
    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const q = args.query ?? {};
      const limit = q.limit ?? 50;
      return { items: entries.slice(0, limit), total: entries.length } satisfies ArchivedPage;
    });

    const board = makeBoard({ lanes: [makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [] })], archivedCounts: { Northwind: 3 }, archivedRev: 1 });
    let setWithArchivedExt: (v: boolean) => void = () => {};
    let res: ReturnType<typeof useQuickArchived> | null = null;

    function Harness() {
      const [withArchived, setWithArchived] = useState(false);
      setWithArchivedExt = setWithArchived;
      res = useQuickArchived(board, 'Northwind', 'Archived', new Map(), withArchived, true);
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    expect((engine.sent('archived_sessions')[0].query as ArchivedQuery).limit).toBe(0);
    expect(res!.extraCount).toBe(3);
    expect(res!.board?.lanes[0].sessions).toHaveLength(0);

    act(() => setWithArchivedExt(true));
    await settle();
    expect((engine.sent('archived_sessions')[1].query as ArchivedQuery).limit).toBe(100);
    expect(res!.board?.lanes[0].sessions).toHaveLength(3);
  });

  it('mergeArchivedItems drops sessions currently live on rawLanes', () => {
    const lane = makeLane({ id: '/p/northwind', project: 'Northwind', sessions: [makeSession({ key: 'k1', archived: false })] });
    const entries = makeEntries(2);
    entries[0].session.key = 'k1';
    const merged = mergeArchivedItems([], entries.map((e) => ({ kind: 'agent', key: `${e.lane.id}::${e.session.key}`, lane: e.lane, session: e.session })), [lane]);
    expect(merged.map((r) => r.session.key)).toEqual(['claude:claude:arch-1']);
  });
});
