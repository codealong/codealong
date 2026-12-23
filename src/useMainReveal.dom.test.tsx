// @vitest-environment jsdom
import { useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { Reveal } from './api';
import { usePicks } from './picks';
import { act, engine, settle } from './testing/dom';
import * as fx from './testing/fixtures';
import type { ArchivedEntry, ArchivedPage, ArchivedQuery, BotItem } from './types';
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
    setShowArchivedBots: vi.fn(),
    setShowDonePrs: vi.fn(),
    setOpenGroups: vi.fn(),
    setOpenPrGroups: vi.fn(),
    setOpenTodoGroups: vi.fn(),
    pickProject: vi.fn(),
    focusCanvasIds: vi.fn(),
    unfoldSessionRow: vi.fn(() => false),
    openNew: vi.fn(),
    setBoxFocus: vi.fn(),
    showTerminal: vi.fn(),
    focusLane: vi.fn(),
    openSettings: vi.fn(),
    setToast: vi.fn(),
    takeLink: vi.fn(),
    ...over,
  };
}

describe('a fork requested from a window without its own panel', () => {
  it('waits for the exact copy to arrive before selecting it and focusing its box', () => {
    const deps = depsFor();
    let show!: (r: Reveal) => void;
    function Host() {
      const { reveal } = useMainReveal(deps);
      show = (r) => reveal.current(r);
      return null;
    }
    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Host />));
    const session = fx.session({ key: 'claude:atlas:copy' });
    act(() => show({ kind: 'fork', key: session.key }));
    expect(deps.setSelectedKey).not.toHaveBeenCalled();
    const lane = fx.lane({ id: 'atlas', project: 'Northwind', sessions: [session] });
    deps.board = fx.board({ lanes: [lane] });
    deps.lists = { ...deps.lists, lanes: [lane], rawLanes: [lane] };
    act(() => root?.render(<Host />));
    expect(deps.setSelectedKey).toHaveBeenCalledWith('atlas::claude:atlas:copy');
    expect(deps.setBoxFocus).toHaveBeenCalledWith('atlas::claude:atlas:copy');
  });
});

describe('Settings asked for from another window', () => {
  it('opens on the section named, and selects nothing', () => {
    const deps = depsFor();
    let show!: (r: Reveal) => void;
    function Host() {
      const { reveal } = useMainReveal(deps);
      show = (r) => reveal.current(r);
      return null;
    }
    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Host />));
    act(() => show({ kind: 'settings', section: 'devices' }));
    expect(deps.openSettings).toHaveBeenCalledWith('devices');
    expect(deps.setSelectedKey).not.toHaveBeenCalled();
  });
});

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

function botItem(id: string, over: Partial<BotItem> = {}): BotItem {
  return { id, slug: id, name: `Bot ${id}`, prompt: 'Keep watch.', folder: '', account: '', freshAfter: '1d', quiet: true, paused: false, may: { send: true, start: true, wake: false }, createdAt: 0, updatedAt: 0, n: 0, waiting: 0, triggers: [], past: [], runs: [], notes: '/n.md', ...over };
}

describe('useMainReveal bots', () => {
  it('reveals a bot’s live session in Sessions, switching project and clearing filters', async () => {
    const live = fx.session({ key: 'claude:claude:bot-sec', title: 'Security', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 3, current: true } });
    const lane = fx.lane({ id: '/p/northwind', project: 'Northwind', sessions: [live] });
    const bot = botItem('b-sec', { slug: 'security', project: 'Northwind', worktree: lane.id, session: live.key, n: 3 });

    const pickProject = vi.fn();
    const setView = vi.fn();
    const setSelectedKey = vi.fn();
    const clearFilters = vi.fn();
    const setQuery = vi.fn();
    const setDrill = vi.fn();
    const setDeviceFilter = vi.fn();
    const unfoldSessionRow = vi.fn(() => true);

    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [lane], bots: [bot] }),
          lists: {
            rawLanes: [],
            lanes: [],
            current: 'Atlas',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          prefs: { ...depsFor().prefs, setView },
          pickProject,
          setSelectedKey,
          clearFilters,
          setQuery,
          setDrill,
          setDeviceFilter,
          unfoldSessionRow,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => callReveal({ kind: 'bot', id: 'b-sec' }));
    await settle();

    expect(pickProject).toHaveBeenCalledWith('Northwind');
    expect(setDeviceFilter).toHaveBeenCalledWith([]);
    expect(setQuery).toHaveBeenCalledWith('');
    expect(setDrill).toHaveBeenCalledWith(null);
    expect(setView).toHaveBeenCalledWith('sessions');
    expect(clearFilters).toHaveBeenCalled();
    expect(unfoldSessionRow).toHaveBeenCalledWith('/p/northwind::claude:claude:bot-sec');
    expect(setSelectedKey).toHaveBeenCalledWith('/p/northwind::claude:claude:bot-sec');
  });

  it.each([undefined, 10])('reveals a bot’s stand-in panel in Sessions, archived at %s', async (archivedAt) => {
    const lane = fx.lane({ id: '/p/northwind', project: 'Northwind', sessions: [] });
    const bot = botItem('b-rel', { archivedAt, slug: 'release', project: 'Northwind', worktree: lane.id });

    const setShowArchivedBots = vi.fn();
    const pickProject = vi.fn();
    const setView = vi.fn();
    const setSelectedKey = vi.fn();
    const unfoldSessionRow = vi.fn(() => true);

    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [lane], bots: [bot] }),
          lists: {
            rawLanes: [lane],
            lanes: [lane],
            current: 'Northwind',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          prefs: { ...depsFor().prefs, setView },
          setShowArchivedBots,
          pickProject,
          setSelectedKey,
          unfoldSessionRow,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => callReveal({ kind: 'bot', id: 'b-rel' }));
    await settle();

    expect(setShowArchivedBots.mock.calls).toEqual(archivedAt ? [[true]] : []);
    expect(pickProject).not.toHaveBeenCalled();
    expect(setView).toHaveBeenCalledWith('sessions');
    expect(unfoldSessionRow).toHaveBeenCalledWith('/p/northwind::bot:b-rel');
    expect(setSelectedKey).toHaveBeenCalledWith('/p/northwind::bot:b-rel');
  });

  it('clears session multi-selection when revealing a bot that was the focused row before leaving Sessions', async () => {
    const live = fx.session({ key: 'claude:claude:bot-sec', title: 'Security', bot: { id: 'b-sec', slug: 'security', name: 'Security', n: 3, current: true } });
    const other = fx.session({ key: 'claude:claude:other', title: 'Other work' });
    const lane = fx.lane({ id: '/p/northwind', project: 'Northwind', sessions: [live, other] });
    const bot = botItem('b-sec', { slug: 'security', project: 'Northwind', worktree: lane.id, session: live.key, n: 3 });
    const rows = [
      { key: `${lane.id}::${live.key}` },
      { key: `${lane.id}::${other.key}` },
    ];

    let state!: { view: string; selectedKey: string | null; pickedKeys: string[] };
    let selectRow!: (row: { key: string }, how: 'one' | 'toggle') => void;
    let switchView!: (v: 'sessions' | 'dashboards') => void;
    let callReveal!: (r: Reveal) => void;

    function Harness() {
      const [view, setView] = useState<'sessions' | 'dashboards'>('sessions');
      const [selectedKey, setSelectedKey] = useState<string | null>(null);
      const picks = usePicks(view === 'sessions' ? rows : null, selectedKey, setSelectedKey);
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [lane], bots: [bot] }),
          lists: {
            rawLanes: [lane],
            lanes: [lane],
            current: 'Northwind',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          prefs: { ...depsFor().prefs, view, setView: setView as MainRevealDeps['prefs']['setView'] },
          selectedKey,
          setSelectedKey,
          unpick: picks.clear,
        }),
      );
      state = { view, selectedKey, pickedKeys: picks.picked.map((r) => r.key) };
      selectRow = picks.select;
      switchView = setView;
      callReveal = (r) => reveal.current(r);
      return <div />;
    }

    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    // Multi-select with the bot row as focus, switch to Dashboards, then reveal the bot.
    act(() => selectRow(rows[1], 'one'));
    act(() => selectRow(rows[0], 'toggle'));
    expect(state.selectedKey).toBe(rows[0].key);
    expect(state.pickedKeys).toEqual([rows[0].key, rows[1].key]);

    act(() => switchView('dashboards'));
    expect(state.view).toBe('dashboards');

    act(() => callReveal({ kind: 'bot', id: 'b-sec' }));
    await settle();

    expect(state.view).toBe('sessions');
    expect(state.selectedKey).toBe(rows[0].key);
    expect(state.pickedKeys).toEqual([]);
  });
});

// Asked 2026-12-08: a snoozed pin is out of sight in Pinned until the chip on its heading lists it.
describe('useMainReveal snoozed pins', () => {
  it('opens the PRs view’s snoozed pins for a pinned PR whose review is snoozed, and only for that', async () => {
    const later = fx.NOW + 86_400_000;
    const snoozed = fx.prItem({ key: 'acme/web#1', number: 1, project: 'Northwind', reviewRequested: true, snoozedUntil: later });
    const awake = fx.prItem({ key: 'acme/web#2', number: 2, project: 'Northwind', reviewRequested: true });
    const loose = fx.prItem({ key: 'acme/web#3', number: 3, project: 'Northwind', reviewRequested: true, snoozedUntil: later });
    const unfoldSection = vi.fn();
    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [], prs: [snoozed, awake, loose] }),
          prPins: { set: new Set([snoozed.key, awake.key]) } as unknown as MainRevealDeps['prPins'],
          unfoldSection,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }
    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => callReveal({ kind: 'pr', key: awake.key }));
    act(() => callReveal({ kind: 'pr', key: loose.key }));
    await settle();
    expect(unfoldSection).not.toHaveBeenCalled();
    act(() => callReveal({ kind: 'pr', key: snoozed.key }));
    await settle();
    expect(unfoldSection).toHaveBeenCalledWith('snoozedPrPins');
  });
});

describe('useMainReveal by session key alone', () => {
  it('finds a live session’s lane when laneId is empty, clearing a machine filter when needed', async () => {
    const live = fx.session({ key: 'claude:a:parent', title: 'Astra 6.3 Usage Verification', archived: false });
    const lane = fx.lane({ id: '/p/codealong', project: 'Codealong', sessions: [live] });
    const setSelectedKey = vi.fn();
    const setDeviceFilter = vi.fn();
    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [lane] }),
          lists: {
            rawLanes: [],
            lanes: [],
            current: 'All projects',
            homes: new Map(),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          setSelectedKey,
          setDeviceFilter,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }
    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => callReveal({ kind: 'session', laneId: '', key: live.key }));
    await settle();
    expect(setDeviceFilter).toHaveBeenCalledWith([]);
    expect(setSelectedKey).toHaveBeenLastCalledWith(`${lane.id}::${live.key}`);
  });

  it('skips visitor lanes ordered before the home lane and selects the home project and row', async () => {
    const key = 'claude:a:parent';
    const visitor = fx.session({ key, title: 'Astra 6.3 Usage Verification', archived: false, visitor: 'Codealong' });
    const home = fx.session({ key, title: 'Astra 6.3 Usage Verification', archived: false });
    const visitorLane = fx.lane({ id: '/p/other', project: 'Other', sessions: [visitor] });
    const homeLane = fx.lane({ id: '/p/codealong', project: 'Codealong', sessions: [home] });
    const pickProject = vi.fn();
    const setSelectedKey = vi.fn();
    let callReveal: (r: Reveal) => void = () => {};
    function Harness() {
      const { reveal } = useMainReveal(
        depsFor({
          board: fx.board({ lanes: [visitorLane, homeLane] }),
          lists: {
            rawLanes: [visitorLane, homeLane],
            lanes: [visitorLane, homeLane],
            current: 'Other',
            homes: new Map([[key, { lane: homeLane, session: home }]]),
            groupedSecs: null,
            groupedPrs: null,
            groupedTodos: null,
          } as unknown as MainRevealDeps['lists'],
          pickProject,
          setSelectedKey,
        }),
      );
      callReveal = (r) => reveal.current(r);
      return <div />;
    }
    root = createRoot(document.body.appendChild(document.createElement('div')));
    act(() => root?.render(<Harness />));
    await settle();

    act(() => callReveal({ kind: 'session', laneId: '', key }));
    await settle();
    expect(pickProject).toHaveBeenCalledWith('Codealong');
    expect(setSelectedKey).toHaveBeenLastCalledWith(`${homeLane.id}::${key}`);
  });
});
