// @vitest-environment jsdom
import { useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Reveal } from './api';
import { act, engine, settle } from './testing/dom';
import * as fx from './testing/fixtures';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery } from './types';
import { useMainReveal, type MainRevealDeps } from './useMainReveal';

let root: Root | null = null;
afterEach(() => {
  if (root) act(() => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

function depsFor(over: Partial<MainRevealDeps> = {}): MainRevealDeps {
  return {
    board: fx.board({ lanes: [], archivedCounts: { Codealong: 1 }, archivedRev: 1 }),
    deviceLanes: [],
    loading: false,
    prefs: {
      views: [],
      boardsOn: false,
      age: 'all',
      setAge: vi.fn(),
      prTab: 'mine',
      setPrTab: vi.fn(),
      view: 'sessions',
      setView: vi.fn(),
      setCanvasMode: vi.fn(),
      setHelpersShownList: vi.fn(),
      sessionGroup: 'none',
      sessionStarted: 'inline',
      prGroup: 'none',
      todoGroup: 'none',
    } as unknown as MainRevealDeps['prefs'],
    lists: {
      rawLanes: [],
      lanes: [],
      current: 'Northwind',
      homes: new Map(),
      groupedSecs: null,
      groupedPrs: null,
      groupedTodos: null,
    } as unknown as MainRevealDeps['lists'],
    archivedByKey: new Map(),
    boards: { pick: vi.fn() } as unknown as MainRevealDeps['boards'],
    schedView: { scheduleListed: { grouped: null }, setScheduleId: vi.fn(), setScheduleSession: vi.fn() } as unknown as MainRevealDeps['schedView'],
    todoStore: { todos: [] } as unknown as MainRevealDeps['todoStore'],
    todoView: { showTodo: vi.fn() } as unknown as MainRevealDeps['todoView'],
    groupPrefs: { uncollapse: vi.fn() } as unknown as MainRevealDeps['groupPrefs'],
    sessionPins: { set: new Set<string>() } as unknown as MainRevealDeps['sessionPins'],
    prPins: { set: new Set<string>() } as unknown as MainRevealDeps['prPins'],
    selectedKey: null,
    setSelectedKey: vi.fn(),
    visible: [],
    setDeviceFilter: vi.fn(),
    setQuery: vi.fn(),
    clearFilters: vi.fn(),
    setDrill: vi.fn(),
    setSnoozing: vi.fn(),
    setRevealFind: vi.fn(),
    setShowArchived: vi.fn(),
    setShowDonePrs: vi.fn(),
    setOpenGroups: vi.fn(),
    setOpenPrGroups: vi.fn(),
    setOpenTodoGroups: vi.fn(),
    pickProject: vi.fn(),
    focusCanvasIds: vi.fn(),
    unfoldSessionRow: vi.fn(() => false),
    openNew: vi.fn(),
    showTerminal: vi.fn(),
    focusLane: vi.fn(),
    setToast: vi.fn(),
    takeLink: vi.fn(),
    ...over,
  };
}

describe('useMainReveal archived sessions', () => {
  it('hydrates an archived session on demand when Archived is folded and selects it', async () => {
    engine.window('main');
    const archivedLane = fx.lane({ id: '/p/codealong', project: 'Codealong', callsign: 'codealong', repo: 'codealong', sessions: [] });
    const archivedSession = fx.session({ key: 'antigravity:antigravity:arc-1', title: 'Arc Browser API Integration Research', archived: true });
    const entry: ArchivedEntry = { lane: archivedLane, session: archivedSession };

    engine.answer('archived_sessions', (args: { query?: ArchivedQuery }) => {
      const keys = args.query?.keys ?? [];
      return { items: keys.includes(archivedSession.key) ? [entry] : [], total: 1 } satisfies ArchivedPage;
    });

    const pickProject = vi.fn();
    const setShowArchived = vi.fn();
    const setSelectedKey = vi.fn();
    const setView = vi.fn();
    const clearFilters = vi.fn();
    const setRevealFind = vi.fn();
    const seedArchived = vi.fn();

    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const [, setTick] = useState(0);
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [archivedLane], archivedCounts: { Codealong: 1 }, archivedRev: 1 }),
          lists: {
            rawLanes: [archivedLane],
            lanes: [archivedLane],
            current: 'Northwind',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          prefs: { ...depsFor().prefs, setView },
          pickProject,
          setShowArchived,
          setSelectedKey,
          clearFilters,
          setRevealFind,
          seedArchived,
        }),
      );
      callReveal = (r) => {
        reveal.current(r);
        setTick((n) => n + 1);
      };
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => callReveal({ kind: 'session', laneId: archivedLane.id, key: archivedSession.key, find: 'arc browser' }));
    await settle();

    expect(engine.sent('archived_sessions')).toEqual([{ query: { keys: [archivedSession.key] } }]);
    expect(pickProject).toHaveBeenCalledWith('Codealong');
    expect(setView).toHaveBeenCalledWith('sessions');
    expect(clearFilters).toHaveBeenCalled();
    expect(setShowArchived).toHaveBeenCalledWith(true);
    expect(seedArchived).toHaveBeenCalledWith(entry);
    expect(setSelectedKey).toHaveBeenCalledWith(`${archivedLane.id}::${archivedSession.key}`);
    expect(setRevealFind).toHaveBeenCalledWith(expect.objectContaining({ key: archivedSession.key }));
  });

  it('ignores a stale archived hydration when a newer reveal arrives first', async () => {
    engine.window('main');
    const liveSession = fx.session({ key: 'claude:claude:live-1', title: 'Live work', archived: false });
    const lane = fx.lane({ id: '/p/codealong', project: 'Codealong', callsign: 'codealong', repo: 'codealong', sessions: [liveSession] });
    const archivedSession = fx.session({ key: 'antigravity:antigravity:arc-old', title: 'Old archived', archived: true });
    const entry: ArchivedEntry = { lane: { ...lane, sessions: [] }, session: archivedSession };

    let resolveArchived!: (page: ArchivedPage) => void;
    engine.answer(
      'archived_sessions',
      () =>
        new Promise<ArchivedPage>((resolve) => {
          resolveArchived = resolve;
        }),
    );

    const setShowArchived = vi.fn();
    const setSelectedKey = vi.fn();
    const seedArchived = vi.fn();

    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [lane], archivedCounts: { Codealong: 1 }, archivedRev: 1 }),
          lists: {
            rawLanes: [lane],
            lanes: [lane],
            current: 'Codealong',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          setShowArchived,
          setSelectedKey,
          seedArchived,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // First ask to reveal an archived session (pending IPC), then reveal a live session before it resolves.
    act(() => callReveal({ kind: 'session', laneId: lane.id, key: archivedSession.key }));
    await settle();
    act(() => callReveal({ kind: 'session', laneId: lane.id, key: liveSession.key }));
    expect(setSelectedKey).toHaveBeenLastCalledWith(`${lane.id}::${liveSession.key}`);

    // Late resolution of the archived session must not clobber the live selection.
    resolveArchived({ items: [entry], total: 1 });
    await settle();

    expect(setShowArchived).not.toHaveBeenCalled();
    expect(seedArchived).not.toHaveBeenCalled();
    expect(setSelectedKey).toHaveBeenCalledTimes(1);
    expect(setSelectedKey).toHaveBeenLastCalledWith(`${lane.id}::${liveSession.key}`);
  });

  it('leaves selection and filters untouched when an unknown session is not in the archive', async () => {
    engine.window('main');
    engine.answer('archived_sessions', () => ({ items: [], total: 0 }) satisfies ArchivedPage);

    const pickProject = vi.fn();
    const setQuery = vi.fn();
    const setSelectedKey = vi.fn();
    const setShowArchived = vi.fn();
    const lane = fx.lane({ id: '/p/codealong', project: 'Codealong', sessions: [] });

    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [lane], archivedCounts: { Codealong: 1 }, archivedRev: 1 }),
          lists: {
            rawLanes: [lane],
            lanes: [lane],
            current: 'Northwind',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          pickProject,
          setQuery,
          setSelectedKey,
          setShowArchived,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => callReveal({ kind: 'session', laneId: lane.id, key: 'antigravity:antigravity:missing' }));
    await settle();

    expect(pickProject).not.toHaveBeenCalled();
    expect(setQuery).not.toHaveBeenCalled();
    expect(setSelectedKey).not.toHaveBeenCalled();
    expect(setShowArchived).not.toHaveBeenCalled();
  });

  it('toasts when an archived reveal lookup rejects, and stays quiet when superseded', async () => {
    engine.window('main');
    const liveSession = fx.session({ key: 'claude:claude:live-2', title: 'Live work', archived: false });
    const lane = fx.lane({ id: '/p/codealong', project: 'Codealong', sessions: [liveSession] });

    let rejectArchived!: (reason: unknown) => void;
    engine.answer(
      'archived_sessions',
      () =>
        new Promise<ArchivedPage>((_, reject) => {
          rejectArchived = reject;
        }),
    );

    const setToast = vi.fn();
    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [lane], archivedCounts: { Codealong: 1 }, archivedRev: 1 }),
          lists: {
            rawLanes: [lane],
            lanes: [lane],
            current: 'Codealong',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          setToast,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // Active request rejects: user sees a toast with the error.
    act(() => callReveal({ kind: 'session', laneId: lane.id, key: 'antigravity:antigravity:err-1' }));
    await settle();
    rejectArchived(new Error('Server is restarting'));
    await settle();
    expect(setToast).toHaveBeenCalledTimes(1);
    expect(setToast).toHaveBeenLastCalledWith('Server is restarting');

    // Superseded request rejects after a newer reveal: stays quiet.
    act(() => callReveal({ kind: 'session', laneId: lane.id, key: 'antigravity:antigravity:err-2' }));
    await settle();
    act(() => callReveal({ kind: 'session', laneId: lane.id, key: liveSession.key }));
    rejectArchived(new Error('Stale failure'));
    await settle();
    expect(setToast).toHaveBeenCalledTimes(1);
  });
});
